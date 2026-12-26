use super::*;

fn macbook() -> Introduction {
    Introduction {
        name: "MacBook Air".into(),
        system: "macOS".into(),
    }
}

fn fixed_key(byte: u8) -> PrivateKey {
    PrivateKey::from_private_key(&X25519, &[byte; 32]).expect("key")
}

/// Both computers up to the number, with the values of the vectors.
fn vector_sides() -> (NewComputer, String, OtherComputer, String) {
    let (new, request) =
        NewComputer::ask_with(fixed_key(0x11), [0x33; 32], macbook()).expect("ask");
    let (other, answer) =
        OtherComputer::answer_with(fixed_key(0x22), [0x44; 32], &request).expect("answer");
    (new, request, other, answer)
}

fn seed() -> Seed {
    Seed::from_bytes(&(0..16).collect::<Vec<u8>>()).expect("16 bytes")
}

fn key_id(seed: &Seed) -> String {
    seed.keys().expect("keys").key_id().to_owned()
}

fn refused<T>(result: Result<T, JoinError>) -> bool {
    result.err() == Some(JoinError::Refused)
}

#[test]
fn a_new_computer_gets_the_seed() {
    let (new, request) = NewComputer::ask(macbook()).expect("ask");
    let (other, answer) = OtherComputer::answer(&request).expect("answer");
    let (new, reveal) = new.take_answer(&answer).expect("reveal");
    let other = other.take_reveal(&reveal).expect("number");
    assert_eq!(new.number(), other.number());
    assert_eq!(new.number().len(), 6);
    assert_eq!(other.introduction(), &macbook());
    let seed = Seed::generate().expect("seed");
    let grant = other.person_said_yes(&seed).expect("grant");
    let got = new
        .person_said_yes()
        .take_grant(&grant, &key_id(&seed))
        .expect("seed");
    assert_eq!(got.bytes(), seed.bytes());
}

/// The vectors in the appendix of SYNC.md, made with a separate program.
#[test]
fn messages_and_number_match_the_vectors() {
    let (new, request, other, answer) = vector_sides();
    assert_eq!(
        request,
        "e06Qm75__kTEZaIgA31gjuNYl9Me-XLwf3SJLLD3PxOn41s-No86h_vN0Y9A4mKyZJi4zE1WfQ6WOIpHPUWLHg"
    );
    assert_eq!(
        answer,
        "D6poTtKIZ7l_Smot7l34zpdOdrcBjj8iocTPJnhXDyBERERERERERERERERERERERERERERERERERERERERERA"
    );
    let (new, _) = new.take_answer(&answer).expect("reveal");
    assert_eq!(new.number(), "000774");
    let reveal = "MzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMzMgISIjJCUmJygpKivLuLbOqNrHX2e7m0d0-jv\
                  Pf1RU93ua-1u0mI4rJCng5EiJDNi1uqWs6iAYybtHjn_Ft5lx0hnX";
    let other = other.take_reveal(reveal).expect("number");
    assert_eq!(other.number(), "000774");
    assert_eq!(other.introduction(), &macbook());
    let grant = "ICEiIyQlJicoKSorGUTCDMN_a00Zutjdc0N9eqbph87zNC5EYym1G1n-QUE";
    let got = new.person_said_yes().take_grant(grant, &key_id(&seed()));
    assert_eq!(got.expect("seed").bytes(), seed().bytes());
}

/// A server that answers in place of the other computer, and asks it in place
/// of the new one. All keys work, but the numbers differ.
#[test]
fn a_server_in_the_middle_with_keys_on_both_sides_shows_in_the_number() {
    let (new, request, _, _) = vector_sides();
    let (to_new, false_answer) =
        OtherComputer::answer_with(fixed_key(0x55), [0x66; 32], &request).expect("answer");
    let (to_other, false_request) =
        NewComputer::ask_with(fixed_key(0x77), [0x88; 32], macbook()).expect("ask");
    let (other, answer) =
        OtherComputer::answer_with(fixed_key(0x22), [0x44; 32], &false_request).expect("answer");
    let (new, reveal) = new.take_answer(&false_answer).expect("reveal");
    let (_, false_reveal) = to_other.take_answer(&answer).expect("reveal");
    let middle = to_new.take_reveal(&reveal).expect("number");
    let other = other.take_reveal(&false_reveal).expect("number");
    assert_eq!(new.number(), middle.number());
    assert_ne!(new.number(), other.number());
}

#[test]
fn a_server_that_changes_one_side_breaks_the_join() {
    // Its own key and random value in the answer: the reveal does not open.
    let (new, request, other, _) = vector_sides();
    let (_, false_answer) = OtherComputer::answer(&request).expect("answer");
    let (_, reveal) = new.take_answer(&false_answer).expect("reveal");
    assert!(refused(other.take_reveal(&reveal)));

    // The real key, but another random value.
    let (new, _, other, answer) = vector_sides();
    let mut changed = decode(&answer).expect("answer");
    changed[63] ^= 1;
    let (_, reveal) = new.take_answer(&BASE64.encode(changed)).expect("reveal");
    assert!(refused(other.take_reveal(&reveal)));

    // Its own key in the request, with the commitment of the real one.
    let (new, request, _, _) = vector_sides();
    let mut changed = decode(&request).expect("request");
    changed[..32].copy_from_slice(&public_key(&fixed_key(0x77)).expect("key"));
    let (other, answer) = OtherComputer::answer(&BASE64.encode(changed)).expect("answer");
    let (_, reveal) = new.take_answer(&answer).expect("reveal");
    assert!(refused(other.take_reveal(&reveal)));
}

/// Without the commitment, a server could look for a random value that gives
/// the number it needs after it has seen the one of the other computer.
#[test]
fn a_random_value_chosen_after_the_answer_is_refused() {
    let (_, request, other, answer) = vector_sides();
    let mut late = NewComputer::ask_with(fixed_key(0x11), [0x33; 32], macbook())
        .expect("ask")
        .0;
    late.nonce = [0x34; 32];
    let (late, reveal) = late.take_answer(&answer).expect("reveal");
    assert!(refused(other.take_reveal(&reveal)));

    // Also if the transcript is made with the commitment that was sent: only
    // the check of the commitment itself is left then.
    let (other, _) =
        OtherComputer::answer_with(fixed_key(0x22), [0x44; 32], &request).expect("answer");
    let sent = commitment(&other.their_public, &[0x33; 32]);
    let transcript = Transcript::new(&[
        &other.their_public,
        &sent,
        &other.public,
        &other.nonce,
        &[0x34; 32],
    ]);
    assert_ne!(transcript.number(), late.number());
    let keys = transcript
        .keys(&fixed_key(0x11), &other.public)
        .expect("keys");
    let text = serde_json::to_vec(&macbook()).expect("json");
    let sealed = seal_box(&keys.from_new, &transcript.0, &text).expect("box");
    let reveal = BASE64.encode([[0x34; 32].as_ref(), &sealed].concat());
    assert!(refused(other.take_reveal(&reveal)));
}

/// Keys of small order make the shared secret zero for everyone.
#[test]
fn public_keys_that_give_a_known_secret_are_refused() {
    let mut one = [0; 32];
    one[0] = 1;
    let mut minus_one = [0xff; 32];
    minus_one[0] = 0xec;
    minus_one[31] = 0x7f;
    for key in [[0; 32], one, minus_one] {
        let (new, _, _, _) = vector_sides();
        let answer = BASE64.encode([key, [0x44; 32]].concat());
        assert!(refused(new.take_answer(&answer)), "{key:?}");

        let request = BASE64.encode([key, commitment(&key, &[0x33; 32])].concat());
        let (other, _) = OtherComputer::answer(&request).expect("answer");
        let reveal = BASE64.encode([[0x33; 32].as_ref(), &[0; 64]].concat());
        assert!(refused(other.take_reveal(&reveal)), "{key:?}");
    }
}

#[test]
fn a_grant_of_another_request_is_refused() {
    let grant_of = |other: OtherComputer, new: NewComputer, answer: &str| {
        let (new, reveal) = new.take_answer(answer).expect("reveal");
        let other = other.take_reveal(&reveal).expect("number");
        (new, other.person_said_yes(&seed()).expect("grant"))
    };
    let (new, _, other, answer) = vector_sides();
    let (_, old_grant) = grant_of(other, new, &answer);
    let (new, request) = NewComputer::ask(macbook()).expect("ask");
    let (other, answer) = OtherComputer::answer(&request).expect("answer");
    let (new, _) = grant_of(other, new, &answer);
    let got = new
        .person_said_yes()
        .take_grant(&old_grant, &key_id(&seed()));
    assert!(refused(got));
}

#[test]
fn a_message_in_the_wrong_place_is_refused() {
    let (new, request, _, answer) = vector_sides();
    let (new, reveal) = new.take_answer(&answer).expect("reveal");
    let other = || vector_sides().2;
    for wrong in [
        request.as_str(),
        &answer,
        "",
        "e0",
        "not base64!",
        &reveal[1..],
    ] {
        assert!(refused(other().take_reveal(wrong)), "{wrong}");
    }
    for wrong in [reveal.as_str(), "", "AAAA", &answer[..80]] {
        assert!(refused(vector_sides().0.take_answer(wrong)), "{wrong}");
        assert!(refused(OtherComputer::answer(wrong)), "{wrong}");
    }
    // The two directions have different keys, so a reveal is no grant.
    let sent_back = BASE64.encode(&decode(&reveal).expect("reveal")[32..]);
    let got = new
        .person_said_yes()
        .take_grant(&sent_back, &key_id(&seed()));
    assert!(refused(got));
    let huge = "A".repeat(MAX_MESSAGE_BYTES + 4);
    assert!(refused(OtherComputer::answer(&huge)));
}

#[test]
fn a_seed_of_another_account_is_not_given_out() {
    let (new, _, other, answer) = vector_sides();
    let (new, reveal) = new.take_answer(&answer).expect("reveal");
    let grant = other
        .take_reveal(&reveal)
        .and_then(|other| other.person_said_yes(&seed()))
        .expect("grant");
    let another = key_id(&Seed::generate().expect("seed"));
    let got = new.person_said_yes().take_grant(&grant, &another);
    assert_eq!(got.err(), Some(JoinError::OtherAccount));
}

#[test]
fn each_step_after_ten_minutes_is_refused() {
    let Some(long_ago) = Instant::now().checked_sub(TIME_LIMIT + Duration::from_secs(1)) else {
        return; // This computer has not been on for that long.
    };
    let late = |error: Option<JoinError>| assert_eq!(error, Some(JoinError::TimedOut));
    let (mut new, _, mut other, answer) = vector_sides();
    let (mut at_number, reveal) = vector_sides().0.take_answer(&answer).expect("reveal");
    let mut letting_in = vector_sides().2.take_reveal(&reveal).expect("number");
    new.started = long_ago;
    other.started = long_ago;
    at_number.started = long_ago;
    letting_in.started = long_ago;
    late(new.take_answer(&answer).err());
    late(other.take_reveal(&reveal).err());
    late(letting_in.person_said_yes(&seed()).err());
    late(at_number.person_said_yes().take_grant("", "").err());
}

#[test]
fn a_name_is_made_showable_before_it_is_sent_and_checked_after() {
    let long = "n".repeat(300);
    let odd = Introduction {
        name: format!("Studio\n\u{1b}[2J{long}"),
        system: " \n".into(),
    };
    let (new, request) = NewComputer::ask(odd).expect("ask");
    let (other, answer) = OtherComputer::answer(&request).expect("answer");
    let (_, reveal) = new.take_answer(&answer).expect("reveal");
    let other = other.take_reveal(&reveal).expect("number");
    assert!(other.introduction().name.starts_with("Studio[2Jnnn"));
    assert_eq!(other.introduction().name.chars().count(), MAX_TEXT_CHARS);
    assert_eq!(other.introduction().system, "Computer");

    // A computer that does not tidy its name.
    let (mut new, request) = NewComputer::ask(macbook()).expect("ask");
    new.introduction.name = "Studio\u{7}".into();
    let (other, answer) = OtherComputer::answer(&request).expect("answer");
    let (_, reveal) = new.take_answer(&answer).expect("reveal");
    assert!(refused(other.take_reveal(&reveal)));
}

/// 100 characters of four bytes each still fit into a message.
#[test]
fn the_longest_name_fits() {
    let name = "\u{1f3a7}".repeat(100);
    let long = Introduction {
        name: name.clone(),
        system: name,
    };
    let (new, request) = NewComputer::ask(long.clone()).expect("ask");
    let (other, answer) = OtherComputer::answer(&request).expect("answer");
    let (_, reveal) = new.take_answer(&answer).expect("reveal");
    let other = other.take_reveal(&reveal).expect("number");
    assert_eq!(other.introduction(), &long);
}
