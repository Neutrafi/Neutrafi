//! A server that lies, somebody else at the listener, and web pages that open
//! links to it.

use super::super::address;
use super::super::contract::*;
use super::super::folder::Folder;
use super::super::http::{Failure, Http};
use super::super::joining::{Asked, Asking};
use super::super::sign_in::Browser;
use super::support::*;
use nf_sync::join::{Introduction, OtherComputer};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::async_runtime::{block_on, spawn};

/// A server that answers each request with `answer`, and tells what it got.
fn fake(
    answer: impl Fn(&str, &str) -> String + Send + 'static,
) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("port");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    let (tell, told) = mpsc::channel();
    let own = address.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = vec![0; 16 * 1024];
            let length = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..length]).into_owned();
            let _ = stream.write_all(answer(&request, &own).as_bytes());
            if tell.send(request).is_err() {
                return;
            }
        }
    });
    (address, told)
}

fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn discovery(address: &str) -> serde_json::Value {
    serde_json::json!({
        "protocol": "neutrafi.sync", "versions": [1], "issuer": address,
        "server_name": "Mira\u{7}'s server", "server_version": "1.2.3",
        "sign_in": ["password"],
    })
}

fn code_of(address: &str) -> String {
    block_on(address::check(address)).expect_err("refused").code
}

#[test]
fn an_address_is_checked_before_anything_is_sent() {
    for (typed, address) in [
        ("sync.example.com", "https://sync.example.com"),
        (" https://sync.example.com/ ", "https://sync.example.com"),
        ("https://sync.example.com:443", "https://sync.example.com"),
        ("sync.example.com:8443", "https://sync.example.com:8443"),
        ("http://localhost:8080", "http://localhost:8080"),
        ("http://127.0.0.1:8080", "http://127.0.0.1:8080"),
        ("http://[::1]:8080", "http://[::1]:8080"),
    ] {
        assert_eq!(address::parse(typed).expect(typed), address);
    }
    for typed in [
        "",
        "   ",
        "not an address",
        "http://sync.example.com",
        "http://192.168.1.10:8080",
        "http://127.0.0.1.example.com",
        "http://localhost.example.com",
        "http://localhost@example.com",
        "ftp://sync.example.com",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://mira:secret@sync.example.com",
        "https://sync.example.com/path",
        "https://sync.example.com/?a=b",
        "https://sync.example.com/#a",
    ] {
        let error = address::parse(typed).expect_err(typed);
        assert_eq!(error.code, "sync.address", "{typed}");
    }
}

#[test]
fn each_wrong_server_has_its_own_code() {
    let (good, _told) = fake(|_, own| ok(&discovery(own).to_string()));
    let info = block_on(address::check(&good)).expect("a server");
    assert_eq!((info.address, info.name.as_str()), (good, "Mira's server"));

    let (website, _told) = fake(|_, _| ok("<html>Welcome</html>"));
    assert_eq!(code_of(&website), "sync.not_a_sync_server");
    let (missing, _told) =
        fake(|_, _| "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".into());
    assert_eq!(code_of(&missing), "sync.not_a_sync_server");
    let (proxy, _told) =
        fake(|_, _| "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n".into());
    assert_eq!(code_of(&proxy), "sync.no_answer");
    let (other, _told) = fake(|_, own| {
        let mut answer = discovery(own);
        answer["protocol"] = "somebody.else".into();
        ok(&answer.to_string())
    });
    assert_eq!(code_of(&other), "sync.not_a_sync_server");
    let (newer, _told) = fake(|_, own| {
        let mut answer = discovery(own);
        answer["versions"] = serde_json::json!([2, 3]);
        ok(&answer.to_string())
    });
    let error = block_on(address::check(&newer)).expect_err("too new");
    assert_eq!(error.code, "sync.other_version");
    assert!(error.message.contains("1.2.3") && error.message.contains(env!("CARGO_PKG_VERSION")));
    // Another server passes itself off as this one, or the person who runs it
    // set the wrong address.
    let (wrong, _told) = fake(|_, _| ok(&discovery("https://sync.example.com").to_string()));
    assert_eq!(code_of(&wrong), "sync.other_address");
    let nobody = TcpListener::bind("127.0.0.1:0").expect("port");
    let address = format!("http://{}", nobody.local_addr().expect("address"));
    drop(nobody);
    assert_eq!(code_of(&address), "sync.no_answer");
}

#[test]
fn a_certificate_that_the_system_does_not_know_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let identity = nf_remote_server::TlsIdentity::load_or_generate(dir.path(), &[]).expect("tls");
    let config = identity.server_config().expect("config");
    let acceptor = tokio_rustls::TlsAcceptor::from(config);
    let listener = block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).expect("port");
    let address = format!("https://{}", listener.local_addr().expect("address"));
    spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let _ = acceptor.accept(stream).await;
        }
    });
    assert_eq!(code_of(&address), "sync.certificate");
}

#[test]
fn a_redirect_never_takes_the_token_along() {
    let (elsewhere, told) = fake(|_, _| ok("{}"));
    let target = elsewhere.clone();
    let (server, _told) = fake(move |_, _| {
        format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {target}/v1/account\r\nContent-Length: 0\r\n\r\n")
    });
    assert_eq!(code_of(&server), "sync.not_a_sync_server");
    let http = Http::new(&server).expect("http").signed_in("very-secret");
    let failure = block_on(http.account()).expect_err("no answer");
    assert!(matches!(failure, Failure::Status { status: 307, .. }));
    assert!(told.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn a_huge_answer_stops_at_the_limit() {
    // Correct answers, so that only their size can be wrong.
    let with = |size: usize| {
        let (server, _told) = fake(move |_, own| {
            let mut body = discovery(own);
            body["joins"] = serde_json::json!([]);
            body["more"] = "0".repeat(size).into();
            // Without a length, so that only counting helps.
            format!("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{body}")
        });
        let http = Http::new(&server).expect("http").signed_in("token");
        let discovered = block_on(address::check(&server)).map_err(|error| error.code);
        let joins = block_on(http.joins());
        let envelope = block_on(http.old_document("key", "a", 1));
        (
            discovered.map(|_| ()),
            joins.map(|_| ()),
            envelope.map(|_| ()),
        )
    };
    let no_server = || Err("sync.not_a_sync_server".to_owned());
    let nonsense = || Err(Failure::Nonsense);
    assert_eq!(with(1000), (Ok(()), Ok(()), Ok(())));
    // The first answer can be 64 KiB, a document 1 MiB, a list 4 MiB.
    assert_eq!(with(100 << 10), (no_server(), Ok(()), Ok(())));
    assert_eq!(with(2 << 20), (no_server(), Ok(()), nonsense()));
    assert_eq!(with(5 << 20), (no_server(), nonsense(), nonsense()));
}

#[test]
fn ids_of_the_server_cannot_leave_their_address() {
    let (server, told) = fake(|_, _| {
        ok(r#"{"devices":[{"id":"../../token","signed_in_at":1,"last_seen_at":1,"this":false}]}"#)
    });
    let http = Http::new(&server).expect("http").signed_in("token");
    assert_eq!(block_on(http.devices()).expect("devices"), []);
    told.recv().expect("one request");
    for id in ["", "../account", "a/b", "a?b", "a%2fb", &"a".repeat(200)] {
        let result = block_on(http.sign_out(id, Duration::from_secs(5)));
        assert_eq!(result, Err(Failure::Nonsense), "{id}");
    }
    assert!(told.recv_timeout(Duration::from_millis(200)).is_err());
}

#[test]
fn a_sign_in_page_of_a_hotel_does_not_sign_out() {
    let page = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 5\r\n\r\nLogin";
    let (server, _told) = fake(move |_, _| page.to_owned());
    let http = Http::new(&server).expect("http").signed_in("token");
    assert!(!block_on(http.account()).expect_err("no").is_signed_out());
}

/// A listener that waits, the page of its sign-in, and the result.
fn listening() -> (String, String, mpsc::Receiver<Option<SignInEnd>>) {
    let address = "https://sync.example.com";
    let browser = Browser::new(Http::new(address).expect("http"));
    let browser = block_on(browser).expect("listener");
    let page = browser.page().expect("page");
    let (tell, told) = mpsc::channel();
    spawn(async move {
        let _ = tell.send(browser.code().await.err());
    });
    let here = query(&page, "redirect_uri").expect("address");
    let state = query(&page, "state").expect("state");
    (here, state, told)
}

const SHORT: Duration = Duration::from_millis(300);
const LONG: Duration = Duration::from_secs(10);

#[test]
fn only_the_right_state_reaches_the_sign_in() {
    let (here, state, told) = listening();
    let issuer = "iss=https%3A%2F%2Fsync.example.com";
    let wrong = "A".repeat(state.len());
    for query in [
        String::new(),
        "favicon.ico".into(),
        format!("?code=stolen&{issuer}"),
        format!("?code=stolen&state={wrong}&{issuer}"),
        format!("?error=access_denied&state={wrong}&{issuer}"),
        format!("?code=stolen&state={}&{issuer}", &state[1..]),
        format!("?code=stolen&state={state}&state={state}&{issuer}"),
        format!("other?code=stolen&state={state}&{issuer}"),
    ] {
        let answer = get(&format!("{here}{query}"));
        assert_eq!(answer.status(), 404, "{query}");
    }
    let post = browser().post(format!("{here}?code=stolen&state={state}&{issuer}"));
    assert_eq!(block_on(post.send()).expect("answer").status(), 404);
    assert!(told.recv_timeout(SHORT).is_err(), "it still waits");

    let answer = get(&format!("{here}?code=right&state={state}&{issuer}"));
    assert_eq!(location(&answer), "https://sync.example.com/signed-in");
    assert_eq!(answer.headers()["cache-control"], "no-store");
    assert_eq!(answer.headers()["referrer-policy"], "no-referrer");
    assert_eq!(told.recv_timeout(LONG).expect("a code"), None);
    // One answer, and then nothing listens.
    let address = here.trim_start_matches("http://").trim_end_matches('/');
    wait_until("the listener ends", || TcpStream::connect(address).is_err());
}

#[test]
fn a_code_of_another_server_ends_the_sign_in() {
    for issuer in [
        "",
        "&iss=https%3A%2F%2Fevil.example",
        "&iss=https%3A%2F%2Fsync.example.com%2F",
    ] {
        let (here, state, told) = listening();
        let answer = get(&format!("{here}?code=theirs&state={state}{issuer}"));
        assert_eq!(location(&answer), "https://sync.example.com/not-signed-in");
        let end = told.recv_timeout(LONG).expect("an end");
        assert_eq!(end, Some(SignInEnd::Failed), "{issuer}");
    }
}

#[test]
fn silent_and_endless_connections_do_not_block_the_browser() {
    let (here, state, told) = listening();
    let address = here.trim_start_matches("http://").trim_end_matches('/');
    let _silent: Vec<TcpStream> = (0..8)
        .map(|_| TcpStream::connect(address).expect("connect"))
        .collect();
    let mut endless = TcpStream::connect(address).expect("connect");
    let _ = endless.write_all(&vec![b'a'; 64 * 1024]);
    let started = Instant::now();
    get(&format!(
        "{here}?code=right&state={state}&iss=https%3A%2F%2Fsync.example.com"
    ));
    assert_eq!(told.recv_timeout(LONG).expect("a code"), None);
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn the_listener_is_not_on_the_network() {
    let (here, ..) = listening();
    assert!(here.starts_with("http://127.0.0.1:"));
    let port: u16 = here
        .trim_end_matches('/')
        .rsplit(':')
        .next()
        .expect("port")
        .parse()
        .expect("port");
    // The address of this computer in its network, if it has one.
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").expect("socket");
    if socket.connect("192.0.2.1:9").is_ok() {
        let own = socket.local_addr().expect("address").ip();
        if !own.is_loopback() {
            assert!(TcpStream::connect_timeout(&(own, port).into(), SHORT).is_err());
        }
    }
}

#[test]
fn a_code_that_is_used_a_second_time_ends_the_sign_in() {
    let server = Server::start();
    server.account("mira");
    let mac = Computer::new("MacBook Air");
    block_on(mac.control.sign_in(&server.address)).expect("sign in");
    let page = mac.page();
    let back = server.approve(&page, "mira");
    get(&back);
    mac.wait("it is on", |state| {
        matches!(state.phase, SyncPhase::On { .. })
    });
    // Somebody read the address of the browser. Without the verifier the code
    // is worth nothing, and trying it ends the sign-in on the safe side.
    let form = [
        ("grant_type", "authorization_code"),
        ("client_id", "neutrafi-desktop"),
        ("code", &query(&back, "code").expect("code")),
        (
            "redirect_uri",
            &query(&page, "redirect_uri").expect("address"),
        ),
        ("code_verifier", &"a".repeat(43)),
    ];
    let answer = server.submit(&format!("{}/token", server.address), &form);
    assert_eq!(answer.status(), 400);
    assert_eq!(mac.sync(), SyncStatus::SignedOut);
}

/// The new computer's side and the other one's, with the server in between.
fn requests(server: &Server) -> (Http, Http) {
    let http = |computer: &Computer| {
        let account = Folder::new(computer.dir.path()).account().expect("account");
        Http::new(&server.address)
            .expect("http")
            .signed_in(&account.token)
    };
    server.account("mira");
    let (mac, pc) = (Computer::new("MacBook Air"), Computer::new("Studio PC"));
    mac.sign_in(server, "mira");
    pc.sign_in(server, "mira");
    (http(&mac), http(&pc))
}

fn introduction() -> Introduction {
    Introduction {
        name: "Studio PC".into(),
        system: "linux".into(),
    }
}

#[test]
fn a_changed_reveal_shows_no_number_and_ends_the_request() {
    let server = Server::start();
    let (mac, pc) = requests(&server);
    let mut new = Asking::new(&pc, introduction()).expect("ask");
    let mut other = Asked::default();
    let look = |other: &mut Asked| other.look(&mac, &block_on(mac.joins()).expect("joins"));
    look(&mut other).expect("look");
    let id = match &other.show()[..] {
        [JoinRequest::Asked { id, .. }] => id.clone(),
        shown => panic!("{shown:?}"),
    };
    other.look_at(&mac, &id).expect("answer");
    let joins = block_on(pc.joins()).expect("joins");
    new.look(&pc, &joins, || panic!("no key yet"))
        .expect("look");
    let JoinHere::Compare { .. } = new.show() else {
        panic!("a number: {:?}", new.show());
    };
    // The server puts in its own random value, to choose the number.
    let database = server.database();
    let reveal: String = database
        .query_row("SELECT reveal FROM joins", [], |row| row.get(0))
        .expect("reveal");
    let first = if reveal.starts_with('A') { "B" } else { "A" };
    let changed = format!("{first}{}", &reveal[1..]);
    let update = "UPDATE joins SET reveal = ?1";
    database.execute(update, [&changed]).expect("update");
    look(&mut other).expect("look");
    assert_eq!(other.show(), []);
    // The new computer sees that it is over, or that its message was changed.
    let joins = block_on(pc.joins()).expect("joins");
    new.look(&pc, &joins, || panic!("no key")).expect("look");
    assert!(matches!(new.show(), JoinHere::Ended { .. }));
}

#[test]
fn a_server_that_answers_itself_gets_no_yes_and_no_key() {
    let server = Server::start();
    let (mac, pc) = requests(&server);
    let mut new = Asking::new(&pc, introduction()).expect("ask");
    let mut other = Asked::default();
    let look = |other: &mut Asked| other.look(&mac, &block_on(mac.joins()).expect("joins"));
    look(&mut other).expect("look");
    let [JoinRequest::Asked { id, .. }] = &other.show()[..] else {
        panic!("one request");
    };
    other.look_at(&mac, id).expect("answer");
    // The server replaces the answer with one of its own.
    let request = block_on(pc.joins()).expect("joins")[0].request.clone();
    let (between, answer) = OtherComputer::answer(&request).expect("answer");
    let database = server.database();
    let update = "UPDATE joins SET answer = ?1";
    database.execute(update, [&answer]).expect("update");
    let joins = block_on(pc.joins()).expect("joins");
    new.look(&pc, &joins, || panic!("no key yet"))
        .expect("look");
    let JoinHere::Compare { number, .. } = new.show() else {
        panic!("a number");
    };
    // The server knows the number, but the other computer shows none, so there
    // is nothing that the person could find to be the same.
    let reveal = block_on(pc.joins()).expect("joins")[0].reveal.clone();
    let between = between
        .take_reveal(&reveal.expect("reveal"))
        .expect("reveal");
    assert_eq!(between.number(), number);
    look(&mut other).expect("look");
    assert_eq!(other.show(), []);
    // A key of the server is refused even after a yes: it is not the one of
    // the account.
    let seed = nf_sync::keys::Seed::generate().expect("seed");
    let grant = between.person_said_yes(&seed).expect("grant");
    database
        .execute("UPDATE joins SET granted = ?1", [&grant])
        .expect("update");
    new.answer(&pc, true);
    let joins = block_on(pc.joins()).expect("joins");
    let key_id = || Ok(block_on(pc.account()).expect("account").key_id);
    assert!(new.look(&pc, &joins, key_id).expect("look").is_none());
    assert!(matches!(
        new.show(),
        JoinHere::Ended {
            reason: JoinEnd::NotTheSame
        }
    ));
}

#[test]
fn nobody_can_confirm_a_number_that_was_not_shown() {
    let server = Server::start();
    let (mac, pc) = requests(&server);
    let mut new = Asking::new(&pc, introduction()).expect("ask");
    new.answer(&pc, true);
    assert!(matches!(new.show(), JoinHere::Waiting { .. }));
    let mut other = Asked::default();
    other
        .look(&mac, &block_on(mac.joins()).expect("joins"))
        .expect("look");
    let [JoinRequest::Asked { id, .. }] = &other.show()[..] else {
        panic!("one request");
    };
    let seed = nf_sync::keys::Seed::generate().expect("seed");
    assert!(other.answer(&mac, id, true, &seed).is_err());
    assert_eq!(block_on(mac.joins()).expect("joins")[0].grant, None);
}
