/*
 * report.c - the controls Core Audio publishes for one device, for the device
 * report. Reads properties only and sets none.
 */

#include <CoreAudio/CoreAudio.h>
#include <CoreFoundation/CoreFoundation.h>

#include <stdint.h>
#include <stdlib.h>

enum { NF_REPORT_NO_DEVICE = -1 };

typedef struct {
    uint32_t class_id;
    uint32_t scope;
    uint32_t element;
    uint8_t has_range;
    double min_db;
    double max_db;
} NFReportControl;

static OSStatus read_property(AudioObjectID object, AudioObjectPropertySelector selector,
                              UInt32 size, void *out) {
    AudioObjectPropertyAddress address = {selector, kAudioObjectPropertyScopeGlobal,
                                          kAudioObjectPropertyElementMain};
    return AudioObjectGetPropertyData(object, &address, 0, NULL, &size, out);
}

static AudioObjectID device_of(const char *uid) {
    CFStringRef name = CFStringCreateWithCString(kCFAllocatorDefault, uid, kCFStringEncodingUTF8);
    if (name == NULL) {
        return kAudioObjectUnknown;
    }
    AudioObjectPropertyAddress address = {kAudioHardwarePropertyTranslateUIDToDevice,
                                          kAudioObjectPropertyScopeGlobal,
                                          kAudioObjectPropertyElementMain};
    AudioObjectID device = kAudioObjectUnknown;
    UInt32 size = sizeof(device);
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &address, sizeof(name), &name, &size,
                                   &device) != noErr) {
        device = kAudioObjectUnknown;
    }
    CFRelease(name);
    return device;
}

/*
 * Writes at most `capacity` controls; `*count` is the number written. Returns
 * an OSStatus, or NF_REPORT_NO_DEVICE when Core Audio knows no such UID.
 */
int32_t nf_report_controls(const char *uid, NFReportControl *out, size_t capacity, size_t *count) {
    if (uid == NULL || out == NULL || count == NULL) {
        return NF_REPORT_NO_DEVICE;
    }
    *count = 0;
    AudioObjectID device = device_of(uid);
    if (device == kAudioObjectUnknown) {
        return NF_REPORT_NO_DEVICE;
    }
    AudioObjectPropertyAddress address = {kAudioObjectPropertyControlList,
                                          kAudioObjectPropertyScopeGlobal,
                                          kAudioObjectPropertyElementMain};
    UInt32 size = 0;
    OSStatus status = AudioObjectGetPropertyDataSize(device, &address, 0, NULL, &size);
    if (status != noErr || size == 0) {
        return status;
    }
    AudioObjectID *controls = malloc(size);
    if (controls == NULL) {
        return kAudio_MemFullError;
    }
    status = AudioObjectGetPropertyData(device, &address, 0, NULL, &size, controls);
    if (status == noErr) {
        size_t total = size / sizeof(AudioObjectID);
        for (size_t i = 0; i < total && *count < capacity; i++) {
            NFReportControl control = {0};
            if (read_property(controls[i], kAudioObjectPropertyClass, sizeof(control.class_id),
                              &control.class_id) != noErr) {
                continue;
            }
            read_property(controls[i], kAudioControlPropertyScope, sizeof(control.scope),
                          &control.scope);
            read_property(controls[i], kAudioControlPropertyElement, sizeof(control.element),
                          &control.element);
            AudioValueRange range = {0};
            if (read_property(controls[i], kAudioLevelControlPropertyDecibelRange, sizeof(range),
                              &range) == noErr) {
                control.has_range = 1;
                control.min_db = range.mMinimum;
                control.max_db = range.mMaximum;
            }
            out[(*count)++] = control;
        }
    }
    free(controls);
    return status;
}
