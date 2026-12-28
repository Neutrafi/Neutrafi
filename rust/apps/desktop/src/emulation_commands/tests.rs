use super::*;
use crate::correction_commands::CorrectionControl;
use nf_eq::headroom::composite_peak;
use nf_eq::EqEngine;

pub(super) fn built_in(id: &str) -> EmulationSettings {
    EmulationSettings {
        device: Some(EmulationDevice::BuiltIn { id: id.to_string() }),
        ..EmulationSettings::default()
    }
}

pub(crate) fn attached() -> (EmulationControl, Consumer<EmulationPacket>) {
    let mut emulation = EmulationControl::default();
    let consumer = emulation.attach(48_000, Arc::new(AtomicU32::new(0)));
    (emulation, consumer)
}

#[test]
pub(super) fn built_in_ids_match_the_ui_list() {
    let ids: Vec<_> = BUILT_IN_DEVICES.iter().map(|device| device.id).collect();
    assert_eq!(
        ids,
        ["laptop", "phone", "earbuds", "car", "club", "tv", "cube"]
    );
}

/// Highest point of what the stage plays: the filters with their headroom, and
/// the gain after them.
fn net_peak_db(rate: u32, curve: GlobalEq, gain: f32) -> f32 {
    let engine = EqEngine::new(rate, 2, curve).expect("engine");
    let (peak_db, _) = composite_peak(rate, |channel, hz| engine.channel_response_db(channel, hz));
    peak_db + 20.0 * gain.log10()
}

fn file(text: &str) -> EmulationSettings {
    EmulationSettings {
        device: Some(EmulationDevice::File {
            name: "speaker.txt".to_string(),
            text: text.to_string(),
        }),
        ..EmulationSettings::default()
    }
}

#[test]
fn a_loud_file_never_boosts_past_the_cap() {
    let one = "Filter 1: ON PK Fc 60 Hz Gain 24 dB Q 1\n";
    for rate in [44_100, 48_000, 96_000] {
        for text in [one.to_string(), one.repeat(2), one.repeat(16)] {
            let compiled = compile(&file(&text), rate).expect("file");
            let net_db = net_peak_db(rate, compiled.curve.expect("curve"), compiled.make_up);
            assert!(
                (net_db - nf_live::MAX_BOOST_DB).abs() < 0.1,
                "{} filters at {rate} Hz: {net_db} dB",
                text.lines().count()
            );
        }
    }
}

#[test]
fn an_autoeq_file_with_shelves_is_an_emulation_device() {
    let text = "Preamp: -4 dB\nFilter 1: ON LSC Fc 105 Hz Gain 4 dB Q 0.7\n\
                Filter 2: ON HSC Fc 10000 Hz Gain -2 dB Q 0.7\n";
    let mut eq = GlobalEq::default();
    eq.parametric.bands = vec![
        ParametricBand {
            kind: FilterKind::LowShelf,
            frequency_hz: 105.0,
            gain_db: 4.0,
            q: 0.7,
            ..ParametricBand::default()
        },
        ParametricBand {
            kind: FilterKind::HighShelf,
            frequency_hz: 10_000.0,
            gain_db: -2.0,
            q: 0.7,
            ..ParametricBand::default()
        },
    ];
    use nf_headphone::eq_file::{export_eq, EqExportFormat};
    let ours = export_eq(&eq, EqExportFormat::AutoEq).expect("export");
    for text in [text, ours.as_str()] {
        let compiled = compile(&file(text), 48_000).expect("both shelves");
        let source = compiled.source.expect("source");
        assert_eq!(source.parametric.bands, eq.parametric.bands, "{text}");
    }
}

#[test]
pub(super) fn every_built_in_compiles_with_a_bounded_match_at_common_rates() {
    for rate in [44_100, 48_000, 96_000] {
        for device in &BUILT_IN_DEVICES {
            let compiled = compile(&built_in(device.id), rate).expect(device.id);
            assert!(
                (-nf_live::MAX_CUT_DB..=nf_live::MAX_BOOST_DB).contains(&compiled.match_db),
                "{}",
                device.id
            );
            assert!(compiled.make_up.is_finite() && compiled.make_up > 0.0);
            let curve = compiled.curve.expect("curve");
            assert!(
                curve.preamp_db <= 0.0,
                "{}: preamp only attenuates",
                device.id
            );
            let net_db = net_peak_db(rate, curve, compiled.make_up);
            assert!(
                net_db <= nf_live::MAX_BOOST_DB + 0.01,
                "{}: {net_db} dB",
                device.id
            );
        }
    }
}

#[test]
pub(super) fn set_publishes_and_clear_returns_to_identity() {
    let (mut emulation, mut consumer) = attached();
    assert!(!emulation.snapshot().active);
    assert!(emulation.snapshot().live);

    let snapshot = emulation
        .set(EmulationSettings {
            mix: EmulationMix::Mono,
            offset_db: -6.0,
            device: None,
        })
        .expect("mono");
    assert!(snapshot.active);
    let packet = consumer.read();
    assert_eq!(packet.matrix, [0.5; 4]);
    assert!((packet.gain - db_to_gain(-6.0)).abs() < 1e-6);
    assert!(packet.engine.is_none());

    let cleared = emulation.clear();
    assert!(!cleared.active);
    assert_eq!(cleared.settings, EmulationSettings::default());
    let packet = consumer.read();
    assert_eq!(packet.matrix, EmulationPacket::IDENTITY);
    assert_eq!(packet.gain, 1.0);
}

#[test]
pub(super) fn solo_routes_one_channel_and_a_device_carries_its_engine() {
    let (mut emulation, mut consumer) = attached();
    emulation
        .set(EmulationSettings {
            mix: EmulationMix::Left,
            ..built_in("phone")
        })
        .expect("phone");
    let packet = consumer.read();
    assert_eq!(packet.matrix, [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(
        packet.engine.as_ref().map(|e| e.sample_rate()),
        Some(48_000.0)
    );
    assert!(
        emulation.snapshot().match_db > 0.0,
        "a thin device is matched up"
    );
}

#[test]
pub(super) fn only_a_new_emulation_bumps_the_sequence() {
    let (mut emulation, mut consumer) = attached();
    emulation.set(built_in("car")).expect("car");
    let seq = consumer.read().seq;
    emulation
        .set(EmulationSettings {
            offset_db: -3.0,
            ..built_in("car")
        })
        .expect("offset");
    assert_eq!(consumer.read().seq, seq, "offset alone keeps the engine");
    emulation.set(built_in("tv")).expect("tv");
    assert_ne!(consumer.read().seq, seq);
}

#[test]
pub(super) fn invalid_requests_are_rejected_and_change_nothing() {
    let (mut emulation, _consumer) = attached();
    emulation.set(built_in("laptop")).expect("laptop");
    let before = emulation.snapshot();

    let unknown = emulation.set(built_in("nope")).unwrap_err();
    assert_eq!(unknown.code, "emulation.device");
    for offset_db in [f32::NAN, 7.0, -41.0] {
        let error = emulation
            .set(EmulationSettings {
                offset_db,
                ..EmulationSettings::default()
            })
            .unwrap_err();
        assert_eq!(error.code, "emulation.offset");
    }
    let file = emulation
        .set(EmulationSettings {
            device: Some(EmulationDevice::File {
                name: "bad.txt".to_string(),
                text: "Preamp: -3 dB\nConvolution: room.wav\n".to_string(),
            }),
            ..EmulationSettings::default()
        })
        .unwrap_err();
    assert_eq!((file.code.as_str(), file.line), ("emulation.file", Some(2)));
    assert_eq!(emulation.snapshot().settings, before.settings);
}

#[test]
pub(super) fn a_user_file_is_parsed_with_the_apo_importer() {
    let (mut emulation, mut consumer) = attached();
    let snapshot = emulation
        .set(EmulationSettings {
            device: Some(EmulationDevice::File {
                name: "speaker.txt".to_string(),
                text: "Preamp: -2 dB\nFilter 1: ON PK Fc 1000 Hz Gain 6 dB Q 1\n".to_string(),
            }),
            ..EmulationSettings::default()
        })
        .expect("file");
    assert!(snapshot.active);
    let engine = consumer.read().engine.as_ref().expect("engine");
    assert_eq!(engine.settings().parametric.bands.len(), 1);
}

#[test]
pub(super) fn stopping_the_session_clears_the_override() {
    let mut control = CorrectionControl::default();
    let _runtime = control.prepare_session(48_000).expect("session");
    control.emulation.set(built_in("club")).expect("club");
    assert!(control.emulation.snapshot().active);
    control.clear_session();
    let snapshot = control.emulation.snapshot();
    assert!(!snapshot.active && !snapshot.live);
    assert_eq!(snapshot.settings, EmulationSettings::default());
}

#[test]
pub(super) fn end_clears_an_active_override_and_reports_nothing_when_idle() {
    let (mut emulation, mut consumer) = attached();
    assert!(emulation.end().is_none(), "idle: no event");
    emulation.set(built_in("tv")).expect("tv");
    let ended = emulation.end().expect("ended");
    assert!(!ended.active && ended.live);
    let packet = consumer.read();
    assert!(packet.engine.is_none());
    assert_eq!(packet.matrix, EmulationPacket::IDENTITY);
    assert_eq!(packet.gain, 1.0);
}

#[test]
pub(super) fn only_a_new_default_output_counts_as_a_switch() {
    let last = Mutex::new(Some("speakers".to_string()));
    assert!(!output_switched(&last, Some("speakers".to_string())));
    assert!(output_switched(&last, Some("headphones".to_string())));
    assert!(!output_switched(&last, Some("headphones".to_string())));
    assert!(output_switched(&last, None), "a lost output ends it too");
}

#[test]
pub(super) fn an_override_set_while_stopped_plays_once_a_session_starts() {
    let mut control = CorrectionControl::default();
    let snapshot = control
        .emulation
        .set(EmulationSettings {
            mix: EmulationMix::Right,
            ..EmulationSettings::default()
        })
        .expect("solo");
    assert!(snapshot.active && !snapshot.live);
    let mut runtime = control.prepare_session(44_100).expect("session");
    assert_eq!(runtime.emulation.read().matrix, [0.0, 0.0, 0.0, 1.0]);
    assert!(control.emulation.snapshot().live);
}

#[test]
pub(super) fn emulation_settings_round_trip_the_ui_shape() {
    let json = r#"{"mix":"left","offsetDb":-6,"device":{"kind":"builtIn","id":"phone"}}"#;
    let settings: EmulationSettings = serde_json::from_str(json).expect("parse");
    assert_eq!(settings.mix, EmulationMix::Left);
    assert_eq!(
        settings.device,
        Some(EmulationDevice::BuiltIn {
            id: "phone".to_string()
        })
    );
    let empty: EmulationSettings = serde_json::from_str("{}").expect("defaults");
    assert!(!empty.is_active());
}

#[test]
pub(super) fn an_idle_packet_is_identity_with_no_engine() {
    let packet = EmulationPacket::default();
    assert_eq!(packet.seq, 0);
    assert!(packet.engine.is_none());
    assert_eq!(packet.matrix, EmulationPacket::IDENTITY);
    assert_eq!(packet.gain, 1.0);
}

#[test]
pub(super) fn a_file_at_the_size_limit_parses_and_one_byte_more_is_refused() {
    let (mut emulation, _consumer) = attached();
    let file = |text: String| EmulationSettings {
        device: Some(EmulationDevice::File {
            name: "size.txt".to_string(),
            text,
        }),
        ..EmulationSettings::default()
    };
    emulation
        .set(file("\n".repeat(MAX_FILE_BYTES)))
        .expect("a file of exactly the limit parses");
    let error = emulation
        .set(file("\n".repeat(MAX_FILE_BYTES + 1)))
        .expect_err("one byte over the limit");
    assert_eq!(error.code, "emulation.file");
    assert_eq!(error.line, None);
    assert_eq!(
        error.message,
        "That file is too large for an Equalizer APO filter list."
    );
}

#[test]
pub(super) fn an_out_of_range_band_is_refused_at_its_line() {
    let (mut emulation, _consumer) = attached();
    let error = emulation
        .set(EmulationSettings {
            device: Some(EmulationDevice::File {
                name: "loud.txt".to_string(),
                text: "Filter 1: ON PK Fc 1000 Hz Gain 500 dB Q 1\n".to_string(),
            }),
            ..EmulationSettings::default()
        })
        .expect_err("gain out of range");
    assert_eq!(
        (error.code.as_str(), error.line),
        ("emulation.file", Some(1))
    );
    assert_eq!(error.message, "gain must be within ±24 dB");
}

#[test]
pub(super) fn a_session_rate_that_cannot_compile_falls_back_to_identity() {
    let mut emulation = EmulationControl::default();
    emulation
        .set(built_in("laptop"))
        .expect("laptop while stopped");
    let mut consumer = emulation.attach(0, Arc::new(AtomicU32::new(0)));
    let snapshot = emulation.snapshot();
    assert!(!snapshot.active);
    assert_eq!(snapshot.settings, EmulationSettings::default());
    let packet = consumer.read();
    assert!(packet.engine.is_none());
    assert_eq!(packet.matrix, EmulationPacket::IDENTITY);
}
