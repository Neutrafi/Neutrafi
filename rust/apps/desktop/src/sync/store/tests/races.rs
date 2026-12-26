//! The person changes a document while a sync writes it.

use super::*;
use crate::mic_library::tests::mic;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn a_sync_never_replaces_an_edit_that_it_has_not_seen() {
    let mut pc = Pc::new("Studio PC");
    let room = pc.save_room("Studio room");
    let eq = pc.save_eq(None, "Bass", 3.0);
    let umik = doc(Kind::Microphone, "umik");
    let added = "2026-01-01T00:00:00.000Z";
    pc.files().mics.save(mic("umik", added)).expect("save");
    let hud = doc(Kind::Settings, "hud");
    let seen = pc.documents();

    // The edits of the person, after the sync listed the files.
    let files = pc.files();
    crate::room_commands::tests::change_room(&files.app_data, &files.profiles, room.id());
    pc.save_eq(Some(eq.id()), "Bass", 5.0);
    let mut renamed = mic("umik", added);
    renamed.model = "My UMIK".to_owned();
    files.mics.save(renamed).expect("save");
    pc.change_osd();

    let edited = pc.documents();
    for doc in [&room, &eq, &umik, &hud] {
        assert_ne!(seen[doc], edited[doc]);
        let theirs = pc.store.check(&seen[doc]).expect("check");
        for expected in [Some(&seen[doc]), None] {
            let written = pc.store.write(&theirs, expected);
            assert_eq!(written, Err(WriteError::Changed), "{doc:?}");
        }
        if *doc != hud {
            let deleted = pc.store.delete(&seen[doc]);
            assert_eq!(deleted, Err(WriteError::Changed), "{doc:?}");
        }
    }
    assert_eq!(pc.documents(), edited);
}

/// The comparison and the write are one step: an edit that is on its way when
/// the sync comes is seen.
#[test]
fn a_sync_waits_for_an_edit_that_has_begun() {
    let mut pc = Pc::new("Studio PC");
    let eq = pc.save_eq(None, "Bass", 3.0);
    let seen = pc.document(&eq);
    let theirs = with_part(
        &seen,
        "eq.json",
        seen.parts["eq.json"].replace("\"Bass\"", "\"Theirs\""),
    );
    let theirs = pc.store.check(&theirs).expect("check");
    let store = pc.files().eqs.clone();
    let editing = store.lock();
    let (done, wait) = mpsc::channel();
    let mut sync = pc.store;
    std::thread::spawn(move || {
        let written = sync.write(&theirs, Some(&seen));
        done.send(written).expect("send");
    });
    let early = wait.recv_timeout(Duration::from_millis(200));
    assert!(early.is_err(), "the sync waits: {early:?}");
    let path = store.root().join(format!("{}.json", eq.id()));
    let mut entry = store.get(eq.id()).expect("entry");
    entry.name = "Mine".to_owned();
    store.write(&entry).expect("write");
    drop(editing);
    let written = wait.recv_timeout(Duration::from_secs(10)).expect("an end");
    assert_eq!(written, Err(WriteError::Changed));
    assert!(fs::read_to_string(path).expect("read").contains("Mine"));
}

#[test]
fn nothing_changes_during_a_measurement_and_the_next_sync_does_it() {
    let (mut pc, mut mac) = two();
    let eq = pc.save_eq(None, "Bass", 3.0);
    pc.sync();
    mac.sync();
    pc.save_eq(Some(eq.id()), "Bass", 5.0);
    pc.sync();
    let before = mac.document(&eq);
    mac.busy.store(true, Ordering::Relaxed);
    let report = mac.sync();
    assert_eq!((report.waiting, report.changes.len()), (1, 0));
    assert_eq!(mac.document(&eq), before);
    assert_eq!(mac.store.delete(&before), Err(WriteError::Busy));
    let other = doc(Kind::Eq, "other");
    assert_eq!(mac.store.move_uses(&eq, &other), Err(WriteError::Busy));
    mac.busy.store(false, Ordering::Relaxed);
    assert_eq!(mac.sync().changes.len(), 1);
    assert_eq!(mac.document(&eq), pc.document(&eq));
}
