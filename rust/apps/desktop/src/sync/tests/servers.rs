//! Servers with a problem: away, full, restored from a copy, or damaged.

use super::super::contract::*;
use super::super::Signal;
use super::support::*;

#[test]
fn a_server_that_is_away_stops_nothing_here() {
    let mut server = Server::start();
    let (mac, pc) = two_computers(&server);
    server.stop();
    mac.save("a", "Name a", "two");
    let SyncStatus::ServerUnreachable {
        synced_at_ms: Some(_),
    } = mac.sync()
    else {
        panic!("no server: {:?}", mac.status());
    };
    assert_eq!(mac.state().unsynced, 1);
    let error = mac.ask(|worker| worker.deleted()).unwrap_err();
    assert_eq!(error.code, "sync.no_answer");
    server.start_again();
    // The person looks at the window.
    mac.signal(Signal::Now);
    mac.wait("it is up to date", |state| {
        state.unsynced == 0
            && matches!(
                state.phase,
                SyncPhase::On {
                    status: SyncStatus::UpToDate { .. }
                }
            )
    });
    assert!(pc.is_up_to_date());
    assert_eq!(pc.text("a").as_deref(), Some("two"));
}

#[test]
fn signing_out_without_a_connection_still_signs_out_here() {
    let mut server = Server::start();
    let (mac, _pc) = two_computers(&server);
    server.stop();
    mac.ask(|worker| worker.sign_out()).expect("sign out");
    assert_eq!(mac.state().phase, SyncPhase::Off);
    assert_eq!(std::fs::read_dir(mac.folder()).expect("dir").count(), 0);
}

#[test]
fn a_full_account_says_so_and_goes_on_when_there_is_room() {
    // Four documents of the two computers and one more.
    let server = Server::with(|settings| settings.max_documents = 6);
    let (mac, pc) = two_computers(&server);
    mac.save("d", "Name d", "one");
    mac.save("e", "Name e", "one");
    assert_eq!(mac.sync(), SyncStatus::Full);
    assert_eq!(mac.names().len(), 5);
    assert_eq!(mac.state().unsynced, 1);
    mac.delete("e");
    mac.delete("d");
    assert!(mac.is_up_to_date() && pc.is_up_to_date());
}

#[test]
fn a_server_from_an_older_copy_gets_the_newer_edits_again() {
    let mut server = Server::start();
    let (mac, pc) = two_computers(&server);
    let copy = tempfile::tempdir().expect("dir");
    server.stop();
    copy_folder(server.dir.path(), copy.path());
    server.start_again();
    mac.save("a", "Name a", "two");
    mac.save("new", "New", "one");
    assert!(mac.is_up_to_date() && pc.is_up_to_date());
    pc.save("b", "Name b", "three");
    assert!(pc.is_up_to_date());

    server.stop();
    for file in std::fs::read_dir(server.dir.path())
        .expect("read")
        .flatten()
    {
        std::fs::remove_file(file.path()).expect("remove");
    }
    copy_folder(copy.path(), server.dir.path());
    server.start_again();
    for one in [&mac, &pc, &mac, &pc] {
        assert!(one.is_up_to_date(), "{:?}", one.status());
    }
    for one in [&mac, &pc] {
        assert_eq!(one.names(), ["Name a", "Name b", "Name c", "New"]);
        assert_eq!(one.text("a").as_deref(), Some("two"));
        assert_eq!(one.text("b").as_deref(), Some("three"));
    }
}

#[test]
fn a_server_that_changes_bytes_changes_nothing_here() {
    let server = Server::start();
    let (mac, pc) = two_computers(&server);
    mac.save("a", "Name a", "two");
    assert!(mac.is_up_to_date());
    // One byte in every document, with a new time so that each is read again.
    let database = server.database();
    let mut documents = database
        .prepare("SELECT id, envelope FROM documents")
        .expect("query");
    let rows: Vec<(String, Vec<u8>)> = documents
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("rows")
        .map(|row| row.expect("row"))
        .collect();
    for (id, mut envelope) in rows {
        let middle = envelope.len() / 2;
        envelope[middle] ^= 1;
        let update = "UPDATE documents SET envelope = ?1, saved_at = saved_at + 1 WHERE id = ?2";
        database.execute(update, (envelope, id)).expect("update");
    }
    let SyncStatus::SomeFailed { failed, .. } = pc.sync() else {
        panic!("damaged: {:?}", pc.status());
    };
    assert!(!failed.is_empty());
    assert_eq!(pc.names(), ["Name a", "Name b", "Name c"]);
    assert_eq!(pc.text("a").as_deref(), Some("one"), "never applied");
}
