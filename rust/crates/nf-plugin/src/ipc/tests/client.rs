//! The client handle: offline construction, the connection state before a
//! desktop answers, and the disable request when no channel is open.

use super::*;

#[test]
fn spawning_without_a_socket_path_is_offline() {
    let client = IpcClient::spawn_at(None);
    assert!(!client.is_connected());
    assert_eq!(client.snapshot(), IpcSnapshot::default());
    assert!(!client.request_disable_systemwide());
}

#[cfg(unix)]
#[test]
fn a_client_with_no_desktop_behind_its_socket_stays_disconnected() {
    // Nothing listens on this path, so the thread keeps retrying in the
    // background; the handle must still answer without blocking.
    let client = IpcClient::spawn_at(Some(temp_socket("nobody-home")));
    assert!(!client.is_connected());
    assert_eq!(client.snapshot().systemwide_correction_active(), None);
    assert!(!client.request_disable_systemwide());
    drop(client);
}

#[test]
fn a_test_client_that_reports_connected_still_cannot_send_a_disable() {
    // No command channel is attached, so the request cannot reach a desktop.
    let client = IpcClient::for_test(IpcSnapshot {
        connected: true,
        status: Some(IpcStatus {
            systemwide_correction_active: true,
            active_profile_id: None,
        }),
        last_error: None,
        version_mismatch: false,
        disable_error: None,
    });
    assert!(client.is_connected());
    assert!(!client.request_disable_systemwide());
    assert_eq!(client.snapshot().systemwide_correction_active(), Some(true));
}

#[cfg(unix)]
#[test]
fn a_desktop_of_another_version_is_told_apart_from_no_desktop() {
    let path = temp_socket("version");
    let listener = std::os::unix::net::UnixListener::bind(&path).expect("bind");
    let client = IpcClient::spawn_at(Some(path.clone()));
    let (mut stream, _) = listener.accept().expect("accept");
    let mut hello = String::new();
    BufReader::new(stream.try_clone().expect("clone"))
        .read_line(&mut hello)
        .expect("hello");
    writeln!(
        stream,
        r#"{{"type":"error","code":"version_unsupported","message":"client sent v1"}}"#
    )
    .expect("answer");
    wait_for(|| client.snapshot().version_mismatch.then_some(()));
    assert!(!client.is_connected());

    // The desktop quits: the next try finds nobody.
    drop((stream, listener));
    let _ = std::fs::remove_file(&path);
    wait_for(|| (!client.snapshot().version_mismatch).then_some(()));
}

#[cfg(unix)]
#[test]
fn dropping_a_connected_client_does_not_wait_for_the_socket() {
    let status = IpcStatus {
        systemwide_correction_active: false,
        active_profile_id: None,
    };
    // The client sits in a read almost all the time; several tries make sure
    // that at least one drop meets it there.
    for _ in 0..4 {
        let path = temp_socket("drop");
        let (server, _seen) = fake_server(path.clone(), status.clone());
        let client = IpcClient::spawn_at(Some(path.clone()));
        wait_for(|| client.snapshot().status);
        thread::sleep(Duration::from_millis(30));

        let started = Instant::now();
        drop(client);
        let waited = started.elapsed();
        assert!(
            waited < Duration::from_millis(50),
            "removing the instance held the host for {waited:?}"
        );
        server.join().expect("server");
        let _ = std::fs::remove_file(&path);
    }
}
