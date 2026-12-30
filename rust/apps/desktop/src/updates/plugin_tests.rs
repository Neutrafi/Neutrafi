//! The updater plugin end to end against a local server, with no window: it
//! replaces a stand-in AppImage on Linux and a stand-in app on macOS. The
//! signatures were made with `tauri signer sign --app-version 0.2.0` and a key
//! that was deleted afterwards.

use super::install::sentence;
use std::io::{Read, Write};
use std::path::PathBuf;
use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IERBRTYxMTc5RjRCODIzNTMKUldSVEk3ajBlUkhtMm9TMklqRnJtbDRYNUR4c3VIbTFJODU4cVBtSzBSWHBlYTNxd1VSYXY0M3kK";

/// The signed file: an AppImage starts as an ELF program does.
#[cfg(target_os = "linux")]
mod signed {
    pub const PAYLOAD: &[u8] =
        b"\x7fELF Neutrafi 0.2.0 stand-in for an AppImage, signed with a throw-away key.\n";
    pub const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSVEk3ajBlUkhtMmhUTHlGbHFVSG56dlljZ2VIc2F4K2FhRGxNYUVERnBhK01JVk1VaWNHYUhPSyt4RXU4dWxBY3NJRVBUUGcyb0NLeU5LMWtxZ1FrUmdITWg4dTlKTWdrPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4NjU4NjU1CWZpbGU6YXBwaW1hZ2UJdmVyc2lvbjowLjIuMApJbmROVDBJK1JRY0JINDJvT0RHOGxCcDNtMyszTFpYaW5NL2Z0Yi9vRThrbmZXVGtXekQ3OUhObG1lY2JKS3ZLeTlwZE1SZkhOSUZCajBTaCtVM2RBdz09Cg==";
}

/// The signed file: `Neutrafi.app`, packed as the macOS bundle is.
#[cfg(target_os = "macos")]
mod signed {
    pub const PAYLOAD: &[u8] = &[
        0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0xff, 0xed, 0xd1, 0x31, 0x0a, 0x83,
        0x40, 0x10, 0x85, 0xe1, 0xa9, 0x73, 0x0a, 0x4f, 0xb0, 0x3b, 0x2b, 0x31, 0x1e, 0x20, 0xb5,
        0xa6, 0xf0, 0x04, 0x4b, 0x30, 0x90, 0x66, 0x23, 0xba, 0xde, 0xdf, 0x35, 0x2c, 0x08, 0xb6,
        0x42, 0x40, 0xf2, 0x7f, 0xcd, 0x1b, 0xde, 0x14, 0x53, 0x4c, 0xdb, 0xcf, 0x71, 0xf4, 0xaf,
        0xb7, 0xf1, 0xc3, 0x60, 0xef, 0x9f, 0x10, 0xfb, 0x10, 0x27, 0xdb, 0xf8, 0xe7, 0xa3, 0xb3,
        0x21, 0xef, 0xe4, 0x20, 0x4d, 0xea, 0xaa, 0xfa, 0x66, 0xb2, 0x4f, 0x55, 0x57, 0x6f, 0xf3,
        0xda, 0xbb, 0xeb, 0x4d, 0x9d, 0x14, 0x2a, 0x3f, 0x30, 0x4f, 0xd1, 0x8f, 0xe9, 0xbc, 0xfc,
        0xa7, 0x36, 0xff, 0xb8, 0x50, 0x53, 0x1a, 0xbd, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xe0, 0x1c, 0x16, 0xa8, 0x7f, 0x12, 0x66, 0x00,
        0x28, 0x00, 0x00,
    ];
    pub const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVSVEk3ajBlUkhtMmlNRVFiMitRUjNsZkwvTE9YaEdsUUlIaVVOMDFhUXZlVVlpaGR4STBPVzNFTGNlUk5malZqdHRDOFNJYTBKb2d6NG8yT3djM01iRDFOWjdXMWpqU2dRPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4NjU4NjU2CWZpbGU6YXBwLnRhci5negl2ZXJzaW9uOjAuMi4wCm5pZ2ZjSXhua1BzWWE5VmdwSzZBQ1ZwaTQ3TlZpc29vSVg5bnc4akhqSlNaRXlDdzNDSVNsK1Q5Sk1nQzFPZzNxdGxTRkNrZDA0ZC9DWmY1akNoN0JnPT0K";
}

/// Serves `latest.json` announcing `version`, and `package` as its download.
fn serve(version: &'static str, package: Vec<u8>) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let entry = format!(
        r#"{{"url":"{base}/package","signature":"{}"}}"#,
        signed::SIGNATURE
    );
    let platforms: Vec<String> = [
        "linux-x86_64",
        "linux-aarch64",
        "darwin-aarch64",
        "darwin-x86_64",
    ]
    .iter()
    .map(|platform| format!(r#""{platform}":{entry}"#))
    .collect();
    let manifest = format!(
        r#"{{"version":"{version}","platforms":{{{}}}}}"#,
        platforms.join(",")
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("accept");
            let mut request = [0; 4096];
            let length = stream.read(&mut request).expect("request");
            let body = if request[..length].starts_with(b"GET /package ") {
                &package[..]
            } else {
                manifest.as_bytes()
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        }
    });
    format!("{base}/latest.json")
}

fn app(endpoint: &str) -> tauri::App<MockRuntime> {
    let mut context = mock_context(noop_assets());
    context.config_mut().plugins.0.insert(
        "updater".into(),
        serde_json::json!({
            "endpoints": [endpoint],
            "pubkey": PUBLIC_KEY,
            "requireSignedVersion": true,
            "dangerousInsecureTransportProtocol": true,
        }),
    );
    mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .expect("app")
}

/// A stand-in for the installed copy: the file that runs and the file whose
/// content tells the versions apart.
fn installed(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let folder = std::env::temp_dir().join(format!("nf-plugin-{name}-{}", std::process::id()));
    let (exe, content) = if cfg!(target_os = "macos") {
        let binary = folder.join("Neutrafi.app/Contents/MacOS/neutrafi");
        (binary.clone(), binary)
    } else {
        let appimage = folder.join("Neutrafi.AppImage");
        (appimage.clone(), appimage)
    };
    std::fs::create_dir_all(exe.parent().expect("parent")).expect("folder");
    std::fs::write(&exe, "old").expect("write");
    (folder, exe, content)
}

async fn check(endpoint: &str, exe: &PathBuf) -> Result<Option<Update>, Error> {
    let app = app(endpoint);
    app.handle()
        .updater_builder()
        .executable_path(exe)
        .no_proxy()
        .build()?
        .check()
        .await
}

#[test]
fn a_signed_newer_version_replaces_the_copy() {
    let (folder, exe, content) = installed("good");
    let endpoint = serve("0.2.0", signed::PAYLOAD.to_vec());
    tauri::async_runtime::block_on(async {
        let update = check(&endpoint, &exe).await.expect("check").expect("newer");
        assert_eq!(update.version, "0.2.0");
        let bytes = update.download(|_, _| {}, || {}).await.expect("download");
        update.install(bytes).expect("install");
    });
    let now = std::fs::read(&content).expect("read");
    if cfg!(target_os = "macos") {
        assert_eq!(now, b"Neutrafi 0.2.0\n");
    } else {
        assert_eq!(now, signed::PAYLOAD);
    }
    std::fs::remove_dir_all(folder).expect("clean up");
}

#[test]
fn a_changed_or_relabelled_download_leaves_the_old_copy() {
    let (folder, exe, content) = installed("bad");
    let mut changed = signed::PAYLOAD.to_vec();
    *changed.last_mut().expect("bytes") ^= 1;
    // A newer number on the signature of an older release is a downgrade attack.
    for (version, package) in [("0.2.0", changed), ("0.3.0", signed::PAYLOAD.to_vec())] {
        let endpoint = serve(version, package);
        let error = tauri::async_runtime::block_on(async {
            let update = check(&endpoint, &exe).await.expect("check").expect("newer");
            update
                .download(|_, _| {}, || {})
                .await
                .expect_err("refused")
        });
        assert!(
            sentence(&error).contains("not signed"),
            "{version}: {error}"
        );
    }
    assert_eq!(std::fs::read(&content).expect("read"), b"old");
    std::fs::remove_dir_all(folder).expect("clean up");
}

#[test]
fn a_version_that_is_not_newer_is_never_offered() {
    let (folder, exe, _) = installed("lower");
    for version in ["0.0.9", "0.1.0"] {
        let endpoint = serve(version, signed::PAYLOAD.to_vec());
        let update = tauri::async_runtime::block_on(check(&endpoint, &exe)).expect("check");
        assert!(update.is_none(), "{version}");
    }
    std::fs::remove_dir_all(folder).expect("clean up");
}
