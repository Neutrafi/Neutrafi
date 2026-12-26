//! The good ways to sign in, and what ends a sign-in.

use super::super::contract::*;
use super::super::folder::Folder;
use super::super::signing_in::TerminalStep;
use super::super::{lock, Signal};
use super::support::*;
use tauri::async_runtime::block_on;

#[test]
fn nothing_happens_before_a_sign_in() {
    let mac = Computer::new("MacBook Air");
    mac.save("a", "Bass", "one");
    mac.control.resume();
    for signal in [Signal::Changed, Signal::Focus, Signal::Outputs, Signal::Now] {
        mac.signal(signal);
    }
    assert!(lock(&mac.control.running).is_none(), "no thread");
    assert!(!mac.folder().exists(), "no file");
    let state = mac.state();
    assert_eq!(state.phase, SyncPhase::Off);
    assert_eq!((state.here.eqs, state.account), (1, None));
    let error = mac.ask(|worker| worker.recovery_key()).unwrap_err();
    assert_eq!(error.code, "sync.off");
}

#[test]
fn the_first_computer_signs_in_and_makes_the_key() {
    let server = Server::start();
    server.account("mira");
    let mac = Computer::new("MacBook Air");
    mac.save("a", "Bass", "one");
    block_on(mac.control.sign_in(&server.address)).expect("sign in");
    assert!(matches!(
        mac.state().phase,
        SyncPhase::SigningIn { ended: None, .. }
    ));
    // The browser again, with the same page.
    let page = mac.page();
    mac.control.open_browser_again().expect("again");
    assert_eq!(mac.page(), page);

    let back = server.approve(&page, "mira");
    assert_eq!(
        location(&get(&back)),
        format!("{}/signed-in", server.address)
    );
    let state = mac.wait("it is on", |state| {
        matches!(state.phase, SyncPhase::On { .. })
    });
    let account = state.account.expect("account");
    assert_eq!(account.account_name.as_deref(), Some("mira"));
    assert_eq!(
        (account.sign_in.as_str(), account.max_bytes),
        ("password", 10 << 20)
    );
    assert!(!state.recovery_key_saved, "the page has to offer it");
    // The page never says that this computer has to be let in.
    let shown = lock(&mac.machine.published);
    let locked = |state: &&SyncState| matches!(state.phase, SyncPhase::Locked { .. });
    assert_eq!(shown.iter().find(locked), None);
    drop(shown);

    assert!(mac.is_up_to_date());
    let state = mac.state();
    assert_eq!(state.unsynced, 0);
    assert!(state.account.expect("account").used_bytes > 0);
    let [this] = &state.computers[..] else {
        panic!("one computer");
    };
    assert_eq!(
        (this.name.as_deref(), this.platform, this.this),
        (Some("MacBook Air"), Some("linux"), true)
    );
    let key = mac.recovery_key();
    assert_eq!(key.split('-').count(), 7, "seven groups");
    mac.ask(|worker| worker.recovery_key_saved())
        .expect("saved");
    mac.wait("the key is saved", |state| state.recovery_key_saved);
}

#[test]
fn a_restart_goes_on_without_a_new_sign_in() {
    let server = Server::start();
    let (mut mac, pc) = two_computers(&server);
    let key = mac.recovery_key();
    mac.restart();
    // The command line asks as soon as the app is there.
    mac.control.now().expect("it is signed in");
    assert!(mac.is_up_to_date());
    assert_eq!(mac.recovery_key(), key);
    mac.save("a", "Name a", "two");
    assert!(mac.is_up_to_date() && pc.is_up_to_date());
    assert_eq!(pc.text("a").as_deref(), Some("two"));
    assert_eq!(server.computers(), 2);
}

#[test]
fn another_account_on_the_same_server_gets_its_own_key() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    server.account("tom");
    let key = pc.recovery_key();
    let account = Folder::new(pc.dir.path()).account().expect("account");
    mac.ask(move |worker| worker.sign_out_computer(&account.device_id))
        .expect("sign out");
    assert_eq!(pc.sync(), SyncStatus::SignedOut);
    pc.sign_in(&server, "tom");
    assert!(pc.is_up_to_date());
    assert_ne!(pc.recovery_key(), key);
    assert!(!pc.state().recovery_key_saved);
    assert_eq!(pc.names().len(), 3);
}

#[test]
fn a_cancelled_sign_in_changes_nothing() {
    let server = Server::start();
    server.account("mira");
    let mac = Computer::new("MacBook Air");
    block_on(mac.control.sign_in(&server.address)).expect("sign in");
    let back = server.approve(&mac.page(), "mira");
    mac.control.cancel_sign_in();
    assert_eq!(mac.state().phase, SyncPhase::Off);
    // Nothing listens any more, so the code is worth nothing.
    wait_until("the listener ends", || {
        block_on(browser().get(&back).send()).is_err()
    });
    assert_eq!(
        mac.control.open_browser_again().unwrap_err().code,
        "sync.failed"
    );
    assert_eq!(server.computers(), 0);
    assert!(!mac.folder().exists());
}

#[test]
fn a_no_in_the_browser_says_so() {
    let server = Server::start();
    let mac = Computer::new("MacBook Air");
    block_on(mac.control.sign_in(&server.address)).expect("sign in");
    let page = mac.page();
    let part = |name| query(&page, name).expect(name);
    let back = format!(
        "{}?error=access_denied&state={}&iss={}",
        part("redirect_uri"),
        part("state"),
        server.address
    );
    let answer = get(&back);
    assert_eq!(
        location(&answer),
        format!("{}/not-signed-in", server.address)
    );
    let ended = |state: &SyncState| match state.phase {
        SyncPhase::SigningIn { ended, .. } => ended == Some(SignInEnd::Refused),
        _ => false,
    };
    mac.wait("it says why", ended);
    // Another try replaces it.
    block_on(mac.control.sign_in(&server.address)).expect("sign in");
    assert!(!ended(&mac.state()));
}

#[test]
fn a_terminal_signs_in_with_a_code() {
    let server = Server::start();
    server.account("mira");
    let mac = Computer::new("Living room PC");
    let code = block_on(mac.control.sign_in_terminal(&server.address)).expect("code");
    assert_eq!(code.address, format!("{}/connect", server.address));
    assert_eq!(mac.control.terminal_step(), Some(TerminalStep::Waiting));
    assert_eq!(mac.state().phase, SyncPhase::Off, "the window did not ask");
    let form = [
        ("code", code.user_code.as_str()),
        ("name", "mira"),
        ("password", PASSWORD),
    ];
    let page = block_on(server.submit(&code.address, &form).text()).expect("page");
    let (_, rest) = page.split_once("name=\"ticket\" value=\"").expect("ticket");
    let ticket = rest.split_once('"').expect("end").0;
    let form = [("ticket", ticket), ("answer", "yes")];
    let done = server.submit(&format!("{}/confirm", server.address), &form);
    assert_eq!(done.status(), 200);
    mac.wait("it is on", |state| {
        matches!(state.phase, SyncPhase::On { .. })
    });
    assert_eq!(mac.control.terminal_step(), None);
}

#[test]
fn signing_out_keeps_everything_but_the_sign_in() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    mac.ask(|worker| worker.sign_out()).expect("sign out");
    let state = mac.state();
    assert_eq!((state.phase, state.here.eqs), (SyncPhase::Off, 3));
    assert_eq!(server.computers(), 1);
    assert_eq!(std::fs::read_dir(mac.folder()).expect("dir").count(), 0);
    assert!(lock(&mac.control.running).is_none());
    assert!(pc.is_up_to_date());
    // And in again, like a new computer.
    mac.join_with_key(&server, "mira", &pc.recovery_key());
    assert!(mac.is_up_to_date());
    assert_eq!(mac.names().len(), 3, "no copies");
}

#[test]
fn deleting_the_account_keeps_what_is_on_each_computer() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    mac.ask(|worker| worker.delete_account()).expect("delete");
    assert_eq!(mac.state().phase, SyncPhase::Off);
    assert_eq!(pc.sync(), SyncStatus::SignedOut);
    assert_eq!((mac.names().len(), pc.names().len()), (3, 3));
}

#[test]
fn a_computer_that_is_signed_out_from_another_one_stops_and_can_come_back() {
    let server = Server::start();
    let (mac, mut pc) = two_computers(&server);
    assert!(mac.is_up_to_date());
    let state = mac.state();
    let other = state.computers.iter().find(|one| !one.this).expect("pc");
    assert_eq!(other.name.as_deref(), Some("Studio PC"));
    let id = other.id.clone();
    mac.ask(move |worker| worker.sign_out_computer(&id))
        .expect("sign out");
    assert_eq!(mac.state().computers.len(), 1);

    pc.save("a", "Name a", "two");
    assert_eq!(pc.sync(), SyncStatus::SignedOut);
    assert_eq!(pc.names().len(), 3);
    pc.restart();
    assert_eq!(pc.sync(), SyncStatus::SignedOut);
    // The key and what it knows are still here, so it goes on where it was.
    pc.sign_in(&server, "mira");
    assert!(pc.is_up_to_date() && mac.is_up_to_date());
    assert_eq!(mac.text("a").as_deref(), Some("two"));
    let error = block_on(pc.control.sign_in(&server.address)).unwrap_err();
    assert_eq!(error.code, "sync.signed_in");
}
