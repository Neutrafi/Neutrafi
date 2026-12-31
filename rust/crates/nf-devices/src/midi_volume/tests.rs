use super::*;

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn adi2_pro_line_out_minus_30_db_matches_reference() {
    let (addr, index) = ADI2_LINE_OUT;
    assert_eq!(
        hex(&adi2_sysex(0x72, addr, index, -300)),
        "F0 00 20 0D 72 02 1B 1D 54 F7"
    );
    // Same through the level mapping: level for -30 dB on the taper.
    let level = db_to_level(-30.0, ADI2_MIN_DB);
    let sent = messages(Protocol::RmeAdi2 { device: 0x72 }, level).unwrap();
    assert_eq!(hex(&sent[0]), "F0 00 20 0D 72 02 1B 1D 54 F7");
}

#[test]
fn adi2_range_is_minus_114_to_0_db() {
    let protocol = Protocol::RmeAdi2 { device: 0x71 };
    let top = messages(protocol, 2.0).unwrap();
    assert_eq!(hex(&top[0]), hex(&adi2_sysex(0x71, 3, 12, 0)));
    let bottom = messages(protocol, -1.0).unwrap();
    assert_eq!(hex(&bottom[0]), hex(&adi2_sysex(0x71, 3, 12, -1140)));
    assert!(messages(protocol, f32::NAN).is_none());
}

#[test]
fn ucx2_register_writes_match_oscmix_vectors() {
    assert_eq!(
        hex(&ucx2_sysex(0x0500, 0)),
        "F0 00 20 0D 10 00 00 00 00 28 08 F7"
    );
    assert_eq!(
        hex(&ucx2_sysex(0x0500, 0xFF38)),
        "F0 00 20 0D 10 00 38 7E 03 28 00 F7"
    );
    let (reg, val) = UCX2_REFRESH;
    assert_eq!(
        hex(&ucx2_sysex(reg, val)),
        "F0 00 20 0D 10 00 4D 4F 11 70 0B F7"
    );
}

#[test]
fn ucx2_parity_makes_total_popcount_odd() {
    for (reg, val) in [
        (0x0500, 0),
        (0x0500, 0xFF38),
        (0x3E04, 0x67CD),
        (1, 1),
        (1, 0),
    ] {
        let frame = ucx2_sysex(reg, val);
        let mut word = 0_u32;
        for (i, b) in frame[6..11].iter().enumerate() {
            word |= u32::from(*b) << (7 * i);
        }
        assert_eq!(word.count_ones() % 2, 1, "reg {reg:#x} val {val:#x}");
    }
}

#[test]
fn ucx2_packing_round_trips() {
    for (reg, val) in [
        (0x0500_u16, 0_i16),
        (0x0500, -200),
        (0x0540, -650),
        (0x3E04, 0x67CD),
        (0x7FFF, i16::MIN),
        (0, -1),
    ] {
        let frame = ucx2_sysex(reg, val as u16);
        assert!(frame[1..11].iter().all(|b| *b < 0x80));
        assert_eq!(ucx2_registers(&frame), vec![(reg, val)]);
    }
    // Several words in one frame, as in a dump.
    let mut frame = vec![0xF0, 0x00, 0x20, 0x0D, 0x10, 0x00];
    frame.extend_from_slice(&ucx2_sysex(0x0500, 0xFF38)[6..11]);
    frame.extend_from_slice(&ucx2_sysex(0x0540, 0)[6..11]);
    frame.push(0xF7);
    assert_eq!(ucx2_registers(&frame), vec![(0x0500, -200), (0x0540, 0)]);
}

#[test]
fn ucx2_decoder_ignores_other_frames() {
    assert!(ucx2_registers(&adi2_sysex(0x72, 3, 12, 0)).is_empty());
    // Sub-ID 1 is not register data.
    assert!(ucx2_registers(&[0xF0, 0, 0x20, 0x0D, 0x10, 0x01, 0, 0, 0, 0, 0, 0xF7]).is_empty());
    // Truncated word.
    assert!(ucx2_registers(&[0xF0, 0, 0x20, 0x0D, 0x10, 0x00, 0, 0, 0xF7]).is_empty());
}

#[test]
fn ucx2_messages_set_outputs_1_and_2_and_mute_at_zero() {
    let sent = messages(Protocol::RmeUcxII, 1.0).unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(hex(&sent[0]), "F0 00 20 0D 10 00 00 00 00 28 08 F7");
    assert_eq!(ucx2_registers(&sent[1]), vec![(0x0540, 0)]);
    let silent = messages(Protocol::RmeUcxII, 0.0).unwrap();
    assert_eq!(ucx2_registers(&silent[0]), vec![(0x0500, UCX2_MUTE)]);
    let level = db_to_level(-20.0, UCX2_MIN_DB);
    let sent = messages(Protocol::RmeUcxII, level).unwrap();
    assert_eq!(hex(&sent[0]), "F0 00 20 0D 10 00 38 7E 03 28 00 F7");
    assert!((ucx2_level(-200) - level).abs() < 1e-4);
    assert_eq!(ucx2_level(UCX2_MUTE), 0.0);
    assert_eq!(ucx2_level(60), 1.0);
}

#[test]
fn flow8_cc_never_exceeds_0_db_point() {
    assert_eq!(flow8_value(0.0), Some(0));
    assert_eq!(flow8_value(-3.0), Some(0));
    assert_eq!(flow8_value(1.0), Some(FLOW8_ZERO_DB));
    assert_eq!(flow8_value(9.0), Some(FLOW8_ZERO_DB));
    assert_eq!(flow8_value(0.001), Some(1));
    assert_eq!(flow8_value(f32::INFINITY), None);
    let mut last = 0;
    for step in 0..=100 {
        let value = flow8_value(step as f32 / 100.0).unwrap();
        assert!(value >= last && value <= FLOW8_ZERO_DB);
        last = value;
    }
    assert_eq!(
        messages(Protocol::Flow8, 1.0).unwrap(),
        vec![vec![0xB7, 0x07, 111]]
    );
}

#[test]
fn taper_is_monotonic_and_capped_at_0_db() {
    assert_eq!(level_to_db(1.0, -114.0), Some(0.0));
    assert_eq!(level_to_db(5.0, -114.0), Some(0.0));
    assert_eq!(level_to_db(0.0, -114.0), Some(-114.0));
    assert_eq!(level_to_db(0.5, -100.0), Some(-25.0));
    for level in [0.0_f32, 0.1, 0.5, 0.9, 1.0] {
        let db = level_to_db(level, -65.0).unwrap();
        assert!((db_to_level(db, -65.0) - level).abs() < 1e-5);
    }
}

#[test]
fn assembler_rebuilds_split_frames_and_drops_interrupted_ones() {
    let frame = ucx2_sysex(0x0500, 0xFF38);
    let mut assembler = SysexAssembler::default();
    let mut seen = Vec::new();
    // Split, with a clock byte inside, after a stray note-on.
    assembler.push(&[0x90, 0x40, 0x7F], |f| seen.push(f.to_vec()));
    assembler.push(&frame[..4], |f| seen.push(f.to_vec()));
    assembler.push(&[0xF8], |f| seen.push(f.to_vec()));
    assembler.push(&frame[4..], |f| seen.push(f.to_vec()));
    assert_eq!(seen, vec![frame.to_vec()]);
    // A status byte mid-frame aborts it.
    seen.clear();
    assembler.push(&[0xF0, 0x00, 0x20, 0x90, 0x01, 0xF7], |f| {
        seen.push(f.to_vec())
    });
    assert!(seen.is_empty());
}

fn endpoint(
    device: u32,
    location: Option<u32>,
    vendor_product: Option<u32>,
    is_source: bool,
    index: u32,
    name: &str,
) -> MidiEndpoint {
    MidiEndpoint {
        device,
        location,
        vendor_product,
        entity: 0,
        index,
        is_source,
        name: name.to_string(),
        unique_id: (device * 100 + index + if is_source { 50 } else { 0 }) as i32,
    }
}

fn ucx2() -> &'static MidiDevice {
    lookup(0x2a39, 0x3fd9).unwrap()
}

#[test]
fn table_lookup_only_knows_listed_devices() {
    assert_eq!(lookup(0x2a39, 0x3fd2).unwrap().name, "RME ADI-2 Pro");
    assert!(lookup(0x2708, 0x0008).is_none()); // Audient iD14
    assert!(lookup(0x2a39, 0x0000).is_none());
}

#[test]
fn matching_uses_location_and_picks_the_control_port() {
    let vp = Some(0x2a39_3fd9);
    let endpoints = vec![
        endpoint(
            0,
            Some(0x0110_0000),
            Some(0x1111_2222),
            false,
            0,
            "Other Port 1",
        ),
        endpoint(1, Some(0x0112_4000), vp, false, 0, "Fireface UCX II Port 1"),
        endpoint(1, Some(0x0112_4000), vp, false, 1, "Fireface UCX II Port 2"),
        endpoint(1, Some(0x0112_4000), vp, true, 0, "Fireface UCX II Port 1"),
        endpoint(1, Some(0x0112_4000), vp, true, 1, "Fireface UCX II Port 2"),
    ];
    let (dest, source) = select_endpoints(0x0112_4000, ucx2(), &endpoints).unwrap();
    assert_eq!(dest.name, "Fireface UCX II Port 2");
    assert!(!dest.is_source);
    assert_eq!(source.unwrap().name, "Fireface UCX II Port 2");
    assert!(source.unwrap().is_source);
    // No device at this location.
    assert!(select_endpoints(0x0220_0000, ucx2(), &endpoints).is_none());
}

#[test]
fn matching_rejects_location_match_with_other_vendor_product() {
    let endpoints = vec![endpoint(
        0,
        Some(0x0112_4000),
        Some(0x1397_050c),
        false,
        0,
        "Port 1",
    )];
    assert!(select_endpoints(0x0112_4000, ucx2(), &endpoints).is_none());
}

#[test]
fn matching_falls_back_to_unique_vendor_product_without_location() {
    let flow8 = lookup(0x1397, 0x050c).unwrap();
    let vp = Some(0x1397_050c);
    let single = vec![endpoint(3, None, vp, false, 0, "FLOW 8")];
    let (dest, source) = select_endpoints(0x0114_0000, flow8, &single).unwrap();
    assert_eq!(dest.name, "FLOW 8");
    assert!(source.is_none());
    // Two identical mixers and no location: ambiguous, never guess.
    let two = vec![
        endpoint(3, None, vp, false, 0, "FLOW 8"),
        endpoint(4, None, vp, false, 0, "FLOW 8"),
    ];
    assert!(select_endpoints(0x0114_0000, flow8, &two).is_none());
}

#[test]
fn port_falls_back_to_ordinal_when_names_have_no_port_label() {
    let vp = Some(0x2a39_3fd9);
    let endpoints = vec![
        endpoint(0, Some(1), vp, false, 1, "MIDI B"),
        endpoint(0, Some(1), vp, false, 0, "MIDI A"),
    ];
    let (dest, _) = select_endpoints(1, ucx2(), &endpoints).unwrap();
    assert_eq!(dest.name, "MIDI B");
    let single = vec![endpoint(0, Some(1), vp, false, 0, "MIDI A")];
    assert!(select_endpoints(1, ucx2(), &single).is_none());
}

#[test]
fn uid_location_reads_bare_hex() {
    assert_eq!(
        uid_location("AppleUSBAudioEngine:Audient:Audient iD14:1124000:1,2"),
        Some(0x0112_4000)
    );
    assert_eq!(uid_location("BuiltInSpeakerDevice"), None);
    assert_eq!(uid_location("AppleUSBAudioEngine:x:y:zz:1"), None);
}
