//! The program itself: settings, commands beside a running server, stopping.

use std::process::{Command, Output, Stdio};

use nf_sync::wire::Documents;
use reqwest::Method;

mod common;

use common::{doc, Server};

const SETTINGS: [&str; 13] = [
    "PUBLIC_URL",
    "LISTEN",
    "DATA_DIR",
    "SERVER_NAME",
    "SIGN_UP",
    "OIDC_ISSUER",
    "OIDC_CLIENT_ID",
    "OIDC_CLIENT_SECRET",
    "OIDC_CLIENT_SECRET_FILE",
    "OIDC_NAME",
    "MAX_BYTES",
    "MAX_DOCUMENTS",
    "MAX_COMPUTERS",
];

fn program(settings: &[(&str, &str)], arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_neutrafi-sync"));
    for name in SETTINGS {
        command.env_remove(name);
    }
    command
        .envs(settings.iter().copied())
        .args(arguments)
        .stdin(Stdio::null());
    command
}

fn run(settings: &[(&str, &str)], arguments: &[&str]) -> Output {
    program(settings, arguments).output().expect("run")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("text")
}

fn works(output: &Output) -> String {
    assert!(output.status.success(), "{}", text(&output.stderr));
    text(&output.stdout)
}

#[test]
fn a_wrong_setting_stops_the_start_with_one_sentence() {
    let dir = tempfile::tempdir().expect("dir");
    let dir = dir.path().to_str().expect("path");
    let url = ("PUBLIC_URL", "https://sync.example.com");
    let data = ("DATA_DIR", dir);
    let id = ("OIDC_CLIENT_ID", "neutrafi");
    let secret = ("OIDC_CLIENT_SECRET", "hidden");
    for (settings, sentence) in [
        (vec![data], "Set PUBLIC_URL"),
        (vec![data, ("PUBLIC_URL", "")], "Set PUBLIC_URL"),
        (
            vec![data, ("PUBLIC_URL", "http://sync.example.com")],
            "PUBLIC_URL must start with https://",
        ),
        (vec![url], "Set DATA_DIR"),
        (vec![url, ("DATA_DIR", "")], "Set DATA_DIR"),
        (
            vec![url, data, ("LISTEN", "8080")],
            "LISTEN must be an address and a port",
        ),
        (
            vec![url, data, ("SIGN_UP", "yes")],
            "SIGN_UP must be invite or open",
        ),
        (
            vec![url, data, ("SIGN_UP", "open")],
            "SIGN_UP=open works only with an OpenID provider",
        ),
        (
            vec![url, data, ("MAX_BYTES", "10 MB")],
            "MAX_BYTES must be a whole number",
        ),
        (
            vec![url, data, ("MAX_COMPUTERS", "0")],
            "MAX_COMPUTERS must be a whole number",
        ),
        (
            vec![url, data, id, secret],
            "Set OIDC_ISSUER, OIDC_CLIENT_ID and OIDC_CLIENT_SECRET",
        ),
        (
            vec![
                url,
                data,
                id,
                secret,
                ("OIDC_ISSUER", "http://id.example.com"),
            ],
            "OIDC_ISSUER must be",
        ),
        (
            vec![url, data, secret, ("OIDC_CLIENT_SECRET_FILE", "/x")],
            "not both",
        ),
        (
            vec![url, data, ("OIDC_CLIENT_SECRET_FILE", "/missing")],
            "Cannot read OIDC_CLIENT_SECRET_FILE",
        ),
    ] {
        let output = run(&settings, &["serve"]);
        let error = text(&output.stderr);
        assert!(!output.status.success(), "{settings:?}");
        assert!(error.contains(sentence), "{settings:?}: {error}");
        assert_eq!(error.trim().lines().count(), 1, "{error}");
        assert!(!error.contains("hidden"), "{error}");
    }
    let help = works(&run(&[secret], &["serve", "--help"]));
    assert!(help.contains("OIDC_CLIENT_SECRET") && !help.contains("hidden"));
}

/// compose.yaml passes every setting on, also those that `.env` does not have.
#[test]
fn an_empty_setting_counts_as_not_set() {
    let dir = tempfile::tempdir().expect("dir");
    let mut settings = SETTINGS.map(|name| (name, ""));
    settings[0].1 = "https://sync.example.com";
    settings[2].1 = dir.path().to_str().expect("path");
    let shown = works(&run(&settings, &["invite", "mira"]));
    assert!(shown.contains("https://sync.example.com/"), "{shown}");
}

/// The commands work on the database while a server uses it.
#[tokio::test(flavor = "multi_thread")]
async fn the_owner_manages_accounts_beside_the_server() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    computer.wrote(&doc(1), 1, "x").await;
    let dir = server.dir.path().to_str().expect("path");
    let settings = [("DATA_DIR", dir), ("PUBLIC_URL", server.address.as_str())];

    let shown = works(&run(&settings, &["invite", "Tom"]));
    let link = shown.lines().last().expect("link");
    let path = link.strip_prefix(&server.address).expect("own link");
    let page = server.submit(path, &[("password", common::PASSWORD)]).await;
    assert!(page.status().is_success());
    assert!(works(&run(&settings, &["invite", "mira"])).contains("keeps the data"));
    let list = works(&run(&settings, &["list"]));
    let mira = list
        .lines()
        .find(|line| line.starts_with("mira"))
        .expect("line");
    let columns: Vec<&str> = mira.split_whitespace().collect();
    assert_eq!(columns, ["mira", "password", "1", "1", "0.0", "MB"]);

    assert!(works(&run(&settings, &["sign-out", "mira"])).contains("Signed out 1"));
    let answer = computer.send(Method::GET, "/v1/docs").await;
    assert_eq!(answer.status(), 401);

    // Without an answer nothing is removed.
    assert!(!run(&settings, &["remove", "mira"]).status.success());
    let computer = server.computer("mira").await;
    let list: Documents = computer.get("/v1/docs").await;
    assert_eq!(list.documents.len(), 1);
    works(&run(&settings, &["remove", "mira", "--yes"]));
    let answer = computer.send(Method::GET, "/v1/docs").await;
    assert_eq!(answer.status(), 401);
    let output = run(&settings, &["remove", "mira", "--yes"]);
    assert!(text(&output.stderr).contains("There is no account with the name mira."));
    works(&run(&settings, &["invite", "eve"]));
    assert!(works(&run(&settings, &["remove", "eve"])).contains("Removed the invite"));
    assert!(!works(&run(&settings, &["list"])).contains("mira"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_is_complete_and_never_replaces_a_file() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    let dir = server.dir.path().to_str().expect("path").to_owned();
    let settings = [("DATA_DIR", dir.as_str())];
    let copies = tempfile::tempdir().expect("dir");
    let file = copies.path().join("neutrafi-sync.db");
    let name = file.to_str().expect("path");
    // While the server writes.
    let backup = program(&settings, &["backup", name])
        .stdout(Stdio::piped())
        .spawn();
    for number in 0..50 {
        computer.wrote(&doc(number), 1, vec![7; 50_000]).await;
    }
    works(&backup.expect("start").wait_with_output().expect("end"));
    let before = std::fs::read(&file).expect("file");
    assert!(!run(&settings, &["backup", name]).status.success());
    assert_eq!(std::fs::read(&file).expect("file"), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).expect("file").permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }

    // A server on the copy has the account and whole documents.
    let restored = Server::in_folder(copies, |settings| settings).await;
    let computer = restored.computer("mira").await;
    let list: Documents = computer.get("/v1/docs").await;
    assert!(list.documents.iter().all(|entry| entry.size == 50_000));

    let empty = tempfile::tempdir().expect("dir");
    let output = run(
        &[("DATA_DIR", empty.path().to_str().expect("path"))],
        &["list"],
    );
    assert!(text(&output.stderr).contains("There is no Neutrafi Sync database"));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_signal_ends_the_program_and_the_log_names_nobody() {
    use std::io::{BufRead, BufReader, Read};
    let dir = tempfile::tempdir().expect("dir");
    let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr());
    let listen = port.expect("port").to_string();
    let address = format!("http://{listen}");
    let settings = [
        ("DATA_DIR", dir.path().to_str().expect("path")),
        ("PUBLIC_URL", address.as_str()),
        ("LISTEN", listen.as_str()),
    ];
    let mut command = program(&settings, &["serve"]);
    let mut child = command.stderr(Stdio::piped()).spawn().expect("start");
    let mut stderr = BufReader::new(child.stderr.take().expect("log"));
    let mut log = String::new();
    while !log.contains("Listening") {
        assert_ne!(stderr.read_line(&mut log).expect("log"), 0, "{log}");
    }
    // This line has the address of the server, not of a person.
    log.clear();
    works(&run(&[("LISTEN", listen.as_str())], &["health"]));
    let http = reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client");
    let link = common::invite_in(dir.path(), &address, "mira");
    let form = [("password", common::PASSWORD)];
    let request = http.post(&link).header("origin", &address).form(&form);
    assert!(request.send().await.expect("answer").status().is_success());
    let request = http
        .get(format!("{address}/v1/docs/{}", doc(1)))
        .bearer_auth("wrong");
    assert_eq!(request.send().await.expect("answer").status(), 401);

    let pid = child.id().to_string();
    assert!(Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .expect("kill")
        .success());
    let status = child.wait().expect("end");
    stderr.read_to_string(&mut log).expect("log");
    assert!(status.success(), "{log}");
    assert!(log.contains("Stopped"), "{log}");
    let token = link.rsplit('/').next().expect("token");
    for private in ["mira", token, "127.0.0.1:", &doc(1), "wrong"] {
        assert!(!log.contains(private), "the log has {private}: {log}");
    }
    assert!(!run(&[("LISTEN", listen.as_str())], &["health"])
        .status
        .success());
}
