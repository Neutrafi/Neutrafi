use super::*;
use crate::sync::store::tests::{doc, Pc};
use std::fs;
use std::sync::atomic::Ordering;

fn all() -> Choices {
    Choices {
        sound: true,
        settings: true,
    }
}

/// A backup file of the computer, and its folder.
fn back_up(pc: &mut Pc) -> PathBuf {
    let path = pc.dir.path.join("my.neutrafi-backup");
    assert_eq!(save(&mut pc.store, &path).expect("save"), [""; 0]);
    path
}

fn before_restore(pc: &Pc) -> Vec<PathBuf> {
    let Ok(items) = fs::read_dir(pc.dir.path.join(BEFORE_RESTORE)) else {
        return Vec::new();
    };
    items.map(|item| item.expect("item").path()).collect()
}

#[test]
fn a_file_brings_everything_to_a_new_computer() {
    let mut pc = Pc::new("Studio PC");
    let (room, eq) = (pc.save_room("Studio room"), pc.save_eq(None, "Bass", 3.0));
    pc.use_profile("dac", &room);
    pc.change_osd();
    let path = back_up(&mut pc);
    let backup = read_file(&path).expect("read");
    let shown = serde_json::to_value(preview("my.neutrafi-backup", &backup)).expect("json");
    assert_eq!(shown["fileName"], "my.neutrafi-backup");
    let sound = serde_json::json!({ "profiles": 1, "eqs": 1, "microphones": 0, "outputs": 1 });
    assert_eq!(shown["sound"], sound);
    assert_eq!(
        (&shown["appSettings"], &shown["otherSystem"]),
        (&true.into(), &false.into())
    );

    let mut mac = Pc::new("MacBook");
    let done = restore(&mut mac.store, &backup, all()).expect("restore");
    assert_eq!(
        (done.restored.holding.profiles, done.restored.holding.eqs),
        (1, 1)
    );
    assert!(done.settings >= 1, "the volume display changed");
    assert_eq!(mac.documents(), pc.documents());
    assert!(mac.documents().contains_key(&eq));

    // The sound of the output is offered, also without an account.
    let outputs = [("usb".to_owned(), "DAC".to_owned())];
    let offers = mac.offers(&outputs);
    assert!(offers.contains(&pc.store.name()), "{offers}");

    // The settings were replaced, and the backup from before has the old ones.
    let hud = |pc: &mut Pc| pc.document(&doc(Kind::Settings, "hud"));
    assert_eq!(hud(&mut mac), hud(&mut pc));
    let was = read_file(&done.before).expect("read");
    restore(&mut mac.store, &was, all()).expect("restore");
    assert_eq!(hud(&mut mac), hud(&mut Pc::new("Another")));
}

#[test]
fn no_sound_here_is_replaced_and_there_is_a_way_back() {
    let mut pc = Pc::new("Studio PC");
    let eq = pc.save_eq(None, "Bass", 3.0);
    pc.load_eq("dac", &eq);
    let path = back_up(&mut pc);
    let backup = read_file(&path).expect("read");
    // The same EQ, changed here since.
    let mut mac = Pc::new("MacBook");
    restore(&mut mac.store, &backup, all()).expect("restore");
    mac.save_eq(Some(eq.id()), "Bass", -6.0);
    let before = mac.documents();
    let done = restore(&mut mac.store, &backup, all()).expect("restore");
    assert_eq!(done.restored.holding.eqs, 1);
    let after = mac.documents();
    for (doc, document) in &before {
        assert_eq!(&after[doc], document);
    }
    let copy = after
        .keys()
        .find(|doc| !before.contains_key(doc))
        .expect("a copy");
    assert!(after[copy].name.starts_with("Bass (from "));

    // The offered sound names the copy, which is the EQ of the file.
    let kept = fs::read_to_string(mac.dir.path.join("restored-outputs.json")).expect("kept");
    assert!(kept.contains(copy.id()), "{kept}");

    // The way back: the first backup of this computer has what was here.
    let was = read_file(&done.before).expect("read");
    let was = was.documents.iter().find(|document| document.doc == eq);
    assert_eq!(was, before.get(&eq));
}

#[test]
fn without_a_backup_of_this_computer_nothing_is_restored() {
    let mut pc = Pc::new("Studio PC");
    pc.save_eq(None, "Bass", 3.0);
    let path = back_up(&mut pc);
    let backup = read_file(&path).expect("read");
    let mut mac = Pc::new("MacBook");
    // A file where the folder has to be.
    let folder = mac.dir.path.join(BEFORE_RESTORE);
    fs::write(&folder, "in the way").expect("write");
    let before = mac.all_files();
    let refused = restore(&mut mac.store, &backup, all())
        .err()
        .expect("refused");
    assert_eq!(refused.code, "backup.no_way_back");
    assert!(
        refused.message.contains("nothing was restored"),
        "{}",
        refused.message
    );
    assert!(mac.all_files() == before);
    assert!(!mac.dir.path.join("restored-outputs.json").exists());

    fs::remove_file(&folder).expect("remove");
    mac.busy.store(true, Ordering::Relaxed);
    let refused = restore(&mut mac.store, &backup, all())
        .err()
        .expect("refused");
    assert_eq!(refused.code, "backup.busy");
    assert!(mac.all_files() == before);
    assert!(before_restore(&mac).is_empty());
}

#[test]
fn what_cannot_be_restored_is_named_and_the_rest_comes_in() {
    let mut pc = Pc::new("Studio PC");
    let (good, bad) = (
        pc.save_eq(None, "Bass", 3.0),
        pc.save_eq(None, "Damaged", 3.0),
    );
    let mut documents = pc.store.list().expect("list").documents;
    let damaged = documents.iter_mut().find(|document| document.doc == bad);
    damaged
        .expect("bad")
        .parts
        .insert("eq.json".to_owned(), "{}".to_owned());
    let about = About {
        created_at_ms: 1,
        computer: "Studio PC".to_owned(),
        app_version: "0.1.0".to_owned(),
    };
    let mut file = Cursor::new(Vec::new());
    Backup::write(&mut file, &about, &documents).expect("write");
    let backup = read(file).expect("read");
    let mut mac = Pc::new("MacBook");
    let done = restore(&mut mac.store, &backup, all()).expect("restore");
    assert_eq!(done.restored.holding.eqs, 1);
    let [problem] = &done.restored.problems[..] else {
        panic!("{:?}", done.restored.problems);
    };
    assert!(problem.starts_with("“Damaged” is not valid"), "{problem}");
    let here = mac.documents();
    assert!(here.contains_key(&good) && !here.contains_key(&bad));
}

#[test]
fn a_backup_says_which_files_are_not_in_it() {
    let mut pc = Pc::new("Studio PC");
    let eq = pc.save_eq(None, "Bass", 3.0);
    let folder = pc.dir.path.join("eq-library");
    for number in 0..=MAX_REASONS {
        fs::write(folder.join(format!("eq-{number}.json")), "{").expect("write");
    }
    let path = pc.dir.path.join("my.neutrafi-backup");
    let missing = save(&mut pc.store, &path).expect("save");
    assert_eq!(missing.len(), MAX_REASONS + 1);
    assert!(missing[0].contains("“eq-"), "{missing:?}");
    assert_eq!(missing[MAX_REASONS], "And 1 more.");
    let mut documents = read_file(&path).expect("read").documents.into_iter();
    assert!(documents.any(|document| document.doc == eq));
}

#[test]
fn a_file_from_anyone_is_refused_with_the_code_of_the_page() {
    let mut pc = Pc::new("Studio PC");
    pc.save_eq(None, "Bass", 3.0);
    let path = back_up(&mut pc);
    let whole = fs::read(&path).expect("read");
    let code = |file: Vec<u8>| read(Cursor::new(file)).err().expect("refused").code;
    assert_eq!(code(b"a song".to_vec()), "backup.not_a_backup");
    assert_eq!(code(whole[..whole.len() / 2].to_vec()), "backup.damaged");
    assert_eq!(code(vec![0; 16 * 1024 * 1024 + 1]), "backup.too_large");
    // A folder is no file, and a pipe would wait for ever.
    let folder = read_file(&pc.dir.path).err().expect("refused");
    assert_eq!(folder.code, "backup.not_a_backup");
    assert!(read_file(&pc.dir.path.join("gone")).is_err());
    let last = OpenedBackup::default();
    let shown = opened(&last, &"x".repeat(5000), read_file(&path).expect("read"));
    assert_eq!(
        shown.expect("shown").file_name.chars().count(),
        MAX_NAME_CHARS
    );
    assert!(last.0.lock().expect("last").is_some());
}

/// A small file that unpacks to more than any backup holds.
#[test]
fn a_zip_bomb_is_refused() {
    use std::io::Write as _;
    let options = zip::write::SimpleFileOptions::default();
    let mut bomb = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let about = br#"{"format":1,"created_at_ms":1,"computer":"PC","app_version":"0"}"#;
    bomb.start_file("backup.json", options).expect("entry");
    bomb.write_all(about).expect("about");
    let zeros = vec![b' '; 1024 * 1024];
    for number in 0..40 {
        let name = format!("documents/{number}.json");
        bomb.start_file(name, options).expect("entry");
        bomb.write_all(&zeros).expect("zeros");
    }
    let bomb = bomb.finish().expect("bomb").into_inner();
    assert!(bomb.len() < 200_000, "{}", bomb.len());
    let refused = read(Cursor::new(bomb)).err().expect("refused");
    assert_eq!(refused.code, "backup.too_large");
}
