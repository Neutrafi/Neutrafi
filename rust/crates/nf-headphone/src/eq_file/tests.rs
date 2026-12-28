use super::*;
use nf_eq::ParametricBand;
use nf_profile::HeadphoneCorrectionKind;

const APO: &str = include_str!("../../../../fixtures/global-eq.apo");
const REW: &str = include_str!("../../../../fixtures/eq/rew-filter-settings.txt");
const PARAMETRIC: &str = include_str!("../../../../fixtures/headphones/synthetic-parametric.txt");
const GRAPHIC: &str = include_str!("../../../../fixtures/headphones/synthetic-graphic.txt");
const GAIN_CSV: &str = include_str!("../../../../fixtures/headphones/synthetic-gain.csv");

fn band(kind: FilterKind, hz: f32, gain: f32, q: f32) -> ParametricBand {
    ParametricBand {
        enabled: true,
        kind,
        frequency_hz: hz,
        gain_db: gain,
        q,
        channel: Channel::Both,
    }
}

fn sample_eq() -> GlobalEq {
    let mut eq = flat_eq();
    eq.preamp_db = -3.0;
    eq.graphic.bands_db[5] = 2.0;
    eq.parametric.bands = vec![
        band(FilterKind::LowShelf, 105.0, 4.0, 0.7),
        band(FilterKind::Peaking, 3_000.0, -2.0, 2.0),
        band(FilterKind::HighShelf, 10_000.0, -1.5, 0.7),
    ];
    eq
}

fn response(eq: &GlobalEq, hz: f32) -> f32 {
    EqEngine::new(48_000, 2, eq.clone())
        .expect("engine")
        .response_db(hz)
}

#[test]
fn detects_every_format_from_content_alone() {
    let cases = [
        (APO, EqFileFormat::Apo),
        (REW, EqFileFormat::Rew),
        (PARAMETRIC, EqFileFormat::AutoEq),
        (GRAPHIC, EqFileFormat::GraphicEq),
        (GAIN_CSV, EqFileFormat::Csv),
        ("Filter: ON PK Fc 1000 Hz Gain 1 dB Q 1", EqFileFormat::Apo),
        (
            "Channel: L\nFilter 1: ON PK Fc 1000 Hz Q 1",
            EqFileFormat::Apo,
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(detect_eq_format(text).expect("detect"), expected);
    }
}

#[test]
fn json_and_ini_presets_are_detected_and_refused() {
    let error = detect_eq_format("{\"name\": \"Bass\", \"gains\": [1, 2]}").unwrap_err();
    assert!(error.to_string().contains("not supported yet"), "{error}");
    let error = detect_eq_format("[General]\nPreAmp=0\n").unwrap_err();
    assert!(error.to_string().contains("Peace"), "{error}");
    let error =
        detect_eq_format("{\"kind\": \"neutrafi.profile\", \"schemaVersion\": 1}").unwrap_err();
    assert!(error.to_string().contains("profile menu"), "{error}");
    assert!(detect_eq_format("hello there").is_err());
    assert!(detect_eq_format("").is_err());
}

#[test]
fn rew_export_imports_without_its_header() {
    let import = import_eq_text(REW, "Room fix.txt").expect("import");
    assert_eq!(import.format, EqFileFormat::Rew);
    assert_eq!(import.filter_count, 8);
    assert!(import.skipped.is_empty());
    assert!(!import.over_budget);
    assert!(!import.eq.parametric.bands[7].enabled);
    let correction = import.correction.expect("fits the correction caps");
    assert_eq!(correction.model_name, "Room fix");
    assert_eq!(correction.source, "Room fix.txt");
    assert_eq!(correction.bands.len(), 8);
    assert_eq!(import.sha256, sha256_hex(REW.as_bytes()));
}

#[test]
fn apo_import_reports_skipped_lines_and_keeps_filters() {
    let text = "Preamp: -4 dB\nInclude: other.txt\nFilter 1: ON LSC Fc 105 Hz Gain 3 dB Q 0.7\n\
                Convolution: room.wav\nFilter 2: ON PK Fc 1000 Hz Gain -2 dB Q 1\n";
    let import = import_eq_text(text, "Desk speakers.txt").expect("import");
    assert_eq!(import.format, EqFileFormat::Apo);
    assert_eq!(import.filter_count, 2);
    assert_eq!(import.eq.parametric.bands[0].kind, FilterKind::LowShelf);
    let skipped: Vec<usize> = import.skipped.iter().map(|skip| skip.line).collect();
    assert_eq!(skipped, vec![2, 4]);
    assert!(import.correction.is_some());
}

#[test]
fn malformed_lines_fail_with_their_line_number() {
    let error =
        import_eq_text("Preamp: -1 dB\nFilter 1: ON PK Fc x Hz Q 1\n", "a.txt").unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
}

#[test]
fn over_budget_keeps_every_filter_and_says_so() {
    let mut text = String::from("Preamp: -6 dB\n");
    for index in 1..=MAX_PARAMETRIC_BANDS + 2 {
        text.push_str(&format!(
            "Filter {index}: ON PK Fc {} Hz Gain -1 dB Q 1\n",
            100 * index
        ));
    }
    let import = import_eq_text(&text, "big.txt").expect("import");
    assert!(import.over_budget);
    assert_eq!(import.filter_count, MAX_PARAMETRIC_BANDS + 2);
    assert_eq!(import.eq.parametric.bands.len(), MAX_PARAMETRIC_BANDS + 2);
    assert!(import.correction.is_none());
    assert!(import
        .correction_error
        .expect("reason")
        .contains("too many correction bands"));
}

#[test]
fn boosts_past_the_correction_cap_still_import_as_eq() {
    let import =
        import_eq_text("Filter 1: ON PK Fc 100 Hz Gain 21 dB Q 1\n", "bass.txt").expect("eq");
    assert_eq!(import.filter_count, 1);
    assert!(import.correction.is_none());
    assert!(import.correction_error.expect("reason").contains("line 1"));
}

#[test]
fn a_measured_headphone_becomes_the_eq_that_corrects_it() {
    let raw = "frequency,raw\n20,100\n100,100\n300,90\n1000,90\n20000,90\n";
    let import = import_eq_text(raw, "Bass.csv").expect("raw");
    assert_eq!(import.format_label, "Headphone measurement");
    assert!(import.measured);
    assert!(import.eq.graphic.bands_db[0] < -3.0, "{:?}", import.eq);
    let correction = import.correction.expect("correction");
    assert!(correction.point_response_db(40.0).unwrap() < -5.0);

    let in_ear = import_eq_text_with_kind(raw, "Bass.csv", HeadphoneKind::InEar).expect("raw");
    assert!(in_ear.measured);
    assert_ne!(
        in_ear.correction.expect("correction").points,
        correction.points
    );
    assert!(!import_eq_text(GAIN_CSV, "Car.csv").unwrap().measured);
    assert!(!import_eq_text(GRAPHIC, "AirPods.txt").unwrap().measured);
}

#[test]
fn graphic_and_csv_files_map_onto_the_graphic_bands() {
    let graphic = import_eq_text(GRAPHIC, "AirPods.txt").expect("graphic");
    assert_eq!(graphic.point_count, 11);
    assert_eq!(graphic.filter_count, 0);
    assert!((graphic.eq.preamp_db + 1.5).abs() < 1e-6);
    assert_eq!(
        graphic.correction.expect("correction").kind,
        HeadphoneCorrectionKind::Graphic
    );

    let csv = import_eq_text(GAIN_CSV, "Car.csv").expect("csv");
    assert_eq!(csv.format, EqFileFormat::Csv);
    assert_eq!(csv.format_label, "Frequency / gain table");
    assert!(csv.point_count >= 2);
    assert!(csv.eq.graphic.bands_db.iter().any(|gain| gain.abs() > 0.1));
    assert_eq!(
        csv.correction.expect("correction").kind,
        HeadphoneCorrectionKind::Response
    );
}

#[test]
fn apo_and_autoeq_exports_round_trip_the_curve() {
    let eq = sample_eq();
    for (format, detected) in [
        (EqExportFormat::Apo, EqFileFormat::Apo),
        (EqExportFormat::AutoEq, EqFileFormat::AutoEq),
    ] {
        let text = export_eq(&eq, format).expect("export");
        let import = import_eq_text(&text, "round trip.txt").expect("reimport");
        assert_eq!(import.format, detected, "{text}");
        for hz in [20.0, 60.0, 105.0, 1_000.0, 3_000.0, 10_000.0, 20_000.0] {
            let a = response(&eq, hz);
            let b = response(&import.eq, hz);
            assert!((a - b).abs() < 0.05, "{format:?} {hz} Hz: {a} vs {b}");
        }
    }
    // Our own export comes back as it was, graphic bands and all.
    let text = export_eq(&eq, EqExportFormat::Apo).expect("apo");
    let import = import_eq_text(&text, "round trip.txt").expect("reimport");
    assert_eq!(import.eq, eq);
    assert_eq!((import.filter_count, import.over_budget), (4, false));
    let correction = import.correction.expect("within the caps");
    assert_eq!(correction.bands.len(), 4, "a correction is filters only");

    let autoeq = export_eq(&eq, EqExportFormat::AutoEq).expect("autoeq");
    assert!(autoeq.starts_with("Preamp: -3 dB\nFilter 1: ON PK Fc 1000 Hz Gain 2 dB Q 1\n"));
    assert!(autoeq.contains("Filter 2: ON LSC Fc 105 Hz Gain 4 dB Q 0.7"));
}

#[test]
fn graphic_and_csv_exports_round_trip_the_sampled_response() {
    let eq = sample_eq();
    for (format, detected) in [
        (EqExportFormat::GraphicEq, EqFileFormat::GraphicEq),
        (EqExportFormat::Csv, EqFileFormat::Csv),
    ] {
        let text = export_eq(&eq, format).expect("export");
        let import = import_eq_text(&text, "curve.txt").expect("reimport");
        assert_eq!(import.format, detected);
        assert_eq!(import.point_count, 127);
        for hz in nf_eq::GRAPHIC_FREQUENCIES_HZ {
            let (before, after) = (response(&eq, hz), response(&import.eq, hz));
            assert!(
                (before - after).abs() < 0.1,
                "{format:?} {hz} Hz: {before} dB exported, {after} dB imported"
            );
        }
        let correction = import.correction.expect("within the caps");
        for point in &correction.points {
            let expected = response(&eq, point.hz);
            assert!(
                (point.db - expected).abs() < 0.06,
                "{format:?} {} Hz: {} vs {expected}",
                point.hz,
                point.db
            );
        }
    }
}

#[test]
fn flat_eq_exports_can_be_imported_again() {
    let eq = GlobalEq::default();
    for format in [
        EqExportFormat::Apo,
        EqExportFormat::AutoEq,
        EqExportFormat::GraphicEq,
        EqExportFormat::Csv,
    ] {
        let text = export_eq(&eq, format).expect("export");
        let imported = import_eq_text(&text, "flat.txt")
            .unwrap_or_else(|error| panic!("{format:?} export must import: {error}\n{text}"));
        assert!(imported.eq.is_flat(), "{format:?}");
    }
}

#[test]
fn empty_and_non_eq_text_keep_their_messages() {
    assert_eq!(
        detect_eq_format("").unwrap_err().to_string(),
        "the file is empty"
    );
    assert!(detect_eq_format("hello there")
        .unwrap_err()
        .to_string()
        .starts_with("unrecognised file"));
}

#[test]
fn a_file_with_only_skipped_lines_is_not_a_flat_eq() {
    let text = "Preamp: 0 dB\nConvolution: room.wav\n";
    assert_eq!(
        import_eq_text(text, "room.txt").unwrap_err().to_string(),
        "found no filters or GraphicEQ in this file"
    );
}

#[test]
fn single_curve_exports_refuse_left_or_right_only_bands() {
    let mut eq = sample_eq();
    eq.parametric.bands[1].channel = Channel::Left;
    for format in [
        EqExportFormat::AutoEq,
        EqExportFormat::GraphicEq,
        EqExportFormat::Csv,
    ] {
        let error = export_eq(&eq, format).unwrap_err();
        assert!(error.to_string().contains("Equalizer APO"), "{error}");
    }
    assert!(export_eq(&eq, EqExportFormat::Apo)
        .expect("apo")
        .contains("Channel: L"));
}

#[test]
fn export_frequencies_are_strictly_increasing_and_span_the_band() {
    let frequencies = export_frequencies();
    assert_eq!(frequencies.len(), 127);
    assert_eq!(frequencies[0], 20.0);
    assert_eq!(*frequencies.last().expect("last"), 20_000.0);
    assert!(frequencies.windows(2).all(|pair| pair[1] > pair[0]));
}
