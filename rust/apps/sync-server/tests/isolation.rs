//! What a computer of one account can do to another account: nothing.

mod common;

use common::{
    doc, hidden, message, oauth_error, read, refused, Computer, Server, DEVICE_CODE_GRANT, KEY,
    PASSWORD,
};
use nf_sync::wire::{
    Account, Devices, Documents, ErrorCode, JoinCreated, Joins, KEY_HEADER, VERSION_HEADER,
};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};

/// Everything the owner of an account can see of it.
async fn state(owner: &Computer) -> Value {
    let account: Account = owner.get("/v1/account").await;
    let devices: Devices = owner.get("/v1/devices").await;
    let documents: Documents = owner.get("/v1/docs").await;
    let versions: Value = owner.get(&format!("/v1/docs/{}/versions", doc(1))).await;
    let joins: Joins = owner.get("/v1/joins").await;
    json!([account, devices, documents, versions, joins])
}

#[tokio::test]
async fn no_route_leads_to_another_account() {
    let server = Server::start().await;
    let mira = server.ready("mira").await;
    let minas = server.computer("mira").await;
    mira.wrote(&doc(1), 1, "secret").await;
    mira.wrote(&doc(1), 2, "secret 2").await;
    let body = json!({ "request": message(1, 64) });
    let answer = minas.send_json(Method::POST, "/v1/joins", body).await;
    let JoinCreated { id: join, .. } = read(answer).await;
    let before = state(&mira).await;

    // Tom uses the same key id, so that only the account keeps them apart.
    let tom = server.ready("tom").await;
    let device = mira.signed_in.device_id.clone();
    let not_found = StatusCode::NOT_FOUND;
    let ok = StatusCode::OK;
    let done = StatusCode::NO_CONTENT;
    let message = json!({ "message": message(9, 44) });
    let one = doc(1);
    let walk = [
        (Method::GET, "/v1/account", Value::Null, ok),
        (
            Method::PUT,
            "/v1/account/key",
            json!({ "key_id": KEY }),
            StatusCode::CONFLICT,
        ),
        (Method::GET, "/v1/devices", Value::Null, ok),
        (
            Method::DELETE,
            "/v1/devices/{device}",
            Value::Null,
            not_found,
        ),
        (Method::GET, "/v1/docs", Value::Null, ok),
        (Method::GET, "/v1/docs/{id}", Value::Null, not_found),
        (
            Method::GET,
            "/v1/docs/{id}/versions",
            Value::Null,
            not_found,
        ),
        (
            Method::GET,
            "/v1/docs/{id}/versions/{version}",
            Value::Null,
            not_found,
        ),
        // Version 3 would be the next one of Mira's document.
        (
            Method::PUT,
            "/v1/docs/{id}",
            json!("x"),
            StatusCode::CONFLICT,
        ),
        (Method::GET, "/v1/joins", Value::Null, ok),
        (
            Method::PUT,
            "/v1/joins/{join}/answer",
            message.clone(),
            not_found,
        ),
        (
            Method::PUT,
            "/v1/joins/{join}/reveal",
            message.clone(),
            not_found,
        ),
        (Method::PUT, "/v1/joins/{join}/grant", message, not_found),
        (Method::DELETE, "/v1/joins/{join}", Value::Null, not_found),
        (Method::POST, "/v1/joins", json!({ "request": "AAAA" }), ok),
        (
            Method::POST,
            "/v1/account/reset",
            json!({ "old_key_id": KEY, "key_id": KEY }),
            done,
        ),
        (Method::DELETE, "/v1/account", Value::Null, done),
    ];
    // A new route must be added to the walk.
    let routes = include_str!("../src/server.rs").matches("\"/v1/").count();
    let known = [
        "/v1/account",
        "/v1/account/key",
        "/v1/account/reset",
        "/v1/devices",
        "/v1/devices/{device}",
        "/v1/docs",
        "/v1/docs/{id}",
        "/v1/docs/{id}/versions",
        "/v1/docs/{id}/versions/{version}",
        "/v1/joins",
        "/v1/joins/{join}",
        "/v1/joins/{join}/answer",
    ];
    // One more is the prefix that the answer for unknown addresses looks at.
    assert_eq!(routes, known.len() + 1, "a route is missing in this test");
    assert!(known
        .iter()
        .all(|route| walk.iter().any(|step| step.1 == *route)));

    for (method, route, body, expected) in walk {
        let path = route
            .replace("{device}", &device)
            .replace("{id}", &one)
            .replace("{version}", "1")
            .replace("{join}", &join);
        // Without a token nothing answers at all.
        let bare = server
            .http
            .request(method.clone(), format!("{}{path}", server.address))
            .header(KEY_HEADER, KEY)
            .header(VERSION_HEADER, 3)
            .json(&body)
            .send()
            .await
            .expect("answer");
        refused(bare, StatusCode::UNAUTHORIZED, ErrorCode::SignedOut).await;
        let request = tom.request(method.clone(), &path).header(VERSION_HEADER, 3);
        let request = if body.is_null() {
            request
        } else {
            request.json(&body)
        };
        let answer = request.send().await.expect("answer");
        assert_eq!(answer.status(), expected, "{method} {route}");
        let text = answer.text().await.expect("text");
        for secret in ["secret", device.as_str(), join.as_str(), "mira"] {
            assert!(!text.contains(secret), "{method} {route} shows {secret}");
        }
        assert_eq!(state(&mira).await, before, "{method} {route}");
    }
}

/// Mira lets a terminal in and removes her account before it asks again. Tom's
/// account comes right after hers and must not be the one that it gets.
#[tokio::test]
async fn a_yes_for_a_removed_account_is_not_one_for_the_next_account() {
    let server = Server::start().await;
    let mira = server.ready("mira").await;
    let start = [("client_id", "neutrafi-desktop")];
    let start = server.submit_from(None, "/device_authorization", &start);
    let start: Value = read(start.await).await;
    let code = start["user_code"].as_str().expect("code");
    let form = [("code", code), ("name", "mira"), ("password", PASSWORD)];
    let page = server.submit("/connect", &form).await.text().await;
    let ticket = hidden(&page.expect("page"), "ticket");
    let yes = [("ticket", ticket.as_str()), ("answer", "yes")];
    assert_eq!(
        server.submit("/confirm", &yes).await.status(),
        StatusCode::OK
    );
    let removed = mira.send(Method::DELETE, "/v1/account").await;
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);

    let tom = server.ready("tom").await;
    let poll = [
        ("grant_type", DEVICE_CODE_GRANT),
        ("client_id", "neutrafi-desktop"),
        ("device_code", start["device_code"].as_str().expect("code")),
    ];
    oauth_error(server.token(&poll).await, "invalid_grant").await;
    let devices: Devices = tom.get("/v1/devices").await;
    assert_eq!(devices.devices.len(), 1);
}
