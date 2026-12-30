use super::check::{latest_version, release_url, CheckError, Record, Version};
use super::install::{
    can_replace, refuse_in_a_measurement, sentence, writable, ThisCopy, MEASUREMENT,
};
use super::Updates;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tauri::utils::config::BundleType;

const DAY: u64 = 24 * 60 * 60;

fn version(text: &str) -> Version {
    Version::parse(text).expect(text)
}

/// A server that answers one request with `status` and `body`.
fn serve(status: &str, body: &str) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let address = listener.local_addr().expect("address");
    let answer = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = stream.read(&mut [0; 4096]);
        let _ = stream.write_all(answer.as_bytes());
    });
    format!("http://{address}/latest.json")
}

fn ask(url: &str) -> Result<Option<Version>, CheckError> {
    tauri::async_runtime::block_on(latest_version(url))
}

#[test]
fn versions_are_three_plain_numbers() {
    assert_eq!(version("v1.20.3").to_string(), "1.20.3");
    assert!(version("0.10.0") > version("0.9.9"));
    for bad in [
        "",
        "1.2",
        "1.2.3.4",
        "1.2.3-beta",
        "1.2.x",
        "+1.2.3",
        "1..3",
        "1.2.3/../x",
    ] {
        assert_eq!(Version::parse(bad), None, "{bad}");
    }
}

#[test]
fn the_check_reads_the_version_and_names_what_went_wrong() {
    let newer = serve("200 OK", r#"{"version":"v0.2.0","platforms":{}}"#);
    assert_eq!(ask(&newer), Ok(Some(version("0.2.0"))));
    // Nothing is released yet.
    assert_eq!(ask(&serve("404 Not Found", "")), Ok(None));
    assert_eq!(
        ask(&serve("503 Service Unavailable", "")),
        Err(CheckError::Status(503))
    );
    for body in ["not json", "{}", r#"{"version":"latest"}"#] {
        assert_eq!(
            ask(&serve("200 OK", body)),
            Err(CheckError::Unreadable),
            "{body}"
        );
    }
    let huge = "x".repeat(2 * 1024 * 1024);
    assert_eq!(ask(&serve("200 OK", &huge)), Err(CheckError::Unreadable));
    // A port that nothing listens on stands for no network.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("listen");
    let url = format!("http://{}", closed.local_addr().expect("address"));
    drop(closed);
    assert_eq!(ask(&url), Err(CheckError::Unreachable));
}

#[test]
fn a_check_is_due_once_a_day_and_never_when_switched_off() {
    let mut record = Record::default();
    assert!(record.due(true, 1_000));
    assert!(!record.due(false, 1_000));
    record.checked(Ok(None), 1_000);
    assert!(!record.due(true, 1_000 + DAY - 1));
    assert!(record.due(true, 1_000 + DAY));
    assert!(record.due(true, 500), "the clock went back");
    record.checked(Err(CheckError::Unreachable), 2_000);
    assert!(record.due(true, 2_001), "a failed check is tried again");
}

#[test]
fn only_a_newer_version_is_offered() {
    let current = version("0.2.0");
    let mut record = Record::default();
    for (seen, offered) in [("0.1.9", false), ("0.2.0", false), ("0.2.1", true)] {
        record.checked(Ok(Some(version(seen))), 0);
        assert_eq!(record.available(current).is_some(), offered, "{seen}");
    }
    // A failed check keeps what an earlier one saw.
    record.checked(Err(CheckError::Status(500)), 1);
    assert_eq!(record.available(current), Some(version("0.2.1")));
    assert_eq!(
        record.error.as_deref(),
        Some("GitHub answered with an error (HTTP 500). Try again later.")
    );
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("nf-update-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("folder");
    folder
}

#[test]
fn the_record_survives_a_start_and_a_damaged_file_is_no_check() {
    let folder = folder("record");
    let path = folder.join("updates.json");
    let mut record = Record::default();
    record.checked(Ok(Some(version("9.0.0"))), 5);
    record.dismissed = Some("9.0.0".into());
    record.save(&path).expect("save");
    assert_eq!(Record::load(&path), record);
    let status = Updates::open(path.clone())
        .lock()
        .status(version("0.1.0"), false);
    assert_eq!(status.available.as_deref(), Some("9.0.0"));
    assert!(status.dismissed);
    // The notice comes back with the next version.
    record.checked(Ok(Some(version("9.0.1"))), 6);
    record.save(&path).expect("save");
    let status = Updates::open(path.clone())
        .lock()
        .status(version("0.1.0"), false);
    assert!(!status.dismissed);
    std::fs::write(&path, "{").expect("damage");
    assert_eq!(Record::load(&path), Record::default());
    std::fs::remove_dir_all(folder).expect("clean up");
}

#[test]
fn the_release_page_is_built_from_the_version() {
    assert_eq!(
        release_url(Some(version("0.2.0"))),
        "https://github.com/Neutrafi/Neutrafi/releases/tag/v0.2.0"
    );
    assert_eq!(
        release_url(None),
        "https://github.com/Neutrafi/Neutrafi/releases/latest"
    );
}

fn copy(bundle: Option<BundleType>) -> ThisCopy {
    ThisCopy {
        release_build: true,
        bundle,
        exe: "/Applications/Neutrafi.app/Contents/MacOS/neutrafi".into(),
        appimage: Some("/home/a/Neutrafi.AppImage".into()),
    }
}

#[test]
fn only_a_release_copy_that_can_be_replaced_installs() {
    let yes = |_: &Path| true;
    let no = |_: &Path| false;
    assert!(can_replace(&copy(Some(BundleType::Nsis)), no));
    for bundle in [BundleType::App, BundleType::AppImage] {
        assert!(can_replace(&copy(Some(bundle.clone())), yes));
        assert!(!can_replace(&copy(Some(bundle)), no), "read-only folder");
    }
    for bundle in [BundleType::Deb, BundleType::Rpm, BundleType::Msi] {
        assert!(!can_replace(&copy(Some(bundle)), yes));
    }
    assert!(!can_replace(&copy(None), yes), "built without a bundle");
    let mut self_built = copy(Some(BundleType::Nsis));
    self_built.release_build = false;
    assert!(!can_replace(&self_built, yes));
    let mut extracted = copy(Some(BundleType::AppImage));
    extracted.appimage = None;
    assert!(!can_replace(&extracted, yes));
    let mut loose = copy(Some(BundleType::App));
    loose.exe = "/Users/a/neutrafi/target/release/neutrafi".into();
    assert!(
        !can_replace(&loose, yes),
        "macOS says App outside a bundle too"
    );
}

#[test]
fn the_folder_of_the_copy_is_probed_and_left_clean() {
    let folder = folder("probe");
    assert!(writable(&folder));
    assert_eq!(std::fs::read_dir(&folder).expect("list").count(), 0);
    assert!(!writable(&folder.join("missing")));
    std::fs::remove_dir_all(folder).expect("clean up");
}

#[test]
fn an_install_waits_for_a_measurement() {
    assert_eq!(refuse_in_a_measurement(false), Ok(()));
    assert_eq!(refuse_in_a_measurement(true), Err(MEASUREMENT.to_string()));
}

#[test]
fn a_failed_install_is_told_in_a_sentence() {
    use tauri_plugin_updater::Error;
    let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
    for (error, text) in [
        (Error::Network("reset".into()), "download failed"),
        (Error::MissingSignedVersion, "not signed by Neutrafi"),
        (
            Error::TargetsNotFound(vec![]),
            "no update for this computer",
        ),
        (Error::ReleaseNotFound, "no release to install"),
        (Error::Io(denied), "not allowed"),
        (Error::BinaryNotFoundInArchive, "could not be installed"),
    ] {
        let said = sentence(&error);
        assert!(said.contains(text), "{said}");
    }
}
