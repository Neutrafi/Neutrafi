// Which app a process belongs to, and listeners for apps that start or stop
// playing.

#import <AppKit/AppKit.h>
#import <CoreAudio/CoreAudio.h>
#import <Foundation/Foundation.h>

#include <dlfcn.h>
#include <libproc.h>
#include <stdatomic.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "shim_private.h"

// The process macOS holds responsible for `pid`: Safari for its WebKit GPU
// process, the browser for a Chromium helper. The function has no public
// header, so it is looked up; without it every process stands for itself.
static pid_t responsible_process(pid_t pid) {
    static pid_t (*lookup)(pid_t) = NULL;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        lookup = (pid_t(*)(pid_t))dlsym(RTLD_DEFAULT, "responsibility_get_pid_responsible_for_pid");
    });
    return lookup ? lookup(pid) : pid;
}

// An app of its own that another app only started, like a game from a
// launcher. A helper is not an .app, or lies inside the one of its owner.
static bool stands_alone(NSRunningApplication *app, NSRunningApplication *owner) {
    NSString *path = app.bundleURL.path;
    NSString *owner_path = owner.bundleURL.path;
    if (![path.pathExtension isEqualToString:@"app"]) {
        return false;
    }
    return !owner_path || ![path hasPrefix:[owner_path stringByAppendingString:@"/"]];
}

// The app that `pid` lies inside, for an app that another one carries: Zoom runs
// its meetings in the ZoomMeeting.app of its own bundle.
static NSString *enclosing_app(pid_t pid) {
    char path[PROC_PIDPATHINFO_MAXSIZE] = {0};
    if (proc_pidpath(pid, path, sizeof(path)) <= 0) {
        return nil;
    }
    char *inside = strstr(path, ".app/Contents/");
    if (!inside) {
        return nil;
    }
    const char *folder = inside + strlen(".app/Contents/");
    if (strncmp(folder, "Frameworks/", 11) != 0 && strncmp(folder, "Helpers/", 8) != 0) {
        return nil;
    }
    inside[strlen(".app")] = '\0';
    return [NSString stringWithUTF8String:path];
}

pid_t nf_dev_app_of_process(pid_t pid, const char *bundle_id, char *id, size_t id_len, char *name,
                            size_t name_len) {
    @autoreleasepool {
        NSRunningApplication *app =
            [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        NSString *identifier = bundle_id ? [NSString stringWithUTF8String:bundle_id] : nil;
        pid_t owner_pid = responsible_process(pid);
        if (owner_pid > 0 && owner_pid != pid) {
            NSRunningApplication *owner =
                [NSRunningApplication runningApplicationWithProcessIdentifier:owner_pid];
            if (owner.bundleIdentifier.length > 0 && !stands_alone(app, owner)) {
                app = owner;
                identifier = owner.bundleIdentifier;
                pid = owner_pid;
            }
        }
        NSString *outer = enclosing_app(pid);
        NSString *outer_identifier = outer ? [NSBundle bundleWithPath:outer].bundleIdentifier : nil;
        NSString *shown = nil;
        if (outer_identifier.length > 0) {
            identifier = outer_identifier;
            app = [NSRunningApplication runningApplicationsWithBundleIdentifier:identifier]
                      .firstObject;
            pid = app ? app.processIdentifier : pid;
            shown = outer.lastPathComponent.stringByDeletingPathExtension;
        }
        // The sound of a FaceTime call comes from a service that belongs to no app.
        if ([identifier isEqualToString:@"com.apple.avconferenced"]) {
            identifier = @"com.apple.FaceTime";
            shown = @"FaceTime";
        }
        if (identifier.length == 0) {
            identifier = app.bundleIdentifier;
        }
        // A command-line program has no bundle: its file name stands for it.
        char path[PROC_PIDPATHINFO_MAXSIZE] = {0};
        if (identifier.length == 0 && proc_pidpath(pid, path, sizeof(path)) > 0) {
            identifier = [NSString stringWithUTF8String:path].lastPathComponent;
        }
        strlcpy(id, identifier.UTF8String ?: "", id_len);
        if (name) {
            NSString *known = app.localizedName.length > 0 ? app.localizedName : shown;
            strlcpy(name, (known ?: identifier).UTF8String ?: "", name_len);
        }
        return pid;
    }
}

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
