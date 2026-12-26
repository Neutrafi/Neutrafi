//! Each row of the table in SYNC.md section 7.

use super::memory::{eq, text};
use super::{assert_same, computers, in_sync, no_copies};
use crate::engine::Change;

#[test]
fn a_new_or_changed_document_goes_to_the_other_computer() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.save(&eq("new"), "Bass", "one");
    mac.save(&eq("a"), "Renamed", "two");
    assert_eq!(mac.sync().uploaded, 2);
    let report = pc.sync();
    assert_eq!(report.changes.len(), 2);
    let previous: Vec<Option<&str>> = report
        .changes
        .iter()
        .map(|change| match change {
            Change::Taken {
                previous, saved_by, ..
            } => {
                assert_eq!(saved_by, "Mac");
                previous.as_ref().map(text)
            }
            other => panic!("{other:?}"),
        })
        .collect();
    // The app can offer to go back to the previous content.
    assert!(previous.contains(&Some("one")) && previous.contains(&None));
    assert_eq!(pc.texts()[&eq("a")], ("Renamed".into(), "two".into()));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn a_deletion_goes_to_the_other_computer() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.delete(&eq("a"));
    mac.sync();
    let report = pc.sync();
    assert!(
        matches!(&report.changes[..], [Change::Deleted { previous, saved_by }]
        if text(previous) == "one" && saved_by == "Mac")
    );
    assert_eq!(pc.text(&eq("a")), None);
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn the_same_change_on_both_sides_makes_no_copy() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.save(&eq("a"), "Name a", "two");
    pc.save(&eq("a"), "Name a", "two");
    mac.sync();
    let report = pc.sync();
    // The two apps write the file in different ways. It is the same all the same.
    assert_ne!(mac.files.files[&eq("a")], pc.files.files[&eq("a")]);
    assert_eq!((report.uploaded, report.changes.len()), (0, 0));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn different_changes_are_both_kept_and_what_plays_stays() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.files.in_use.insert(eq("a"));
    for (number, name) in [(1, "Name a (from Mac)"), (2, "Name a (from Mac) 2")] {
        // The outputs of the Mac use the original again before each conflict.
        mac.files.in_use = [eq("a")].into();
        mac.save(&eq("a"), "Name a", &format!("mac {number}"));
        pc.save(&eq("a"), "Name a", &format!("pc {number}"));
        pc.sync();
        let report = mac.sync();
        let [Change::KeptBoth { document, copy }] = &report.changes[..] else {
            panic!("{:?}", report.changes);
        };
        assert_eq!(text(document), format!("pc {number}"));
        assert_eq!(document.name, "Name a");
        assert_eq!(text(copy), format!("mac {number}"));
        assert_eq!(copy.name, name);
        assert_eq!(mac.files.in_use, [copy.doc.clone()].into());
        assert_same(&mut [&mut mac, &mut pc], &cloud);
        assert_eq!(pc.text(&copy.doc), Some(format!("mac {number}")));
    }
    assert_eq!(pc.texts().len(), 5);
}

#[test]
fn an_edit_wins_over_a_deletion() {
    // changed | deleted
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.delete(&eq("a"));
    mac.sync();
    pc.save(&eq("a"), "Name a", "two");
    assert_eq!(pc.sync().uploaded, 1);
    mac.sync();
    assert_eq!(mac.text(&eq("a")).as_deref(), Some("two"));
    assert_same(&mut [&mut mac, &mut pc], &cloud);

    // deleted | changed
    pc.delete(&eq("b"));
    mac.save(&eq("b"), "Name b", "two");
    mac.sync();
    assert_eq!(pc.sync().uploaded, 0);
    assert_eq!(pc.text(&eq("b")).as_deref(), Some("two"));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn a_document_that_the_server_lost_is_uploaded_and_never_deleted() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let id = mac.engine().id_of(&eq("a"));
    cloud.borrow_mut().account.documents.remove(&id);
    assert_eq!(pc.sync().uploaded, 1);
    assert_eq!(pc.texts().len(), 3);
    assert_same(&mut [&mut mac, &mut pc], &cloud);

    // A whole account without documents, as after a lost database.
    cloud.borrow_mut().account.documents.clear();
    assert_eq!(mac.sync().changes, []);
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(pc.texts().len(), 3);
}

#[test]
fn an_older_version_on_the_server_is_replaced_by_ours() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let backup = cloud.borrow().account.clone();
    mac.save(&eq("a"), "Name a", "two");
    mac.delete(&eq("b"));
    mac.sync();
    pc.sync();
    cloud.borrow_mut().account = backup;
    let report = mac.sync();
    // The new content and the deletion go up again.
    assert_eq!((report.uploaded, report.changes.len()), (2, 0));
    assert_eq!(pc.sync().changes, []);
    assert_eq!(pc.text(&eq("a")).as_deref(), Some("two"));
    assert_eq!(pc.text(&eq("b")), None);
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn what_is_gone_on_both_sides_is_forgotten() {
    let ([mut mac, _], cloud) = in_sync();
    let id = mac.engine().id_of(&eq("a"));
    mac.delete(&eq("a"));
    cloud.borrow_mut().account.documents.remove(&id);
    assert_eq!(mac.sync().uploaded, 0);
    assert!(!mac.files.state.as_ref().expect("state").contains(&id));
}

#[test]
fn a_new_document_that_was_deleted_elsewhere_long_ago_stays() {
    let ([mut mac, mut pc, mut old], cloud) = computers(["Mac", "PC", "Old"]);
    mac.save(&eq("a"), "Name a", "one");
    mac.sync();
    mac.delete(&eq("a"));
    mac.sync();
    // This one never synced, so its document is no leftover of that one.
    old.save(&eq("a"), "Name a", "mine");
    assert!(no_copies(&old.sync()));
    assert_same(&mut [&mut mac, &mut pc, &mut old], &cloud);
    assert_eq!(mac.text(&eq("a")).as_deref(), Some("mine"));
}
