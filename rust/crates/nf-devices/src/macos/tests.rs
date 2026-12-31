use super::*;
use crate::types::DeviceEvent;
use std::sync::mpsc;

#[test]
fn ffi_structs_have_stable_plain_c_layout() {
    assert_eq!(std::mem::offset_of!(FfiProcessInfo, bundle_id), 4);
    assert_eq!(std::mem::offset_of!(FfiProcessInfo, name), 4 + NAME_MAX);
    assert_eq!(
        std::mem::offset_of!(FfiProcessInfo, running_output),
        4 + NAME_MAX * 2
    );
    assert_eq!(
        std::mem::offset_of!(FfiProcessInfo, object_id),
        4 + NAME_MAX * 2 + 4
    );
    assert!(std::mem::size_of::<FfiDeviceInfo>() > 0);
}

#[test]
fn macos_backend_lists_devices_without_touching_the_default() {
    let backend = MacOsBackend::new();
    match backend.list_devices() {
        Ok(devices) => {
            eprintln!("CoreAudio reported {} devices", devices.len());
            assert!(devices.iter().all(|device| !device.name.is_empty()));
        }
        Err(error) => {
            // CI and headless sessions may expose no HAL at all. The test
            // must not fail the workspace for a missing audio server.
            eprintln!("skipping device list: {error}");
        }
    }
}

#[test]
fn our_own_aggregate_devices_are_not_listed() {
    let named = |uid: &str| {
        let mut info = FfiDeviceInfo {
            output_channels: 2,
            ..FfiDeviceInfo::default()
        };
        for (to, from) in info.uid.iter_mut().zip(uid.bytes()) {
            *to = from as c_char;
        }
        info
    };
    let listed = devices_from(vec![
        named("com.neutrafi.live.21C4B11F"),
        named("BuiltInSpeakerDevice"),
        named("com.neutrafi.group.21C4B11F"),
        named("com.neutrafi.measure.21C4B11F"),
    ]);
    let uids: Vec<&str> = listed.iter().map(|device| device.uid.as_str()).collect();
    assert_eq!(uids, ["BuiltInSpeakerDevice"]);
}

/// `AudioStreamBasicDescription`.
#[repr(C)]
struct StreamFormat {
    sample_rate: f64,
    format: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

unsafe extern "C" {
    fn nf_dev_can_replace_format(
        current: *const StreamFormat,
        offered: *const StreamFormat,
    ) -> bool;
    fn nf_dev_output_event(selector: u32) -> u32;
}

#[test]
fn a_bit_depth_change_stays_on_mixable_pcm_with_the_same_channels() {
    const SIGNED: u32 = 1 << 2;
    const NON_MIXABLE: u32 = 1 << 6;
    let format = |format: &[u8; 4], channels: u32, flags: u32| StreamFormat {
        sample_rate: 48_000.0,
        format: u32::from_be_bytes(*format),
        flags,
        bytes_per_packet: 0,
        frames_per_packet: 1,
        bytes_per_frame: 0,
        channels,
        bits: 16,
        reserved: 0,
    };
    let current = format(b"lpcm", 2, SIGNED);
    // SAFETY: both pointers are to live locals laid out as AudioStreamBasicDescription.
    let allowed = |current: &StreamFormat, offered: &StreamFormat| unsafe {
        nf_dev_can_replace_format(current, offered)
    };
    assert!(allowed(&current, &format(b"lpcm", 2, SIGNED)));
    assert!(
        !allowed(&current, &format(b"cac3", 2, SIGNED)),
        "AC-3 over HDMI"
    );
    assert!(!allowed(&current, &format(b"lpcm", 8, SIGNED)));
    assert!(!allowed(
        &current,
        &format(b"lpcm", 2, SIGNED | NON_MIXABLE)
    ));
    assert!(
        !allowed(&format(b"cac3", 2, SIGNED), &current),
        "a bitstream is left alone"
    );
}

#[test]
fn a_new_rate_or_channel_count_of_the_output_in_use_is_a_device_change() {
    // SAFETY: the shim compares numbers and touches nothing else.
    let event = |selector: &[u8; 4]| unsafe { nf_dev_output_event(u32::from_be_bytes(*selector)) };
    assert_eq!(event(b"nsrt"), 0, "nominal sample rate");
    assert_eq!(event(b"slay"), 0, "stream configuration");
    for level in [b"volm", b"vmvc", b"mute"] {
        assert_eq!(event(level), 3);
    }
}

fn wait_for_volume_event(receiver: &mpsc::Receiver<DeviceEvent>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match receiver.recv_timeout(left) {
            Ok(DeviceEvent::Volume) => return,
            Ok(_) => {}
            Err(error) => panic!("no volume event from the Core Audio monitor: {error}"),
        }
    }
    panic!("no volume event from the Core Audio monitor");
}

#[test]
#[ignore = "needs the real macOS audio device and changes its mute briefly"]
fn monitor_reports_volume_changes_from_outside() {
    let backend = MacOsBackend::new();
    let monitor = backend.monitor().expect("monitor");
    let uid = backend
        .default_output_uid()
        .expect("default output")
        .expect("a default output");
    let original = backend
        .get_mute(&uid)
        .expect("read mute")
        .expect("a mute control");
    if !original.writable {
        panic!("the default output mute is not writable");
    }
    backend
        .set_mute(&uid, !original.muted)
        .expect("toggle mute");
    wait_for_volume_event(&monitor.receiver);
    backend
        .set_mute(&uid, original.muted)
        .expect("restore mute");
    wait_for_volume_event(&monitor.receiver);
}

unsafe extern "C" {
    fn nf_dev_app_of_process(
        pid: i32,
        bundle_id: *const c_char,
        id: *mut c_char,
        id_len: usize,
        name: *mut c_char,
        name_len: usize,
    ) -> i32;
}

fn app_of(pid: i32, bundle_id: Option<&CStr>) -> (i32, String, String) {
    let (mut id, mut name) = ([0; NAME_MAX], [0; NAME_MAX]);
    // SAFETY: the bundle id is null or a live C string, and both buffers go with their length.
    let app = unsafe {
        nf_dev_app_of_process(
            pid,
            bundle_id.map_or(std::ptr::null(), CStr::as_ptr),
            id.as_mut_ptr(),
            id.len(),
            name.as_mut_ptr(),
            name.len(),
        )
    };
    (app, c_string(&id), c_string(&name))
}

#[test]
fn a_process_that_belongs_to_no_app_keeps_its_own_identifier() {
    // No process has this number.
    let gone = i32::MAX - 1;
    let same = "com.example.player".to_string();
    assert_eq!(
        app_of(gone, Some(c"com.example.player")),
        (gone, same.clone(), same)
    );
    assert_eq!(app_of(gone, None), (gone, String::new(), String::new()));
}

#[test]
fn a_program_without_a_bundle_still_has_an_identifier() {
    let (app, id, name) = app_of(std::process::id() as i32, None);
    assert!(app > 0 && !id.is_empty() && !name.is_empty());
}

#[test]
fn the_service_that_plays_a_call_is_facetime() {
    let gone = i32::MAX - 1;
    assert_eq!(
        app_of(gone, Some(c"com.apple.avconferenced")),
        (
            gone,
            "com.apple.FaceTime".to_string(),
            "FaceTime".to_string()
        )
    );
}

#[test]
fn an_app_inside_another_one_is_the_outer_app() {
    let folder = std::env::temp_dir().join(format!("nf-nested-app-{}", std::process::id()));
    let contents = folder.join("Outer.app/Contents");
    let inner = contents.join("Frameworks/Inner.app/Contents/MacOS");
    std::fs::create_dir_all(&inner).expect("create the bundles");
    std::fs::write(
        contents.join("Info.plist"),
        r#"<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.example.outer</string></dict></plist>"#,
    )
    .expect("write the property list");
    std::fs::copy("/bin/sleep", inner.join("Inner")).expect("copy a program");
    let mut child = std::process::Command::new(inner.join("Inner"))
        .arg("30")
        .spawn()
        .expect("start the inner app");
    let pid = child.id() as i32;
    let app = app_of(pid, Some(c"com.example.inner"));
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(
        app,
        (pid, "com.example.outer".to_string(), "Outer".to_string())
    );
}

#[test]
fn the_apps_listener_starts_and_ends_with_its_monitor() {
    let (changes, stop) = apps::listen();
    // Other processes may report a change here at any time.
    assert_ne!(
        changes.recv_timeout(std::time::Duration::from_millis(100)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    stop();
    let _ = changes.try_iter().count();
    assert_eq!(changes.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}
