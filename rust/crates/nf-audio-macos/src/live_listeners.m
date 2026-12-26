// Process-list and HAL overload listeners for the live tap. Callbacks run on
// HAL notification threads, not the IOProc, and only touch atomics or the
// registered callback.

#import <Foundation/Foundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreGraphics/CoreGraphics.h>
#include <stddef.h>
#include <stdlib.h>
#include <unistd.h>
#include "aggregate.h"
#include "live_private.h"

extern void nf_dropout_note_overload(void);

typedef void (*NFLiveProcessListFn)(void *ctx);

static NFLiveProcessListFn g_process_list_callback = NULL;
static void *g_process_list_context = NULL;

// Property address of the process list, shared with the live tap code in live.m.
AudioObjectPropertyAddress nf_live_process_list_address = {
    kAudioHardwarePropertyProcessObjectList,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain
};

static const AudioObjectPropertyAddress g_overload_address = {
    kAudioDeviceProcessorOverload,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain
};

// HAL notification thread, not the IOProc: one atomic increment in Rust.
static OSStatus overload_listener(AudioObjectID object,
                                  UInt32 count,
                                  const AudioObjectPropertyAddress addresses[],
                                  void *client_data) {
    (void)object; (void)count; (void)addresses; (void)client_data;
    nf_dropout_note_overload();
    return noErr;
}

// Count processor overloads of a device Neutrafi drives. Shared with group.m.
// A failed add only loses the count; audio is unaffected.
void nf_dropout_watch_device(AudioObjectID device) {
    if (device == kAudioObjectUnknown) return;
    AudioObjectAddPropertyListener(device, &g_overload_address, overload_listener, NULL);
}

void nf_dropout_unwatch_device(AudioObjectID device) {
    if (device == kAudioObjectUnknown) return;
    AudioObjectRemovePropertyListener(device, &g_overload_address, overload_listener, NULL);
}

static OSStatus process_list_listener(AudioObjectID object,
                                      UInt32 count,
                                      const AudioObjectPropertyAddress addresses[],
                                      void *client_data) {
    (void)object; (void)count; (void)addresses; (void)client_data;
    NFLiveProcessListFn callback = g_process_list_callback;
    if (callback) {
        callback(g_process_list_context);
    }
    return noErr;
}

int nf_live_process_listener_start(NFLiveProcessListFn callback,
                                   void *ctx,
                                   char *err,
                                   size_t err_len) {
    if (@available(macOS 14.4, *)) {
        if (g_process_list_callback) {
            nf_live_set_error(err, err_len, "a process listener is already running");
            return -1;
        }
        // The callback context is intentionally a plain pointer owned by the
        // caller; the Rust watcher leaks it if a HAL callback may still be in
        // flight, exactly like the device monitor.
        OSStatus status = AudioObjectAddPropertyListener(
            kAudioObjectSystemObject, &nf_live_process_list_address, process_list_listener, NULL);
        if (status != noErr) {
            nf_live_set_error(err, err_len, "cannot listen for process changes");
            return -2;
        }
        g_process_list_context = ctx;
        g_process_list_callback = callback;
        return 0;
    }
    nf_live_set_error(err, err_len, "process changes require macOS 14.4 or newer");
    return -2;
}

static const AudioObjectPropertyAddress g_plays_address = {
    kAudioProcessPropertyIsRunningOutput,
    kAudioObjectPropertyScopeGlobal,
    kAudioObjectPropertyElementMain
};

// macOS 27 never reports a change of IsRunningOutput, only of IsRunning and of
// the devices of the process, so listen for every change.
static const AudioObjectPropertyAddress g_any_change_address = {
    kAudioObjectPropertySelectorWildcard,
    kAudioObjectPropertyScopeWildcard,
    kAudioObjectPropertyElementWildcard
};

// The processes with a listener. Only the watcher thread touches them.
static AudioObjectID *g_listened = NULL;
static UInt32 g_listened_count = 0;

// Every process that Core Audio knows, without this one. The caller frees it.
static AudioObjectID *copy_other_processes(UInt32 *count) {
    *count = 0;
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &nf_live_process_list_address, 0, NULL,
                                       &size) != noErr || size == 0) {
        return NULL;
    }
    AudioObjectID *processes = malloc(size);
    if (!processes) return NULL;
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &nf_live_process_list_address, 0, NULL, &size,
                                   processes) != noErr) {
        free(processes);
        return NULL;
    }
    for (UInt32 index = 0; index < size / sizeof(AudioObjectID); index++) {
        UInt32 pid = 0;
        if (nf_process_pid(processes[index], &pid) == noErr && (pid_t)pid != getpid()) {
            processes[(*count)++] = processes[index];
        }
    }
    return processes;
}

// True while another process has a running output, also a silent one: that one
// keeps the Mac awake by itself.
bool nf_live_others_play(void) {
    UInt32 count = 0;
    AudioObjectID *processes = copy_other_processes(&count);
    bool plays = false;
    for (UInt32 index = 0; index < count && !plays; index++) {
        UInt32 running = 0;
        UInt32 size = sizeof(running);
        plays = AudioObjectGetPropertyData(processes[index], &g_plays_address, 0, NULL, &size, &running) ==
                    noErr && running != 0;
    }
    free(processes);
    return plays;
}

void nf_live_stop_listening_for_play(void) {
    for (UInt32 index = 0; index < g_listened_count; index++) {
        // Fails for a process that has ended, which took its listener along.
        AudioObjectRemovePropertyListener(g_listened[index], &g_any_change_address, process_list_listener, NULL);
    }
    free(g_listened);
    g_listened = NULL;
    g_listened_count = 0;
}

// Call the process-list callback when a process that runs now starts or ends its
// output. Call it again when the process list changed.
void nf_live_listen_for_play(void) {
    nf_live_stop_listening_for_play();
    g_listened = copy_other_processes(&g_listened_count);
    for (UInt32 index = 0; index < g_listened_count; index++) {
        AudioObjectAddPropertyListener(g_listened[index], &g_any_change_address, process_list_listener, NULL);
    }
}

// Seconds since the last key, click or movement, also from a remote session.
double nf_live_seconds_without_input(void) {
    return CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateCombinedSessionState,
                                                  kCGAnyInputEventType);
}

void nf_live_process_listener_stop(void) {
    if (!g_process_list_callback) {
        return;
    }
    AudioObjectRemovePropertyListener(
        kAudioObjectSystemObject, &nf_live_process_list_address, process_list_listener, NULL);
    g_process_list_callback = NULL;
    g_process_list_context = NULL;
}
