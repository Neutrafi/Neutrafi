//! Races, crashes, a server that cannot be trusted, and other versions of the
//! app.

use super::memory::{eq, offline, text, Computer};
use super::{assert_same, computers, in_sync, no_copies};
use crate::engine::{Change, Problem, ServerError, SyncError};
use crate::payload::{DocRef, Kind};
use crate::wire::MAX_ENVELOPE_BYTES;

#[test]
fn a_document_that_changed_after_the_list_is_read_again() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let old_list = cloud.borrow().account.clone();
    mac.save(&eq("a"), "Name a", "mac");
    mac.save(&eq("b"), "Name b", "mac");
    mac.sync();
    pc.save(&eq("a"), "Name a", "pc");
    pc.line.old_list = Some(old_list);
    let report = pc.sync();
    assert!(report.complete);
    assert_eq!(report.changes.len(), 2);
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    let mut texts: Vec<String> = mac.texts().into_values().map(|(_, text)| text).collect();
    texts.sort();
    assert_eq!(texts, ["mac", "mac", "one", "pc"]);
}

#[test]
fn an_edit_during_the_sync_is_not_overwritten() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.save(&eq("a"), "Name a", "mac");
    mac.sync();
    let mut edited = pc.files.files[&eq("a")].clone();
    edited
        .parts
        .insert("eq.json".into(), "style-PC|a|Name a|pc".into());
    pc.files.edit_before_write = Some(edited);
    let report = pc.sync();
    assert!(matches!(&report.changes[..], [Change::KeptBoth { copy, .. }] if text(copy) == "pc"));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn our_own_upload_without_an_answer_is_no_conflict() {
    let ([mut mac, mut pc], cloud) = in_sync();
    // Calls that a sync without a change needs, then the state and the upload.
    mac.save(&eq("a"), "Name a", "two");
    mac.files.fuse.set(Some(3));
    let puts = cloud.borrow().puts;
    assert_eq!(mac.try_sync().err(), Some(offline().into()));
    assert_eq!(cloud.borrow().puts, puts + 1, "the upload arrived");
    mac.files.fuse.set(None);
    mac.save(&eq("a"), "Name a", "three");
    assert!(no_copies(&mac.sync()));
    // Also if the other computer went on from the upload.
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    mac.save(&eq("a"), "Name a", "four");
    mac.files.fuse.set(Some(3));
    assert!(mac.try_sync().is_err());
    mac.files.fuse.set(None);
    pc.sync();
    pc.save(&eq("a"), "Name a", "five");
    pc.sync();
    assert!(no_copies(&mac.sync()));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(mac.text(&eq("a")).as_deref(), Some("five"));
}

/// One change of each kind, and an end after each single call.
#[test]
fn a_crash_at_any_call_loses_nothing() {
    let mut calls = 1;
    loop {
        let ([mut mac, mut pc], cloud) = in_sync();
        pc.save(&eq("taken"), "Taken", "pc");
        pc.save(&eq("a"), "Name a", "pc");
        pc.delete(&eq("b"));
        pc.sync();
        mac.files.in_use.insert(eq("a"));
        mac.save(&eq("a"), "Name a", "mac");
        mac.save(&eq("mine"), "Mine", "mac");
        mac.delete(&eq("c"));
        mac.files.fuse.set(Some(calls));
        let ended = mac.try_sync().is_err();
        mac.files.fuse.set(None);
        assert_same(&mut [&mut mac, &mut pc], &cloud);
        let shown: Vec<(String, String)> = pc.texts().into_values().collect();
        let mut expected = vec![
            ("Mine", "mac"),
            ("Name a", "pc"),
            ("Name a (from Mac)", "mac"),
            ("Taken", "pc"),
        ];
        expected.sort_unstable();
        let mut shown: Vec<(&str, &str)> = shown.iter().map(|(n, t)| (&**n, &**t)).collect();
        shown.sort_unstable();
        assert_eq!(shown, expected, "after {calls} calls");
        // The outputs still play what they played.
        let used = mac.files.in_use.iter().next().expect("a use");
        assert_eq!(mac.text(used).as_deref(), Some("mac"));
        if !ended {
            break;
        }
        calls += 1;
    }
    assert!(calls > 20, "only {calls} calls");
}

#[test]
fn a_full_disk_stops_only_what_it_has_to() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.save(&eq("a"), "Name a", "mac");
    mac.save(&eq("b"), "Name b", "mac");
    mac.sync();
    pc.save(&eq("b"), "Name b", "pc");
    pc.save(&eq("d"), "Name d", "pc");
    pc.files.disk_full = true;
    let before = pc.texts();
    let report = pc.sync();
    assert_eq!(pc.texts(), before);
    assert_eq!((report.uploaded, report.problems.len()), (1, 2));
    assert!(report.problems.iter().all(|problem| matches!(problem,
        Problem::NotSaved { reason, .. } if reason == "the disk is full")));
    pc.files.disk_full = false;
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(pc.texts().len(), 5);
}

#[test]
fn a_document_of_a_newer_version_is_neither_applied_nor_replaced() {
    let ([mut mac, mut pc], cloud) = in_sync();
    // The app of the Mac is newer. The one of the PC refuses the schema.
    mac.files.files.insert(
        eq("a"),
        super::memory::file("style-Mac", &eq("a"), "Name a", "newer schema"),
    );
    mac.sync();
    let id = pc.engine().id_of(&eq("a"));
    let version = cloud.borrow().account.documents[&id].version;
    let newer = Problem::Newer {
        name: Some("Name a".into()),
        saved_by: Some("Mac".into()),
    };
    pc.sync();
    pc.save(&eq("a"), "Name a", "pc");
    let edited = pc.sync().problems;
    pc.delete(&eq("a"));
    let deleted = pc.sync().problems;
    assert_eq!([edited, deleted], [vec![newer.clone()], vec![newer]]);
    assert_eq!(cloud.borrow().account.documents[&id].version, version);
}

#[test]
fn a_document_that_is_not_valid_is_skipped_and_reported() {
    let ([mut mac, mut pc], _) = in_sync();
    mac.save(&eq("a"), "Name a", "invalid filter");
    mac.save(&eq("b"), "Name b", "two");
    mac.sync();
    let report = pc.sync();
    assert_eq!(
        report.problems,
        [Problem::Damaged {
            doc: Some(eq("a")),
            name: Some("Name a".into()),
            reason: "a filter is not valid".into(),
        }]
    );
    assert_eq!(pc.text(&eq("a")).as_deref(), Some("one"));
    assert_eq!(pc.text(&eq("b")).as_deref(), Some("two"));
}

/// The server gives the envelope of `b` for `a`, an old one of `c` under the
/// new version, and changes a byte of the document of the Mac.
#[test]
fn a_server_cannot_pass_one_document_off_as_another() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let id = |doc: &DocRef| mac.engine().id_of(doc);
    let (a, b, c) = (id(&eq("a")), id(&eq("b")), id(&eq("c")));
    let own = id(&mac.own_document());
    for name in ["a", "b", "c"] {
        mac.save(&eq(name), "Name", "two");
    }
    let old = cloud.borrow().account.documents[&c].envelope.clone();
    mac.sync();
    {
        let documents = &mut cloud.borrow_mut().account.documents;
        let other = documents[&b].envelope.clone();
        documents.get_mut(&a).expect("a").envelope = other;
        documents.get_mut(&c).expect("c").envelope = old;
        let own = documents.get_mut(&own).expect("own");
        own.envelope[20] ^= 1;
        own.saved_at += 1000;
    }
    let puts = cloud.borrow().puts;
    let report = pc.sync();
    assert_eq!(report.changes.len(), 1);
    assert_eq!(report.problems.len(), 3);
    assert!(report
        .problems
        .iter()
        .all(|problem| matches!(problem, Problem::Damaged { .. })));
    assert_eq!(pc.text(&eq("a")).as_deref(), Some("one"));
    assert_eq!(pc.text(&eq("b")).as_deref(), Some("two"));
    assert_eq!(pc.text(&eq("c")).as_deref(), Some("one"));
    assert_eq!(cloud.borrow().puts, puts);
}

/// Only somebody with the keys can make this, such as a faulty client.
#[test]
fn a_document_under_the_id_of_another_one_is_refused() {
    let ([mac, mut pc], cloud) = in_sync();
    let (a, b) = (mac.engine().id_of(&eq("a")), mac.engine().id_of(&eq("b")));
    {
        let keys = mac.seed.keys().expect("keys");
        let documents = &mut cloud.borrow_mut().account.documents;
        let from = &documents[&b];
        let json = keys.open(&b, from.version, &from.envelope).expect("open");
        let to = documents.get_mut(&a).expect("a");
        to.version += 1;
        to.envelope = keys.seal(&a, to.version, &json).expect("seal");
    }
    let report = pc.sync();
    assert!(
        matches!(&report.problems[..], [Problem::Damaged { doc: Some(doc), .. }] if *doc == eq("a"))
    );
    assert_eq!(report.changes, []);
}

#[test]
fn a_list_that_makes_no_sense_changes_nothing() {
    let ([mut mac, _], cloud) = in_sync();
    let stored = cloud.borrow().account.documents.values().next().cloned();
    let mut stored = stored.expect("a document");
    for (id, version) in [
        ("../../etc/passwd", 1),
        ("0123456789abcdef0123456789abcdef", 0),
    ] {
        stored.version = version;
        let documents = &mut cloud.borrow_mut().account.documents;
        documents.insert(id.to_owned(), stored.clone());
    }
    let error = mac.try_sync().err().expect("a wrong list");
    assert!(matches!(
        error,
        SyncError::Server(ServerError::Unavailable { .. })
    ));
    assert_eq!(mac.texts().len(), 3);
}

/// Version numbers repeat after a backup of the server was restored. The PC
/// must not take its version for the one of the Mac, or the other way round.
#[test]
fn versions_that_repeat_after_a_restored_backup_hide_nothing() {
    for edits in 1..=3 {
        let ([mut mac, mut pc], cloud) = in_sync();
        let backup = cloud.borrow().account.clone();
        mac.save(&eq("a"), "Name a", "mac 1");
        mac.sync();
        mac.save(&eq("a"), "Name a", "mac 2");
        mac.sync();
        cloud.borrow_mut().account = backup;
        // One, the same number and more versions than the Mac made.
        for edit in 1..=edits {
            pc.save(&eq("a"), "Name a", &format!("pc {edit}"));
            pc.sync();
        }
        assert_same(&mut [&mut mac, &mut pc], &cloud);
        let texts: Vec<String> = pc.texts().into_values().map(|(_, text)| text).collect();
        assert!(texts.contains(&"mac 2".to_owned()), "{texts:?}");
        assert!(texts.contains(&format!("pc {edits}")), "{texts:?}");
        assert_eq!(texts.len(), 4);
    }
}

/// The computer that wrote it may never come back to save it.
#[test]
fn a_lower_version_after_a_restored_backup_is_read_and_not_replaced() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let backup = cloud.borrow().account.clone();
    for text in ["mac 1", "mac 2"] {
        mac.save(&eq("a"), "Name a", text);
        mac.sync();
    }
    cloud.borrow_mut().account = backup;
    pc.save(&eq("a"), "Name a", "pc");
    pc.sync();
    mac.sync();
    let texts: Vec<String> = mac.texts().into_values().map(|(_, text)| text).collect();
    assert!(texts.contains(&"mac 2".to_owned()), "{texts:?}");
    assert!(texts.contains(&"pc".to_owned()), "{texts:?}");
}

/// Two computers that both had the lost version make one copy together.
#[test]
fn a_restored_backup_makes_one_copy_and_not_one_for_each_computer() {
    let ([mut mac, mut pc, mut old], cloud) = computers(["Mac", "PC", "Old"]);
    mac.files.style = "same".into();
    pc.files.style = "same".into();
    mac.save(&eq("a"), "Name a", "one");
    mac.sync();
    old.sync();
    let backup = cloud.borrow().account.clone();
    mac.save(&eq("a"), "Name a", "two");
    mac.sync();
    pc.sync();
    cloud.borrow_mut().account = backup;
    old.save(&eq("a"), "Name a", "old");
    old.sync();
    assert_same(&mut [&mut mac, &mut pc, &mut old], &cloud);
    assert_eq!(old.texts().len(), 2, "{:?}", old.texts());
}

/// A state that went back in time, or was copied to a second computer, must not
/// give a number to a write that another write has.
#[test]
fn an_old_copy_of_the_state_does_not_hide_a_change() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let mut twin = Computer::new("Mac", &mac.seed, &cloud);
    twin.files.files.clone_from(&mac.files.files);
    twin.files.state.clone_from(&mac.files.state);
    mac.save(&eq("a"), "Name a", "mac");
    mac.sync();
    twin.save(&eq("a"), "Name a", "twin");
    twin.sync();
    twin.save(&eq("a"), "Name a", "twin 2");
    twin.sync();
    assert_same(&mut [&mut mac, &mut twin, &mut pc], &cloud);
    let texts: Vec<String> = pc.texts().into_values().map(|(_, text)| text).collect();
    assert!(texts.contains(&"twin".to_owned()), "{texts:?}");
    assert!(texts.contains(&"twin 2".to_owned()), "{texts:?}");
}

/// The upload of the Mac did not arrive, and the one of its copy did. The Mac
/// must not take that one for its own.
#[test]
fn an_upload_of_a_copied_computer_is_not_taken_for_our_own() {
    for pc_goes_on in [false, true] {
        let ([mut mac, mut pc], cloud) = in_sync();
        let mut twin = Computer::new("Mac", &mac.seed, &cloud);
        twin.files.files.clone_from(&mac.files.files);
        twin.files.state.clone_from(&mac.files.state);
        let old_list = cloud.borrow().account.clone();
        twin.save(&eq("a"), "Name a", "twin");
        twin.sync();
        if pc_goes_on {
            pc.sync();
            pc.save(&eq("a"), "Name a", "pc");
            pc.sync();
        }
        mac.save(&eq("a"), "Name a", "mac");
        mac.line.old_list = Some(old_list);
        mac.sync();
        assert_same(&mut [&mut mac, &mut twin, &mut pc], &cloud);
        let texts: Vec<String> = pc.texts().into_values().map(|(_, text)| text).collect();
        assert!(texts.contains(&"mac".to_owned()), "{texts:?}");
    }
}

/// As after a backup of the whole computer was restored.
#[test]
fn a_computer_that_went_back_in_time_can_still_change_something() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let (state, files) = (mac.files.state.clone(), mac.files.files.clone());
    for text in ["two", "three", "four"] {
        mac.save(&eq("a"), "Name a", text);
        mac.sync();
    }
    pc.sync();
    (mac.files.state, mac.files.files) = (state, files);
    mac.sync();
    assert_eq!(mac.text(&eq("a")).as_deref(), Some("four"));
    mac.save(&eq("a"), "Name a", "five");
    mac.sync();
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(pc.text(&eq("a")).as_deref(), Some("five"));
}

#[test]
fn a_full_account_still_gives_and_takes_deletions() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.save(&eq("b"), "Name b", "two");
    mac.delete(&eq("c"));
    mac.sync();
    cloud.borrow_mut().max_documents = Some(5);
    pc.save(&eq("d"), "Name d", "pc");
    pc.save(&eq("e"), "Name e", "pc");
    pc.delete(&eq("a"));
    let report = pc.sync();
    assert_eq!(report.problems, [Problem::Full]);
    assert_eq!(report.changes.len(), 2);
    mac.sync();
    assert_eq!(mac.texts().len(), 1);
    cloud.borrow_mut().max_documents = None;
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(mac.texts().len(), 3);
}

#[test]
fn a_document_that_is_too_large_does_not_stop_the_others() {
    let ([mut mac, mut pc], _) = in_sync();
    let large = DocRef::new(Kind::Profile, "large").expect("id");
    mac.save(&large, "Large", &"x".repeat(MAX_ENVELOPE_BYTES));
    mac.save(&eq("z"), "Name z", "one");
    let report = mac.sync();
    assert_eq!(report.uploaded, 1);
    assert!(matches!(&report.problems[..], [Problem::TooLarge { doc, .. }] if *doc == large));
    assert!(report.complete);
    pc.sync();
    assert_eq!(pc.texts().len(), 4);
}
