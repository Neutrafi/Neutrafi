//! The token, the key and the state of sync stay in their folder.

use super::super::address;
use super::super::commands::write_recovery_key;
use super::super::contract::*;
use super::super::folder::Folder;
use super::super::http::Http;
use super::support::*;
use std::io::Write;
use std::sync::{Arc, Mutex};
use tauri::async_runtime::block_on;

/// What must not be anywhere else. A key also without its hyphens.
fn secrets(computer: &Computer) -> Vec<String> {
    let account = Folder::new(computer.dir.path()).account().expect("account");
    let key = account.seed.expect("key");
    vec![account.token, key.replace('-', ""), key]
}

fn assert_clean(what: &str, text: &str, secrets: &[String]) {
    let lower = text.to_lowercase();
    for secret in secrets {
        assert!(
            !lower.contains(&secret.to_lowercase()),
            "a secret is in {what}"
        );
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn no_secret_is_in_a_log_an_error_or_what_the_page_and_the_terminal_get() {
    let mut server = Server::start();
    let (mac, pc) = two_computers(&server);
    let secrets = [secrets(&mac), secrets(&pc)].concat();
    let log = Log::default();
    let writer = log.clone();
    let everything = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    // On this thread, because a log is caught by thread.
    let account = Folder::new(mac.dir.path()).account().expect("account");
    let http = Http::new(&server.address)
        .expect("http")
        .signed_in(&account.token);
    let mut errors = Vec::new();
    tracing::subscriber::with_default(everything, || {
        tracing::info!("the log works");
        assert!(block_on(http.account()).is_ok());
        errors.push(format!("{:?}", block_on(http.document("wrong key", "0"))));
        let page = block_on(mac.control.sign_in(&server.address));
        errors.push(format!("{page:?}"));
        server.stop();
        errors.push(format!("{:?}", block_on(http.account())));
        errors.push(format!("{:?}", block_on(address::check(&server.address))));
    });
    let mut show = |computer: &Computer| {
        let failed = computer.ask(|worker| worker.deleted()).unwrap_err();
        errors.push(serde_json::to_string(&failed).expect("json"));
        errors.push(serde_json::to_string(&computer.state()).expect("json"));
        for state in super::super::lock(&computer.machine.published).iter() {
            errors.push(serde_json::to_string(state).expect("json"));
        }
    };
    show(&mac);
    show(&pc);
    let log = String::from_utf8(log.0.lock().expect("log").clone()).expect("text");
    assert!(log.contains("the log works"));
    assert_clean("the log", &log, &secrets);
    assert_clean("an answer", &errors.join("\n"), &secrets);
}

#[cfg(unix)]
#[test]
fn only_this_user_can_read_the_files() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &std::path::Path| {
        let about = std::fs::metadata(path).expect("metadata");
        about.permissions().mode() & 0o777
    };
    let server = Server::start();
    let (mac, _pc) = two_computers(&server);
    let folder = mac.folder();
    // A folder that somebody made with the usual rights gets the right ones.
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("mode");
    mac.ask(|worker| worker.recovery_key_saved()).expect("save");
    assert_eq!(mode(&folder), 0o700);
    let mut files = 0;
    for entry in std::fs::read_dir(&folder).expect("dir").flatten() {
        assert_eq!(mode(&entry.path()), 0o600, "{:?}", entry.path());
        files += 1;
    }
    assert_eq!(files, 3);
}

#[test]
fn a_recovery_key_file_holds_the_key_for_this_user_only() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("key.txt");
    std::fs::write(&path, "an old file that everybody can read").expect("write");
    write_recovery_key(&path, "0000-1111").expect("save");
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(text.lines().any(|line| line == "0000-1111"), "{text}");
    #[cfg(unix)]
    {
        // Somebody guessed the name of the file that is written first.
        let theirs = dir.path().join("theirs");
        std::fs::write(&theirs, "").expect("write");
        std::os::unix::fs::symlink(&theirs, dir.path().join("key.txt.tmp")).expect("link");
        write_recovery_key(&path, "0000-1111").expect("save");
        assert_eq!(std::fs::read_to_string(&theirs).expect("read"), "");
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let error = write_recovery_key(&dir.path().join("no/such/folder.txt"), "0000-1111");
    assert_clean(
        "the error",
        &error.unwrap_err().message,
        &["0000-1111".into()],
    );
}

#[test]
fn a_damaged_sign_in_is_kept_and_its_content_not_logged() {
    let mac = Computer::new("MacBook Air");
    std::fs::create_dir_all(mac.folder()).expect("dir");
    let path = mac.folder().join("account.json");
    std::fs::write(&path, "{\"token\": \"very-secret\", broken").expect("write");
    let log = Log::default();
    let writer = log.clone();
    let everything = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(everything, || mac.control.resume());
    let log = String::from_utf8(log.0.lock().expect("log").clone()).expect("text");
    assert!(log.contains("account.json"));
    assert_clean("the log", &log, &["very-secret".into()]);
    assert_eq!(mac.state().phase, SyncPhase::Off);
    let kept = std::fs::read_to_string(path.with_extension("json.bad")).expect("kept");
    assert!(kept.contains("very-secret"));
}
