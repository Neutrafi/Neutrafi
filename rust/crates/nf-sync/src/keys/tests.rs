use super::*;
use std::fmt::Debug;

/// The vectors in the appendix of SYNC.md, made with a separate program.
fn vector_seed() -> Seed {
    Seed::from_bytes(&(0..16).collect::<Vec<u8>>()).expect("16 bytes")
}

const RECOVERY_KEY: &str = "000G-40R4-0M30-E209-185G-R38E-1W46";

#[test]
fn derived_keys_match_the_vectors() {
    let keys = vector_seed().keys().expect("keys");
    assert_eq!(keys.key_id(), "5ae119b2a90bb09e53d283eaa8df09cb");
    assert_eq!(
        keys.document_id("profile", "room-studio-room"),
        "e356ac47630a7a177aa44fa86f1b403f"
    );
    assert_eq!(
        keys.document_id("settings", "hud"),
        "0cac828370def2a9687ee183a5e8acae"
    );
    let envelope = "01202122232425262728292a2b85cddbf1b1175b64cabf9776e7a3d0aadf80fba514ab954a3b\
                    52e869";
    let envelope: Vec<u8> = (0..envelope.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&envelope[at..at + 2], 16).expect("hex"))
        .collect();
    let opened = keys.open("e356ac47630a7a177aa44fa86f1b403f", 7, &envelope);
    assert_eq!(opened.expect("open"), br#"{"format":1}"#);
}

#[test]
fn the_recovery_key_matches_the_vector_and_reads_back() {
    assert_eq!(*vector_seed().recovery_key(), RECOVERY_KEY);
    for _ in 0..200 {
        let seed = Seed::generate().expect("seed");
        let text = seed.recovery_key();
        assert_eq!(text.len(), 34);
        let read = Seed::from_recovery_key(&text).expect("read");
        assert_eq!(read.bytes(), seed.bytes());
    }
}

#[test]
fn a_recovery_key_may_be_typed_carelessly() {
    for text in [
        "000g40r40m30e209185gr38e1w46",
        "  OOOG 4OR4 oM3o E2o9 I85G R38E LW46\n",
        "000G\u{2013}40R4\u{2014}0M30-E209-l85G-R38E-1W46",
    ] {
        let seed = Seed::from_recovery_key(text).expect(text);
        assert_eq!(seed.bytes(), vector_seed().bytes());
    }
}

#[test]
fn a_mistake_in_a_recovery_key_is_found() {
    let error = |text: &str| Seed::from_recovery_key(text).err();
    assert_eq!(error(""), Some(RecoveryKeyError::Length));
    assert_eq!(error(&RECOVERY_KEY[..33]), Some(RecoveryKeyError::Length));
    let longer = format!("{RECOVERY_KEY}0");
    assert_eq!(error(&longer), Some(RecoveryKeyError::Length));
    let not_in_the_alphabet = RECOVERY_KEY.replace('W', "U");
    assert_eq!(error(&not_in_the_alphabet), Some(RecoveryKeyError::Mistake));
    // One wrong character passes the 12 check bits once in 4096 times, so ask
    // for nearly all of them, and for every one in the check bits.
    let mut passed = 0;
    for (at, right) in RECOVERY_KEY.char_indices().filter(|(_, c)| *c != '-') {
        for wrong in ALPHABET.iter().map(|letter| char::from(*letter)) {
            if wrong != right {
                let mut text = RECOVERY_KEY.to_owned();
                text.replace_range(at..=at, &wrong.to_string());
                match error(&text) {
                    Some(RecoveryKeyError::Mistake) => {}
                    None if at < 31 => passed += 1,
                    other => panic!("{text}: {other:?}"),
                }
            }
        }
    }
    assert!(passed <= 3, "{passed} of 868 wrong keys passed");
}

#[test]
fn accounts_share_no_ids() {
    let id = |keys: &Keys| keys.document_id("eq", "a");
    let one = vector_seed().keys().expect("keys");
    let two = Seed::generate().expect("seed").keys().expect("keys");
    assert_ne!(id(&one), id(&two));
    assert_ne!(one.key_id(), two.key_id());
    assert_ne!(id(&one), one.document_id("profile", "a"));
}

/// Does not compile when one of these types gets a `Debug`: then two
/// implementations fit and the compiler cannot choose.
#[test]
fn secrets_have_no_debug_output() {
    trait NoDebug<Marker> {
        fn check() {}
    }
    struct HasDebug;
    impl<T: ?Sized> NoDebug<()> for T {}
    impl<T: ?Sized + Debug> NoDebug<HasDebug> for T {}
    <Seed as NoDebug<_>>::check();
    <Keys as NoDebug<_>>::check();
    <crate::join::NewComputer as NoDebug<_>>::check();
    <crate::join::NewComputerNumber as NoDebug<_>>::check();
    <crate::join::NewComputerConfirmed as NoDebug<_>>::check();
    <crate::join::OtherComputer as NoDebug<_>>::check();
    <crate::join::OtherComputerNumber as NoDebug<_>>::check();
    <crate::payload::Payload as NoDebug<_>>::check();
}
