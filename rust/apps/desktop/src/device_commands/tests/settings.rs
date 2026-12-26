use super::*;
use crate::device_commands::volume::save_explained_later;

#[test]
fn missing_device_settings_load_as_defaults() {
    let temp = TempDir::new();
    let loaded = DeviceSettings::load(&temp.path.join("absent.json")).expect("missing is fine");
    assert!(loaded.routes.is_empty());
    assert_eq!(loaded.software_volume, 1.0);
}

#[test]
fn a_directory_where_settings_belong_is_an_io_error() {
    let temp = TempDir::new();
    assert!(matches!(
        DeviceSettings::load(&temp.path),
        Err(SettingsError::Io(_))
    ));
    assert!(matches!(
        AppsSettings::load(&temp.path),
        Err(SettingsError::Io(_))
    ));
}

#[test]
fn apps_settings_round_trip_and_create_their_folder() {
    let temp = TempDir::new();
    let path = temp.path.join("devices").join("apps.json");
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(30));
    settings.save(&path).expect("save creates the folder");
    assert_eq!(AppsSettings::load(&path).expect("load"), settings);
    let text = fs::read_to_string(&path).expect("read");
    assert!(text.ends_with("}\n"), "file ends with a newline: {text:?}");
    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn saving_again_replaces_the_previous_file() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    let mut settings = AppsSettings::default();
    settings.apps.push(spotify_level(10));
    settings.save(&path).expect("first save");
    settings.apps[0].level = 80;
    settings.save(&path).expect("second save");
    assert_eq!(AppsSettings::load(&path).expect("load").apps[0].level, 80);
}

#[test]
fn unknown_app_fields_survive_a_round_trip() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    fs::write(
        &path,
        r#"{"apps":[{"identifier":"com.x","name":"X","level":10,"muted":false,"future":"keep"}]}"#,
    )
    .expect("write");
    let loaded = AppsSettings::load(&path).expect("load");
    assert_eq!(
        loaded.apps[0].extra.get("future").and_then(|v| v.as_str()),
        Some("keep")
    );
    loaded.save(&path).expect("save");
    assert!(fs::read_to_string(&path)
        .unwrap()
        .contains("\"future\": \"keep\""));
}

#[test]
fn corrupt_or_empty_app_settings_fall_back_to_defaults() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    for text in ["{", "", "[1,2]"] {
        fs::write(&path, text).expect("write");
        let loaded = AppsSettings::load(&path).expect("corrupt is non-fatal");
        assert!(loaded.apps.is_empty(), "input {text:?}");
    }
}

#[test]
fn app_settings_without_an_apps_key_load_empty() {
    let temp = TempDir::new();
    let path = temp.path.join("apps.json");
    fs::write(&path, "{}").expect("write");
    assert!(AppsSettings::load(&path).expect("load").apps.is_empty());
}

#[test]
fn a_damaged_settings_file_loads_defaults_and_is_kept_aside() {
    let temp = TempDir::new();
    // A file cut short, and one with bytes that are not text.
    for damaged in [&b"{\"routes\":[{\"id\""[..], &[0xff, 0xfe, 0x00][..]] {
        let devices = temp.path.join("state.json");
        fs::write(&devices, damaged).expect("damage devices");
        let settings = DeviceSettings::load(&devices).expect("devices still open");
        settings.save(&devices).expect("save devices");
        let kept = fs::read(devices.with_extension("json.bad")).expect("devices kept");
        assert_eq!(kept, damaged);

        let apps = temp.path.join("apps.json");
        fs::write(&apps, damaged).expect("damage apps");
        let settings = AppsSettings::load(&apps).expect("apps still open");
        settings.save(&apps).expect("save apps");
        let kept = fs::read(apps.with_extension("json.bad")).expect("apps kept");
        assert_eq!(kept, damaged);
    }
}

#[cfg(unix)]
#[test]
fn a_save_keeps_the_permissions_of_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new();
    let path = temp.path.join("state.json");
    DeviceSettings::default().save(&path).expect("first save");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("private");
    DeviceSettings::default().save(&path).expect("second save");
    let mode = fs::metadata(&path).expect("metadata").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_start_of_audio_does_not_wait_for_the_settings_lock() {
    let temp = TempDir::new();
    let path = temp.path.join("state.json");
    let (sender, returned) = std::sync::mpsc::channel();
    let group_change = settings_guard();
    let saved = path.clone();
    std::thread::spawn(move || {
        save_explained_later(saved);
        let _ = sender.send(());
    });
    let returned = returned.recv_timeout(Duration::from_secs(5));
    drop(group_change);
    returned.expect("a group that starts system audio holds the lock itself");
    let asked = std::time::Instant::now();
    while !DeviceSettings::load(&path).is_ok_and(|settings| settings.system_audio_explained) {
        assert!(asked.elapsed() < Duration::from_secs(20), "never saved");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A settings file that cannot be written: a file stands where its folder belongs.
fn blocked(temp: &TempDir) -> (PathBuf, PathBuf) {
    let folder = temp.path.join("devices");
    fs::write(&folder, "not a folder").expect("block");
    (folder.clone(), folder.join("state.json"))
}

#[test]
fn settings_that_cannot_be_written_stay_in_use_and_are_written_later() {
    let temp = TempDir::new();
    let (folder, path) = blocked(&temp);
    let mut settings = DeviceSettings::default();
    settings.routes.push(route("near", "dac", 1, 2));
    settings.save(&path).expect("the change itself worked");
    assert_eq!(crate::saved_files::told(&path), (None, true));
    let used = DeviceSettings::load(&path).expect("still known");
    assert_eq!(used.routes[0].id, "near");

    fs::remove_file(&folder).expect("make room");
    used.save(&path).expect("save");
    assert_eq!(crate::saved_files::told(&path), (None, false));
    assert!(fs::read_to_string(&path).expect("written").contains("near"));
}

#[cfg(unix)]
#[test]
fn settings_that_did_not_change_need_no_write() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new();
    let path = temp.path.join("state.json");
    let settings = DeviceSettings::default();
    settings.save(&path).expect("first save");
    let mode = |mode| fs::set_permissions(&temp.path, fs::Permissions::from_mode(mode));
    mode(0o500).expect("lock the folder");
    let root = fs::write(temp.path.join("probe"), "").is_ok();
    settings.save(&path).expect("nothing to write");
    let told = crate::saved_files::told(&path);
    mode(0o700).expect("unlock the folder");
    assert!(root || told == (None, false), "root writes everywhere");
}

#[test]
fn a_damaged_settings_file_is_told_once_with_the_name_of_the_copy() {
    let temp = TempDir::new();
    let path = temp.path.join("state.json");
    fs::write(&path, "{\"routes\":").expect("damage");
    DeviceSettings::load(&path).expect("defaults");
    let (told, _) = crate::saved_files::told(&path);
    let told = told.expect("the user hears of it");
    assert!(told.contains("output settings"), "{told}");
    assert!(told.contains("state.json.bad"), "{told}");
    assert!(path.exists(), "a read does not touch the file");
    // Not at each read, nor at each start.
    DeviceSettings::load(&path).expect("defaults");
    assert_eq!(crate::saved_files::told(&path).0, None);
}
