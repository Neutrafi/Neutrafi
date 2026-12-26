//! What happens between two computers that sync.

use super::super::contract::*;
use super::super::Signal;
use super::support::*;
use crate::sync::lock;
use std::sync::atomic::Ordering;

#[test]
fn edits_deletions_and_a_conflict_reach_the_other_computer() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    mac.save("a", "Name a", "two");
    pc.save("b", "Name b", "three");
    pc.save("new", "New", "one");
    mac.delete("c");
    assert_eq!(mac.state().unsynced, 0, "nobody has looked yet");
    for one in [&mac, &pc, &mac] {
        assert!(one.is_up_to_date());
    }
    for one in [&mac, &pc] {
        assert_eq!(one.names(), ["Name a", "Name b", "New"]);
        assert_eq!(one.text("a").as_deref(), Some("two"));
        assert_eq!(one.text("b").as_deref(), Some("three"));
    }

    mac.save("a", "Name a", "from the Mac");
    pc.save("a", "Name a", "from the PC");
    assert!(mac.is_up_to_date() && pc.is_up_to_date() && mac.is_up_to_date());
    let mut names = mac.names();
    names.sort();
    assert_eq!(
        names,
        ["Name a", "Name a (from Studio PC)", "Name b", "New"]
    );
    let notices = pc.state().notices;
    let [SyncNotice::KeptBoth {
        id,
        copy_name,
        item_kind,
        ..
    }] = &notices[..]
    else {
        panic!("one notice: {notices:?}");
    };
    assert_eq!(copy_name, "Name a (from Studio PC)");
    assert_eq!(item_kind.as_str(), "eq");
    let id = id.clone();
    pc.ask(move |worker| worker.close_notice(&id))
        .expect("close");
    pc.wait("it is closed", |state| state.notices.is_empty());
}

#[test]
fn a_change_here_syncs_by_itself_and_other_events_ask_nobody() {
    let mut server = Server::start();
    let (mac, pc) = two_computers(&server);
    let synced = |computer: &Computer| match computer.status() {
        SyncStatus::UpToDate { synced_at_ms } => synced_at_ms,
        other => panic!("{other:?}"),
    };
    let before = synced(&mac);
    // Something that does not sync, such as the volume.
    mac.signal(Signal::Changed);
    std::thread::sleep(std::time::Duration::from_millis(5500));
    assert_eq!(synced(&mac), before);
    mac.save("a", "Name a", "two");
    mac.signal(Signal::Changed);
    mac.wait("it syncs", |state| match state.phase {
        SyncPhase::On {
            status: SyncStatus::UpToDate { synced_at_ms },
        } => synced_at_ms != before,
        _ => false,
    });
    assert!(pc.is_up_to_date());
    assert_eq!(pc.text("a").as_deref(), Some("two"));
    server.stop();
}

#[test]
fn a_change_to_what_plays_can_be_taken_back_also_after_a_restart() {
    let server = Server::start();
    let (mac, mut pc) = two_computers(&server);
    pc.plays("a");
    for text in ["two", "three"] {
        mac.save("a", "Name a", text);
        assert!(mac.is_up_to_date() && pc.is_up_to_date());
    }
    assert_eq!(pc.text("a").as_deref(), Some("three"));
    pc.restart();
    let state = pc.wait("the notice", |state| !state.notices.is_empty());
    let [SyncNotice::ChangedWhilePlaying {
        id,
        changed_by,
        can_go_back: true,
        ..
    }] = &state.notices[..]
    else {
        panic!("one notice: {:?}", state.notices);
    };
    assert_eq!(changed_by, "MacBook Air");
    let id = id.clone();
    let again = id.clone();
    pc.ask(move |worker| worker.go_back(&id)).expect("go back");
    assert_eq!(pc.text("a").as_deref(), Some("one"), "what it heard before");
    assert!(pc.ask(move |worker| worker.go_back(&again)).is_err());
    assert!(pc.is_up_to_date() && mac.is_up_to_date());
    assert_eq!(mac.text("a").as_deref(), Some("one"));
}

#[test]
fn going_back_never_throws_an_edit_away() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    pc.plays("a");
    mac.save("a", "Name a", "two");
    assert!(mac.is_up_to_date() && pc.is_up_to_date());
    let id = match &pc.state().notices[..] {
        [SyncNotice::ChangedWhilePlaying { id, .. }] => id.clone(),
        other => panic!("{other:?}"),
    };
    pc.save("a", "Name a", "mine");
    assert!(pc.ask(move |worker| worker.go_back(&id)).is_err());
    assert_eq!(pc.text("a").as_deref(), Some("mine"));
}

#[test]
fn deletions_wait_for_an_answer_when_much_is_at_stake() {
    let server = Server::start();
    let (mac, mut pc) = two_computers(&server);
    pc.plays("a");
    mac.delete("a");
    assert!(mac.is_up_to_date() && pc.is_up_to_date());
    pc.restart();
    let state = pc.wait("the question", |state| !state.questions.is_empty());
    let [SyncQuestion::DeletedInUse {
        id,
        deleted_by,
        outputs,
        ..
    }] = &state.questions[..]
    else {
        panic!("one question: {:?}", state.questions);
    };
    assert_eq!(
        (deleted_by.as_str(), &outputs[..]),
        ("MacBook Air", &["Speakers".to_owned()][..])
    );
    let id = id.clone();
    pc.ask(move |worker| worker.answer(&id, KeepOrDelete::Keep))
        .expect("keep");
    assert!(pc.is_up_to_date() && mac.is_up_to_date());
    assert_eq!(mac.text("a").as_deref(), Some("one"), "it came back");

    // Most of the account at once.
    for id in ["d", "e"] {
        mac.save(id, id, "one");
    }
    assert!(mac.is_up_to_date());
    for id in ["b", "c", "d", "e"] {
        mac.delete(id);
    }
    mac.sync();
    let state = mac.wait("the question", |state| !state.questions.is_empty());
    let [SyncQuestion::LargeDeletion {
        id,
        count: 4,
        here: false,
    }] = &state.questions[..]
    else {
        panic!("one question: {:?}", state.questions);
    };
    let id = id.clone();
    mac.ask(move |worker| worker.answer(&id, KeepOrDelete::Delete))
        .expect("delete");
    assert!(mac.is_up_to_date());
    assert_eq!(mac.state().questions, []);
}

#[test]
fn a_deleted_eq_comes_back_from_the_server() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    mac.save("a", "Name a", "two");
    assert!(mac.is_up_to_date());
    mac.delete("a");
    assert!(mac.is_up_to_date() && pc.is_up_to_date());
    assert_eq!(pc.names().len(), 2);
    let deleted = pc.ask(|worker| worker.deleted()).expect("list");
    let [item] = &deleted[..] else {
        panic!("one: {deleted:?}");
    };
    assert_eq!(
        (item.name.as_str(), item.deleted_by.as_str()),
        ("Name a", "MacBook Air")
    );
    let id = item.id.clone();
    pc.ask(move |worker| worker.restore_deleted(&id))
        .expect("restore");
    assert_eq!(pc.text("a").as_deref(), Some("two"), "the last version");
    assert!(pc.is_up_to_date() && mac.is_up_to_date());
    assert_eq!(mac.text("a").as_deref(), Some("two"));
    assert_eq!(pc.ask(|worker| worker.deleted()).expect("list"), []);
    let error = pc.ask(|worker| worker.restore_deleted("../v1/account"));
    assert!(error.is_err());
}

#[test]
fn a_measurement_makes_changes_wait() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    pc.machine.busy.store(true, Ordering::SeqCst);
    mac.save("a", "Name a", "two");
    assert!(mac.is_up_to_date());
    assert_eq!(pc.sync(), SyncStatus::WaitingForMeasurement);
    pc.machine.busy.store(false, Ordering::SeqCst);
    assert!(pc.is_up_to_date());
    assert_eq!(pc.text("a").as_deref(), Some("two"));
}

#[test]
fn files_that_cannot_be_read_are_no_deletions() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    mac.machine.unreadable.store(true, Ordering::SeqCst);
    let SyncStatus::SomeFailed { failed, .. } = mac.sync() else {
        panic!("a problem of this computer");
    };
    assert_eq!(failed[0].reason, "The folder cannot be read.");
    mac.machine.unreadable.store(false, Ordering::SeqCst);
    assert!(mac.is_up_to_date() && pc.is_up_to_date());
    assert_eq!(pc.names().len(), 3);
}

#[test]
fn the_switches_leave_a_kind_alone() {
    let server = Server::start();
    let (mac, mut pc) = two_computers(&server);
    pc.ask(|worker| worker.set_kinds(false, true)).expect("off");
    mac.save("a", "Name a", "two");
    pc.delete("b");
    assert!(mac.is_up_to_date() && pc.is_up_to_date() && mac.is_up_to_date());
    assert_eq!(pc.text("a").as_deref(), Some("one"));
    assert_eq!(mac.names().len(), 3);
    pc.restart();
    let state = pc.state();
    assert_eq!((state.your_sound, state.app_settings), (false, true));
}

#[test]
fn a_new_output_gets_an_offer_once() {
    let server = Server::start();
    let (_mac, mut pc) = two_computers(&server);
    let offer = |id: &str, same_name| OutputOffer {
        output_id: id.into(),
        output_name: format!("Output {id}"),
        offers: vec![SoundOffer {
            id: "sound".into(),
            computer: "MacBook Air".into(),
            output_name: "Output".into(),
            same_name,
        }],
    };
    // Only the first one: the second has no sound for its name over there, and
    // the third has its own sound here.
    assert!(pc.is_up_to_date());
    *lock(&pc.machine.own_sound) = Some("desk".into());
    *lock(&pc.machine.offers) = vec![offer("dac", true), offer("tv", false), offer("desk", true)];
    pc.signal(Signal::Outputs);
    let state = pc.wait("the offer", |state| !state.notices.is_empty());
    let [SyncNotice::OutputOffer {
        id,
        output_name,
        from,
    }] = &state.notices[..]
    else {
        panic!("one notice: {:?}", state.notices);
    };
    assert_eq!(
        (output_name.as_str(), from.as_str()),
        ("Output dac", "MacBook Air")
    );
    let id = id.clone();
    pc.ask(move |worker| worker.close_notice(&id))
        .expect("close");
    pc.restart();
    pc.signal(Signal::Outputs);
    assert!(pc.is_up_to_date());
    assert_eq!(pc.state().notices, []);
}
