use super::*;
use nf_target::{TargetParams, TargetPreset};

#[test]
fn safety_ranges_are_enforced() {
    let mut profile = example_profile();
    profile.safety.headroom_db = -1.0;
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::HeadroomOutOfRange(_))
    ));
    profile.safety.headroom_db = 0.0;
    profile.safety.limiter_ceiling_dbfs = 1.0;
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::LimiterCeilingOutOfRange(_))
    ));
    profile.safety.limiter_ceiling_dbfs = -0.3;
    assert!(profile.validate().is_ok());
}

#[test]
fn provenance_is_validated() {
    let mut profile = example_profile();
    profile.provenance[0].source.clear();
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::EmptyProvenanceSource(0))
    ));
    profile.provenance[0].source = "file.txt".to_string();
    profile.provenance[0].sha256 = "xyz".to_string();
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::InvalidSha256 { .. })
    ));
}

#[test]
fn response_tables_are_strictly_increasing() {
    let points = vec![
        ResponsePoint { hz: 100.0, db: 0.0 },
        ResponsePoint { hz: 100.0, db: 1.0 },
    ];
    let profile = headphone_profile_with_points(points);
    let error = profile.validate().unwrap_err();
    assert!(matches!(
        error,
        ProfileError::NonMonotonicPoints { index: 1, .. }
    ));
    assert!(error.to_string().contains("strictly increasing"));
}

#[test]
fn response_points_are_capped_and_range_checked() {
    let profile = headphone_profile_with_points(vec![
        ResponsePoint {
            hz: 100.0,
            db: 20.5,
        },
        ResponsePoint {
            hz: 1_000.0,
            db: 0.0,
        },
    ]);
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::PointGainOutOfRange { index: 0, .. })
    ));

    let profile = headphone_profile_with_points(vec![
        ResponsePoint { hz: 0.0, db: 0.0 },
        ResponsePoint {
            hz: 1_000.0,
            db: 0.0,
        },
    ]);
    assert!(matches!(
        profile.validate(),
        Err(ProfileError::InvalidPointFrequency { index: 0, .. })
    ));
}

#[test]
fn point_interpolation_never_extrapolates() {
    let correction = HeadphoneCorrection {
        model_name: "Test".to_string(),
        source: "test.csv".to_string(),
        file_sha256: "a".repeat(64),
        kind: HeadphoneCorrectionKind::Response,
        bands: Vec::new(),
        points: vec![
            ResponsePoint {
                hz: 100.0,
                db: -2.0,
            },
            ResponsePoint {
                hz: 1_000.0,
                db: 0.0,
            },
            ResponsePoint {
                hz: 10_000.0,
                db: 2.0,
            },
        ],
        preamp_db: 0.0,
    };
    assert_eq!(correction.point_response_db(100.0), Some(-2.0));
    assert_eq!(correction.point_response_db(1_000.0), Some(0.0));
    assert_eq!(correction.point_response_db(10_000.0), Some(2.0));
    assert!(correction.point_response_db(20.0).is_none());
    assert!(correction.point_response_db(20_000.0).is_none());
    let midpoint = correction.point_response_db(316.227_75).unwrap();
    assert!(midpoint > -2.0 && midpoint < 0.0, "midpoint {midpoint}");
}

#[test]
fn parametric_correction_builds_the_runtime_eq() {
    let profile = example_profile();
    let Correction::Headphone(correction) = &profile.correction else {
        panic!("expected a headphone correction");
    };
    let eq = correction.to_global_eq().expect("parametric EQ");
    assert_eq!(eq.preamp_db, correction.preamp_db);
    assert_eq!(eq.parametric.bands, correction.bands);
    assert!(correction.suggested_headroom_db() >= 0.0);
}

#[test]
fn target_ref_resolves_preset_defaults_and_overrides() {
    let flat = TargetRef::from_preset(TargetPreset::Flat);
    assert_eq!(flat.resolved_params(), TargetPreset::Flat.params());
    assert_eq!(flat.resolved_shape().ear_gain_db, 0.0);
    assert!(flat.response_db(3_000.0).abs() < 1e-9);

    let more_bass = TargetRef::from_preset(TargetPreset::MoreBass);
    assert!((more_bass.response_db(20.0) - 5.0).abs() < 0.5);
    assert!(more_bass.response_db(1_000.0).abs() < 1e-9);

    let custom = TargetRef::with_params(
        TargetPreset::Flat,
        TargetParams {
            bass_db: 12.0,
            tilt_db_at_20k: -12.0,
            treble_db: 6.0,
        },
    );
    assert!(custom.response_db(20.0) > 10.0);
}

#[test]
fn latency_modes_use_camel_case() {
    assert_eq!(
        serde_json::to_string(&LatencyMode::LinearPhase).unwrap(),
        "\"linearPhase\""
    );
    assert_eq!(
        serde_json::to_string(&LatencyMode::ZeroLatency).unwrap(),
        "\"zeroLatency\""
    );
}

#[test]
fn correction_is_internally_tagged() {
    let profile = example_profile();
    let json = profile.to_json().expect("serialize");
    assert!(json.contains("\"mode\":\"headphone\""), "{json}");
}

#[test]
fn load_and_save_round_trip() {
    let dir = std::env::temp_dir().join(format!(
        "nf-profile-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("profile.json");
    let profile = example_profile();
    profile.save(&path).unwrap();
    let loaded = Profile::load(&path).unwrap();
    assert_eq!(profile, loaded);
    std::fs::remove_dir_all(&dir).ok();
}

fn headphone_profile_with_points(points: Vec<ResponsePoint>) -> Profile {
    let mut profile = example_profile();
    profile.correction = Correction::Headphone(HeadphoneCorrection {
        model_name: "Test".to_string(),
        source: "test.csv".to_string(),
        file_sha256: "a".repeat(64),
        kind: HeadphoneCorrectionKind::Response,
        bands: Vec::new(),
        points,
        preamp_db: 0.0,
    });
    profile
}

#[test]
fn example_bands_use_engine_vocabulary() {
    let profile = example_profile();
    let Correction::Headphone(correction) = &profile.correction else {
        panic!("expected headphone correction");
    };
    assert_eq!(correction.kind, HeadphoneCorrectionKind::Parametric);
    assert_eq!(correction.bands[0].kind, FilterKind::LowShelf);
    assert_eq!(correction.bands[0].channel, Channel::Both);
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PresetFixture {
    name: String,
    bass_db: f64,
    tilt_db: f64,
    treble_db: f64,
    ear_gain_db: f64,
}

#[test]
fn presets_match_the_ui_fixture() {
    let text = include_str!("../../../../fixtures/target-presets.json");
    let expected: Vec<PresetFixture> = serde_json::from_str(text).expect("fixture");
    let presets = [
        TargetPreset::Flat,
        TargetPreset::MoreBass,
        TargetPreset::LessBass,
    ];
    assert_eq!(expected.len(), presets.len());
    for (preset, fixture) in presets.iter().zip(expected) {
        let params = preset.params();
        assert_eq!(preset.label(), fixture.name);
        assert!((params.bass_db - fixture.bass_db).abs() < 1e-9);
        assert!((params.tilt_db_at_20k - fixture.tilt_db).abs() < 1e-9);
        assert!((params.treble_db - fixture.treble_db).abs() < 1e-9);
        assert!((preset.shape().ear_gain_db - fixture.ear_gain_db).abs() < 1e-9);
    }
}

fn target_from_json(json: &str) -> TargetRef {
    serde_json::from_str(json).expect("saved target loads")
}

#[test]
fn a_target_saved_as_preference_keeps_its_values() {
    let target = target_from_json(
        r#"{"preset":"preference","params":{"bassDb":6,"tiltDbAt20k":-6,"trebleDb":0},"shape":{"earGainDb":4}}"#,
    );
    assert_eq!(target.preset, TargetPreset::Flat);
    assert_eq!(
        target.resolved_params(),
        TargetParams {
            bass_db: 6.0,
            tilt_db_at_20k: -6.0,
            treble_db: 0.0,
        }
    );
    assert_eq!(target.resolved_shape().ear_gain_db, 4.0);
    assert!(target.response_db(20.0) > 5.0);
}

#[test]
fn a_target_saved_as_gentle_tilt_keeps_its_values() {
    let target = target_from_json(
        r#"{"preset":"gentleTilt","params":{"bassDb":3,"tiltDbAt20k":-3,"trebleDb":0},"shape":{"earGainDb":2}}"#,
    );
    assert_eq!(target.preset, TargetPreset::Flat);
    assert_eq!(target.resolved_params().bass_db, 3.0);
    assert_eq!(target.resolved_params().tilt_db_at_20k, -3.0);
    assert_eq!(target.resolved_shape().ear_gain_db, 2.0);
    assert!(target.response_db(20.0) > 2.5);
}

#[test]
fn a_target_saved_as_bass_forward_keeps_its_values() {
    let target = target_from_json(
        r#"{"preset":"bassForward","params":{"bassDb":9,"tiltDbAt20k":-4,"trebleDb":1},"shape":{"earGainDb":4}}"#,
    );
    assert_eq!(target.preset, TargetPreset::MoreBass);
    assert_eq!(target.resolved_params().bass_db, 9.0);
    assert_eq!(target.resolved_params().tilt_db_at_20k, -4.0);
    assert_eq!(target.resolved_params().treble_db, 1.0);
    assert_eq!(target.resolved_shape().ear_gain_db, 4.0);
    assert!(target.response_db(20.0) > 8.0);
}
