use super::*;
use gtk::gio::{prelude::*, BusNameOwnerFlags, DBusConnectionFlags};
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
fn a_tray_is_there_only_while_its_name_has_an_owner() {
    let folder = std::env::temp_dir().join(format!("nf-tray-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let address = format!("unix:path={}", folder.join("bus").display());
    let daemon = Command::new("dbus-daemon")
        .args([
            "--session",
            "--nofork",
            "--nopidfile",
            "--address",
            &address,
        ])
        .stdin(Stdio::null())
        .spawn();
    let Ok(mut daemon) = daemon else {
        eprintln!("skipping the tray test: dbus-daemon is not installed");
        return;
    };
    let connect = || {
        DBusConnection::for_address_sync(
            &address,
            DBusConnectionFlags::AUTHENTICATION_CLIENT
                | DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            None::<&Cancellable>,
        )
    };
    let bus = (0..100).find_map(|_| {
        std::thread::sleep(Duration::from_millis(50));
        connect().ok()
    });
    let bus = bus.expect("the private bus");
    assert!(!has_owner(&bus, WATCHER).unwrap(), "no tray yet");

    let tray = connect().unwrap();
    let request = (WATCHER, BusNameOwnerFlags::NONE.bits()).to_variant();
    tray.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&request),
        None,
        DBusCallFlags::NONE,
        1_000,
        None::<&Cancellable>,
    )
    .unwrap();
    assert!(has_owner(&bus, WATCHER).unwrap(), "the tray started");

    tray.close_sync(None::<&Cancellable>).unwrap();
    let gone = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        !has_owner(&bus, WATCHER).unwrap()
    });
    assert!(gone, "the tray ended");
    let _ = daemon.kill();
    let _ = daemon.wait();
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_missing_icon_library_is_noticed_before_the_tray_is_made() {
    assert!(!one_loads(&[c"libneutrafi-not-installed.so.1"]));
    assert!(one_loads(&[
        c"libneutrafi-not-installed.so.1",
        c"libc.so.6"
    ]));
}
