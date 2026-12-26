//! The order and the sides of a join request.

mod common;

use common::{message, read, refused, Computer, Server};
use nf_sync::wire::{ErrorCode, JoinCreated, Joins};
use reqwest::{Method, StatusCode};
use serde_json::json;

async fn ask(computer: &Computer) -> String {
    let body = json!({ "request": message(1, 64) });
    let answer = computer.send_json(Method::POST, "/v1/joins", body).await;
    assert_eq!(answer.status(), StatusCode::OK);
    read::<JoinCreated>(answer).await.id
}

async fn step(computer: &Computer, id: &str, step: &str) -> reqwest::Response {
    let body = json!({ "message": message(2, 64) });
    computer
        .send_json(Method::PUT, &format!("/v1/joins/{id}/{step}"), body)
        .await
}

#[tokio::test]
async fn messages_come_once_in_order_and_from_the_right_side() {
    let server = Server::start().await;
    let old = server.ready("mira").await;
    let other = server.computer("mira").await;
    let new = server.computer("mira").await;
    let id = ask(&new).await;
    let steps = [
        (&new, "answer", false),
        (&old, "reveal", false),
        (&new, "reveal", false),
        (&old, "grant", false),
        (&old, "answer", true),
        // The first answer wins.
        (&other, "answer", false),
        (&old, "answer", false),
        (&old, "grant", false),
        (&old, "reveal", false),
        (&new, "reveal", true),
        (&new, "reveal", false),
        (&new, "grant", false),
        (&old, "grant", true),
        (&old, "grant", false),
    ];
    for (number, (computer, name, works)) in steps.into_iter().enumerate() {
        let answer = step(computer, &id, name).await;
        if works {
            assert_eq!(answer.status(), StatusCode::NO_CONTENT, "{number} {name}");
        } else {
            refused(answer, StatusCode::CONFLICT, ErrorCode::JoinState).await;
        }
    }
    let answer = step(&old, &id, "request").await;
    refused(answer, StatusCode::NOT_FOUND, ErrorCode::NotFound).await;
}

#[tokio::test]
async fn a_request_ends_when_it_is_replaced_too_old_or_its_computer_leaves() {
    let server = Server::start().await;
    let old = server.ready("mira").await;
    let new = server.computer("mira").await;
    let first = ask(&new).await;
    let second = ask(&new).await;
    let answer = step(&old, &first, "answer").await;
    refused(answer, StatusCode::NOT_FOUND, ErrorCode::NotFound).await;
    let Joins { joins } = old.get("/v1/joins").await;
    assert_eq!(joins.len(), 1);
    assert_eq!(
        (joins[0].id.as_str(), joins[0].mine),
        (second.as_str(), false)
    );
    assert_eq!(joins[0].device_id, new.signed_in.device_id);

    let sql = "UPDATE joins SET expires_at = expires_at - 10 * 60 * 1000";
    assert_eq!(server.database().execute(sql, []).expect("change"), 1);
    let answer = step(&old, &second, "answer").await;
    refused(answer, StatusCode::NOT_FOUND, ErrorCode::NotFound).await;
    let Joins { joins } = old.get("/v1/joins").await;
    assert!(joins.is_empty());

    ask(&new).await;
    let path = format!("/v1/devices/{}", new.signed_in.device_id);
    assert_eq!(
        new.send(Method::DELETE, &path).await.status(),
        StatusCode::NO_CONTENT
    );
    let Joins { joins } = old.get("/v1/joins").await;
    assert!(joins.is_empty());
}

#[tokio::test]
async fn a_message_is_short_base64url() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    for request in ["", "a+b/", "YQ==", "a b", &"a".repeat(4097)] {
        let answer = computer
            .send_json(Method::POST, "/v1/joins", json!({ "request": request }))
            .await;
        refused(answer, StatusCode::BAD_REQUEST, ErrorCode::Invalid).await;
    }
}
