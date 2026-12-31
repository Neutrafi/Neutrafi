//! What is in use, and what a copy takes over.

use super::*;
use crate::mic_library::tests::mic;

#[test]
fn a_profile_and_an_eq_are_in_use_on_any_output() {
    let mut pc = Pc::new("Studio PC");
    let room = pc.save_room("Studio room");
    let (eq, copy) = (pc.save_eq(None, "Bass", 3.0), pc.save_eq(None, "Copy", 3.0));
    for doc in [&room, &eq] {
        assert!(!pc.store.in_use(doc));
    }
    // One that does not play now counts too.
    pc.use_profile("headphones", &room);
    pc.load_eq("headphones", &eq);
    for doc in [&room, &eq] {
        assert!(pc.store.in_use(doc));
    }

    let ours = pc.document(&room);
    let other = doc(Kind::Profile, "room-copy");
    let renamed = pc.store.renamed(&ours, &other, "Copy").expect("renamed");
    pc.store.write(&renamed, None).expect("write");
    let before = pc.files().control().sound_of("headphones");
    pc.store.move_uses(&room, &other).expect("move");
    pc.store.move_uses(&eq, &copy).expect("move");
    let after = pc.files().control().sound_of("headphones");
    assert_eq!(after.correction.as_deref(), Some("room-copy"));
    assert_eq!(after.eq_entry.as_deref(), Some(copy.id()));
    assert_eq!(after.eq, before.eq);
    assert!(!pc.store.in_use(&room) && !pc.store.in_use(&eq));
    assert!(pc.store.in_use(&other) && pc.store.in_use(&copy));
}

#[test]
fn the_unused_sound_of_a_group_uses_nothing() {
    let mut pc = Pc::new("Studio PC");
    let (room, eq) = (pc.save_room("Studio room"), pc.save_eq(None, "Bass", 3.0));
    pc.use_profile("group-desk", &room);
    pc.load_eq("group-desk", &eq);
    for doc in [&room, &eq] {
        assert!(!pc.store.in_use(doc));
        let named = outputs_using(&pc.files().control(), doc);
        assert!(named.is_empty(), "{named:?}");
    }
}

#[test]
fn a_microphone_file_is_in_use_by_a_choice_and_by_a_paired_phone() {
    let mut pc = Pc::new("Studio PC");
    let save = |id: &str, phone: Option<&str>| {
        let mut file = mic(id, "2026-01-01T00:00:00.000Z");
        file.phone_id = phone.map(str::to_owned);
        pc.files().mics.save(file).expect("save");
        doc(Kind::Microphone, id)
    };
    let (chosen, input) = (save("chosen", None), save("input", None));
    let (paired, gone) = (save("paired", Some("pixel")), save("gone", Some("old")));
    let copy = save("copy", None);
    let mics = &pc.files().mics;
    mics.set_default(Some("chosen".to_owned()))
        .expect("default");
    let to_input = mics.remember_input("scarlett".to_owned(), Some("input".to_owned()));
    to_input.expect("input");
    pc.phones.lock().expect("phones").push("pixel".to_owned());
    for (doc, expected) in [
        (&chosen, true),
        (&input, true),
        (&paired, true),
        (&gone, false),
    ] {
        assert_eq!(pc.store.in_use(doc), expected, "{doc:?}");
    }
    pc.store.move_uses(&input, &copy).expect("move");
    assert!(pc.store.in_use(&copy) && !pc.store.in_use(&input));
}

#[test]
fn what_is_in_use_is_not_deleted_without_a_question() {
    let (mut pc, mut mac) = two();
    let (eq, unused) = (
        pc.save_eq(None, "Bass", 3.0),
        pc.save_eq(None, "Unused", 3.0),
    );
    for name in ["One", "Two", "Three", "Four", "Five"] {
        pc.save_eq(None, name, 1.0);
    }
    pc.sync();
    mac.sync();
    mac.load_eq(SPEAKERS, &eq);
    for doc in [&eq, &unused] {
        pc.files().eqs.delete(doc.id()).expect("delete");
    }
    pc.sync();
    mac.sync();
    let here = mac.documents();
    assert!(here.contains_key(&eq) && !here.contains_key(&unused));
    let engine = mac.engine();
    let [question] = engine.questions() else {
        panic!("{:?}", engine.questions());
    };
    assert_eq!(question.doc, eq);

    // The person says delete: the output keeps its sound, as in the app.
    let mut engine = mac.engine();
    let answer = nf_sync::engine::Answer::Delete;
    engine.answer(&mut mac.store, &eq, answer).expect("answer");
    mac.sync();
    assert!(!mac.documents().contains_key(&eq));
    let sound = mac.files().control().sound_of(SPEAKERS);
    assert_eq!((sound.eq, sound.eq_entry), (peak_eq(3.0), None));
}
