//! `platform-support.json` says which feature works on which system. The guide
//! and the UI tests read it; here it must match what this build reports.

use nf_devices::DeviceError;
use std::collections::BTreeMap;
use std::path::Path;

/// What the code of this system says, for every row of the table.
fn reported() -> BTreeMap<&'static str, bool> {
    let backend = nf_devices::platform_backend();
    let apps = nf_devices::offered_process_capability();
    // A refusal by name, not by a missing device: nothing is written.
    let fixed_buffer = matches!(
        backend.set_buffer_frames("", 0),
        Err(DeviceError::Unsupported(reason)) if reason.contains("buffer size")
    );
    let counts = crate::dropout_counters::status()
        .counts
        .expect("dropout counts");
    let audio_unit = crate::plugin_scan::default_roots(Some(Path::new("home")), &|_| None)
        .iter()
        .any(|root| root.format == "AU");
    BTreeMap::from([
        (
            "liveCorrection",
            crate::host_commands::live_correction_supported(),
        ),
        (
            "roomMeasurement",
            crate::host_commands::room_measurement_supported(),
        ),
        (
            "bitPerfect",
            crate::host_commands::host_permissions().bit_perfect,
        ),
        ("appLevels", apps.per_app_volume && apps.per_app_mute),
        ("appBoost", apps.max_level > 100),
        ("exclusions", apps.exclusions),
        ("ducking", apps.ducking),
        ("outputGroups", crate::device_commands::GROUPS_SUPPORTED),
        ("groupSound", crate::device_commands::GROUP_SOUND),
        ("bufferSize", !fixed_buffer),
        ("interfaceMixer", backend.mixers().is_some()),
        ("volumeKeys", crate::media_keys::SUPPORTED),
        ("trayWindow", crate::tray::HAS_POPOVER),
        ("audioUnit", audio_unit),
        ("overloads", counts.overloads.is_some()),
        ("underruns", counts.underruns.is_some()),
        ("lateBlocks", counts.late_blocks.is_some()),
        ("refusedBlocks", counts.refused_blocks.is_some()),
    ])
}

#[test]
fn the_platform_table_matches_what_this_build_reports() {
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../platform-support.json")).expect("valid table");
    let here = if cfg!(target_os = "macos") {
        "mac"
    } else if cfg!(windows) {
        "win"
    } else {
        "linux"
    };
    let mut reported = reported();
    for row in &rows {
        let id = row["id"].as_str().expect("row id");
        for system in ["mac", "win", "linux"] {
            let cell = &row[system];
            assert!(
                cell == true || cell.as_str().is_some_and(|reason| !reason.is_empty()),
                "{id} on {system}: write true or the reason for the no"
            );
        }
        let answer = reported
            .remove(id)
            .unwrap_or_else(|| panic!("no probe for the row {id}, or the row is there twice"));
        assert_eq!(row[here] == true, answer, "{id} on {here}");
    }
    assert!(reported.is_empty(), "no row for {:?}", reported.keys());
}
