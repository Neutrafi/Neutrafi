// Listeners for apps that start or stop playing.

#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>

#include <stdatomic.h>
#include <stdlib.h>
#include <unistd.h>

#include "shim_private.h"

static const AudioObjectPropertyAddress g_system_addresses[] = {
    {kAudioHardwarePropertyProcessObjectList, kAudioObjectPropertyScopeGlobal,
     kAudioObjectPropertyElementMain},
    {kAudioHardwarePropertyServiceRestarted, kAudioObjectPropertyScopeGlobal,
     kAudioObjectPropertyElementMain},
};
#define NF_APPS_SYSTEM_LISTENERS 2

// macOS 27 never reports a change of IsRunningOutput, only of IsRunning and of
// the devices of the process, so listen for every change.
static const AudioObjectPropertyAddress g_any_change = {
    kAudioObjectPropertySelectorWildcard,
    kAudioObjectPropertyScopeWildcard,
    kAudioObjectPropertyElementWildcard,
};

static NFAppsChangedFn g_apps_changed = NULL;
static void *g_apps_context = NULL;
static atomic_bool g_apps_restarted = false;
// The processes with a listener. Only the caller's one thread touches them.
static AudioObjectID *g_heard = NULL;
static uint32_t g_heard_count = 0;

static OSStatus apps_listener(AudioObjectID object, UInt32 count,
                              const AudioObjectPropertyAddress addresses[], void *client_data) {
    (void)client_data;
    for (UInt32 index = 0; object == kAudioObjectSystemObject && index < count; index++) {
        if (addresses[index].mSelector == kAudioHardwarePropertyServiceRestarted) {
            atomic_store(&g_apps_restarted, true);
        }
    }
    g_apps_changed(g_apps_context);
    return noErr;
}

static bool contains(const AudioObjectID *objects, uint32_t count, AudioObjectID wanted) {
    for (uint32_t index = 0; index < count; index++) {
        if (objects[index] == wanted) {
            return true;
        }
    }
    return false;
}

int nf_devices_apps_listen_start(NFAppsChangedFn changed, void *context) {
    if (@available(macOS 14.4, *)) {
        g_apps_changed = changed;
        g_apps_context = context;
        for (int index = 0; index < NF_APPS_SYSTEM_LISTENERS; index++) {
            if (AudioObjectAddPropertyListener(kAudioObjectSystemObject, &g_system_addresses[index],
                                               apps_listener, NULL) != noErr) {
                nf_devices_apps_listen_stop();
                return 1;
            }
        }
        nf_devices_apps_listen_refresh();
        return 0;
    }
    return 2;
}

// Listen to the processes that are new since the last call. The listeners of
// the others stay, so no change is missed. One that ended took its own along.
void nf_devices_apps_listen_refresh(void) {
    if (atomic_exchange(&g_apps_restarted, false)) {
        // Every process has a new id after a restart of the audio service.
        g_heard_count = 0;
    }
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &g_system_addresses[0], 0, NULL,
                                       &size) != noErr) {
        return;
    }
    AudioObjectID *processes = malloc(size > 0 ? size : 1);
    if (!processes) {
        return;
    }
    if (size > 0 && AudioObjectGetPropertyData(kAudioObjectSystemObject, &g_system_addresses[0], 0,
                                               NULL, &size, processes) != noErr) {
        free(processes);
        return;
    }
    uint32_t heard = 0;
    for (uint32_t index = 0; index < size / sizeof(AudioObjectID); index++) {
        AudioObjectID process = processes[index];
        if (!contains(g_heard, g_heard_count, process)) {
            uint32_t pid = 0;
            // Neutrafi's own changes say nothing about other apps.
            if (nf_dev_get_uint32(process, kAudioProcessPropertyPID,
                                  kAudioObjectPropertyScopeGlobal, &pid) != noErr ||
                (pid_t)pid == getpid() ||
                AudioObjectAddPropertyListener(process, &g_any_change, apps_listener, NULL) !=
                    noErr) {
                continue;
            }
        }
        processes[heard++] = process;
    }
    free(g_heard);
    g_heard = processes;
    g_heard_count = heard;
}

void nf_devices_apps_listen_stop(void) {
    for (int index = 0; index < NF_APPS_SYSTEM_LISTENERS; index++) {
        AudioObjectRemovePropertyListener(kAudioObjectSystemObject, &g_system_addresses[index],
                                          apps_listener, NULL);
    }
    for (uint32_t index = 0; index < g_heard_count; index++) {
        AudioObjectRemovePropertyListener(g_heard[index], &g_any_change, apps_listener, NULL);
    }
    free(g_heard);
    g_heard = NULL;
    g_heard_count = 0;
    // g_apps_changed stays: a callback already in flight still reads it.
}
