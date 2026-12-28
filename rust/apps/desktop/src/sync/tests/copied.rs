//! A computer that was set up from a copy of another one, for example with
//! Migration Assistant. Both have one sign-in, one id and one memory.

use super::super::contract::*;
use super::super::Signal;
use super::real_files::{settle, Real};
use super::support::*;
use crate::sync::store::tests::Pc;

/// A computer that syncs, and one that was set up from a copy of it.
fn original_and_copy(server: &Server) -> (Real, Real) {
    server.account("mira");
    let original = Real::of(Pc::new("MacBook Air"));
    for (name, gain_db) in [("Bass", 3.0), ("Treble", 1.0)] {
        original.pc.save_eq(None, name, gain_db);
    }
    original.app.sign_in(server, "mira");
    assert!(original.app.is_up_to_date());
    let copy = Real::of(original.pc.copy("MacBook Pro"));
    copy.app.control.resume();
    (original, copy)
}

fn writes(server: &Server) -> u64 {
    let sum = "SELECT sum(version) FROM documents";
    let row = server.database().query_row(sum, [], |row| row.get(0));
    row.expect("versions")
}

#[test]
fn both_sync_with_one_sign_in_and_lose_no_edit() {
    let server = Server::start();
    let (mut original, mut copy) = original_and_copy(&server);
    settle(&mut original, &mut copy);
    assert_eq!(server.computers(), 1, "one sign-in for both");
    let docs = original.pc.documents();
    let bass = docs.values().find(|one| one.name == "Bass").expect("bass");
    let bass = bass.doc.clone();
    original.pc.save_eq(Some(bass.id()), "Bass", 5.0);
    copy.pc.save_eq(Some(bass.id()), "Bass", -5.0);
    original.pc.save_eq(None, "On the first", 2.0);
    copy.pc.save_eq(None, "On the copy", 2.0);
    let mine = [original.text(&bass), copy.text(&bass)];

    // Both at the same moment, as after one power cut.
    let (one, other) = (&original.app, &copy.app);
    std::thread::scope(|scope| {
        scope.spawn(|| one.sync());
        scope.spawn(|| other.sync());
    });
    let documents = settle(&mut original, &mut copy);
    assert_eq!(documents.len(), docs.len() + 3, "{documents:#?}");
    let gains = |text: &str| {
        let entry: crate::eq_library_commands::EqLibraryEntry =
            serde_json::from_str(text).expect("an EQ");
        entry.eq
    };
    let all: Vec<_> = documents
        .values()
        .filter_map(|document| document.parts.get("eq.json"))
        .map(|text| gains(text))
        .collect();
    for text in &mine {
        assert!(all.contains(&gains(text)), "an edit is gone");
    }

    // They do not write their common `computer` document in turns, although
    // each has another sound to say in it.
    copy.pc.load_eq("dac", &bass);
    settle(&mut original, &mut copy);
    let before = writes(&server);
    for _ in 0..2 {
        settle(&mut original, &mut copy);
    }
    assert_eq!(writes(&server), before);
}

#[test]
fn a_sign_out_on_one_ends_the_other_without_a_loop_and_it_can_come_back() {
    let server = Server::start();
    let (mut original, mut copy) = original_and_copy(&server);
    settle(&mut original, &mut copy);
    original.app.ask(|worker| worker.sign_out()).expect("out");
    assert_eq!(server.computers(), 0);

    copy.pc.save_eq(None, "On the copy", 2.0);
    let signed_out = SyncPhase::On {
        status: SyncStatus::SignedOut,
    };
    copy.app.signal(Signal::Now);
    // The look for join requests may hear of it first, but it counts no edits.
    copy.app
        .wait("it is signed out and counts the edit", |state| {
            state.phase == signed_out && state.unsynced == 1
        });
    // Nothing that happens in the app asks the server again.
    for signal in [Signal::Changed, Signal::Focus, Signal::Outputs] {
        copy.app.signal(signal);
        let next = copy.app.ask(|worker| Ok(worker.schedule.next()));
        assert_eq!(next.expect("no crash"), None, "after {signal:?}");
    }
    copy.restart();
    assert_eq!(copy.app.sync(), SyncStatus::SignedOut);
    assert_eq!(copy.eqs(), ["Bass", "On the copy", "Treble"]);

    // Each of them gets its own sign-in, and neither ends the other.
    copy.app.sign_in(&server, "mira");
    assert!(copy.app.is_up_to_date());
    let key = copy.app.recovery_key();
    original.app.join_with_key(&server, "mira", &key);
    settle(&mut original, &mut copy);
    assert_eq!(original.eqs(), ["Bass", "On the copy", "Treble"]);
    assert_eq!(server.computers(), 2);
    let before = writes(&server);
    settle(&mut original, &mut copy);
    assert_eq!(writes(&server), before);
}
