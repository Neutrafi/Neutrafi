//! Attacks on signing in: SYNC.md section 4 and RFC 9700.

mod common;

use common::*;
use nf_sync::wire::{Account, ErrorCode};
use reqwest::{header, Method, StatusCode};
use serde_json::Value;

const EVIL: &str = "https://evil.example";

#[tokio::test]
async fn a_changed_request_of_the_app_never_redirects() {
    let server = Server::start().await;
    server.account("mira").await;
    for change in [
        ("response_type", "token"),
        ("client_id", "another"),
        ("redirect_uri", "https://evil.example/"),
        ("redirect_uri", "http://127.0.0.1:49152/x"),
        ("redirect_uri", "http://127.0.0.1:49152@evil.example/"),
        ("redirect_uri", "http://localhost:49152/"),
        ("redirect_uri", ""),
        ("state", ""),
        ("code_challenge", ""),
        ("code_challenge", "short"),
        ("code_challenge_method", "plain"),
        ("code_challenge_method", ""),
    ] {
        let path = authorize_path(&[change]);
        let form = [("name", "mira"), ("password", PASSWORD)];
        for answer in [server.get(&path).await, server.submit(&path, &form).await] {
            assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{change:?}");
            assert_eq!(answer.headers().get(header::LOCATION), None);
        }
    }
    // A second value for one parameter.
    let twice = "redirect_uri=https%3A%2F%2Fevil.example%2F";
    let path = format!("{}&{twice}", authorize_path(&[]));
    assert_eq!(server.get(&path).await.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_form_of_another_site_does_nothing() {
    let server = Server::start().await;
    server.account("mira").await;
    let link = server.invite("tom");
    let invite = link.strip_prefix(&server.address).expect("own link");
    let authorize = authorize_path(&[]);
    let form = [
        ("name", "mira"),
        ("password", PASSWORD),
        ("code", "K7QM-2XPD"),
    ];
    let near = format!("{}.evil.example", server.address);
    for origin in [None, Some("null"), Some(EVIL), Some(near.as_str())] {
        for path in [&authorize, "/connect", "/confirm", invite] {
            let answer = server.submit_from(origin, path, &form).await;
            assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{origin:?} {path}");
            let page = answer.text().await.expect("page");
            assert!(page.contains("did not come from this server"), "{path}");
        }
    }
}

#[tokio::test]
async fn a_code_works_once_and_a_second_use_ends_its_token() {
    let server = Server::start().await;
    server.account("mira").await;
    let other = server.computer("mira").await;
    let code = server.code("mira").await;
    let answer = server.exchange(&code).await;
    assert_eq!(answer.headers()[header::CACHE_CONTROL], "no-store");
    let token: Value = read(answer).await;
    let ask = || async {
        let request = server.http.get(format!("{}/v1/account", server.address));
        let request = request.bearer_auth(token["access_token"].as_str().expect("token"));
        request.send().await.expect("answer").status()
    };
    assert_eq!(ask().await, StatusCode::OK);
    oauth_error(server.exchange(&code).await, "invalid_grant").await;
    assert_eq!(ask().await, StatusCode::UNAUTHORIZED);
    let _: Account = other.get("/v1/account").await;
}

#[tokio::test]
async fn a_code_that_is_used_twice_at_once_leaves_no_token() {
    let server = Server::start().await;
    server.account("mira").await;
    for _ in 0..10 {
        let code = server.code("mira").await;
        let (one, two) = tokio::join!(server.exchange(&code), server.exchange(&code));
        let worked = [one.status(), two.status()]
            .iter()
            .filter(|s| s.is_success())
            .count();
        assert_eq!(worked, 1);
        let sql = "SELECT COUNT(*) FROM devices";
        let count: i64 = server
            .database()
            .query_row(sql, [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 0);
    }
}

#[tokio::test]
async fn a_stolen_code_is_worth_nothing_without_the_verifier() {
    let server = Server::start().await;
    server.account("mira").await;
    let exchange = |change: (&'static str, &'static str)| {
        let server = &server;
        async move {
            let code = server.code("mira").await;
            let mut form = vec![
                ("grant_type", "authorization_code"),
                ("client_id", "neutrafi-desktop"),
                ("code", code.as_str()),
                ("redirect_uri", APP),
                ("code_verifier", VERIFIER),
            ];
            form.retain(|(name, _)| *name != change.0);
            if !change.1.is_empty() {
                form.push(change);
            }
            server.token(&form).await
        }
    };
    let long: &'static str = "a".repeat(129).leak();
    for verifier in [CHALLENGE, "short", long] {
        oauth_error(exchange(("code_verifier", verifier)).await, "invalid_grant").await;
    }
    oauth_error(exchange(("code_verifier", "")).await, "invalid_request").await;
    let other_port = "http://127.0.0.1:49153/";
    oauth_error(
        exchange(("redirect_uri", other_port)).await,
        "invalid_grant",
    )
    .await;
    oauth_error(exchange(("client_id", "another")).await, "invalid_client").await;
    oauth_error(
        exchange(("grant_type", "password")).await,
        "unsupported_grant_type",
    )
    .await;
    let count: i64 = server
        .database()
        .query_row("SELECT COUNT(*) FROM devices", [], |row| row.get(0))
        .expect("count");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn five_wrong_passwords_close_a_name_for_a_minute() {
    let server = Server::start().await;
    server.account("mira").await;
    server.account("tom").await;
    // All at the same moment, and with another way to write the name.
    let names = [
        "mira", "Mira", " mira", "MIRA", "mira ", "mira", "mira", "mira",
    ];
    let attempts = names.map(|name| server.sign_in_form(name, "wrong horse battery"));
    let mut statuses = Vec::new();
    for attempt in attempts {
        statuses.push(attempt);
    }
    let [a, b, c, d, e, f, g, h] = <[_; 8]>::try_from(statuses).ok().expect("eight");
    let answers = tokio::join!(a, b, c, d, e, f, g, h);
    let answers = [
        answers.0, answers.1, answers.2, answers.3, answers.4, answers.5, answers.6, answers.7,
    ];
    let wrong = answers
        .iter()
        .filter(|a| a.status() == StatusCode::FORBIDDEN)
        .count();
    let closed = answers
        .iter()
        .filter(|a| a.status() == StatusCode::TOO_MANY_REQUESTS)
        .count();
    assert_eq!((wrong, closed), (5, 3));
    let answer = server.sign_in_form("mira", PASSWORD).await;
    assert_eq!(answer.status(), StatusCode::TOO_MANY_REQUESTS);
    let page = answer.text().await.expect("page");
    assert!(page.contains("Wait one minute, then try again."));
    // The other page counts as well, the other person does not.
    let form = [
        ("code", "K7QM-2XPD"),
        ("name", "mira"),
        ("password", PASSWORD),
    ];
    let answer = server.submit("/connect", &form).await;
    assert_eq!(answer.status(), StatusCode::TOO_MANY_REQUESTS);
    // Right passwords do not count.
    for _ in 0..7 {
        server.code("tom").await;
    }
}

#[tokio::test]
async fn nobody_learns_whether_a_name_exists() {
    let server = Server::start().await;
    server.account("mira").await;
    let mut pages = Vec::new();
    for name in ["mira", "nobody"] {
        for _ in 0..6 {
            let started = std::time::Instant::now();
            let answer = server.sign_in_form(name, "wrong horse battery").await;
            let (status, time) = (answer.status(), started.elapsed());
            if status == StatusCode::FORBIDDEN {
                // A hash was made for the unknown name too.
                assert!(time.as_millis() >= 2, "{name} answered after {time:?}");
            }
            let page = answer.text().await.expect("page").replace(name, "NAME");
            let until = hidden(&page, "until");
            pages.push((name, status, page.replace(&until, "UNTIL")));
        }
    }
    let (known, unknown) = pages.split_at(6);
    for (one, other) in known.iter().zip(unknown) {
        assert_eq!((one.1, &one.2), (other.1, &other.2));
    }
}

#[tokio::test]
async fn an_invite_works_once_for_seven_days_and_keeps_the_data() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    computer.wrote(&doc(1), 1, "x").await;
    let old = server.invite("mira");
    let link = server.invite("mira");
    let gone = |link: String| {
        let server = &server;
        async move {
            let path = link
                .strip_prefix(&server.address)
                .expect("own link")
                .to_owned();
            let form = [("password", "another long password")];
            for answer in [server.get(&path).await, server.submit(&path, &form).await] {
                assert_eq!(answer.status(), StatusCode::NOT_FOUND);
                let page = answer.text().await.expect("page");
                assert!(page.contains("This link does not work any more"));
            }
        }
    };
    // A newer invite replaces the older one.
    gone(old).await;
    let path = link.strip_prefix(&server.address).expect("own link");
    let answer = server.submit(path, &[("password", "elevenchars")]).await;
    assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // A program that previews the link does not use it up. The name in the form
    // does not count.
    server.get(path).await;
    let form = [("name", "tom"), ("password", "another long password")];
    assert_eq!(server.submit(path, &form).await.status(), StatusCode::OK);
    gone(link).await;
    let answer = server.sign_in_form("mira", PASSWORD).await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    let answer = server.sign_in_form("mira", "another long password").await;
    assert_eq!(answer.status(), StatusCode::SEE_OTHER);
    let account: Account = computer.get("/v1/account").await;
    assert_eq!(account.documents, 1);

    let late = server.invite("tom");
    let sql = "UPDATE invites SET expires_at = expires_at - 7 * 24 * 60 * 60 * 1000";
    assert_eq!(server.database().execute(sql, []).expect("change"), 1);
    gone(late).await;
}

#[tokio::test]
async fn the_database_holds_no_secret() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    let link = server.invite("tom");
    let code = server.code("mira").await;
    let device: Value = read(server.token_start().await).await;
    let secrets = [
        PASSWORD,
        &computer.signed_in.access_token,
        link.rsplit('/').next().expect("token"),
        &code,
        device["device_code"].as_str().expect("code"),
    ];
    for name in ["neutrafi-sync.db", "neutrafi-sync.db-wal"] {
        let bytes = std::fs::read(server.dir.path().join(name)).expect("file");
        for secret in secrets {
            let found = bytes
                .windows(secret.len())
                .any(|part| part == secret.as_bytes());
            assert!(!found, "{name} holds {secret}");
        }
    }
}

impl Server {
    async fn token_start(&self) -> reqwest::Response {
        let form = [("client_id", "neutrafi-desktop")];
        self.submit_from(None, "/device_authorization", &form).await
    }

    async fn poll(&self, device_code: &str) -> reqwest::Response {
        self.token(&[
            ("grant_type", DEVICE_CODE_GRANT),
            ("client_id", "neutrafi-desktop"),
            ("device_code", device_code),
        ])
        .await
    }
}

#[tokio::test]
async fn a_terminal_connects_after_a_yes_in_the_browser() {
    let server = Server::start().await;
    server.account("mira").await;
    let start: Value = read(server.token_start().await).await;
    assert_eq!(
        start["verification_uri"],
        format!("{}/connect", server.address)
    );
    assert_eq!(
        (&start["expires_in"], &start["interval"]),
        (&600.into(), &5.into())
    );
    let device_code = start["device_code"].as_str().expect("code");
    let user_code = start["user_code"].as_str().expect("code").to_lowercase();
    oauth_error(server.poll(device_code).await, "authorization_pending").await;
    oauth_error(server.poll(device_code).await, "slow_down").await;

    // Without the password nobody learns whether a code is right.
    for code in [user_code.as_str(), "0000-0000"] {
        let form = [("code", code), ("name", "mira"), ("password", "wrong")];
        let answer = server.submit("/connect", &form).await;
        assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    }
    let form = [
        ("code", "0000-0000"),
        ("name", "mira"),
        ("password", PASSWORD),
    ];
    let answer = server.submit("/connect", &form).await;
    assert_eq!(answer.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // The password alone does not connect it: the page asks first.
    let ticket = server.ticket(&user_code).await;
    let sql = "SELECT COUNT(*) FROM devices";
    let count = || -> i64 {
        server
            .database()
            .query_row(sql, [], |r| r.get(0))
            .expect("count")
    };
    assert_eq!(count(), 0);
    let yes = [("ticket", ticket.as_str()), ("answer", "yes")];
    let page = server
        .submit("/confirm", &yes)
        .await
        .text()
        .await
        .expect("page");
    assert!(page.contains("The terminal is connected"));
    let again = server.submit("/confirm", &yes).await;
    assert_eq!(again.status(), StatusCode::BAD_REQUEST);
    // The terminal was told to wait ten seconds.
    tokio::time::sleep(std::time::Duration::from_millis(10_100)).await;
    let token: Value = read(server.poll(device_code).await).await;
    assert_eq!(token["token_type"], "Bearer");
    assert_eq!(count(), 1);
    oauth_error(server.poll(device_code).await, "expired_token").await;
}

impl Server {
    async fn ticket(&self, user_code: &str) -> String {
        let form = [
            ("code", user_code),
            ("name", "mira"),
            ("password", PASSWORD),
        ];
        let page = self
            .submit("/connect", &form)
            .await
            .text()
            .await
            .expect("page");
        assert!(page.contains("Go on only if you started this yourself a moment ago."));
        hidden(&page, "ticket")
    }
}

#[tokio::test]
async fn a_terminal_that_nobody_wants_gets_a_no() {
    let server = Server::start().await;
    server.account("mira").await;
    let start: Value = read(server.token_start().await).await;
    let ticket = server
        .ticket(start["user_code"].as_str().expect("code"))
        .await;
    let no = [("ticket", ticket.as_str()), ("answer", "no")];
    assert_eq!(
        server.submit("/confirm", &no).await.status(),
        StatusCode::OK
    );
    let device_code = start["device_code"].as_str().expect("code");
    oauth_error(server.poll(device_code).await, "access_denied").await;
}

#[tokio::test]
async fn an_account_has_only_so_many_computers() {
    let server = Server::with(|mut settings| {
        settings.max_computers = 1;
        settings
    })
    .await;
    server.account("mira").await;
    let (one, two) = (server.code("mira").await, server.code("mira").await);
    assert_eq!(server.exchange(&one).await.status(), StatusCode::OK);
    oauth_error(server.exchange(&two).await, "access_denied").await;
    let answer = server.sign_in_form("mira", PASSWORD).await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    assert!(answer
        .text()
        .await
        .expect("page")
        .contains("Too many computers"));
}

#[tokio::test]
async fn pages_run_no_script_and_show_text_as_text() {
    let server = Server::start().await;
    let evil = "\"><script>alert(1)</script>";
    let mut pages = vec![
        server
            .get(&authorize_path(&[("state", "\"><script>")]))
            .await,
        server.sign_in_form(evil, "x").await,
        server
            .submit("/connect", &[("code", evil), ("name", evil)])
            .await,
        server.get("/invite/%22%3E%3Cscript%3E").await,
        server.get("/%22%3E%3Cscript%3E").await,
    ];
    for page in pages.drain(..) {
        let headers = page.headers().clone();
        let policy = headers[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .expect("text");
        assert!(
            policy.starts_with("default-src 'none'; style-src 'self';"),
            "{policy}"
        );
        assert!(policy.contains("frame-ancestors 'none'"), "{policy}");
        assert_eq!(headers[header::REFERRER_POLICY], "same-origin");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(headers.get(header::SET_COOKIE), None);
        let html = page.text().await.expect("page");
        assert!(!html.contains("<script"), "{html}");
    }
    // Chrome applies `form-action` to the redirect after the form.
    let page = server.get(&authorize_path(&[])).await;
    let policy = page.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .expect("text");
    assert!(
        policy.ends_with("form-action 'self' http://127.0.0.1:49152"),
        "{policy}"
    );
}

#[tokio::test]
async fn links_do_not_follow_the_headers_of_a_request() {
    let server = Server::start().await;
    server.account("mira").await;
    let form = [("name", "mira"), ("password", PASSWORD)];
    let answer = server
        .http
        .post(format!("{}{}", server.address, authorize_path(&[])))
        .header(header::ORIGIN, &server.address)
        .header(header::HOST, "evil.example")
        .header("x-forwarded-host", "evil.example")
        .header("forwarded", "host=evil.example")
        .form(&form)
        .send()
        .await
        .expect("answer");
    assert_eq!(
        query(&location(&answer), "iss"),
        Some(server.address.clone())
    );
    let request = server.http.request(
        Method::POST,
        format!("{}/device_authorization", server.address),
    );
    let request = request.header(header::HOST, "evil.example");
    let start: Value = read(
        request
            .form(&[("client_id", "neutrafi-desktop")])
            .send()
            .await
            .expect("answer"),
    )
    .await;
    assert_eq!(
        start["verification_uri"],
        format!("{}/connect", server.address)
    );
}

#[tokio::test]
async fn a_request_without_a_working_token_is_signed_out() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    let url = format!("{}/v1/account", server.address);
    let token = &computer.signed_in.access_token;
    for value in [
        String::new(),
        "Bearer".to_owned(),
        "Bearer ".to_owned(),
        format!("Basic {token}"),
        format!("Bearer {}", &token[1..]),
        format!("Bearer {}", token.to_uppercase()),
    ] {
        let request = server.http.get(&url).header(header::AUTHORIZATION, &value);
        let answer = request.send().await.expect("answer");
        refused(answer, StatusCode::UNAUTHORIZED, ErrorCode::SignedOut).await;
    }
    let answer = server.http.get(&url).send().await.expect("answer");
    refused(answer, StatusCode::UNAUTHORIZED, ErrorCode::SignedOut).await;
}
