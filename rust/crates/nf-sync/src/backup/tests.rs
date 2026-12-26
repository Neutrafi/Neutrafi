use super::*;
use crate::engine::tests::memory::{both, eq, file, text, Cloud, Computer};
use crate::keys::Seed;
use crate::payload::DocRef;
use std::cell::RefCell;
use std::io::Cursor;
use std::rc::Rc;

fn about() -> About {
    About {
        created_at_ms: 1_798_286_000_000,
        computer: "Studio PC".into(),
        app_version: "0.1.0".into(),
    }
}

fn computer(name: &str) -> Computer {
    let seed = Rc::new(Seed::generate().expect("seed"));
    let cloud = Rc::new(RefCell::new(Cloud::default()));
    cloud.borrow_mut().account.key_id = seed.keys().expect("keys").key_id().to_owned();
    Computer::new(name, &seed, &cloud)
}

fn settings(id: &str) -> DocRef {
    DocRef::new(Kind::Settings, id).expect("settings")
}

/// A backup file of the computer.
fn back_up(computer: &mut Computer) -> Vec<u8> {
    let here = computer.files.list().expect("list");
    let mut file = Cursor::new(Vec::new());
    Backup::write(&mut file, &about(), &here.documents).expect("write");
    file.into_inner()
}

fn read(file: &[u8]) -> Result<Backup, BackupError> {
    Backup::read(Cursor::new(file))
}

fn restore(file: &[u8], to: &mut Computer, choices: Choices) -> Restored {
    let backup = read(file).expect("read");
    backup
        .restore(&mut to.files, "linux", choices)
        .expect("restore")
}

/// A ZIP file with these entries.
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in entries {
        zip.start_file(*name, SimpleFileOptions::default())
            .expect("entry");
        zip.write_all(text).expect("text");
    }
    zip.finish().expect("zip").into_inner()
}

const ABOUT: &[u8] =
    br#"{"format":1,"created_at_ms":1,"computer":"Studio PC","app_version":"0.1.0"}"#;

#[test]
fn a_backup_reads_back_and_restores_on_an_empty_computer() {
    let mut pc = computer("Studio PC");
    pc.save(&eq("a"), "Bass", "one");
    pc.save(&settings("hud"), "", "big");
    let file = back_up(&mut pc);
    let backup = read(&file).expect("read");
    assert_eq!(backup.about, about());
    assert_eq!(backup.documents, pc.files.list().expect("list").documents);

    let mut mac = computer("Mac");
    let restored = restore(&file, &mut mac, both());
    assert_eq!((restored.changes.len(), restored.problems.len()), (2, 0));
    assert_eq!(restored.computers.len(), 1);
    assert_eq!(mac.texts(), pc.texts());
    // The computers of the file do not become documents of this one.
    assert!(!mac.files.files.contains_key(&pc.own_document()));
}

#[test]
fn a_restore_replaces_and_renames_nothing_here() {
    let mut pc = computer("Studio PC");
    pc.save(&eq("a"), "Studio room", "of the file");
    pc.save(&eq("same"), "Same", "one");
    let file = back_up(&mut pc);
    let mut mac = computer("Mac");
    mac.save(&eq("a"), "Studio room", "mine");
    mac.save(&eq("same"), "Same", "one");
    mac.save(&eq("only"), "Only here", "one");
    mac.files.in_use.insert(eq("a"));
    let before = mac.texts();
    let restored = restore(&file, &mut mac, both());
    let [Change::Taken {
        document,
        previous: None,
        ..
    }] = &restored.changes[..]
    else {
        panic!("{:?}", restored.changes);
    };
    assert_eq!(document.name, "Studio room (from Studio PC)");
    assert_eq!(text(document), "of the file");
    let copy = document.doc.clone();
    assert_eq!(restored.copies, [(eq("a"), copy.clone())].into());
    for (doc, shown) in &before {
        assert_eq!(&mac.texts()[doc], shown);
    }
    assert_eq!(mac.files.in_use, [eq("a")].into());

    // The same file again changes nothing, also after a rename of the copy.
    mac.save(&copy, "Renamed", "of the file");
    let before = mac.texts();
    let again = restore(&file, &mut mac, both());
    assert_eq!(again.changes, []);
    assert_eq!(again.copies, [(eq("a"), copy.clone())].into());
    assert_eq!(mac.texts(), before);

    // What came from the file goes to the account with the next sync.
    assert_eq!(mac.sync().uploaded, 5);
}

#[test]
fn settings_are_taken_only_if_chosen_and_only_on_the_same_system() {
    let mut pc = computer("Studio PC");
    pc.save(&settings("hud"), "", "of the file");
    pc.save(&settings("shortcuts-windows"), "", "of the file");
    pc.save(&settings("shortcuts-linux"), "", "of the file");
    let file = back_up(&mut pc);
    let mut mac = computer("Mac");
    mac.save(&settings("hud"), "", "mine");
    let without = Choices {
        sound: true,
        settings: false,
    };
    assert_eq!(restore(&file, &mut mac, without).changes, []);
    assert_eq!(mac.text(&settings("hud")).as_deref(), Some("mine"));

    let restored = restore(&file, &mut mac, both());
    assert_eq!(restored.changes.len(), 2);
    assert!(restored.changes.iter().any(|change| matches!(change,
        Change::Taken { previous: Some(previous), .. } if text(previous) == "mine")));
    assert_eq!(mac.text(&settings("hud")).as_deref(), Some("of the file"));
    assert_eq!(mac.text(&settings("shortcuts-windows")), None);
}

#[test]
fn a_document_that_cannot_be_restored_does_not_stop_the_others() {
    let mut pc = computer("Studio PC");
    pc.save(&eq("a"), "A", "newer schema");
    pc.save(&eq("b"), "B", "invalid filter");
    pc.save(&eq("c"), "C", "one");
    pc.save(&eq("d"), "D", "one");
    let file = back_up(&mut pc);
    let mut mac = computer("Mac");
    mac.save(&eq("d"), "D", "mine");
    mac.files.unreadable.insert(eq("d"));
    let restored = restore(&file, &mut mac, both());
    assert_eq!(restored.problems.len(), 3);
    assert_eq!(restored.changes.len(), 1);
    assert_eq!(mac.text(&eq("d")).as_deref(), Some("mine"));

    mac.delete(&eq("c"));
    mac.files.disk_full = true;
    let restored = restore(&file, &mut mac, both());
    assert_eq!(restored.changes, []);
    assert_eq!(restored.problems.len(), 4);
}

#[test]
fn a_file_of_a_newer_version_asks_for_an_update() {
    let newer = br#"{"format":2,"who":"knows"}"#;
    assert!(matches!(
        read(&zip(&[("backup.json", newer)])),
        Err(BackupError::Newer)
    ));
    let document = br#"{"format":2,"kind":"eq","name":"Bass"}"#;
    let file = zip(&[("backup.json", ABOUT), ("documents/1.json", document)]);
    let backup = read(&file).expect("read");
    assert!(backup.documents.is_empty());
    assert!(matches!(&backup.problems[..],
        [Problem::Newer { name: Some(name), .. }] if name == "Bass"));
}

#[test]
fn a_file_that_is_no_backup_is_refused() {
    for file in [
        Vec::new(),
        b"hello".to_vec(),
        zip(&[]),
        zip(&[("documents/1.json", b"{}")]),
    ] {
        assert!(matches!(read(&file), Err(BackupError::NotABackup)));
    }
    let mut cut = zip(&[("backup.json", ABOUT)]);
    cut.truncate(cut.len() - 1);
    for file in [
        cut,
        zip(&[("backup.json", b"{}")]),
        zip(&[("backup.json", b"[1]")]),
        zip(&[("backup.json", br#"{"format":1}"#)]),
    ] {
        assert!(matches!(read(&file), Err(BackupError::Damaged)));
    }
    // A cut or changed file is refused or read in part, and never panics.
    let mut pc = computer("Studio PC");
    pc.save(&eq("a"), "Bass", "one");
    let whole = back_up(&mut pc);
    for at in 0..whole.len() {
        let _ = read(&whole[..at]);
        let mut changed = whole.clone();
        changed[at] ^= 0x55;
        let _ = read(&changed);
    }
}

/// An id is a file name on this computer, so a file must not choose any.
#[test]
fn a_document_that_points_outside_is_refused() {
    let document = br#"{"format":1,"kind":"eq","id":"../../autostart","name":"","saved_at_ms":1,
        "saved_by":"","deleted":false,"parts":{"eq.json":"{}"}}"#;
    let file = zip(&[("backup.json", ABOUT), ("documents/1.json", document)]);
    let backup = read(&file).expect("read");
    assert!(backup.documents.is_empty());
    assert_eq!(backup.problems.len(), 1);
}

#[test]
fn a_zip_bomb_stops_at_the_limit() {
    let zeros = vec![b' '; MAX_TOTAL_BYTES as usize / 2 + 1];
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let bomb = |entries: &[&str]| {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("backup.json", options).expect("entry");
        zip.write_all(ABOUT).expect("about");
        for name in entries {
            zip.start_file(*name, options).expect("entry");
            zip.write_all(&zeros).expect("zeros");
        }
        zip.finish().expect("zip").into_inner()
    };
    let one = bomb(&["documents/1.json"]);
    assert!(one.len() < 100_000);
    assert_eq!(read(&one).expect("read").problems.len(), 1);
    // The limit is for all documents together.
    let two = bomb(&["documents/1.json", "documents/2.json"]);
    assert!(matches!(read(&two), Err(BackupError::TooLarge)));

    let mut about = ABOUT.to_vec();
    about.resize(MAX_ABOUT_BYTES as usize + 1, b' ');
    assert!(matches!(
        read(&zip(&[("backup.json", &about)])),
        Err(BackupError::TooLarge)
    ));
    let long = vec![0; MAX_FILE_BYTES as usize + 1];
    assert!(matches!(read(&long), Err(BackupError::TooLarge)));

    // It does not unpack the rest first.
    let mut entry = std::io::repeat(b' ').take(5000);
    assert!(matches!(
        limited(&mut entry, 1000),
        Err(BackupError::TooLarge)
    ));
    assert_eq!(entry.limit(), 5000 - 1001);
}

#[test]
fn a_backup_that_could_not_be_read_again_is_not_written() {
    let large = file(
        "style",
        &eq("a"),
        "A",
        &"x".repeat(MAX_TOTAL_BYTES as usize),
    );
    let result = Backup::write(Cursor::new(Vec::new()), &about(), &[large]);
    assert!(matches!(result, Err(BackupError::TooLarge)));
}
