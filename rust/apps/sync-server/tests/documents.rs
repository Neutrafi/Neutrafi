//! Versions, limits and the key check of `/v1/docs`.

mod common;

use common::{doc, read, refused, Server, KEY};
use nf_sync::wire::{Account, Documents, ErrorCode, Versions, MAX_ENVELOPE_BYTES};
use reqwest::{header, Method, StatusCode};
use serde_json::json;

#[tokio::test]
async fn one_of_many_equal_writes_wins() {
    let server = Server::start().await;
    let first = server.ready("mira").await;
    let second = server.computer("mira").await;
    let id = doc(1);
    for version in 1..=10 {
        let writes = (0..8).map(|n| {
            let computer = if n % 2 == 0 { &first } else { &second };
            computer.write(&id, version, format!("{n}"))
        });
        let mut statuses = Vec::new();
        for answer in join_all(writes).await {
            statuses.push(answer.status());
        }
        let won = statuses.iter().filter(|s| **s == StatusCode::NO_CONTENT);
        let lost = statuses.iter().filter(|s| **s == StatusCode::CONFLICT);
        assert_eq!((won.count(), lost.count()), (1, 7), "version {version}");
    }
}

/// Polls all futures at the same time.
async fn join_all<F: std::future::Future>(futures: impl Iterator<Item = F>) -> Vec<F::Output> {
    let mut futures: Vec<_> = futures.map(|future| (Box::pin(future), None)).collect();
    std::future::poll_fn(|context| {
        let mut ready = true;
        for (future, output) in &mut futures {
            if output.is_none() {
                match future.as_mut().poll(context) {
                    std::task::Poll::Ready(value) => *output = Some(value),
                    std::task::Poll::Pending => ready = false,
                }
            }
        }
        if ready {
            std::task::Poll::Ready(())
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    futures
        .into_iter()
        .filter_map(|(_, output)| output)
        .collect()
}

#[tokio::test]
async fn a_version_must_be_the_next_one() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    for version in [0, 2, u64::MAX] {
        let answer = computer.write(&doc(1), version, "x").await;
        let error = refused(answer, StatusCode::CONFLICT, ErrorCode::Version).await;
        assert_eq!(error.error.current, Some(0), "{version}");
    }
    let request = computer.request(Method::PUT, &format!("/v1/docs/{}", doc(1)));
    let answer = request.body("x").send().await.expect("answer");
    refused(answer, StatusCode::BAD_REQUEST, ErrorCode::Invalid).await;
}

#[tokio::test]
async fn a_computer_with_an_old_key_reads_and_writes_nothing() {
    let server = Server::start().await;
    let first = server.ready("mira").await;
    first.wrote(&doc(1), 1, "x").await;
    let mut second = server.computer("mira").await;
    second.key = "f".repeat(32);
    let one = format!("/v1/docs/{}", doc(1));
    for path in [
        "/v1/docs",
        &one,
        &format!("{one}/versions"),
        &format!("{one}/versions/1"),
    ] {
        let answer = second.send(Method::GET, path).await;
        refused(answer, StatusCode::CONFLICT, ErrorCode::KeyChanged).await;
    }
    let answer = second.write(&doc(1), 2, "y").await;
    refused(answer, StatusCode::CONFLICT, ErrorCode::KeyChanged).await;
    for key in ["", "F0000000000000000000000000000000", "0"] {
        second.key = key.to_owned();
        let answer = second.send(Method::GET, "/v1/docs").await;
        refused(answer, StatusCode::BAD_REQUEST, ErrorCode::Invalid).await;
    }
    // A key can be claimed once.
    let body = json!({ "key_id": KEY });
    let answer = first.send_json(Method::PUT, "/v1/account/key", body).await;
    refused(answer, StatusCode::CONFLICT, ErrorCode::KeyChanged).await;
}

#[tokio::test]
async fn the_list_says_when_nothing_changed() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    computer.wrote(&doc(1), 1, "x").await;
    let answer = computer.send(Method::GET, "/v1/docs").await;
    let etag = answer.headers()[header::ETAG]
        .to_str()
        .expect("text")
        .to_owned();
    let ask = |tag: String| async {
        let request = computer.request(Method::GET, "/v1/docs");
        let request = request.header(header::IF_NONE_MATCH, tag);
        request.send().await.expect("answer").status()
    };
    assert_eq!(ask(etag.clone()).await, StatusCode::NOT_MODIFIED);
    assert_eq!(
        ask(format!("\"a\", W/{etag}")).await,
        StatusCode::NOT_MODIFIED
    );
    assert_eq!(ask("\"a\"".to_owned()).await, StatusCode::OK);
    computer.wrote(&doc(1), 2, "x").await;
    assert_eq!(ask(etag).await, StatusCode::OK);
}

#[tokio::test]
async fn an_envelope_has_at_most_one_mebibyte() {
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    computer
        .wrote(&doc(1), 1, vec![1; MAX_ENVELOPE_BYTES])
        .await;
    let answer = computer
        .write(&doc(2), 1, vec![1; MAX_ENVELOPE_BYTES + 1])
        .await;
    refused(answer, StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLarge).await;
    let answer = computer.write(&doc(2), 1, "").await;
    refused(answer, StatusCode::BAD_REQUEST, ErrorCode::Invalid).await;
    // Everything else is small.
    let body = json!({ "key_id": "0".repeat(20_000) });
    let answer = computer
        .send_json(Method::PUT, "/v1/account/key", body)
        .await;
    refused(answer, StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::TooLarge).await;
}

#[tokio::test]
async fn an_account_has_room_for_so_much_and_no_more() {
    let server = Server::with(|mut settings| {
        settings.max_bytes = 10;
        settings.max_documents = 2;
        settings
    })
    .await;
    let computer = server.ready("mira").await;
    computer.wrote(&doc(1), 1, "123456").await;
    let answer = computer.write(&doc(2), 1, "12345").await;
    refused(answer, StatusCode::INSUFFICIENT_STORAGE, ErrorCode::Full).await;
    // A replaced version does not count.
    computer.wrote(&doc(1), 2, "1234567890").await;
    computer.wrote(&doc(1), 3, "1").await;
    computer.wrote(&doc(2), 1, "1").await;
    let answer = computer.write(&doc(3), 1, "1").await;
    refused(answer, StatusCode::INSUFFICIENT_STORAGE, ErrorCode::Full).await;
    let account: Account = computer.get("/v1/account").await;
    assert_eq!((account.used_bytes, account.max_bytes), (2, 10));
    assert_eq!((account.documents, account.max_documents), (2, 2));
}

#[tokio::test]
async fn old_versions_go_first() {
    let server = Server::with(|mut settings| {
        settings.max_bytes = 100;
        settings
    })
    .await;
    let computer = server.ready("mira").await;
    let numbers = |list: Versions| list.versions.iter().map(|v| v.version).collect::<Vec<_>>();
    // Twenty for a document.
    for version in 1..=23 {
        computer.wrote(&doc(1), version, "1").await;
    }
    let path = format!("/v1/docs/{}/versions", doc(1));
    let kept = numbers(computer.get(&path).await);
    assert_eq!(kept, (3..=22).rev().collect::<Vec<_>>());
    // `max_bytes` for the account: 60 and 30 fit, and ten of the older ones.
    computer.wrote(&doc(2), 1, vec![2; 60]).await;
    computer.wrote(&doc(2), 2, vec![2; 30]).await;
    computer.wrote(&doc(2), 3, "2").await;
    assert_eq!(
        numbers(computer.get(&path).await),
        (13..=22).rev().collect::<Vec<_>>()
    );
    let path = format!("/v1/docs/{}/versions", doc(2));
    assert_eq!(numbers(computer.get(&path).await), [2, 1]);
    let missing = format!("/v1/docs/{}/versions", doc(3));
    let answer = computer.send(Method::GET, &missing).await;
    refused(answer, StatusCode::NOT_FOUND, ErrorCode::NotFound).await;
}

#[tokio::test]
async fn a_computer_that_asks_too_often_waits() {
    let server = Server::with(|mut settings| {
        settings.requests_per_minute = 3;
        settings
    })
    .await;
    let first = server.ready("mira").await;
    let second = server.computer("mira").await;
    for _ in 0..2 {
        let _: Documents = first.get("/v1/docs").await;
    }
    let answer = first.send(Method::GET, "/v1/docs").await;
    let wait = answer.headers()[header::RETRY_AFTER]
        .to_str()
        .expect("text");
    assert!((1..=60).contains(&wait.parse::<u32>().expect("seconds")));
    refused(answer, StatusCode::TOO_MANY_REQUESTS, ErrorCode::SlowDown).await;
    let _: Documents = second.get("/v1/docs").await;
}

#[tokio::test]
async fn the_running_server_removes_what_is_too_old() {
    const DAY: i64 = 24 * 60 * 60 * 1000;
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    let unused = server.computer("mira").await;
    let id = doc(1);
    for version in 1..=3 {
        computer.wrote(&id, version, "x").await;
    }
    let body = json!({ "request": common::message(1, 64) });
    computer.send_json(Method::POST, "/v1/joins", body).await;
    server.invite("tom");
    let database = server.database();
    let change = |sql: &str, days: i64| {
        let changed = database.execute(sql, [days * DAY]).expect("change");
        assert_eq!(changed, 1, "{sql}");
    };
    change(
        "UPDATE versions SET replaced_at = replaced_at - ?1 WHERE version = 1",
        31,
    );
    change(
        "UPDATE versions SET replaced_at = replaced_at - ?1 WHERE version = 2",
        29,
    );
    change("UPDATE joins SET expires_at = expires_at - ?1", 1);
    change("UPDATE invites SET expires_at = expires_at - ?1", 8);
    let sql = "UPDATE devices SET last_seen_at = last_seen_at - ?1 WHERE rowid = 2";
    change(sql, 401);
    // A token that was not used for too long does not even work before that.
    let answer = unused.send(Method::GET, "/v1/docs").await;
    refused(answer, StatusCode::UNAUTHORIZED, ErrorCode::SignedOut).await;
    drop(database);

    let server = Server::in_folder(server.stop().await, |settings| settings).await;
    let database = server.database();
    let count = |table: &str| -> i64 {
        let sql = format!("SELECT COUNT(*) FROM {table}");
        database
            .query_row(&sql, [], |row| row.get(0))
            .expect("count")
    };
    let expected = [
        ("versions", 1),
        ("joins", 0),
        ("invites", 0),
        ("devices", 1),
    ];
    for _ in 0..100 {
        if expected.iter().all(|(table, rows)| count(table) == *rows) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    for (table, rows) in expected {
        assert_eq!(count(table), rows, "{table}");
    }
    assert_eq!(count("documents"), 1);
}

#[tokio::test]
async fn the_health_check_and_the_pages_answer() {
    let server = Server::start().await;
    assert_eq!(server.get("/healthz").await.status(), StatusCode::OK);
    assert_eq!(server.get("/style.css").await.status(), StatusCode::OK);
    let answer = server.get("/v1/nothing").await;
    refused(answer, StatusCode::NOT_FOUND, ErrorCode::NotFound).await;
    let page = server.get("/nothing").await;
    assert_eq!(page.status(), StatusCode::NOT_FOUND);
    let discovery: serde_json::Value = read(server.get("/.well-known/neutrafi-sync").await).await;
    assert_eq!(discovery["server_name"], server.address["http://".len()..]);
}
