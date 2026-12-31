/*
 * hid.c - HID reports for DACs whose volume goes over them, through
 * IOHIDManager. It decides nothing: which device gets which bytes lives in
 * usb_volume/maker.rs. The device is opened without seizing it.
 *
 * A handle is used on one thread from open to close: input reports arrive on
 * that thread's run loop, in a mode of its own.
 */

#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/hid/IOHIDLib.h>

#include <stdint.h>
#include <stdlib.h>
#include <string.h>

/* Status codes shared with the Rust side (macos/hid.rs). */
enum {
    NF_HID_OK = 0,
    NF_HID_NOT_FOUND = 1,
    NF_HID_OPEN_FAILED = 2,
    NF_HID_TRANSFER_FAILED = 3
};

#define NF_HID_REPORT_MAX 256
#define NF_HID_QUEUE 16
#define NF_HID_MODE CFSTR("com.neutrafi.hid")

typedef struct {
    IOHIDDeviceRef device;
    uint8_t buffer[NF_HID_REPORT_MAX];
    uint8_t queue[NF_HID_QUEUE][NF_HID_REPORT_MAX];
    size_t lengths[NF_HID_QUEUE];
    size_t first;
    size_t count;
} NFHidSession;

static long number_property(IOHIDDeviceRef device, CFStringRef key) {
    CFTypeRef value = IOHIDDeviceGetProperty(device, key);
    long number = 0;
    if (value == NULL || CFGetTypeID(value) != CFNumberGetTypeID()
            || !CFNumberGetValue((CFNumberRef)value, kCFNumberLongType, &number)) {
        return -1;
    }
    return number;
}

static void input_report(void *context, IOReturn result, void *sender, IOHIDReportType type,
                         uint32_t report_id, uint8_t *report, CFIndex length) {
    (void)sender;
    (void)type;
    (void)report_id;
    NFHidSession *session = context;
    if (result != kIOReturnSuccess || length <= 0 || session->count == NF_HID_QUEUE) {
        return;
    }
    size_t at = (session->first + session->count) % NF_HID_QUEUE;
    size_t size = (size_t)length < NF_HID_REPORT_MAX ? (size_t)length : NF_HID_REPORT_MAX;
    memcpy(session->queue[at], report, size);
    session->lengths[at] = size;
    session->count++;
}

/*
 * Opens the HID interface of the USB device at `location_id` that takes output
 * reports of at least `output` bytes. Of several, the one with the largest.
 */
int nf_hid_open(uint32_t location_id, size_t output, void **handle) {
    *handle = NULL;
    IOHIDManagerRef manager = IOHIDManagerCreate(kCFAllocatorDefault, kIOHIDOptionsTypeNone);
    if (manager == NULL) {
        return NF_HID_NOT_FOUND;
    }
    IOHIDManagerSetDeviceMatching(manager, NULL);
    CFSetRef set = IOHIDManagerCopyDevices(manager);
    IOHIDDeviceRef match = NULL;
    long largest = 0;
    if (set != NULL) {
        CFIndex count = CFSetGetCount(set);
        const void **devices = calloc((size_t)count, sizeof(void *));
        if (devices != NULL) {
            CFSetGetValues(set, devices);
            for (CFIndex i = 0; i < count; i++) {
                IOHIDDeviceRef device = (IOHIDDeviceRef)devices[i];
                long size = number_property(device, CFSTR(kIOHIDMaxOutputReportSizeKey));
                if ((uint32_t)number_property(device, CFSTR(kIOHIDLocationIDKey)) == location_id
                        && size >= (long)output && size > largest) {
                    match = device;
                    largest = size;
                }
            }
            if (match != NULL) {
                CFRetain(match);
            }
            free(devices);
        }
        CFRelease(set);
    }
    CFRelease(manager);
    if (match == NULL) {
        return NF_HID_NOT_FOUND;
    }
    NFHidSession *session = calloc(1, sizeof(NFHidSession));
    if (session == NULL || IOHIDDeviceOpen(match, kIOHIDOptionsTypeNone) != kIOReturnSuccess) {
        free(session);
        CFRelease(match);
        return NF_HID_OPEN_FAILED;
    }
    session->device = match;
    IOHIDDeviceRegisterInputReportCallback(match, session->buffer, NF_HID_REPORT_MAX, input_report,
                                           session);
    IOHIDDeviceScheduleWithRunLoop(match, CFRunLoopGetCurrent(), NF_HID_MODE);
    *handle = session;
    return NF_HID_OK;
}

void nf_hid_close(void *handle) {
    NFHidSession *session = handle;
    if (session == NULL) {
        return;
    }
    IOHIDDeviceUnscheduleFromRunLoop(session->device, CFRunLoopGetCurrent(), NF_HID_MODE);
    IOHIDDeviceRegisterInputReportCallback(session->device, session->buffer, NF_HID_REPORT_MAX,
                                           NULL, NULL);
    IOHIDDeviceClose(session->device, kIOHIDOptionsTypeNone);
    CFRelease(session->device);
    free(session);
}

/* `report` starts with the report id; 0 means the device numbers no reports. */
int nf_hid_send(void *handle, const uint8_t *report, size_t length) {
    NFHidSession *session = handle;
    if (session == NULL || length < 2) {
        return NF_HID_TRANSFER_FAILED;
    }
    uint8_t id = report[0];
    /* Without report ids the id byte is not part of the report. */
    size_t skip = id == 0 ? 1 : 0;
    IOReturn result = IOHIDDeviceSetReport(session->device, kIOHIDReportTypeOutput, id,
                                           report + skip, (CFIndex)(length - skip));
    return result == kIOReturnSuccess ? NF_HID_OK : NF_HID_TRANSFER_FAILED;
}

/*
 * The next input report, waiting up to `milliseconds`. `*actual` is 0 when
 * none came.
 */
int nf_hid_receive(void *handle, uint8_t *data, size_t capacity, uint32_t milliseconds,
                   size_t *actual) {
    NFHidSession *session = handle;
    *actual = 0;
    if (session == NULL) {
        return NF_HID_TRANSFER_FAILED;
    }
    if (session->count == 0) {
        CFRunLoopRunInMode(NF_HID_MODE, (double)milliseconds / 1000.0, true);
    }
    if (session->count == 0) {
        return NF_HID_OK;
    }
    size_t size = session->lengths[session->first];
    size = size < capacity ? size : capacity;
    memcpy(data, session->queue[session->first], size);
    session->first = (session->first + 1) % NF_HID_QUEUE;
    session->count--;
    *actual = size;
    return NF_HID_OK;
}

/* The feature report `data[0]`, with that id in front of it. */
int nf_hid_feature(void *handle, uint8_t *data, size_t capacity, size_t *actual) {
    NFHidSession *session = handle;
    *actual = 0;
    if (session == NULL || capacity == 0) {
        return NF_HID_TRANSFER_FAILED;
    }
    CFIndex length = (CFIndex)capacity;
    IOReturn result = IOHIDDeviceGetReport(session->device, kIOHIDReportTypeFeature, data[0], data,
                                           &length);
    if (result != kIOReturnSuccess || length < 0) {
        return NF_HID_TRANSFER_FAILED;
    }
    *actual = (size_t)length;
    return NF_HID_OK;
}
