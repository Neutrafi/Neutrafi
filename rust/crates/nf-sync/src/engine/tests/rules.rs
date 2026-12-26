//! The rules below the table in SYNC.md section 7.

use super::memory::{both, eq, text, Computer};
use super::{assert_same, computers, in_sync, no_copies};
use crate::engine::{Answer, Change, Outcome, Problem, Reason};
use crate::keys::Seed;
use crate::payload::{DocRef, Kind};
use std::rc::Rc;

fn settings(id: &str) -> DocRef {
    DocRef::new(Kind::Settings, id).expect("settings")
}

fn questions(computer: &Computer) -> Vec<(DocRef, Reason)> {
    let engine = computer.engine();
    let questions = engine.questions().iter();
    questions
        .map(|q| (q.doc.clone(), q.reason.clone()))
        .collect()
}

#[test]
fn an_empty_account_takes_everything_without_a_question() {
    let ([mut mac], _) = computers(["Mac"]);
    mac.save(&eq("a"), "Name a", "one");
    mac.save(&settings("hud"), "", "big");
    let Ok(Outcome::Synced(report)) = mac.try_sync() else {
        panic!("a question about an empty account");
    };
    assert_eq!(report.uploaded, 3);
}

#[test]
fn the_first_contact_shows_both_sides_before_anything_changes() {
    let ([mut mac, mut pc], cloud) = computers(["Mac", "PC"]);
    mac.save(&eq("a"), "Bass", "mac");
    mac.save(&eq("gone"), "Gone", "mac");
    mac.save(&settings("hud"), "", "mac");
    mac.sync();
    mac.delete(&eq("gone"));
    mac.sync();
    pc.save(&eq("a"), "Bass", "pc");
    pc.save(&settings("hud"), "", "pc");
    let before = (pc.texts(), cloud.borrow().puts);
    // Also a second time: the answer may come later.
    for _ in 0..2 {
        let preview = pc.preview();
        let mut account: Vec<_> = preview.account.iter().map(|item| &item.doc).collect();
        account.sort();
        assert_eq!(account, [&eq("a"), &settings("hud"), &mac.own_document()]);
        assert!(preview.account.iter().all(|item| item.saved_by == "Mac"));
        assert_eq!(preview.here.len(), 3);
        assert_eq!((pc.texts(), cloud.borrow().puts), before);
    }
    // Only the sound: the settings of both sides stay as they are.
    pc.choose(true, false);
    assert_eq!(pc.sync().changes.len(), 1);
    mac.sync();
    assert_eq!(pc.text(&settings("hud")).as_deref(), Some("pc"));
    assert_eq!(mac.text(&settings("hud")).as_deref(), Some("mac"));
    assert_eq!(mac.texts().len(), 3);
}

#[test]
fn a_preview_is_not_downloaded_twice() {
    let ([mut mac, mut pc], cloud) = computers(["Mac", "PC"]);
    mac.save(&eq("a"), "Bass", "mac");
    mac.sync();
    let mut engine = pc.engine();
    let before = cloud.borrow().gets;
    assert!(matches!(
        engine.sync(&mut pc.files, &mut pc.line),
        Ok(Outcome::FirstContact(_))
    ));
    engine.choose(&mut pc.files, both()).expect("choose");
    assert!(engine.sync(&mut pc.files, &mut pc.line).is_ok());
    assert_eq!(cloud.borrow().gets, before + 2);
    assert_eq!(pc.texts(), mac.texts());
}

#[test]
fn settings_that_are_turned_on_take_the_ones_of_the_account() {
    let ([mut mac, mut pc], cloud) = computers(["Mac", "PC"]);
    mac.save(&settings("hud"), "", "mac");
    mac.sync();
    pc.save(&settings("hud"), "", "pc");
    pc.choose(true, false);
    pc.sync();
    pc.save(&settings("hud"), "", "pc 2");
    assert_eq!(pc.sync().uploaded, 0);
    pc.choose(true, true);
    assert!(no_copies(&pc.sync()));
    assert_eq!(pc.text(&settings("hud")).as_deref(), Some("mac"));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn settings_that_changed_on_both_sides_take_ours_without_a_copy() {
    let ([mut mac, mut pc], cloud) = computers(["Mac", "PC"]);
    mac.save(&settings("hud"), "", "one");
    mac.sync();
    pc.sync();
    mac.save(&settings("hud"), "", "mac");
    pc.save(&settings("hud"), "", "pc");
    mac.sync();
    let report = pc.sync();
    assert_eq!((report.uploaded, report.changes.len()), (1, 0));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(mac.text(&settings("hud")).as_deref(), Some("pc"));
    assert_eq!(mac.texts().len(), 1);
}

#[test]
fn a_kind_that_is_off_is_ignored_and_never_looks_deleted() {
    let ([mut mac, mut pc], cloud) = in_sync();
    pc.choose(false, true);
    for id in ["a", "b", "c"] {
        pc.delete(&eq(id));
    }
    pc.save(&eq("mine"), "Mine", "pc");
    mac.save(&eq("new"), "New", "mac");
    mac.sync();
    let report = pc.sync();
    assert_eq!((report.uploaded, report.changes.len()), (0, 0));
    assert_eq!(pc.texts().len(), 1);
    // Turned on again, it gets back what went away in between.
    pc.choose(true, true);
    pc.sync();
    assert!(questions(&pc).is_empty());
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(mac.texts().len(), 5);
}

#[test]
fn settings_of_another_system_stay_in_the_account() {
    let ([mut mac, mut pc], cloud) = computers(["Mac", "PC"]);
    mac.this.system = "macos".into();
    mac.save(&settings("shortcuts-macos"), "", "cmd");
    mac.sync();
    pc.save(&settings("shortcuts-linux"), "", "ctrl");
    pc.sync();
    mac.sync();
    assert_eq!(mac.texts().len(), 1);
    assert_eq!(pc.texts().len(), 1);
    let puts = cloud.borrow().puts;
    mac.sync();
    pc.sync();
    assert_eq!(cloud.borrow().puts, puts);
}

#[test]
fn the_document_of_a_computer_is_written_by_it_alone() {
    let ([mut mac, mut pc], cloud) = in_sync();
    let own = mac.own_document();
    let names = |computer: &Computer| -> Vec<String> {
        let engine = computer.engine();
        engine.computers().map(|other| other.name.clone()).collect()
    };
    assert_eq!(names(&mac), ["PC"]);
    assert_eq!(names(&pc), ["Mac"]);
    assert!(!pc.files.files.contains_key(&own));

    // Another installation with the same id, as on a cloned disk.
    let mut clone = Computer::new("Mac", &mac.seed, &cloud);
    clone.save(&own, "Clone", "other outputs");
    clone.sync();
    let puts = cloud.borrow().puts;
    for _ in 0..3 {
        assert_eq!(mac.sync().uploaded, 0);
        assert_eq!(clone.sync().uploaded, 0);
    }
    assert_eq!(cloud.borrow().puts, puts, "the two write in turns");
    assert_eq!(mac.text(&own).as_deref(), Some("outputs"));
    mac.save(&own, "Mac", "new outputs");
    assert_eq!(mac.sync().uploaded, 1);
    pc.sync();
    let engine = pc.engine();
    assert!(engine.computers().any(|other| text(other) == "new outputs"));
}

#[test]
fn something_in_use_is_deleted_only_after_the_answer() {
    for (answer, left) in [(Answer::Delete, 2), (Answer::Keep, 3)] {
        let ([mut mac, mut pc], cloud) = in_sync();
        pc.files.in_use.insert(eq("a"));
        mac.delete(&eq("a"));
        mac.sync();
        // Days pass, with restarts. The question stays and nothing changes.
        for _ in 0..3 {
            let report = pc.sync();
            assert!(report.complete && report.changes.is_empty());
            let reason = Reason::InUse {
                saved_by: "Mac".into(),
            };
            assert_eq!(questions(&pc), [(eq("a"), reason)]);
        }
        pc.answer(&eq("a"), answer);
        assert!(questions(&pc).is_empty());
        pc.sync();
        assert_same(&mut [&mut mac, &mut pc], &cloud);
        assert_eq!(mac.texts().len(), left);
        assert!(questions(&pc).is_empty());
    }
}

#[test]
fn a_question_ends_when_its_reason_does() {
    // Not in use any more.
    let ([mut mac, mut pc], cloud) = in_sync();
    pc.files.in_use.insert(eq("a"));
    mac.delete(&eq("a"));
    mac.sync();
    pc.sync();
    pc.files.in_use.clear();
    pc.sync();
    assert_eq!(pc.text(&eq("a")), None);
    assert!(questions(&pc).is_empty());

    // Edited here after the answer: the answer was about the old content.
    pc.files.in_use.insert(eq("b"));
    mac.delete(&eq("b"));
    mac.sync();
    pc.sync();
    pc.answer(&eq("b"), Answer::Delete);
    pc.save(&eq("b"), "Name b", "two");
    pc.sync();
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(mac.text(&eq("b")).as_deref(), Some("two"));

    // The old answer does not count for a later deletion.
    pc.files.in_use.insert(eq("b"));
    mac.delete(&eq("b"));
    mac.sync();
    pc.sync();
    assert_eq!(questions(&pc).len(), 1);
}

#[test]
fn deleting_most_of_everything_asks_first() {
    for answer in [Answer::Delete, Answer::Keep] {
        let ([mut mac, mut pc], cloud) = in_sync();
        for id in ["d", "e", "f"] {
            mac.save(&eq(id), &format!("Name {id}"), "one");
        }
        mac.sync();
        pc.sync();
        // Four of six are gone here, as with a lost folder.
        let lost = ["a", "b", "c", "d"].map(eq);
        for doc in &lost {
            mac.delete(doc);
        }
        assert_eq!(mac.sync().uploaded, 0);
        assert_eq!(questions(&mac).len(), 4);
        assert!(questions(&mac)
            .iter()
            .all(|(_, reason)| *reason == Reason::ManyInAccount));
        for question in mac.engine().questions() {
            assert_eq!(question.name, format!("Name {}", question.doc.id()));
        }
        for doc in &lost {
            mac.answer(doc, answer);
        }
        mac.sync();
        if answer == Answer::Delete {
            // The other computer would lose most of its documents too.
            pc.sync();
            assert_eq!(questions(&pc).len(), 4);
            assert_eq!(pc.texts().len(), 6);
            for doc in &lost {
                pc.answer(doc, answer);
            }
        }
        assert_same(&mut [&mut mac, &mut pc], &cloud);
        let left = if answer == Answer::Delete { 2 } else { 6 };
        assert_eq!(pc.texts().len(), left);
    }
}

#[test]
fn three_deletions_or_half_of_everything_need_no_question() {
    let ([mut mac, mut pc], cloud) = in_sync();
    for id in ["a", "b", "c"] {
        mac.delete(&eq(id));
    }
    mac.sync();
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert!(pc.texts().is_empty());
    for id in 0..8 {
        mac.save(&eq(&id.to_string()), "Name", "one");
    }
    mac.sync();
    pc.sync();
    for id in 0..4 {
        mac.delete(&eq(&id.to_string()));
    }
    mac.sync();
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(pc.texts().len(), 4);
}

#[test]
fn nothing_is_applied_during_a_measurement() {
    let ([mut mac, mut pc], cloud) = in_sync();
    mac.save(&eq("a"), "Name a", "mac");
    mac.save(&eq("b"), "Name b", "mac");
    mac.delete(&eq("c"));
    mac.sync();
    pc.save(&eq("b"), "Name b", "pc");
    pc.save(&eq("d"), "Name d", "pc");
    pc.files.busy = true;
    let before = pc.texts();
    let report = pc.sync();
    // Uploads go on: they change nothing here.
    assert_eq!((report.waiting, report.uploaded), (3, 1));
    assert_eq!(pc.texts(), before);
    pc.files.busy = false;
    let report = pc.sync();
    assert_eq!((report.waiting, report.changes.len()), (0, 3));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
}

#[test]
fn a_file_that_cannot_be_read_is_left_alone_and_reported() {
    let ([mut mac, mut pc], cloud) = in_sync();
    pc.files.unreadable.insert(eq("a"));
    let report = pc.sync();
    assert_eq!(report.problems, [Problem::Unreadable(eq("a"))]);
    assert_eq!(report.uploaded, 0);
    mac.save(&eq("a"), "Name a", "two");
    mac.sync();
    assert_eq!(pc.sync().changes, []);
    assert_eq!(pc.text(&eq("a")).as_deref(), Some("one"));
    pc.files.unreadable.clear();
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    assert_eq!(pc.text(&eq("a")).as_deref(), Some("two"));
}

#[test]
fn another_key_meets_the_account_for_the_first_time() {
    let ([mut mac, mut pc], cloud) = in_sync();
    pc.choose(true, false);
    // A new start on the Mac.
    let seed = Rc::new(Seed::generate().expect("seed"));
    let key_id = seed.keys().expect("keys").key_id().to_owned();
    cloud.borrow_mut().account = super::memory::Account {
        key_id: key_id.clone(),
        ..Default::default()
    };
    mac.seed = Rc::clone(&seed);
    mac.line.key_id.clone_from(&key_id);
    assert_eq!(mac.sync().changes, []);
    mac.delete(&eq("a"));
    mac.sync();

    let error = pc.try_sync().err().expect("the old key");
    assert_eq!(
        error,
        crate::engine::SyncError::Server(crate::engine::ServerError::KeyChanged)
    );
    assert_eq!(pc.texts().len(), 3);
    pc.save(&eq("b"), "Name b", "pc");
    pc.seed = seed;
    pc.line.key_id = key_id;
    assert_eq!(pc.preview().account.len(), 3);
    // The switches are of this computer and not of the account.
    assert_eq!(
        pc.engine().choices(),
        super::super::Choices {
            sound: true,
            settings: false
        }
    );
    let report = pc.sync();
    assert!(matches!(&report.changes[..], [Change::KeptBoth { copy, .. }] if text(copy) == "pc"));
    assert_same(&mut [&mut mac, &mut pc], &cloud);
    // What the old key deleted is no deletion for the new one.
    assert_eq!(mac.texts().len(), 4);
}
