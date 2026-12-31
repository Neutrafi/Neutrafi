use super::*;

fn volume(level: f32, muted: bool) -> SinkVolume {
    sink_volume_for(level, muted)
}

fn same(actual: &SinkVolume, expected: &SinkVolume) -> bool {
    actual.same(expected)
}

#[test]
fn copied_linux_node_names_match_the_engine() {
    assert_eq!(
        nf_devices::LINUX_SINK_NODE_NAME,
        nf_audio_linux::SINK_NODE_NAME
    );
    assert_eq!(
        nf_devices::LINUX_OUTPUT_NODE_NAME,
        nf_audio_linux::OUTPUT_NODE_NAME
    );
}

#[test]
fn device_level_is_the_cube_root_of_the_sink_channel() {
    for level in [0.0_f32, 0.1, 0.25, 0.5, 0.8, 1.0] {
        let round_trip = device_level(sink_channel(level));
        assert!((round_trip - level).abs() < 1e-6, "{level}");
    }
    assert!((sink_channel(0.5) - 0.125).abs() < 1e-6);
    assert!((device_level(0.125) - 0.5).abs() < 1e-6);
}

#[test]
fn out_of_range_values_are_clamped() {
    assert_eq!(sink_channel(2.0), 1.0);
    assert_eq!(device_level(-1.0), 0.0);
}

#[test]
fn the_loudest_channel_sets_the_device_level() {
    let volume = SinkVolume {
        volumes: vec![0.125, 0.001],
        mute: false,
    };
    assert!((loudest_device_level(&volume) - 0.5).abs() < 1e-6);
}

#[test]
fn a_different_level_or_mute_is_a_change() {
    let base = sink_volume_for(0.5, false);
    assert!(!base.same(&sink_volume_for(0.6, false)));
    assert!(!base.same(&sink_volume_for(0.5, true)));
}

#[test]
fn a_drag_ignores_late_device_reports_and_writes_only_the_newest_value() {
    let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
    let stale_ticket = bridge.report_begin().expect("idle monitor");
    assert!(bridge.sink_changed(volume(0.4, false)));
    assert!(same(
        &bridge.take_write().expect("first write"),
        &volume(0.4, false)
    ));
    assert!(bridge.report_begin().is_none(), "a write is running");
    assert!(bridge.sink_changed(volume(0.5, false)));
    assert!(bridge.sink_changed(volume(0.8, false)));
    assert!(
        bridge.take_write().is_none(),
        "the newest drag waits for the writer"
    );
    assert!(
        bridge
            .device_reported(volume(0.25, false), stale_ticket)
            .is_none(),
        "a late device report never goes back to the sink"
    );
    assert!(
        bridge.write_finished(Ok(volume(0.4, false))).is_none(),
        "do not settle on an intermediate write while a newer value is queued"
    );
    assert!(same(
        &bridge.take_write().expect("queued write"),
        &volume(0.8, false)
    ));
    assert!(bridge
        .device_reported(volume(0.4, false), stale_ticket)
        .is_none());
    let settled = bridge
        .write_finished(Ok(volume(0.8, false)))
        .expect("settle after the last write");
    assert!(same(&settled, &volume(0.8, false)));
    assert!(
        bridge.report_begin().is_none(),
        "own result is not shown yet"
    );
    bridge.settle_finished();
    let ticket = bridge.report_begin().expect("idle again");
    assert!(bridge.device_reported(volume(0.8, false), ticket).is_none());
    assert!(bridge.take_write().is_none());
}

#[test]
fn a_device_knob_during_idle_mirrors_to_the_sink_without_writing_back() {
    let mut bridge = VolumeBridge::new(Some(volume(0.5, false)));
    let ticket = bridge.report_begin().expect("idle monitor");
    assert!(bridge.device_reported(volume(0.5, false), ticket).is_none());
    let ticket = bridge.report_begin().expect("idle monitor");
    let mirrored = bridge
        .device_reported(volume(0.7, false), ticket)
        .expect("new device level");
    assert!(same(&mirrored, &volume(0.7, false)));
    let ticket = bridge.report_begin().expect("idle monitor");
    assert!(bridge.device_reported(volume(0.7, false), ticket).is_none());
    assert!(
        bridge.take_write().is_none(),
        "device changes never write back"
    );
}

#[test]
fn a_rounded_device_result_settles_the_sink_without_a_rewrite_loop() {
    let requested = volume(0.6, false);
    // pactl stores the device level as a whole number on a 65536 scale.
    let raw = (loudest_device_level(&requested) * 65536.0).round() / 65536.0;
    let taken = sink_volume_for(raw, false);
    let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
    assert!(bridge.sink_changed(requested));
    assert!(bridge.take_write().is_some());
    let settled = bridge
        .write_finished(Ok(taken.clone()))
        .expect("sink shows what the device took");
    assert!(same(&settled, &taken));
    bridge.settle_finished();
    let ticket = bridge.report_begin().expect("idle monitor");
    assert!(bridge.device_reported(taken.clone(), ticket).is_none());
    assert!(
        !bridge.sink_changed(taken),
        "the settled value is not written back to the device"
    );
}

#[test]
fn a_coarse_device_result_shows_the_device_value_on_the_sink() {
    let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
    assert!(bridge.sink_changed(volume(0.6, false)));
    assert!(bridge.take_write().is_some());
    let taken = volume(0.5, false);
    let settled = bridge.write_finished(Ok(taken.clone())).expect("settle");
    assert!(same(&settled, &taken));
    bridge.settle_finished();
}

#[test]
fn mute_follows_the_same_rule_as_level() {
    let starting = volume(0.5, false);
    let muted = volume(0.5, true);
    let mut bridge = VolumeBridge::new(Some(starting.clone()));
    let stale_ticket = bridge.report_begin().expect("idle monitor");
    assert!(bridge.sink_changed(muted.clone()));
    assert!(bridge.take_write().is_some());
    assert!(bridge
        .device_reported(starting.clone(), stale_ticket)
        .is_none());
    let settled = bridge.write_finished(Ok(muted.clone())).expect("settle");
    assert!(settled.mute);
    bridge.settle_finished();
    let ticket = bridge.report_begin().expect("idle monitor");
    assert!(bridge.device_reported(muted, ticket).is_none());
    let ticket = bridge.report_begin().expect("idle monitor");
    let mirrored = bridge
        .device_reported(starting, ticket)
        .expect("an outside unmute reaches the sink");
    assert!(!mirrored.mute);
}

#[test]
fn an_outside_change_right_after_a_drag_mirrors_to_the_sink() {
    let mut bridge = VolumeBridge::new(Some(volume(0.2, false)));
    let before_drag = bridge.report_begin().expect("idle monitor");
    assert!(bridge.sink_changed(volume(0.6, false)));
    assert!(bridge.take_write().is_some());
    assert!(bridge.write_finished(Ok(volume(0.6, false))).is_some());
    bridge.settle_finished();
    assert!(
        bridge
            .device_reported(volume(0.3, false), before_drag)
            .is_none(),
        "a read from before the drag is stale"
    );
    let ticket = bridge.report_begin().expect("idle monitor");
    let mirrored = bridge
        .device_reported(volume(0.3, false), ticket)
        .expect("the outside change reaches the sink");
    assert!(same(&mirrored, &volume(0.3, false)));
    assert!(bridge.take_write().is_none());
}

#[test]
fn a_failing_write_settles_the_sink_back_to_the_device_and_clears_busy() {
    let device = volume(0.5, false);
    let mut bridge = VolumeBridge::new(Some(device.clone()));
    assert!(bridge.sink_changed(volume(0.9, false)));
    assert!(bridge.take_write().is_some());
    let settled = bridge
        .write_finished(Err(()))
        .expect("sink returns to the device level");
    assert!(same(&settled, &device));
    bridge.settle_finished();
    let ticket = bridge.report_begin().expect("idle again after a failure");
    assert!(bridge.device_reported(device, ticket).is_none());
    assert!(
        bridge.take_write().is_none(),
        "a failed write is not retried"
    );
    assert!(bridge.sink_changed(volume(0.6, false)));
    assert!(bridge.take_write().is_some());
}

#[test]
fn volume_functions_use_the_device_not_software_while_the_engine_relinks() {
    use crate::correction_commands::CorrectionControl;
    use nf_devices::{sample_output, DeviceBackend, DeviceMute, DeviceVolume, FakeBackend};

    let mut device = sample_output("dev-a", "Desk A");
    device.is_default_output = true;
    device.volume = Some(DeviceVolume {
        level: 0.4,
        writable: true,
        path: "usb".to_string(),
    });
    device.mute = Some(DeviceMute {
        muted: false,
        writable: true,
    });
    let backend = FakeBackend::with_devices(vec![device]);
    let software = Mutex::new(CorrectionControl::default());
    software.lock().unwrap().set_software_volume(0.9).unwrap();

    let now = crate::volume_control::current(&backend, &software, true);
    assert_eq!(now.path, "usb");
    assert_eq!(now.level, 0.4);
    assert!(!now.muted);

    let step = crate::volume_control::step(&backend, &software, 0.02, true).unwrap();
    assert_eq!(step.path, "usb");
    assert!((step.level - 0.42).abs() < 1e-5);
    assert_eq!(
        backend.get_volume("dev-a").unwrap().unwrap().level,
        step.level
    );
    assert_eq!(
        software.lock().unwrap().software_volume(),
        0.9,
        "nothing is saved to software volume"
    );

    let muted = crate::volume_control::toggle_mute(&backend, &software, true).unwrap();
    assert!(muted.muted);
    assert!(backend.get_mute("dev-a").unwrap().unwrap().muted);
    assert!(
        !software.lock().unwrap().software_muted(),
        "mute stays on the device"
    );
}

#[test]
fn a_failing_write_with_a_newer_drag_keeps_that_drag_queued() {
    let mut bridge = VolumeBridge::new(Some(volume(0.5, false)));
    assert!(bridge.sink_changed(volume(0.9, false)));
    assert!(bridge.take_write().is_some());
    assert!(bridge.sink_changed(volume(0.6, false)));
    assert!(bridge.write_finished(Err(())).is_none());
    assert!(same(
        &bridge.take_write().expect("newest drag still runs"),
        &volume(0.6, false)
    ));
}

#[test]
fn a_device_control_at_zero_does_not_silence_the_sink() {
    let at = |path: &str| DeviceVolume {
        level: 0.0,
        writable: true,
        path: path.to_string(),
    };
    for path in ["usb", "midi"] {
        let shown = sink_volume_for(shown_level(&at(path)), false);
        assert!(shown.volumes.iter().all(|channel| *channel > 0.0), "{path}");
        // It still reads as 0 % on the pactl scale.
        assert!(device_level(shown.volumes[0]) < 0.005, "{path}");
    }
    assert_eq!(shown_level(&at("system")), 0.0);
    assert_eq!(shown_level(&at("hardware")), 0.0);
}

#[test]
fn a_step_after_the_knob_moved_starts_at_the_real_level() {
    let close = |level: f32, want: f32| assert!((level - want).abs() < 1e-5, "{level}, {want}");
    // The sink shows 60 %, the knob is at 20 %, one step up.
    close(level_to_write(0.65, Some(0.6), Some(0.2)), 0.25);
    close(level_to_write(0.55, Some(0.6), Some(0.9)), 0.85);
    close(level_to_write(0.65, Some(0.6), Some(0.02)), 0.07);
    close(level_to_write(0.1, Some(0.6), Some(0.2)), 0.0);
    close(level_to_write(1.0, Some(0.2), Some(0.6)), 1.0);
    // Rounding is not a turned knob, and silence is silence.
    close(level_to_write(0.65, Some(0.6), Some(0.595)), 0.65);
    close(level_to_write(0.0, Some(0.6), Some(0.9)), 0.0);
    close(level_to_write(0.4, None, Some(0.9)), 0.4);
    close(level_to_write(0.4, Some(0.6), None), 0.4);
}

#[test]
fn a_step_queued_during_a_write_stays_a_step() {
    let mut bridge = VolumeBridge::new(Some(volume(0.6, false)));
    assert!(bridge.sink_changed(volume(0.65, false)));
    assert!(bridge.take_write().is_some());
    assert!(bridge.sink_changed(volume(0.7, false)));
    // The knob was at 20 %, so the first step wrote 25 %.
    assert!(bridge.write_finished(Ok(volume(0.25, false))).is_none());
    let next = bridge.take_write().expect("queued step");
    let level = level_to_write(
        loudest_device_level(&next),
        bridge.known_level(),
        Some(0.25),
    );
    assert!((level - 0.3).abs() < 1e-5, "{level}");
    assert!(bridge.write_finished(Ok(volume(0.3, false))).is_some());
    bridge.settle_finished();
    assert!((bridge.known_level().unwrap() - 0.3).abs() < 1e-5);
}
