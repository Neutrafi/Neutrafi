use super::*;
use crate::config::tests::TempDir;
use serde_json::json;

const TEXT: &str = "* a header\n20 1.0\n1000 0.0\n20000 -2.5\n";

pub(crate) fn mic(id: &str, added_at: &str) -> MicFile {
    MicFile {
        id: id.to_string(),
        model: "UMIK-1".to_string(),
        serial: Some("7001234".to_string()),
        orientation: Some(90),
        sensitivity_db: Some(-1.2),
        range: "20 Hz–20 kHz".to_string(),
        points: 3,
        file_name: "7001234_90deg.txt".to_string(),
        calibration_text: TEXT.to_string(),
        phone_id: None,
        sha256: Some(sha256_hex(TEXT)),
        added_at: added_at.to_string(),
    }
}

fn store() -> (TempDir, MicStore) {
    let temp = TempDir::new();
    let store = MicStore::new(&temp.path);
    (temp, store)
}

fn ids(list: &MicList) -> Vec<&str> {
    list.mics.iter().map(|mic| mic.id.as_str()).collect()
}

#[test]
fn files_and_choices_come_back_after_a_restart() {
    let (temp, store) = store();
    store.save(mic("new", "2026-02-01T00:00:00.000Z")).unwrap();
    store.save(mic("old", "2026-01-01T00:00:00.000Z")).unwrap();
    store.set_default(Some("new".to_string())).unwrap();
    store
        .remember_input("umik".to_string(), Some("old".to_string()))
        .unwrap();

    let list = MicStore::new(&temp.path).list().unwrap();
    assert_eq!(ids(&list), ["old", "new"], "the oldest first");
    assert_eq!(list.mics[0], mic("old", "2026-01-01T00:00:00.000Z"));
    assert_eq!(list.default_id.as_deref(), Some("new"));
    assert_eq!(list.by_input["umik"], "old");

    // A file that arrives by a sync is no choice of the person.
    store.set_default(None).unwrap();
    store
        .save(mic("third", "2026-03-01T00:00:00.000Z"))
        .unwrap();
    assert_eq!(store.list().unwrap().default_id, None);
}

#[test]
fn a_deleted_file_leaves_the_choices_and_the_oldest_becomes_the_default() {
    let (_temp, store) = store();
    for (id, day) in [("a", "1"), ("b", "2"), ("c", "3")] {
        store.save(mic(id, day)).unwrap();
    }
    store.set_default(Some("c".to_string())).unwrap();
    for (input, id) in [("umik", "c"), ("scarlett", "b")] {
        store
            .remember_input(input.to_string(), Some(id.to_string()))
            .unwrap();
    }
    assert!(store.is_chosen("c") && store.is_chosen("b") && !store.is_chosen("a"));
    store.delete("c").unwrap();
    let list = store.list().unwrap();
    assert_eq!(ids(&list), ["a", "b"]);
    assert_eq!(list.default_id.as_deref(), Some("a"));
    assert_eq!(list.by_input.len(), 1);
    // Deleted already: the web view may ask for a file that only its list has.
    store.delete("c").unwrap();

    store.move_choices("b", "a").unwrap();
    assert_eq!(store.list().unwrap().by_input["scarlett"], "a");
}

#[test]
fn a_file_that_cannot_be_read_is_named_and_the_others_stay() {
    let (temp, store) = store();
    store.save(mic("good", "1")).unwrap();
    let write = |name: &str, text: &str| {
        fs::write(temp.path.join("microphones").join(name), text).unwrap();
    };
    write("cut.json", "{\"id\": \"cut\", \"mod");
    let mut other = mic("another", "2");
    other.file_name = "umik.txt".to_string();
    write("copied.json", &other.to_text().unwrap());
    fs::write(temp.path.join("microphones/bytes.json"), [0xff, 0xfe]).unwrap();
    write(".good.json.tmp-1-1", "left behind by a crash");

    let list = store.list().unwrap();
    assert_eq!(ids(&list), ["good"]);
    assert_eq!(list.unreadable, ["bytes.json", "cut.json", "umik.txt"]);
}

#[test]
fn only_a_calibration_file_with_plain_texts_is_valid() {
    let refused = |change: fn(&mut MicFile)| {
        let mut file = mic("mic", "1");
        change(&mut file);
        assert!(
            matches!(file.validate(), Err(MicStoreError::Invalid(_))),
            "{file:?}"
        );
    };
    refused(|mic| mic.id = "../profiles/flat".to_string());
    refused(|mic| mic.id = String::new());
    refused(|mic| mic.model = " ".to_string());
    refused(|mic| mic.model = "UMIK\u{1b}[2J".to_string());
    refused(|mic| mic.model = "m".repeat(121));
    refused(|mic| mic.file_name = "a\nb".to_string());
    refused(|mic| mic.serial = Some("s".repeat(256)));
    refused(|mic| mic.orientation = Some(45));
    refused(|mic| mic.sensitivity_db = Some(f64::NAN));
    refused(|mic| mic.sha256 = Some("0".repeat(64)));
    refused(|mic| {
        mic.calibration_text = "hello".to_string();
        mic.sha256 = None;
    });
    refused(|mic| {
        mic.calibration_text = format!("{}{TEXT}", "# a long comment\n".repeat(40_000));
        mic.sha256 = None;
    });

    // The app's own import takes any header, and no other text.
    let (_temp, store) = store();
    let mut own = mic("mic", "1");
    own.model = "UMIK\t1 ".repeat(40);
    store.save(own).unwrap();
    assert_eq!(store.list().unwrap().mics[0].model.len(), 120);
    let mut own = mic("mic", "1");
    own.calibration_text = "hello".to_string();
    assert!(matches!(store.save(own), Err(MicStoreError::Invalid(_))));
}

fn old_library() -> serde_json::Value {
    json!({
        "mics": [
            { "id": "UMIK-1-1767225600000", "model": "UMIK-1", "serial": null, "orientation": 0,
              "sensitivityDb": null, "range": "20–20000 Hz", "points": 3, "fileName": "umik.txt",
              "calibrationText": TEXT, "addedAt": "2026-01-01T00:00:00.000Z" },
            { "id": "Dad's phone/2-1767225600001", "model": "Dad's\tphone", "fileName": "a/b.txt",
              "calibrationText": TEXT, "phoneId": "phone-1", "addedAt": "2026-01-02T00:00:00.000Z" }
        ],
        "defaultId": "Dad's phone/2-1767225600001",
        "byInput": { "umik": "Dad's phone/2-1767225600001", "gone": "deleted-1" }
    })
}

fn import(store: &MicStore, old: &serde_json::Value) -> Vec<String> {
    store
        .import(serde_json::from_value(old.clone()).unwrap())
        .unwrap()
}

#[test]
fn the_old_library_moves_with_its_choices_and_only_unsafe_ids_change() {
    let (_temp, store) = store();
    assert!(import(&store, &old_library()).is_empty());
    let list = store.list().unwrap();
    assert!(list.unreadable.is_empty());
    assert_eq!(list.mics[0].id, "UMIK-1-1767225600000");
    let phone = &list.mics[1];
    assert!(is_safe_id(&phone.id));
    assert_eq!(phone.model, "Dad'sphone", "without the control character");
    assert_eq!(phone.phone_id.as_deref(), Some("phone-1"));
    assert_eq!(phone.calibration_text, TEXT);
    assert_eq!(list.default_id.as_ref(), Some(&phone.id));
    assert_eq!(
        list.by_input,
        BTreeMap::from([("umik".to_string(), phone.id.clone())])
    );

    // The app ended before the web view removed its list. Nothing is there
    // twice, and what the person chose since stays.
    store.set_default(None).unwrap();
    assert!(import(&store, &old_library()).is_empty());
    let again = store.list().unwrap();
    assert_eq!(again.mics, list.mics);
    assert_eq!(again.default_id, None);
}

#[test]
fn what_cannot_be_moved_stays_with_the_web_view() {
    let (temp, store) = store();
    let mut old = old_library();
    old["mics"][0]["points"] = json!("three");
    old["mics"][1]["calibrationText"] = json!("no numbers");
    assert_eq!(import(&store, &old), ["UMIK-1-1767225600000"]);
    // Damaged before the move: it is kept as a file and counted.
    assert_eq!(store.list().unwrap().unreadable, ["a/b.txt"]);

    // A folder that takes no files.
    let blocked = MicStore::new(&temp.path.join("blocked"));
    fs::create_dir_all(temp.path.join("blocked")).unwrap();
    fs::write(temp.path.join("blocked/microphones"), "a file").unwrap();
    assert_eq!(import(&blocked, &old_library()).len(), 2);

    // The next start moves them, and the choices still fit.
    fs::remove_file(temp.path.join("blocked/microphones")).unwrap();
    assert!(import(&blocked, &old_library()).is_empty());
    let list = blocked.list().unwrap();
    assert_eq!(list.default_id.as_ref(), Some(&list.mics[1].id));
}

#[test]
fn a_move_that_failed_halfway_leaves_files_that_can_be_deleted() {
    let (temp, store) = store();
    // The files can be written, the choices cannot: their folder is a file.
    fs::write(temp.path.join("blocked"), "a file").unwrap();
    let halfway = MicStore {
        choices: temp.path.join("blocked/choices.json"),
        ..store.clone()
    };
    let old = old_library();
    let moved = halfway.import(serde_json::from_value(old.clone()).unwrap());
    assert!(moved.is_err());
    assert_eq!(store.texts().unwrap().len(), 2);

    // The web view still has the old ids.
    for mic in old["mics"].as_array().unwrap() {
        store.delete(mic["id"].as_str().unwrap()).unwrap();
    }
    assert!(store.texts().unwrap().is_empty());
}
