//! A profile is a document and a room folder. After a crash at any point there
//! is the whole old or the whole new version.

use super::*;
use crate::room_commands::tests::change_room;

/// Make `to` a copy of the folder `from`.
fn copy_dir(from: &Path, to: &Path) {
    let _ = fs::remove_dir_all(to);
    crate::room_commands::copy_dir_all(from, to).expect("copy");
}

#[test]
fn a_crash_while_a_room_is_written_leaves_the_old_or_the_new_one() {
    // Both versions, each with its files.
    let mut pc = Pc::new("Studio PC");
    let room = pc.save_room("Studio room");
    let old = pc.document(&room);
    let live = pc.dir.path.join("room").join(room.id());
    let profile = pc
        .files()
        .profiles
        .root()
        .join(format!("{}.json", room.id()));
    let kept = TempDir::new();
    let (old_room, old_profile) = (kept.path.join("old"), kept.path.join("old.json"));
    copy_dir(&live, &old_room);
    fs::copy(&profile, &old_profile).expect("copy");
    change_room(&pc.files().app_data, &pc.files().profiles, room.id());
    let new = pc.document(&room);
    let new_room = kept.path.join("new");
    copy_dir(&live, &new_room);
    let new_profile = kept.path.join("new.json");
    fs::copy(&profile, &new_profile).expect("copy");
    assert_ne!(old, new);

    let slot = |name: &str| live.with_file_name(format!("{}.{name}", room.id()));
    let (staging, aside) = (slot("staging"), slot("old"));
    // The state on the disk after each step of the write, in order.
    type Step<'a> = (&'a str, &'a dyn Fn(), &'a Document);
    let steps: [Step<'_>; 6] = [
        (
            "half of the next folder",
            &|| {
                fs::create_dir_all(&staging).expect("staging");
                fs::write(staging.join("profile.json"), "{").expect("half");
            },
            &old,
        ),
        ("the next folder", &|| copy_dir(&new_room, &staging), &old),
        (
            "the live folder moved aside",
            &|| {
                fs::rename(&live, &aside).expect("aside");
            },
            &old,
        ),
        (
            "the next folder is live",
            &|| {
                fs::rename(&aside, &live).ok();
                fs::rename(&live, &aside).expect("aside");
                copy_dir(&new_room, &live);
                let _ = fs::remove_dir_all(&staging);
            },
            &old,
        ),
        (
            "the document is saved",
            &|| {
                copy_dir(&live, &aside);
                copy_dir(&new_room, &live);
                fs::copy(&new_profile, &profile).expect("document");
            },
            &new,
        ),
        (
            "the old folder is gone",
            &|| {
                let _ = fs::remove_dir_all(&aside);
            },
            &new,
        ),
    ];
    copy_dir(&old_room, &live);
    fs::copy(&old_profile, &profile).expect("old");
    for (step, happens, expected) in steps {
        happens();
        assert_eq!(&pc.document(&room), expected, "after the crash: {step}");
        // The next sync goes on from there, whichever version there is.
        let checked = pc.store.check(&new).expect("check");
        assert_eq!(
            pc.store.write(&checked, Some(expected)),
            Ok(checked.clone()),
            "{step}"
        );
        assert_eq!(pc.document(&room), checked);
        assert!(
            !staging.exists() && !aside.exists(),
            "nothing is left over: {step}"
        );
        // Back to the state that the next step starts from.
        let (folder, document) = if expected == &old {
            (&old_room, &old_profile)
        } else {
            (&new_room, &new_profile)
        };
        copy_dir(folder, &live);
        fs::copy(document, &profile).expect("document");
    }
}

/// The disk is full, or somebody took the right to write away.
#[cfg(unix)]
#[test]
fn a_document_that_cannot_be_saved_leaves_the_room_of_before() {
    use std::os::unix::fs::PermissionsExt;
    let mut pc = Pc::new("Studio PC");
    let room = pc.save_room("Studio room");
    let old = pc.document(&room);
    let mut mac = Pc::new("MacBook");
    mac.store.write(&old, None).expect("write");
    change_room(&mac.files().app_data, &mac.files().profiles, room.id());
    let new = mac.document(&room);

    let before = pc.all_files();
    let folder = pc.files().profiles.root().to_owned();
    let may = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).expect("mode");
    may(0o500);
    let written = pc.store.write(&new, Some(&old));
    may(0o700);
    assert!(matches!(written, Err(WriteError::Failed(_))), "{written:?}");
    assert!(pc.all_files() == before, "nothing changed");
    assert_eq!(pc.document(&room), old);
}
