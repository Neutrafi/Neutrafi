//! The life of an account, from the invite to its end.

mod common;

use common::{doc, message, oauth_error, query, read, refused, Server, APP, KEY, PASSWORD};
use nf_sync::wire::{
    Account, Devices, Discovery, Documents, ErrorCode, JoinCreated, Joins, Versions, VERSION_HEADER,
};
use reqwest::{Method, StatusCode};
use serde_json::json;

#[tokio::test]
async fn an_account_lives_from_the_invite_to_its_end() {
    let server = Server::start().await;
    let found: Discovery = read(server.get("/.well-known/neutrafi-sync").await).await;
    assert_eq!(found.issuer, server.address);
    assert_eq!(
        (found.protocol.as_str(), found.versions),
        ("neutrafi.sync", vec![1])
    );
    assert_eq!(found.sign_in, ["password"]);

    // The invite shows the name and takes the password.
    let link = server.invite("mira");
    let path = link.strip_prefix(&server.address).expect("own link");
    let page = server.get(path).await.text().await.expect("page");
    assert!(page.contains("Create your account") && page.contains("value=\"mira\""));
    let done = server.submit(path, &[("password", PASSWORD)]).await;
    assert!(done
        .text()
        .await
        .expect("page")
        .contains("Your account is ready"));

    // The first computer signs in and claims a key.
    let answer = server.sign_in_form("Mira", PASSWORD).await;
    let back = common::location(&answer);
    assert!(back.as_str().starts_with(APP));
    assert_eq!(query(&back, "state").as_deref(), Some("state-of-the-app"));
    assert_eq!(query(&back, "iss"), Some(server.address.clone()));
    let first = server.computer("mira").await;
    let account: Account = first.get("/v1/account").await;
    assert_eq!(account.key_id, None);
    assert_eq!(account.account_name.as_deref(), Some("mira"));
    assert_eq!(account.device_id, first.signed_in.device_id);
    first.claim().await;

    // It writes, reads and writes again.
    let id = doc(1);
    first.wrote(&id, 1, "one").await;
    first.wrote(&id, 2, "second").await;
    let answer = first.send(Method::GET, &format!("/v1/docs/{id}")).await;
    assert_eq!(answer.headers()[VERSION_HEADER], "2");
    assert_eq!(answer.bytes().await.expect("body").as_ref(), b"second");
    let conflict = first.write(&id, 2, "late").await;
    let error = refused(conflict, StatusCode::CONFLICT, ErrorCode::Version).await;
    assert_eq!(error.error.current, Some(2));
    let old: Versions = first.get(&format!("/v1/docs/{id}/versions")).await;
    assert_eq!(old.versions.len(), 1);
    assert_eq!((old.versions[0].version, old.versions[0].size), (1, 3));
    let answer = first
        .send(Method::GET, &format!("/v1/docs/{id}/versions/1"))
        .await;
    assert_eq!(answer.bytes().await.expect("body").as_ref(), b"one");

    // A second computer asks to be let in, and the first one answers.
    let second = server.computer("mira").await;
    let request = json!({ "request": message(1, 64) });
    let answer = second.send_json(Method::POST, "/v1/joins", request).await;
    let JoinCreated { id: join, .. } = read(answer).await;
    for (computer, step, byte) in [
        (&first, "answer", 2),
        (&second, "reveal", 3),
        (&first, "grant", 4),
    ] {
        let body = json!({ "message": message(byte, 44) });
        let path = format!("/v1/joins/{join}/{step}");
        let answer = computer.send_json(Method::PUT, &path, body).await;
        assert_eq!(answer.status(), StatusCode::NO_CONTENT, "{step}");
    }
    let Joins { joins } = second.get("/v1/joins").await;
    assert!(joins[0].mine);
    assert_eq!(joins[0].request, message(1, 64));
    assert_eq!(joins[0].grant, Some(message(4, 44)));
    let answer = second
        .send(Method::DELETE, &format!("/v1/joins/{join}"))
        .await;
    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    let list: Documents = second.get("/v1/docs").await;
    assert_eq!((list.documents[0].version, list.documents[0].size), (2, 6));

    // The first signs the second one out.
    let Devices { devices } = first.get("/v1/devices").await;
    let this: Vec<bool> = devices.iter().map(|device| device.this).collect();
    assert_eq!(this, [true, false]);
    let path = format!("/v1/devices/{}", second.signed_in.device_id);
    let answer = first.send(Method::DELETE, &path).await;
    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    let answer = second.send(Method::GET, "/v1/docs").await;
    refused(answer, StatusCode::UNAUTHORIZED, ErrorCode::SignedOut).await;

    // A new start removes everything and changes the key.
    let new_key = "f".repeat(32);
    let body = json!({ "old_key_id": KEY, "key_id": new_key });
    let answer = first
        .send_json(Method::POST, "/v1/account/reset", body.clone())
        .await;
    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    let answer = first.write(&id, 1, "old key").await;
    refused(answer, StatusCode::CONFLICT, ErrorCode::KeyChanged).await;
    let answer = first
        .send_json(Method::POST, "/v1/account/reset", body)
        .await;
    refused(answer, StatusCode::CONFLICT, ErrorCode::KeyChanged).await;
    let account: Account = first.get("/v1/account").await;
    assert_eq!(account.key_id, Some(new_key));
    assert_eq!((account.documents, account.used_bytes), (0, 0));

    // The end of the account.
    let code = server.code("mira").await;
    let answer = first.send(Method::DELETE, "/v1/account").await;
    assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    let answer = first.send(Method::GET, "/v1/account").await;
    refused(answer, StatusCode::UNAUTHORIZED, ErrorCode::SignedOut).await;
    oauth_error(server.exchange(&code).await, "invalid_grant").await;
    let answer = server.sign_in_form("mira", PASSWORD).await;
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    let database = server.database();
    for table in [
        "accounts",
        "devices",
        "documents",
        "versions",
        "joins",
        "invites",
    ] {
        let count = format!("SELECT COUNT(*) FROM {table}");
        let rows: i64 = database
            .query_row(&count, [], |row| row.get(0))
            .expect("count");
        assert_eq!(rows, 0, "{table}");
    }
}

#[tokio::test]
async fn the_server_stops_after_the_open_requests() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let server = Server::start().await;
    let computer = server.ready("mira").await;
    let address = server.address.strip_prefix("http://").expect("scheme");
    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("connect");
    let head = format!(
        "PUT /v1/docs/{} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nNeutrafi-Key: {KEY}\r\n\
         Neutrafi-Version: 1\r\nContent-Length: 6\r\n\r\nabc",
        doc(1),
        computer.signed_in.access_token
    );
    stream.write_all(head.as_bytes()).await.expect("send");
    // Until the server has read the first half.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let finish = async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        stream.write_all(b"def").await.expect("send");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.expect("read");
        answer
    };
    let (dir, answer) = tokio::join!(server.stop(), finish);
    assert!(answer.starts_with("HTTP/1.1 204"), "{answer}");

    // The data is there after a restart.
    let server = Server::in_folder(dir, |settings| settings).await;
    let computer = server.computer("mira").await;
    let list: Documents = computer.get("/v1/docs").await;
    assert_eq!(list.documents[0].size, 6);
}
