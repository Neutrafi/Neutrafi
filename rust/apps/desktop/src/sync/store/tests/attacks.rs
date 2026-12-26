//! What a document from outside must not do.

use super::*;
use crate::mic_library::tests::mic;

fn refused(store: &mut FileStore, document: &Document) -> bool {
    let is_refused = matches!(store.check(document), Err(Refused::Invalid(_)));
    let is_written = store.write(document, None).is_ok();
    assert_eq!(is_refused, !is_written, "write has the rules of check");
    is_refused
}

/// One document of each kind that a person makes, from another computer.
fn from_outside() -> Vec<Document> {
    let mut pc = Pc::new("Studio PC");
    let room = pc.save_room("Studio room");
    let eq = pc.save_eq(None, "Bass", 3.0);
    let umik = mic("umik", "2026-01-01T00:00:00.000Z");
    pc.files().mics.save(umik).expect("save");
    let mut documents = pc.documents();
    [room, eq, doc(Kind::Microphone, "umik")]
        .iter()
        .map(|doc| documents.remove(doc).expect("document"))
        .collect()
}

#[test]
fn a_document_that_is_not_what_it_says_is_refused_and_nothing_is_written() {
    let mut here = Pc::new("MacBook");
    let before = here.all_files();
    for document in from_outside() {
        let store = &mut here.store;
        assert!(store.check(&document).is_ok(), "{:?}", document.doc);
        for (part, text) in &document.parts {
            let with = |text: String| with_part(&document, part, text);
            let value: Value = serde_json::from_str(text).expect("json");
            assert!(
                refused(store, &with(text[..text.len() / 2].to_owned())),
                "cut {part}"
            );
            assert!(refused(store, &with("[]".to_owned())), "{part} is a list");
            let huge = format!("{text}{}", " ".repeat(MAX_DOCUMENT_BYTES as usize));
            assert!(refused(store, &with(huge)), "huge {part}");
            let mut newer = value.clone();
            newer["schemaVersion"] = 2.into();
            assert_eq!(
                store.check(&with(newer.to_string())),
                Err(Refused::Newer),
                "{part}"
            );
            // Also in a field that no other rule looks at.
            let mut noted = value.clone();
            noted["note"] = "a\u{1b}[31m".into();
            assert_eq!(
                store.check(&with(noted.to_string())),
                Err(invalid("It contains control characters.")),
                "{part}"
            );
            for name in ["name", "model"] {
                if value[name].is_string() {
                    let mut named = value.clone();
                    named[name] = "Bass\u{1b}[31m".into();
                    assert!(refused(store, &with(named.to_string())), "{name} of {part}");
                    named[name] = "x".repeat(300).into();
                    assert!(refused(store, &with(named.to_string())), "long {name}");
                }
            }
        }
        // Its id is the name of its file, so the content must not have another.
        let other = Document {
            doc: doc(document.doc.kind(), "other"),
            ..document.clone()
        };
        assert!(refused(store, &other), "{:?}", other.doc.kind());
        let mut empty = document.clone();
        empty.parts.clear();
        assert!(refused(store, &empty));
    }
    assert!(
        here.all_files() == before,
        "a refused document leaves no file"
    );
}

#[test]
fn a_room_that_names_a_path_outside_gets_its_own_folder() {
    let mut documents = from_outside();
    let room = documents.remove(0);
    let mut here = Pc::new("MacBook");
    let mine = here.dir.path.join("mine.json");
    fs::write(&mine, "mine").expect("write");
    let change = |change: &dyn Fn(&mut Value)| {
        let mut value: Value = serde_json::from_str(&room.parts["profile.json"]).expect("json");
        change(&mut value);
        value.to_string()
    };

    // The hash of the room file is one that the document must know.
    let wrong_hash = change(&|value| value["correction"]["sha256"] = "a".repeat(64).into());
    assert!(refused(
        &mut here.store,
        &with_part(&room, "profile.json", wrong_hash)
    ));

    for (path, owner) in [
        ("room/other/profile.json", "other"),
        ("../../mine.json", "../.."),
    ] {
        let elsewhere = change(&|value| {
            value["correction"]["path"] = path.into();
            value["correction"]["profileId"] = owner.into();
        });
        let checked = here
            .store
            .check(&with_part(&room, "profile.json", elsewhere));
        assert!(
            checked == Ok(room.clone()) || owner != "other" && checked.is_err(),
            "it names its own folder and nothing else: {path}"
        );
    }

    // A recording is no part of a document. Here one names a file outside, which
    // a new version of the room would remove as an old recording.
    let mut inner: Value = serde_json::from_str(&room.parts["room/profile.json"]).expect("json");
    inner["measurements"][0]["ir"]["path"] = "../../mine.json".into();
    let inner = inner.to_string();
    let outer = change(&|value| {
        value["correction"]["sha256"] = nf_headphone::sha256_hex(inner.as_bytes()).into();
    });
    let outside = with_part(&room, "room/profile.json", inner);
    assert!(refused(
        &mut here.store,
        &with_part(&outside, "profile.json", outer)
    ));
    assert_eq!(fs::read_to_string(&mine).expect("read"), "mine");
}

#[test]
fn a_name_that_windows_keeps_does_not_stop_the_others() {
    let (mut pc, mut mac) = two();
    mac.store.files.system = "windows";
    let mut ids = Vec::new();
    for id in ["con", "AUX", "com1", "console"] {
        let mut entry = pc
            .files()
            .eqs
            .get(pc.save_eq(None, id, 1.0).id())
            .expect("entry");
        let made = entry.id.clone();
        entry.id = id.to_owned();
        pc.files().eqs.write(&entry).expect("write");
        pc.files().eqs.delete(&made).expect("delete");
        ids.push(doc(Kind::Eq, id));
    }
    pc.sync();
    let report = mac.sync();
    assert_eq!(report.problems.len(), 3);
    for problem in &report.problems {
        assert!(
            matches!(problem, nf_sync::engine::Problem::NotSaved { reason, .. }
                if reason.contains("Windows keeps the name")),
            "{problem:?}"
        );
    }
    let here = mac.documents();
    assert_eq!(ids.iter().filter(|doc| here.contains_key(doc)).count(), 1);
    assert!(here.contains_key(&doc(Kind::Eq, "console")));
}

#[test]
fn settings_with_an_unknown_key_or_a_wrong_value_change_nothing() {
    let mut here = Pc::new("MacBook");
    let hud = here.document(&doc(Kind::Settings, "hud"));
    let with = |text: &str| with_part(&hud, "settings.json", text);
    let store = &mut here.store;
    assert_eq!(
        store.check(&with(r#"{"osd": true, "later": 1}"#)),
        Err(Refused::Newer)
    );
    assert!(refused(store, &with(r#"{"osd": "yes"}"#)));
    let reminders = here.document(&doc(Kind::Settings, "reminders"));
    let login = r#"{"reminder_months": 3, "launch_at_login": true}"#;
    let login = with_part(&reminders, "settings.json", login);
    assert!(
        here.store.check(&login).is_err(),
        "it starts no program here"
    );
}

#[test]
fn a_damaged_file_is_named_and_a_folder_that_cannot_be_read_ends_the_list() {
    let mut here = Pc::new("MacBook");
    let eq = here.save_eq(None, "Bass", 3.0);
    let folder = here.files().eqs.root().to_owned();
    fs::write(folder.join(format!("{}.json", eq.id())), "{").expect("damage");
    let found = here.store.list().expect("list");
    assert_eq!(found.unreadable, [eq]);

    // Without this, everything in it would count as deleted.
    fs::remove_dir_all(&folder).expect("remove");
    fs::write(&folder, "a file").expect("write");
    assert!(here.store.list().is_err());
}
