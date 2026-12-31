//! Whether the screen shows the tray icon. A Linux desktop can come without a
//! tray. The icon is made there all the same and waits for one.

use super::{AppHandle, Manager, Tray};
#[cfg(target_os = "linux")]
use gtk::gio::{self, BusType, Cancellable, DBusCallFlags, DBusConnection};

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
