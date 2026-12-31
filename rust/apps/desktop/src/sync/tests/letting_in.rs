//! The key: another computer, the recovery key, and a new start.

use super::super::contract::*;
use super::super::http::Http;
use super::support::*;
use nf_sync::keys::Seed;
use std::sync::atomic::Ordering;
use tauri::async_runtime::block_on;

pub(super) fn number_here(state: &SyncState) -> Option<String> {
    match &state.phase {
        SyncPhase::Locked {
            join: Some(JoinHere::Compare { number, .. }),
        } => Some(number.clone()),
        _ => None,
    }
}

pub(super) fn number_there(state: &SyncState) -> Option<(String, String)> {
    match &state.join_requests[..] {
        [JoinRequest::Compare { id, number, .. }] => Some((id.clone(), number.clone())),
        _ => None,
    }
}

fn ended(state: &SyncState) -> Option<JoinEnd> {
    match state.phase {
        SyncPhase::Locked {
            join: Some(JoinHere::Ended { reason }),
        } => Some(reason),
        _ => None,
    }
}

/// A computer with the key, and a new one that asks. Returns the request.
fn asking(server: &Server) -> (Computer, Computer, String) {
    server.account("mira");
    let mac = Computer::new("MacBook Air");
    mac.save("a", "Bass", "one");
    mac.sign_in(server, "mira");
    assert!(mac.is_up_to_date());
    let pc = Computer::new("Studio PC");
    pc.save("b", "Treble", "one");
    pc.sign_in(server, "mira");
    assert_eq!(pc.state().phase, SyncPhase::Locked { join: None });
    pc.ask(|worker| worker.join_ask()).expect("ask");
    // Once more, as a page that opens again does.
    pc.ask(|worker| worker.join_ask()).expect("ask");
    mac.sync();
    let state = mac.state();
    let [JoinRequest::Asked { id, computer_id }] = &state.join_requests[..] else {
        panic!("one request: {state:?}");
    };
    let new = state.computers.iter().find(|one| !one.this).expect("new");
    assert_eq!((&new.id, &new.name), (computer_id, &None));
    (mac, pc, id.clone())
}

/// Both show a number.
fn comparing(server: &Server) -> (Computer, Computer, String) {
    let (mac, pc, id) = asking(server);
    let request = id.clone();
    mac.ask(move |worker| worker.request_look(&request))
        .expect("look");
    let here = pc.wait("a number here", |state| number_here(state).is_some());
    let there = mac.wait("a number there", |state| number_there(state).is_some());
    let (_, number) = number_there(&there).expect("number");
    assert_eq!(number_here(&here), Some(number));
    (mac, pc, id)
}

#[test]
fn a_second_computer_is_let_in_after_a_yes_on_both() {
    let server = Server::start();
    let (mac, pc, id) = comparing(&server);
    let state = mac.state();
    assert!(matches!(
        &state.join_requests[..],
        [JoinRequest::Compare { name, platform, .. }] if name == "Studio PC" && platform == "linux"
    ));
    // The yes there alone gives the new computer nothing.
    mac.ask(move |worker| worker.request_answer(&id, true))
        .expect("yes");
    assert_eq!(mac.state().join_requests, []);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(number_here(&pc.state()).is_some());
    pc.ask(|worker| worker.join_answer(true)).expect("yes");
    let state = pc.wait("both sides", |state| {
        matches!(state.phase, SyncPhase::FirstContact { .. })
    });
    let SyncPhase::FirstContact { preview } = state.phase else {
        panic!("a preview");
    };
    assert_eq!((preview.account.eqs, preview.here.eqs), (1, 1));
    assert_eq!(preview.settings_from, None);
    assert!(state.recovery_key_saved, "the other computer has it");
    assert_eq!(pc.names(), ["Treble"], "nothing changed before the answer");
    // The switches would skip the question.
    let error = pc.ask(|worker| worker.set_kinds(true, false)).unwrap_err();
    assert_eq!(error.code, "sync.not_ready");

    pc.ask(|worker| worker.first_contact(false)).expect("meet");
    assert_eq!(pc.names(), ["Bass", "Treble"]);
    let state = pc.wait("it is on", |state| {
        matches!(state.phase, SyncPhase::On { .. })
    });
    assert!(state.app_settings, "the account had none to refuse");
    assert!(mac.is_up_to_date());
    assert_eq!(mac.names(), ["Bass", "Treble"]);
    assert_eq!(mac.recovery_key(), pc.recovery_key());
}

#[test]
fn a_server_that_is_gone_after_the_preview_brings_nothing_yet() {
    let mut server = Server::start();
    server.account("mira");
    let mac = Computer::new("MacBook Air");
    mac.save("a", "Treble", "one");
    mac.sign_in(&server, "mira");
    assert!(mac.is_up_to_date());
    let pc = Computer::new("Studio PC");
    pc.sign_in(&server, "mira");
    let key = mac.recovery_key();
    pc.ask(move |worker| worker.use_recovery_key(&key))
        .expect("the key");
    pc.wait("the preview", |state| {
        matches!(state.phase, SyncPhase::FirstContact { .. })
    });
    server.stop();
    // The answer is taken, so the page needs the state to know what came.
    pc.ask(|worker| worker.first_contact(false)).expect("meet");
    assert!(matches!(pc.status(), SyncStatus::ServerUnreachable { .. }));
    assert_eq!(pc.state().here.eqs, 0);
}

#[test]
fn a_no_on_either_side_ends_the_request() {
    let server = Server::start();
    let (mac, pc, _) = comparing(&server);
    pc.ask(|worker| worker.join_answer(false)).expect("no");
    assert_eq!(ended(&pc.state()), Some(JoinEnd::NotTheSame));
    mac.wait("it is gone there", |state| state.join_requests.is_empty());

    // Again, and now the other one says no.
    pc.ask(|worker| worker.join_ask()).expect("ask");
    mac.sync();
    let state = mac.state();
    let [JoinRequest::Asked { id, .. }] = &state.join_requests[..] else {
        panic!("one request");
    };
    let id = id.clone();
    mac.ask(move |worker| worker.request_answer(&id, false))
        .expect("no");
    assert_eq!(mac.state().join_requests, []);
    pc.wait("it ended", |state| ended(state) == Some(JoinEnd::Refused));
}

#[test]
fn not_mine_signs_the_computer_out_and_ends_its_request() {
    let server = Server::start();
    let (mac, pc, _) = asking(&server);
    let state = mac.state();
    let [JoinRequest::Asked { computer_id, .. }] = &state.join_requests[..] else {
        panic!("one request");
    };
    let id = computer_id.clone();
    mac.ask(move |worker| worker.sign_out_computer(&id))
        .expect("out");
    let state = mac.state();
    assert_eq!((state.join_requests.len(), state.computers.len()), (0, 1));
    assert!(mac.is_up_to_date());
    assert_eq!(mac.state().join_requests, []);
    pc.wait("it is signed out", |state| {
        state.phase
            == SyncPhase::On {
                status: SyncStatus::SignedOut,
            }
    });
}

#[test]
fn an_open_window_hears_of_a_new_request_by_itself() {
    let server = Server::start();
    server.account("mira");
    let mac = Computer::new("MacBook Air");
    mac.sign_in(&server, "mira");
    assert!(mac.is_up_to_date());
    mac.machine.window.store(false, Ordering::SeqCst);
    let pc = Computer::new("Studio PC");
    pc.sign_in(&server, "mira");
    pc.ask(|worker| worker.join_ask()).expect("ask");
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert_eq!(mac.state().join_requests, []);
    mac.machine.window.store(true, Ordering::SeqCst);
    mac.wait("the request", |state| !state.join_requests.is_empty());
}

#[test]
fn requests_are_only_followed_while_a_window_shows_them() {
    let server = Server::start();
    let (mac, pc, id) = asking(&server);
    pc.machine.window.store(false, Ordering::SeqCst);
    mac.ask(move |worker| worker.request_look(&id))
        .expect("look");
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(matches!(
        pc.state().phase,
        SyncPhase::Locked {
            join: Some(JoinHere::Waiting { .. })
        }
    ));
    pc.machine.window.store(true, Ordering::SeqCst);
    pc.wait("a number", |state| number_here(state).is_some());
}

#[test]
fn the_recovery_key_lets_a_computer_in() {
    let server = Server::start();
    let (mac, pc, _) = asking(&server);
    let code = |key: &str| {
        let key = key.to_owned();
        let result = pc.ask(move |worker| worker.use_recovery_key(&key));
        result.unwrap_err().code
    };
    let key = mac.recovery_key();
    assert_eq!(code(&key[..20]), "sync.key_incomplete");
    let swapped = if key.starts_with('0') { "1" } else { "0" };
    assert_eq!(code(&format!("{swapped}{}", &key[1..])), "sync.key_wrong");
    let other = Seed::generate().expect("seed").recovery_key().to_string();
    assert_eq!(code(&other), "sync.key_other_account");
    assert!(matches!(pc.state().phase, SyncPhase::Locked { .. }));

    let typed = key.to_lowercase().replace('-', " ");
    pc.ask(move |worker| worker.use_recovery_key(&typed))
        .expect("key");
    pc.meet();
    assert_eq!(pc.names(), ["Bass", "Treble"]);
}

#[test]
fn a_new_start_keeps_every_file_and_locks_the_others_out() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    let old_key = mac.recovery_key();
    pc.ask(|worker| worker.start_new()).expect("start anew");
    assert!(pc.is_up_to_date());
    assert_ne!(pc.recovery_key(), old_key);
    assert!(!pc.state().recovery_key_saved);

    mac.save("a", "Name a", "after the new start");
    assert_eq!(mac.sync(), SyncStatus::KeyChanged);
    assert_eq!(mac.names().len(), 3);
    let error = mac.ask(|worker| worker.recovery_key()).unwrap_err();
    assert_eq!(error.code, "sync.locked", "the old key is worth nothing");
    assert!(pc.is_up_to_date());
    assert_eq!(pc.text("a").as_deref(), Some("one"), "it could not write");

    // It asks again, as the page does from there.
    mac.ask(|worker| worker.join_ask()).expect("ask");
    assert!(matches!(
        mac.state().phase,
        SyncPhase::Locked {
            join: Some(JoinHere::Waiting { .. })
        }
    ));
    let key = pc.recovery_key();
    mac.ask(move |worker| worker.use_recovery_key(&key))
        .expect("key");
    mac.meet();
    // What it changed in the meantime is a copy, like any first contact.
    assert_eq!(mac.names().len(), 4, "{:?}", mac.names());
}

#[test]
fn a_new_start_with_a_lost_answer_does_not_lose_the_key() {
    let server = Server::start();
    let (mut mac, _pc) = two_computers(&server);
    // The app saves the next key and sends the request. Then it ends, before
    // the answer of the server.
    let next = Seed::generate().expect("seed");
    let text = next.recovery_key().to_string();
    let saved = text.clone();
    mac.ask(move |worker| {
        worker.account.next_seed = Some(saved);
        worker.folder.save_account(&worker.account).expect("save");
        Ok(())
    })
    .expect("save");
    let account = mac.control.folder.account().expect("account");
    let http = Http::new(&server.address)
        .expect("http")
        .signed_in(&account.token);
    let old = block_on(http.account())
        .expect("account")
        .key_id
        .expect("key");
    let next_id = next.keys().expect("keys").key_id().to_owned();
    block_on(http.reset(&old, &next_id)).expect("reset");
    mac.restart();
    assert!(mac.is_up_to_date());
    assert_eq!(mac.recovery_key(), text);
}
