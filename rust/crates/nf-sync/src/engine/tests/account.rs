//! What the app shows between two syncs.

use super::memory::{eq, offline, text};
use super::{assert_same, in_sync};
use crate::engine::{Change, LocalStore, SyncError};

#[test]
fn counts_what_the_person_changed_since_the_last_sync() {
    let ([mut mac, _], _) = in_sync();
    let count = |mac: &mut super::Computer| {
        let here = mac.files.list().expect("list");
        mac.engine().unsynced(&here)
    };
    assert_eq!(count(&mut mac), 0);
    mac.save(&eq("a"), "Name a", "two");
    mac.save(&eq("new"), "New", "one");
    mac.delete(&eq("b"));
    // The app writes this one, and a file that cannot be read is no change.
    let own = mac.own_document();
    mac.save(&own, "Mac", "other outputs");
    mac.files.unreadable.insert(eq("c"));
    assert_eq!(count(&mut mac), 3);
    mac.files.unreadable.clear();
    mac.sync();
    assert_eq!(count(&mut mac), 0);
    mac.save(&eq("a"), "Name a", "three");
    mac.choose(false, true);
    assert_eq!(count(&mut mac), 0, "that switch is off");
}

#[test]
fn an_account_with_something_in_it_is_met_after_the_answer_of_the_person() {
    let ([mut mac, mut pc], _) = super::computers(["Mac", "PC"]);
    mac.sync();
    assert!(mac.engine().has_met(), "the account was empty");
    pc.preview();
    assert!(!pc.engine().has_met());
    pc.choose(true, true);
    assert!(pc.engine().has_met());
}

#[test]
fn a_deleted_document_can_be_brought_back() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let id = |doc| mac.engine().id_of(&doc);
    let (a, b) = (id(eq("a")), id(eq("b")));
    let old = cloud.borrow().account.documents[&a].clone();
    pc.delete(&eq("a"));
    pc.sync();
    mac.sync();
    assert_eq!(mac.text(&eq("a")), None);

    let deleted = mac.engine().deleted(&mut mac.line, 0).expect("list");
    assert_eq!(deleted.len(), 1);
    assert_eq!((&deleted[0].id, &deleted[0].doc), (&a, &eq("a")));
    assert_eq!(
        (deleted[0].name.as_str(), deleted[0].deleted_by.as_str()),
        ("Name a", "PC")
    );
    let later = cloud.borrow().clock + 1;
    let none = mac.engine().deleted(&mut mac.line, later).expect("list");
    assert_eq!(none, []);

    let engine = mac.engine();
    let deletion = cloud.borrow().account.documents[&a].clone();
    let open = |id: &str, version, envelope: &[u8]| engine.open_version(id, version, envelope);
    assert!(open(&a, deletion.version, &deletion.envelope).is_none());
    // The server passes one version off as another, or as another document.
    assert!(open(&a, old.version + 1, &old.envelope).is_none());
    assert!(open(&b, old.version, &old.envelope).is_none());
    let document = open(&a, old.version, &old.envelope).expect("the version before");
    assert_eq!(text(&document), "one");

    mac.files.write(&document, None).expect("write");
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(pc.text(&eq("a")).as_deref(), Some("one"));
}

#[test]
fn changes_before_an_error_are_not_forgotten() {
    let ([mut mac, mut pc], _) = in_sync();
    for id in ["a", "b"] {
        mac.save(&eq(id), &format!("Name {id}"), "two");
    }
    mac.sync();
    let mut engine = pc.engine();
    // It reads and writes the first one, then the connection ends.
    pc.files.fuse.set(Some(5));
    let error = engine.sync(&mut pc.files, &mut pc.line).err();
    assert_eq!(error, Some(SyncError::Server(offline())));
    let changes = engine.take_unreported();
    assert!(
        matches!(&changes[..], [Change::Taken { saved_by, .. }] if saved_by == "Mac"),
        "{changes:?}"
    );
    assert_eq!(engine.take_unreported(), []);
}
