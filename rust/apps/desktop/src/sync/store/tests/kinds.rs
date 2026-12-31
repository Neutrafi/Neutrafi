//! Each kind goes to another computer and back.

use super::*;
use crate::mic_library::tests::mic;
use nf_headphone::sha256_hex;
use nf_room::RoomProfile;
use nf_sync::engine::Change;

#[test]
fn a_profile_with_its_room_travels_without_the_recordings() {
    let (mut pc, mut mac) = two();
    let room = pc.save_room("Studio room");
    let live = pc.dir.path.join("room").join(room.id());
    let recordings = |pc: &Pc| {
        let mut files = BTreeMap::new();
        add_files(&pc.dir.path.join("room"), &mut files);
        files.retain(|path, _| !path.to_string_lossy().ends_with(".json"));
        files
    };
    let recorded = recordings(&pc);
    assert!(!recorded.is_empty(), "the survey has recordings");

    pc.sync();
    let report = mac.sync();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(mac.document(&room), pc.document(&room));
    assert_eq!(mac.document(&room).parts.len(), 3);
    assert!(recordings(&mac).is_empty());
    let there = mac.dir.path.join("room").join(room.id());
    for file in ["profile.json", "design-input.json"] {
        let same =
            fs::read(there.join(file)).expect("there") == fs::read(live.join(file)).expect("here");
        assert!(same, "{file}");
    }

    // Another target, chosen on the other computer, and the profile plays here.
    pc.use_profile(SPEAKERS, &room);
    let before = pc.files().control().snapshot();
    let files = mac.files();
    crate::room_commands::tests::change_room(&files.app_data, &files.profiles, room.id());
    mac.sync();
    pc.told();
    pc.sync();
    assert_eq!(pc.document(&room), mac.document(&room));
    assert!(recordings(&pc) == recorded, "the recordings stay");
    let after = pc.files().control().snapshot();
    assert_ne!(before.settings, after.settings, "it plays at once");
    assert_eq!(pc.told(), ["sound"]);

    // Nothing is left to do: the text is the same on both.
    for computer in [&mut mac, &mut pc] {
        computer.sync();
        let report = computer.sync();
        assert_eq!((report.uploaded, report.changes.len()), (0, 0));
    }

    // Deleted there, and not in use here.
    pc.files().control().forget_output(SPEAKERS);
    let ours = mac.document(&room);
    mac.store.delete(&ours).expect("delete");
    mac.sync();
    pc.sync();
    assert!(!pc.documents().contains_key(&room));
    assert!(!live.exists(), "its folder is gone with it");
}

#[test]
fn an_eq_travels_and_plays_at_once_where_it_is_loaded() {
    let (mut pc, mut mac) = two();
    let eq = pc.save_eq(None, "Bass", 3.0);
    pc.sync();
    mac.sync();
    assert_eq!(mac.document(&eq), pc.document(&eq));
    let entry = mac.files().eqs.get(eq.id()).expect("entry");
    assert_eq!(entry.credit.as_deref(), Some(CREDIT));
    mac.load_eq(SPEAKERS, &eq);
    mac.load_eq("headphones", &eq);
    mac.files().control().set_eq_of("headphones", peak_eq(-9.0));

    pc.save_eq(Some(eq.id()), "Bass", 5.0);
    pc.sync();
    mac.told();
    mac.sync();
    let control = mac.files().control();
    assert_eq!(control.eq(), &peak_eq(5.0), "the output that plays follows");
    assert_eq!(
        control.sound_of("headphones").eq,
        peak_eq(-9.0),
        "an unsaved edit stays"
    );
    drop(control);
    assert_eq!(mac.told(), ["sound"]);
}

#[test]
fn a_microphone_file_travels_and_is_no_choice_over_there() {
    let (mut pc, mut mac) = two();
    let umik = doc(Kind::Microphone, "umik");
    let mics = &pc.files().mics;
    mics.save(mic("umik", "2026-01-01T00:00:00.000Z"))
        .expect("save");
    mics.set_default(Some("umik".to_owned())).expect("default");
    pc.sync();
    mac.sync();
    assert_eq!(mac.document(&umik), pc.document(&umik));
    let list = mac.files().mics.list().expect("list");
    assert_eq!(list.mics.len(), 1);
    assert_eq!(list.default_id, None);
    assert!(mac.told().contains(&"microphones"));
}

#[test]
fn settings_travel_and_the_rest_of_the_file_stays() {
    let (mut pc, mut mac) = two();
    let config = "\
# my file
version = 1

[general]
reminder_months = 3 # twice a year is too rare
launch_at_login = true

[hud]
osd = true
";
    fs::write(mac.dir.path.join("config.toml"), config).expect("config");
    fs::write(
        pc.dir.path.join("config.toml"),
        "version = 1\n[general]\nreminder_months = 6\nlaunch_at_login = false\n[hud]\nosd = false\n",
    )
    .expect("config");
    mac.sync();
    pc.sync();
    mac.sync();
    let there = fs::read_to_string(mac.dir.path.join("config.toml")).expect("config");
    let here = fs::read_to_string(pc.dir.path.join("config.toml")).expect("config");
    // The settings of the account win at the first contact, and those are from
    // the computer that was there first.
    assert_eq!(pc.files().config.config().general.reminder_months, 3);
    assert!(!pc.files().config.config().general.launch_at_login);
    assert!(pc.files().config.config().hud.osd);
    assert_eq!(there, config, "{here}");

    pc.files()
        .config
        .set_section("general", &serde_json::json!({ "reminder_months": 1 }))
        .expect("save");
    pc.sync();
    mac.told();
    mac.sync();
    let there = fs::read_to_string(mac.dir.path.join("config.toml")).expect("config");
    let expected = config.replace("reminder_months = 3", "reminder_months = 1");
    assert_eq!(there, expected, "the comments stay");
    assert_eq!(mac.files().config.config().general.reminder_months, 1);
    assert_eq!(mac.told(), ["settings"]);
}

#[test]
fn a_computer_tells_the_others_its_outputs_without_the_volume() {
    let (mut pc, mut mac) = two();
    let eq = pc.save_eq(None, "Bass", 3.0);
    pc.load_eq(SPEAKERS, &eq);
    let names = [(SPEAKERS, "Studio monitors")];
    pc.files().control().name_outputs(names.into_iter());
    pc.sync();
    mac.sync();
    let engine = mac.engine();
    let computers: Vec<&Document> = engine.computers().collect();
    let [computer] = computers[..] else {
        panic!("one other computer");
    };
    let text = &computer.parts["computer.json"];
    let value: Value = serde_json::from_str(text).expect("json");
    let sound = &value["outputs"][SPEAKERS];
    assert_eq!(sound["name"], "Studio monitors");
    assert_eq!(sound["eq_entry"], eq.id());
    assert!(!text.contains("volume") && !text.contains("mute"), "{text}");
    let keys: Vec<&String> = sound.as_object().expect("object").keys().collect();
    assert_eq!(keys, ["correction", "eq", "eq_entry", "name", "target"]);
}

/// Two computers change the same EQ. Both versions stay, and nobody hears a
/// change that nobody made.
#[test]
fn what_plays_here_goes_on_when_both_versions_stay() {
    let (mut pc, mut mac) = two();
    let eq = pc.save_eq(None, "Bass", 3.0);
    pc.sync();
    mac.sync();
    mac.save_eq(Some(eq.id()), "Bass", -3.0);
    mac.load_eq(SPEAKERS, &eq);
    pc.save_eq(Some(eq.id()), "Bass", 6.0);
    pc.sync();
    let report = mac.sync();
    let copies: Vec<&Document> = report
        .changes
        .iter()
        .filter_map(|change| match change {
            Change::KeptBoth { copy, .. } => Some(copy),
            _ => None,
        })
        .collect();
    let [copy] = copies[..] else {
        panic!("{:?}", report.changes);
    };
    assert_eq!(copy.name, "Bass (from MacBook)");
    let sound = mac.files().control().sound_of(SPEAKERS);
    assert_eq!(sound.eq, peak_eq(-3.0));
    assert_eq!(sound.eq_entry.as_deref(), Some(copy.doc.id()));
    assert_eq!(
        mac.files().eqs.get(eq.id()).expect("theirs").eq,
        peak_eq(6.0)
    );
}

/// The same with a profile: the copy has a room of its own.
#[test]
fn the_copy_of_a_profile_has_its_own_room() {
    let (mut pc, mut mac) = two();
    let room = pc.save_room("Studio room");
    pc.sync();
    mac.sync();
    let files = mac.files();
    crate::room_commands::tests::change_room(&files.app_data, &files.profiles, room.id());
    mac.use_profile(SPEAKERS, &room);
    let mut profile = pc.files().profiles.get(room.id()).expect("profile");
    profile.name = "Control room".to_owned();
    pc.files().profiles.save(&profile).expect("save");
    pc.sync();
    let before = mac.files().control().snapshot();
    let ours = mac.document(&room);
    mac.sync();
    let sound = mac.files().control().sound_of(SPEAKERS);
    let copy = doc(Kind::Profile, &sound.correction.expect("corrected"));
    assert_ne!(copy, room);
    assert_eq!(
        mac.files().control().snapshot().settings.bands,
        before.settings.bands
    );
    let copy = mac.document(&copy);
    assert_eq!(copy.parts.len(), 3);
    assert_eq!(
        copy.parts["room/design-input.json"],
        ours.parts["room/design-input.json"]
    );
    assert_eq!(mac.document(&room), pc.document(&room));
}

#[test]
fn the_same_edit_on_two_computers_makes_no_copy() {
    let (mut pc, mut mac) = two();
    let bass = pc.save_eq(None, "Bass", 3.0);
    pc.sync();
    mac.sync();
    for side in [&pc, &mac] {
        std::thread::sleep(std::time::Duration::from_millis(2));
        side.save_eq(Some(bass.id()), "Bass", 5.0);
    }
    assert_ne!(pc.document(&bass), mac.document(&bass), "two times");
    pc.sync();
    for side in [&mut mac, &mut pc] {
        assert!(side.sync().changes.is_empty());
    }

    // The next edit still goes over.
    mac.save_eq(Some(bass.id()), "Bass", 6.0);
    mac.sync();
    let report = pc.sync();
    assert!(matches!(&report.changes[..], [Change::Taken { .. }]));
    assert_eq!(pc.document(&bass), mac.document(&bass));
}

/// Two rooms with the same name have the same id. The recordings do not sync,
/// so the only ones of this computer have to go with its copy.
#[test]
fn a_room_that_both_computers_measured_keeps_its_recordings() {
    let (mut pc, mut mac) = two();
    let room = pc.save_room("Studio room");
    assert_eq!(mac.save_room("Studio room"), room);
    let rooms = mac.dir.path.join("room");
    let recordings = |id: &str| {
        let mut files = BTreeMap::new();
        add_files(&rooms.join(id).join("ir"), &mut files);
        files.into_values().collect::<Vec<_>>()
    };
    // Another room, so the recordings and their hashes differ.
    let folder = rooms.join(room.id());
    let text = fs::read_to_string(folder.join("profile.json")).expect("room");
    let mut measured = RoomProfile::from_json(&text).expect("room");
    for (number, measurement) in measured.measurements.iter_mut().enumerate() {
        let recording = format!("recorded on the MacBook {}", number / 2);
        fs::write(folder.join(&measurement.ir.path), &recording).expect("write");
        measurement.ir.sha256 = sha256_hex(recording.as_bytes());
    }
    let text = measured.to_json_pretty().expect("text");
    fs::write(folder.join("profile.json"), &text).expect("write");
    let mut profile = mac.files().profiles.get(room.id()).expect("profile");
    crate::room_commands::name_room_file(&mut profile, &sha256_hex(text.as_bytes()));
    mac.files().profiles.save(&profile).expect("save");
    mac.use_profile(SPEAKERS, &room);
    let ours = recordings(room.id());
    assert!(!ours.is_empty(), "the survey has recordings");

    pc.sync();
    let report = mac.sync();
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(mac.document(&room), pc.document(&room));
    let copy = mac.sound_of(SPEAKERS).correction.expect("corrected");
    assert_ne!(copy, room.id());
    assert_eq!(recordings(&copy), ours);
}
