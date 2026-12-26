//! Sign-in with an OpenID provider, against a small one that runs here.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{digest, SHA256};
use axum::extract::{Form, State};
use axum::http::{header, HeaderMap, StatusCode as Status};
use axum::response::{IntoResponse, Response as Answer};
use axum::routing::{get, post};
use axum::Router;
use base64::prelude::{Engine, BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD};
use common::*;
use nf_sync::wire::{Account, Discovery};
use reqwest::{Response, StatusCode, Url};
use serde_json::{json, Value};

#[derive(Default)]
struct Provider {
    address: String,
    /// What the ID token says instead of the right claims.
    lies: Value,
    /// What the provider remembers for each code.
    codes: HashMap<String, (HashMap<String, String>, String)>,
}

type Shared = Arc<Mutex<Provider>>;

async fn start_provider() -> Shared {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("port");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    let shared = Shared::default();
    shared.lock().expect("lock").address = address;
    let router = Router::new()
        .route("/.well-known/openid-configuration", get(configuration))
        .route("/token", post(token))
        .with_state(shared.clone());
    tokio::spawn(async { axum::serve(listener, router).await });
    shared
}

async fn configuration(State(shared): State<Shared>) -> Answer {
    let address = shared.lock().expect("lock").address.clone();
    let body = json!({
        "issuer": address,
        "authorization_endpoint": format!("{address}/authorize?tenant=1"),
        "token_endpoint": format!("{address}/token"),
    });
    (
        [(header::CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

async fn token(
    State(shared): State<Shared>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Answer {
    let mut provider = shared.lock().expect("lock");
    let refuse = |why: &str| (Status::BAD_REQUEST, json!({ "error": why }).to_string());
    let basic = format!("Basic {}", BASE64_STANDARD.encode("neutrafi:s%3Acret%2B"));
    if headers
        .get(header::AUTHORIZATION)
        .is_none_or(|given| *given != *basic)
    {
        return refuse("invalid_client").into_response();
    }
    let Some((asked, subject)) = provider.codes.remove(&form["code"]) else {
        return refuse("invalid_grant").into_response();
    };
    let hash = digest(&SHA256, form["code_verifier"].as_bytes());
    let proof = BASE64_URL_SAFE_NO_PAD.encode(hash.as_ref());
    if proof != asked["code_challenge"] || form["redirect_uri"] != asked["redirect_uri"] {
        return refuse("invalid_grant").into_response();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("time")
        .as_secs();
    let mut claims = json!({
        "iss": provider.address, "sub": subject, "aud": "neutrafi",
        "iat": now, "exp": now + 300, "nonce": asked["nonce"],
        "email": "mira@example.com",
    });
    if let Some(lies) = provider.lies.as_object() {
        for (name, value) in lies {
            claims[name] = value.clone();
        }
    }
    let token = format!(
        "e30.{}.c2ln",
        BASE64_URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    json!({ "access_token": "x", "token_type": "Bearer", "id_token": token })
        .to_string()
        .into_response()
}

async fn server_with(provider: &Shared, open: bool) -> Server {
    let issuer = provider.lock().expect("lock").address.clone();
    Server::with(|settings| {
        settings
            .with_provider(&issuer, "neutrafi", "s:cret+", Some("Google"), open)
            .expect("provider")
    })
    .await
}

/// Presses the button of the provider and returns the address behind it.
async fn press(server: &Server, path: &str, form: &[(&str, &str)]) -> Url {
    let mut form = form.to_vec();
    form.push(("with", "provider"));
    let page = server.submit(path, &form).await;
    assert_eq!(page.status(), StatusCode::OK);
    let html = page.text().await.expect("page");
    let (_, rest) = html
        .split_once("http-equiv=\"refresh\" content=\"0;url=")
        .expect("refresh");
    let address = rest.split_once('"').expect("end").0.replace("&amp;", "&");
    Url::parse(&address).expect("address")
}

/// The provider makes `code` for `subject`, who asked with these parameters.
fn remember(provider: &Shared, code: &str, asked: HashMap<String, String>, subject: &str) {
    let mut provider = provider.lock().expect("lock");
    let answer = (asked, subject.to_owned());
    provider.codes.insert(code.to_owned(), answer);
}

/// `subject` says yes at the provider, whose answer then goes to the server.
async fn say_yes(server: &Server, provider: &Shared, address: &Url, subject: &str) -> Response {
    let asked: HashMap<String, String> = address.query_pairs().into_owned().collect();
    let state = asked["state"].clone();
    let code = format!("code-{subject}-{state}");
    remember(provider, &code, asked, subject);
    server
        .get(&format!("/callback?state={state}&code={code}&scope=openid"))
        .await
}

async fn sign_in(server: &Server, provider: &Shared, subject: &str) -> Response {
    let address = press(server, &authorize_path(&[]), &[]).await;
    say_yes(server, provider, &address, subject).await
}

#[tokio::test]
async fn an_invite_and_the_provider_make_an_account() {
    let provider = start_provider().await;
    let server = server_with(&provider, false).await;
    let found: Discovery = read(server.get("/.well-known/neutrafi-sync").await).await;
    assert_eq!(found.sign_in, ["password", "Google"]);

    // Without an invite there is no account.
    let answer = sign_in(&server, &provider, "42").await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    let page = answer.text().await.expect("page");
    assert!(page.contains("Ask the owner of this server for an invite."));

    let link = server.invite("mira");
    let path = link.strip_prefix(&server.address).expect("own link");
    let address = press(&server, path, &[]).await;
    assert_eq!(query(&address, "scope").as_deref(), Some("openid"));
    assert_eq!(
        query(&address, "code_challenge_method").as_deref(),
        Some("S256")
    );
    assert_eq!(query(&address, "tenant").as_deref(), Some("1"));
    let page = say_yes(&server, &provider, &address, "42")
        .await
        .text()
        .await
        .expect("page");
    // Nothing has changed until the person says yes here.
    let sql = "SELECT COUNT(*) FROM accounts";
    let count = || -> i64 {
        server
            .database()
            .query_row(sql, [], |r| r.get(0))
            .expect("count")
    };
    assert_eq!(count(), 0);
    let ticket = hidden(&page, "ticket");
    let yes = [("ticket", ticket.as_str()), ("answer", "yes")];
    let page = server
        .submit("/confirm", &yes)
        .await
        .text()
        .await
        .expect("page");
    assert!(page.contains("Your account is ready"), "{page}");
    assert_eq!(count(), 1);

    let back = location(&sign_in(&server, &provider, "42").await);
    let code = query(&back, "code").expect("code");
    let token: Value = read(server.exchange(&code).await).await;
    let account = server.http.get(format!("{}/v1/account", server.address));
    let account = account.bearer_auth(token["access_token"].as_str().expect("token"));
    let account: Account = read(account.send().await.expect("answer")).await;
    assert_eq!(
        (account.sign_in.as_str(), account.account_name),
        ("Google", None)
    );

    // It has no password, and nothing of the person but the subject is stored.
    let answer = server.sign_in_form("mira", "").await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    let stored = std::fs::read(server.dir.path().join("neutrafi-sync.db-wal")).expect("file");
    assert!(!stored.windows(11).any(|part| part == b"example.com"));

    // One identity belongs to one account.
    let link = server.invite("tom");
    let path = link.strip_prefix(&server.address).expect("own link");
    let address = press(&server, path, &[]).await;
    let page = say_yes(&server, &provider, &address, "42")
        .await
        .text()
        .await
        .expect("page");
    let ticket = hidden(&page, "ticket");
    let yes = [("ticket", ticket.as_str()), ("answer", "yes")];
    assert_eq!(
        server.submit("/confirm", &yes).await.status(),
        StatusCode::CONFLICT
    );
    // The invite still works.
    assert_eq!(server.get(path).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn open_sign_up_makes_one_account_for_each_person() {
    let provider = start_provider().await;
    let server = server_with(&provider, true).await;
    for subject in ["1", "2", "1"] {
        let answer = sign_in(&server, &provider, subject).await;
        assert!(query(&location(&answer), "code").is_some());
    }
    let sql = "SELECT COUNT(*) FROM accounts";
    let count: i64 = server
        .database()
        .query_row(sql, [], |r| r.get(0))
        .expect("count");
    assert_eq!(count, 2);
}

#[tokio::test]
async fn a_no_at_the_provider_goes_back_to_the_app() {
    let provider = start_provider().await;
    let server = server_with(&provider, false).await;
    let address = press(&server, &authorize_path(&[]), &[]).await;
    let state = query(&address, "state").expect("state");
    let answer = server
        .get(&format!("/callback?state={state}&error=access_denied"))
        .await;
    let back = location(&answer);
    assert_eq!(query(&back, "error").as_deref(), Some("access_denied"));
    assert_eq!(query(&back, "state").as_deref(), Some("state-of-the-app"));
    assert_eq!(query(&back, "iss"), Some(server.address.clone()));
    let page = server
        .get("/not-signed-in")
        .await
        .text()
        .await
        .expect("page");
    assert!(page.contains("You did not sign in"));
    assert!(page.contains("Nothing changed. Go back to Neutrafi to try again."));
}

#[tokio::test]
async fn an_answer_of_the_provider_counts_once_and_only_for_its_sign_in() {
    let provider = start_provider().await;
    let server = server_with(&provider, true).await;
    let address = press(&server, &authorize_path(&[]), &[]).await;
    let state = query(&address, "state").expect("state");
    assert_eq!(
        server.get("/callback?state=x&code=y").await.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        server.get("/callback?code=y").await.status(),
        StatusCode::BAD_REQUEST
    );
    location(&say_yes(&server, &provider, &address, "42").await);
    let again = server.get(&format!("/callback?state={state}&code=y")).await;
    assert_eq!(again.status(), StatusCode::BAD_REQUEST);

    // A code of another sign-in fails at the provider, which knows the challenge.
    let mine = press(&server, &authorize_path(&[]), &[]).await;
    let theirs = press(&server, &authorize_path(&[]), &[]).await;
    let asked: HashMap<String, String> = theirs.query_pairs().into_owned().collect();
    remember(&provider, "stolen", asked, "42");
    let state = query(&mine, "state").expect("state");
    let answer = server
        .get(&format!("/callback?state={state}&code=stolen"))
        .await;
    assert_eq!(answer.status(), StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn a_wrong_id_token_signs_nobody_in() {
    let provider = start_provider().await;
    let server = server_with(&provider, true).await;
    for lies in [
        json!({ "iss": "https://evil.example" }),
        json!({ "aud": "another" }),
        json!({ "aud": ["neutrafi", "another"], "azp": "another" }),
        json!({ "exp": 1 }),
        json!({ "iat": 1 }),
        json!({ "nonce": "another" }),
    ] {
        provider.lock().expect("lock").lies = lies.clone();
        let answer = sign_in(&server, &provider, "42").await;
        assert_eq!(answer.status(), StatusCode::BAD_GATEWAY, "{lies}");
    }
    let sql = "SELECT COUNT(*) FROM accounts";
    let count: i64 = server
        .database()
        .query_row(sql, [], |r| r.get(0))
        .expect("count");
    assert_eq!(count, 0);
}

#[tokio::test]
async fn an_address_that_somebody_sends_does_not_connect_their_terminal() {
    let provider = start_provider().await;
    let server = server_with(&provider, true).await;
    let form = [("client_id", "neutrafi-desktop")];
    let start: Value = read(
        server
            .submit_from(None, "/device_authorization", &form)
            .await,
    )
    .await;
    // An attacker enters the code of their own terminal and sends the address
    // at the provider to Mira, who is signed in there and only opens it.
    let code = start["user_code"].as_str().expect("code");
    let address = press(&server, "/connect", &[("code", code)]).await;
    let page = say_yes(&server, &provider, &address, "mira").await;
    let html = page.text().await.expect("page");
    assert!(html.contains("Go on only if you started this yourself a moment ago."));
    assert!(html.contains(code));
    let poll = [
        ("grant_type", DEVICE_CODE_GRANT),
        ("client_id", "neutrafi-desktop"),
        ("device_code", start["device_code"].as_str().expect("code")),
    ];
    oauth_error(server.token(&poll).await, "authorization_pending").await;
}

#[tokio::test]
async fn a_provider_that_is_away_or_calls_itself_differently_is_an_error_page() {
    let provider = start_provider().await;
    let issuer = provider.lock().expect("lock").address.clone();
    for wrong in ["http://127.0.0.1:1", &format!("{issuer}/")] {
        let server = Server::with(|settings| {
            settings
                .with_provider(wrong, "neutrafi", "s", None, false)
                .expect("provider")
        })
        .await;
        let form = [("with", "provider")];
        let answer = server.submit(&authorize_path(&[]), &form).await;
        assert_eq!(answer.status(), StatusCode::BAD_GATEWAY, "{wrong}");
    }
}
