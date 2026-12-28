use super::*;

#[test]
fn cascade_response_matches_analytic_reference() {
    for sample_rate in [44_100_u32, 48_000, 96_000] {
        let banks = cascade_banks(sample_rate, CORRECTION_DB, &graphic_eq(EQ_DB));
        let preamp_db = played_preamp_db(&banks, banks.applied_headroom_db());
        let mut processor = MonitorProcessor::new(sample_rate);
        processor.set_banks(banks);
        let mut worst = 0.0_f32;
        for frequency in check_frequencies() {
            let reference = cascade_db(sample_rate, frequency, &CORRECTION_DB, &EQ_DB, preamp_db);
            let measured = measured_gain_db(
                &mut processor,
                &MonitorSettings::default(),
                sample_rate,
                frequency,
            );
            worst = worst.max((measured - reference).abs());
        }
        assert!(
            worst < 0.01,
            "{sample_rate} Hz: cascade response deviates {worst} dB from the analytic reference"
        );
    }
}

#[test]
fn eq_response_helper_matches_the_user_graphic_stage() {
    let processor = cascade_processor(48_000, [0.0; GRAPHIC_BAND_COUNT], &graphic_eq(EQ_DB));
    let eq = processor.eq_bank();
    let preamp_db = 20.0 * eq.preamp_linear().log10();
    for frequency in check_frequencies() {
        let expected = cascade_db(
            48_000,
            frequency,
            &[0.0; GRAPHIC_BAND_COUNT],
            &EQ_DB,
            preamp_db,
        );
        assert!((eq.response_db(frequency) - expected).abs() < 1e-3);
    }
}

#[test]
fn zero_gains_are_bit_exact_identity() {
    let correction = CorrectionCoreBank::flat(48_000);
    let eq = EqBank::flat(48_000);
    let mut processor = MonitorProcessor::new(48_000);
    processor.set_banks(BankSet::new(correction, eq));

    let input: Vec<f32> = (0..512).map(|n| (n as f32 * 0.37).sin() * 0.5).collect();
    for settings in [
        MonitorSettings::default(),
        MonitorSettings {
            bypass: true,
            ..MonitorSettings::default()
        },
    ] {
        let mut left = input.clone();
        let mut right = input.clone();
        process_settled(&mut processor, &mut left, &mut right, &settings);
        assert_eq!(bits(&left), bits(&input));
        assert_eq!(bits(&right), bits(&input));
    }
}

#[test]
fn ten_correction_bands_and_sixteen_user_bands_fit_the_stage_limits() {
    let bands: Vec<ParametricBand> = GRAPHIC_FREQUENCIES_HZ
        .iter()
        .enumerate()
        .map(|(index, frequency_hz)| ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: *frequency_hz,
            gain_db: if index % 2 == 0 { 2.0 } else { -2.0 },
            q: 1.0,
            channel: Channel::Both,
        })
        .collect();
    let correction = CorrectionCoreBank::from_settings(
        48_000,
        &nf_correction::CorrectionSettings {
            enabled: true,
            source: nf_correction::CorrectionSource::Headphone,
            bands,
            preamp_db: 0.0,
        },
    )
    .expect("ten correction bands");
    assert_eq!(correction.stage_count(), 10);

    let target = TargetRef::from_preset(nf_target::TargetPreset::Preference);
    let mut eq = GlobalEq::default();
    eq.parametric.bands = (0..MAX_PARAMETRIC_BANDS)
        .map(|index| ParametricBand {
            enabled: true,
            kind: FilterKind::Peaking,
            frequency_hz: 40.0 + index as f32 * 700.0,
            gain_db: if index % 2 == 0 { 1.0 } else { -1.0 },
            q: 1.0,
            channel: Channel::Both,
        })
        .collect();
    let eq_bank = EqBank::from_settings_with_correction(48_000, &eq, Some(&target))
        .expect("target filters and sixteen user bands fit");
    assert!(eq_bank.stage_count() <= MAX_STAGES);
    let banks = BankSet::new(correction, eq_bank);
    assert_eq!(banks.correction.stage_count(), 10);
    assert!(banks.applied_headroom_db().is_finite());
}
