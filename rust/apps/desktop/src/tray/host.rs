//! Whether the screen shows the tray icon. A Linux desktop can come without a
//! tray, and the icon library reports success there all the same.

use super::{AppHandle, Manager, Tray};
#[cfg(target_os = "linux")]
use gtk::gio::{self, BusType, Cancellable, DBusCallFlags, DBusConnection};
#[cfg(target_os = "linux")]
use std::ffi::{c_char, c_int, c_void, CStr};

/// Owned on the session bus while the desktop has a tray for icons.
#[cfg(target_os = "linux")]
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// Whether a hidden window can be opened again from the tray icon.
pub(super) fn shows_icon(app: &AppHandle) -> bool {
    app.try_state::<Tray>().is_some() && desktop_has_tray()
}

/// The hover text of the window's close button follows this.
#[tauri::command(async)]
pub fn tray_shows_icon(app: AppHandle) -> bool {
    shows_icon(&app)
}

/// The names under which `libappindicator-sys` looks for the icon library.
#[cfg(target_os = "linux")]
pub(super) const ICON_LIBRARIES: [&CStr; 4] = [
    c"libayatana-appindicator3.so.1",
    c"libappindicator3.so.1",
    c"libayatana-appindicator3.so",
    c"libappindicator3.so",
];

/// Whether one of these libraries can be loaded. It stays loaded.
#[cfg(target_os = "linux")]
pub(super) fn one_loads(libraries: &[&CStr]) -> bool {
    extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    libraries.iter().any(|name| {
        // SAFETY: `name` ends with NUL and outlives the call. Loading these runs only their own
        // start code, as it does when the tray icon is made.
        !unsafe { dlopen(name.as_ptr(), RTLD_LAZY) }.is_null()
    })
}

#[cfg(not(target_os = "linux"))]
fn desktop_has_tray() -> bool {
    true
}

#[cfg(target_os = "linux")]
fn desktop_has_tray() -> bool {
    gio::bus_get_sync(BusType::Session, None::<&Cancellable>)
        .and_then(|bus| has_owner(&bus, WATCHER))
        .unwrap_or_else(|error| {
            tracing::warn!("Neutrafi cannot ask the desktop for its tray: {error}");
            false
        })
}

#[cfg(target_os = "linux")]
fn has_owner(bus: &DBusConnection, name: &str) -> Result<bool, gtk::glib::Error> {
    use gtk::glib::prelude::ToVariant;
    let reply = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(name,).to_variant()),
        None,
        DBusCallFlags::NONE,
        1_000,
        None::<&Cancellable>,
    )?;
    Ok(reply.get::<(bool,)>().is_some_and(|(owned,)| owned))
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

/// Hides the icon while the Windows installer replaces the app, and shows it
/// again if that fails.
pub(crate) fn set_icon_visible(app: &AppHandle, visible: bool) {
    if let Some(tray) = app.tray_by_id(super::TRAY_ID) {
        let _ = tray.set_visible(visible);
    }
}
