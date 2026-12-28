//! Correction settings through the public API: every validation cap at its
//! edge, boost accounting, and how each profile correction mode is turned
//! into the document the live stage applies.

use nf_correction::{
    CorrectionBank, CorrectionError, CorrectionSettings, CorrectionSource, CorrectionStage,
    MAX_CORRECTION_BANDS, MAX_ROOM_CORRECTION_BOOST_DB, MIN_ROOM_CORRECTION_GAIN_DB,
};
use nf_eq::{BiquadCoeffs, Channel, FilterKind, ParametricBand};
use nf_profile::{
    ChannelDelayMs, Correction, HeadphoneCorrection, HeadphoneCorrectionKind, Profile,
    ResponsePoint, RoomRef,
};

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn band(kind: FilterKind, frequency_hz: f32, gain_db: f32, q: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind,
        frequency_hz,
        gain_db,
        q,
        channel: Channel::Both,
    }
}

fn peaking(frequency_hz: f32, gain_db: f32) -> ParametricBand {
    band(FilterKind::Peaking, frequency_hz, gain_db, 1.0)
}

fn settings(bands: Vec<ParametricBand>) -> CorrectionSettings {
    CorrectionSettings {
        bands,
        ..CorrectionSettings::default()
    }
}

fn fixture() -> Profile {
    Profile::from_json(include_str!(
        "../../../fixtures/profiles/example-profile.json"
    ))
    .expect("fixture profile")
}

fn headphone(kind: HeadphoneCorrectionKind) -> HeadphoneCorrection {
    HeadphoneCorrection {
        model_name: "Model".to_string(),
        source: "model.txt".to_string(),
        file_sha256: SHA.to_string(),
        kind,
        bands: Vec::new(),
        points: Vec::new(),
        preamp_db: -3.0,
    }
}

fn room_ref(bands: Vec<ParametricBand>, preamp_db: f32) -> RoomRef {
    RoomRef {
        channel_delay_ms: ChannelDelayMs::default(),
        profile_id: "room-1".to_string(),
        path: "rooms/room-1.json".to_string(),
        sha256: SHA.to_string(),
        bands,
        preamp_db,
        target: None,
        saved_targets: Vec::new(),
    }
}

#[test]
fn band_frequency_and_q_caps_are_inclusive_at_their_edges() {
    let cases: &[(f32, f32, bool)] = &[
        (1.0, 1.0, true),
        (24_000.0, 1.0, true),
        (0.999, 1.0, false),
        (24_000.5, 1.0, false),
        (f32::NAN, 1.0, false),
        (1_000.0, 0.1, true),
        (1_000.0, 18.0, true),
        (1_000.0, 0.09, false),
        (1_000.0, 18.5, false),
        (1_000.0, f32::INFINITY, false),
    ];
    for &(frequency_hz, q, ok) in cases {
        let result = settings(vec![band(FilterKind::Peaking, frequency_hz, 0.0, q)]).validate();
        assert_eq!(result.is_ok(), ok, "frequency {frequency_hz} q {q}");
    }
}

#[test]
fn invalid_frequency_and_q_report_the_band_index() {
    let bands = vec![
        peaking(1_000.0, 0.0),
        band(FilterKind::Peaking, 30_000.0, 0.0, 1.0),
    ];
    assert_eq!(
        settings(bands).validate(),
        Err(CorrectionError::InvalidFrequency {
            index: 1,
            value: 30_000.0
        })
    );
    let bands = vec![band(FilterKind::Peaking, 1_000.0, 0.0, 0.05)];
    assert_eq!(
        settings(bands).validate(),
        Err(CorrectionError::InvalidQ {
            index: 0,
            value: 0.05
        })
    );
}

#[test]
fn gain_caps_apply_only_to_gain_filters() {
    let boost_edge = settings(vec![peaking(1_000.0, MAX_ROOM_CORRECTION_BOOST_DB)]);
    assert!(boost_edge.validate().is_ok());
    let cut_edge = settings(vec![peaking(1_000.0, MIN_ROOM_CORRECTION_GAIN_DB)]);
    assert!(cut_edge.validate().is_ok());

    let bad_gains = [
        MAX_ROOM_CORRECTION_BOOST_DB + 0.01,
        MIN_ROOM_CORRECTION_GAIN_DB - 0.01,
        f32::NAN,
        f32::NEG_INFINITY,
    ];
    for gain in bad_gains {
        let result = settings(vec![peaking(1_000.0, gain)]).validate();
        assert!(
            matches!(result, Err(CorrectionError::InvalidGain { index: 0, .. })),
            "gain {gain}: {result:?}"
        );
    }

    // A low-pass has no gain, so an out-of-range value is not a gain error.
    let lowpass = band(FilterKind::LowPass, 1_000.0, 50.0, 0.7);
    assert!(settings(vec![lowpass]).validate().is_ok());
}

#[test]
fn preamp_must_be_finite_and_between_the_caps() {
    let mut document = CorrectionSettings::default();
    for preamp in [-24.0_f32, -12.0, 0.0] {
        document.preamp_db = preamp;
        assert!(document.validate().is_ok(), "preamp {preamp}");
    }
    for preamp in [-24.5_f32, 0.5, f32::NAN, f32::INFINITY] {
        document.preamp_db = preamp;
        assert!(
            matches!(document.validate(), Err(CorrectionError::InvalidPreamp(_))),
            "preamp {preamp}"
        );
    }
}

#[test]
fn band_count_is_capped_at_the_stage_maximum() {
    let full = settings(vec![peaking(1_000.0, 0.0); MAX_CORRECTION_BANDS]);
    assert!(full.validate().is_ok());
    let over = settings(vec![peaking(1_000.0, 0.0); MAX_CORRECTION_BANDS + 1]);
    assert_eq!(
        over.validate(),
        Err(CorrectionError::TooManyBands(MAX_CORRECTION_BANDS + 1))
    );
}

#[test]
fn none_is_disabled_and_the_default_stays_enabled() {
    let none = CorrectionSettings::none();
    assert!(!none.enabled);
    assert_eq!(none.source, CorrectionSource::None);
    assert!(none.bands.is_empty());
    assert_eq!(none.preamp_db, 0.0);
    assert!(CorrectionSettings::default().enabled);
}

#[test]
fn max_boost_ignores_disabled_and_non_gain_bands() {
    let mut disabled = peaking(1_000.0, 5.0);
    disabled.enabled = false;
    let bands = vec![
        disabled,
        band(FilterKind::LowPass, 2_000.0, 6.0, 0.7),
        peaking(500.0, 2.5),
        peaking(4_000.0, -4.0),
    ];
    assert_eq!(settings(bands).max_band_boost_db(), 2.5);
    assert_eq!(
        settings(vec![peaking(1_000.0, -4.0)]).max_band_boost_db(),
        0.0
    );
}

#[test]
fn to_room_bands_returns_the_bands_unchanged() {
    let bands = vec![
        peaking(100.0, 3.0),
        band(FilterKind::HighShelf, 8_000.0, -2.0, 0.7),
    ];
    let document = settings(bands.clone());
    assert_eq!(document.to_room_bands(), bands);
}

#[test]
fn profile_without_correction_yields_the_disabled_document() {
    let mut profile = fixture();
    profile.correction = Correction::None;
    let document = CorrectionSettings::from_profile(&profile).expect("none");
    assert_eq!(document, CorrectionSettings::none());
}

#[test]
fn room_correction_carries_its_bands_and_preamp() {
    let mut profile = fixture();
    let bands = vec![peaking(250.0, -4.0), peaking(3_000.0, 2.0)];
    profile.correction = Correction::Room(room_ref(bands.clone(), -2.0));
    let document = CorrectionSettings::from_profile(&profile).expect("room");
    assert!(document.enabled);
    assert_eq!(document.source, CorrectionSource::Room);
    assert_eq!(document.bands, bands);
    assert_eq!(document.preamp_db, -2.0);
}

#[test]
fn room_correction_with_an_invalid_band_is_a_profile_error() {
    let mut profile = fixture();
    profile.correction = Correction::Room(room_ref(vec![peaking(1_000.0, 9.0)], -3.0));
    let error = CorrectionSettings::from_profile(&profile).expect_err("gain cap");
    assert!(matches!(error, CorrectionError::Profile(_)), "{error:?}");
    assert!(error.to_string().starts_with("correction profile: "));
}

#[test]
fn parametric_headphone_correction_keeps_its_bands() {
    let mut correction = headphone(HeadphoneCorrectionKind::Parametric);
    correction.bands = vec![peaking(105.0, 4.0), peaking(3_000.0, -3.0)];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction.clone());
    let document = CorrectionSettings::from_profile(&profile).expect("parametric");
    assert_eq!(document.source, CorrectionSource::Headphone);
    assert_eq!(document.bands, correction.bands);
    assert_eq!(document.preamp_db, -3.0);
}

#[test]
fn headphone_bands_outside_the_correction_caps_are_a_profile_error() {
    let mut correction = headphone(HeadphoneCorrectionKind::Parametric);
    correction.bands = vec![peaking(1_000.0, -20.5)];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);
    let error = CorrectionSettings::from_profile(&profile).expect_err("cut cap");
    assert!(matches!(error, CorrectionError::Profile(_)), "{error:?}");
}

fn fitted_profile(
    kind: HeadphoneCorrectionKind,
    points: Vec<ResponsePoint>,
    preamp_db: f32,
) -> CorrectionSettings {
    let mut correction = headphone(kind);
    correction.points = points;
    correction.preamp_db = preamp_db;
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);
    CorrectionSettings::from_profile(&profile).expect("fitted correction")
}

/// A smooth curve made of known filters plus an offset.
fn known_curve(hz: f32) -> f32 {
    let mut total = -5.0_f32;
    for (kind, fc, gain, q) in [
        (FilterKind::LowShelf, 100.0, -4.0, 0.7),
        (FilterKind::Peaking, 1_200.0, 4.5, 2.0),
        (FilterKind::HighShelf, 8_000.0, -3.0, 0.7),
    ] {
        total += BiquadCoeffs::new(kind, 48_000.0, fc, gain, q).response_db(hz, 48_000.0);
    }
    total
}

#[test]
fn graphic_and_response_curves_are_fitted_with_ten_bands() {
    for kind in [
        HeadphoneCorrectionKind::Graphic,
        HeadphoneCorrectionKind::Response,
    ] {
        let settings = fitted_profile(
            kind,
            vec![
                ResponsePoint { hz: 20.0, db: 0.0 },
                ResponsePoint {
                    hz: 20_000.0,
                    db: -6.0,
                },
            ],
            -3.0,
        );
        assert_eq!(settings.source, CorrectionSource::Headphone);
        assert_eq!(settings.bands.len(), 10);
        assert_eq!(settings.bands[0].kind, FilterKind::LowShelf);
        assert_eq!(settings.bands[9].kind, FilterKind::HighShelf);
        assert!(settings.bands[1..9]
            .iter()
            .all(|band| band.kind == FilterKind::Peaking));
        assert!(settings
            .bands
            .iter()
            .all(|band| band.channel == Channel::Both));
        settings.validate().expect("fitted bands validate");
    }
}

#[test]
fn a_curve_of_known_filters_plus_an_offset_is_reproduced() {
    let points: Vec<ResponsePoint> = (0..128)
        .map(|index| {
            let hz = 20.0 * 1_000.0_f32.powf(index as f32 / 127.0);
            ResponsePoint {
                hz,
                db: known_curve(hz),
            }
        })
        .collect();
    let settings = fitted_profile(HeadphoneCorrectionKind::Graphic, points, 0.0);
    let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
    for index in 0..128 {
        let hz = 20.0 * 1_000.0_f32.powf(index as f32 / 127.0);
        let wanted = known_curve(hz);
        let played = bank.response_db(hz);
        assert!(
            (played - wanted).abs() < 0.5,
            "{hz} Hz plays {played} dB, the curve says {wanted} dB"
        );
    }
}

/// Curves with a detail at every tenth of the range, as measured headphones
/// have. A fit that starts badly stays flat on some of them.
#[test]
fn a_fit_never_stalls_far_from_the_curve() {
    for seed in 0..24_u32 {
        let points: Vec<ResponsePoint> = (0..31)
            .map(|index| {
                let step = index as f32;
                let phase = seed as f32;
                ResponsePoint {
                    hz: 20.0 * 1_000.0_f32.powf(step / 30.0),
                    db: 5.0 * (step * 0.35 + phase).sin()
                        + 3.0 * (step * (0.6 + phase * 0.02) + 2.0 * phase).cos(),
                }
            })
            .collect();
        let settings = fitted_profile(HeadphoneCorrectionKind::Graphic, points.clone(), 0.0);
        let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
        let errors: Vec<f32> = points
            .iter()
            .map(|point| bank.channel_filter_response_db(0, point.hz) - point.db)
            .collect();
        // A level that the preamp or the headroom takes is no error of shape.
        let mean = errors.iter().sum::<f32>() / errors.len() as f32;
        let rms =
            (errors.iter().map(|e| (e - mean).powi(2)).sum::<f32>() / errors.len() as f32).sqrt();
        assert!(rms < 0.6, "curve {seed}: {rms} dB off");
    }
}

#[test]
fn a_constant_offset_goes_to_the_preamp_once() {
    for kind in [
        HeadphoneCorrectionKind::Graphic,
        HeadphoneCorrectionKind::Response,
    ] {
        let points = vec![
            ResponsePoint { hz: 20.0, db: -6.0 },
            ResponsePoint {
                hz: 20_000.0,
                db: -6.0,
            },
        ];
        let settings = fitted_profile(kind, points, 0.0);
        assert!(
            (settings.preamp_db + 6.0).abs() < 0.01,
            "{}",
            settings.preamp_db
        );
        assert!(
            settings.bands.iter().all(|band| band.gain_db.abs() < 0.1),
            "bands {:?}",
            settings.bands
        );
        let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
        for hz in [20.0, 50.0, 200.0, 1_000.0, 5_000.0, 20_000.0] {
            let played = bank.response_db(hz);
            assert!((played + 6.0).abs() < 0.05, "{hz} Hz plays {played} dB");
        }
    }
    // The file preamp is added, and a positive level is dropped.
    let cut = fitted_profile(
        HeadphoneCorrectionKind::Graphic,
        vec![
            ResponsePoint { hz: 20.0, db: -6.0 },
            ResponsePoint {
                hz: 20_000.0,
                db: -6.0,
            },
        ],
        -3.0,
    );
    assert!((cut.preamp_db + 9.0).abs() < 0.01);
    let boost = fitted_profile(
        HeadphoneCorrectionKind::Graphic,
        vec![
            ResponsePoint { hz: 20.0, db: 6.0 },
            ResponsePoint {
                hz: 20_000.0,
                db: 6.0,
            },
        ],
        -3.0,
    );
    assert!((boost.preamp_db + 3.0).abs() < 0.01, "{}", boost.preamp_db);
    let clamped = fitted_profile(
        HeadphoneCorrectionKind::Graphic,
        vec![
            ResponsePoint {
                hz: 20.0,
                db: -20.0,
            },
            ResponsePoint {
                hz: 20_000.0,
                db: -20.0,
            },
        ],
        -20.0,
    );
    assert_eq!(clamped.preamp_db, -24.0);
}

#[test]
fn hard_curves_stay_finite_and_validate() {
    let mut cases: Vec<(&str, Vec<ResponsePoint>)> = vec![
        (
            "flat",
            vec![
                ResponsePoint { hz: 20.0, db: 0.0 },
                ResponsePoint {
                    hz: 20_000.0,
                    db: 0.0,
                },
            ],
        ),
        (
            "all -20 dB",
            vec![
                ResponsePoint {
                    hz: 20.0,
                    db: -20.0,
                },
                ResponsePoint {
                    hz: 20_000.0,
                    db: -20.0,
                },
            ],
        ),
        (
            "two points -20 to +20",
            vec![
                ResponsePoint {
                    hz: 20.0,
                    db: -20.0,
                },
                ResponsePoint {
                    hz: 20_000.0,
                    db: 20.0,
                },
            ],
        ),
        (
            "thousands of points zigzag",
            (0..1_024)
                .map(|index| {
                    let hz = 20.0 * 1_000.0_f32.powf(index as f32 / 1_023.0);
                    ResponsePoint {
                        hz,
                        db: if index % 2 == 0 { -20.0 } else { 20.0 },
                    }
                })
                .collect(),
        ),
    ];
    for (name, points) in cases.drain(..) {
        for kind in [
            HeadphoneCorrectionKind::Graphic,
            HeadphoneCorrectionKind::Response,
        ] {
            let settings = fitted_profile(kind, points.clone(), 0.0);
            settings.validate().expect(name);
            assert_eq!(settings.bands.len(), 10);
            assert!(settings.preamp_db.is_finite());
            let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
            assert!(bank.response_db(1_000.0).is_finite(), "{name}");
            for (index, band) in settings.bands.iter().enumerate() {
                assert!(band.frequency_hz.is_finite(), "{name} band {index}");
                assert!(band.gain_db.is_finite(), "{name} band {index}");
                assert!(band.q.is_finite(), "{name} band {index}");
                assert!((20.0..=20_000.0).contains(&band.frequency_hz), "{name}");
                assert!((-20.0..=20.0).contains(&band.gain_db), "{name}");
                let (q_lo, q_hi) = if index == 0 || index == 9 {
                    (0.4, 1.0)
                } else {
                    (0.3, 6.0)
                };
                assert!((q_lo..=q_hi).contains(&band.q), "{name} Q {}", band.q);
            }
        }
    }
}

#[test]
fn a_single_point_import_has_no_range_and_fits_flat() {
    let mut correction = headphone(HeadphoneCorrectionKind::Graphic);
    correction.points = vec![ResponsePoint {
        hz: 1_000.0,
        db: 2.0,
    }];
    let mut profile = fixture();
    profile.correction = Correction::Headphone(correction);
    let document = CorrectionSettings::from_profile(&profile).expect("fitted");
    assert_eq!(document.bands.len(), 10);
    assert!(document.bands.iter().all(|band| band.gain_db == 0.0));
}

#[test]
fn a_fitted_graphic_correction_stage_follows_the_curve() {
    let points = vec![
        ResponsePoint { hz: 20.0, db: -6.0 },
        ResponsePoint {
            hz: 20_000.0,
            db: -6.0,
        },
    ];
    let settings = fitted_profile(HeadphoneCorrectionKind::Graphic, points, 0.0);
    let bank = CorrectionBank::from_settings(48_000, &settings).expect("bank");
    let expected_gain = 10.0_f32.powf(-6.0 / 20.0);
    let mut stage = CorrectionStage::with_bank(bank);
    for frequency_hz in [100.0_f32, 1_000.0, 5_000.0] {
        let frames = 9_600;
        let mut left: Vec<f32> = (0..frames)
            .map(|frame| {
                0.25 * (2.0 * std::f32::consts::PI * frequency_hz * frame as f32 / 48_000.0).sin()
            })
            .collect();
        let mut right = left.clone();
        stage.process_stereo(&mut left, &mut right, false);
        let rms = (left[4_800..]
            .iter()
            .map(|sample| sample * sample)
            .sum::<f32>()
            / 4_800.0)
            .sqrt();
        let expected = 0.25 / 2.0_f32.sqrt() * expected_gain;
        assert!(
            (rms / expected - 1.0).abs() < 0.01,
            "{frequency_hz} Hz: RMS {rms}, expected {expected}"
        );
    }
}
