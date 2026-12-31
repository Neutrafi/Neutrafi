//! The layer shell on Wayland, for the two windows that have a place of their
//! own: the tray window and the volume display. Wayland lets no program choose
//! where a normal window opens. KDE Plasma, Sway, Hyprland and COSMIC have this
//! protocol, GNOME does not. `libgtk-layer-shell` speaks it for GTK; the calls
//! and the numbers are those of its `gtk-layer-shell.h`. It is loaded here, so
//! Neutrafi starts without it. GTK: call everything here on the main thread.

use crate::tray::geometry::{beside_click, monitor_at, Edge, PxRect, GAP, MARGIN};
use gtk::gdk;
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::sync::OnceLock;
use tauri::WebviewWindow;

const LIBRARY: &CStr = c"libgtk-layer-shell.so.0";
// GtkLayerShellLayer and GtkLayerShellKeyboardMode.
const LAYER_TOP: c_int = 2;
const LAYER_OVERLAY: c_int = 3;
const KEYBOARD_NONE: c_int = 0;
const KEYBOARD_ON_DEMAND: c_int = 2;

type Window = *mut gtk::ffi::GtkWindow;

struct Library {
    is_supported: unsafe extern "C" fn() -> c_int,
    protocol_version: unsafe extern "C" fn() -> c_uint,
    init_for_window: unsafe extern "C" fn(Window),
    is_layer_window: unsafe extern "C" fn(Window) -> c_int,
    set_namespace: unsafe extern "C" fn(Window, *const c_char),
    set_layer: unsafe extern "C" fn(Window, c_int),
    set_monitor: unsafe extern "C" fn(Window, *mut gdk::ffi::GdkMonitor),
    set_anchor: unsafe extern "C" fn(Window, c_int, c_int),
    set_margin: unsafe extern "C" fn(Window, c_int, c_int),
    set_keyboard_mode: unsafe extern "C" fn(Window, c_int),
}

/// The function `name` of `library` as `F`, which must be a function pointer
/// with the signature the header gives it.
unsafe fn symbol<F: Copy>(library: *mut c_void, name: &CStr) -> Option<F> {
    extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: `library` came from dlopen and `name` ends with NUL.
    let address = unsafe { dlsym(library, name.as_ptr()) };
    // SAFETY: the address is not null, has the size of `F`, and the caller says
    // that `F` is the type of this function.
    (!address.is_null()).then(|| unsafe { std::mem::transmute_copy(&address) })
}

/// Load the library under `name`. It stays loaded.
fn load(name: &CStr) -> Option<Library> {
    extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    }
    const RTLD_LAZY: c_int = 1;
    // SAFETY: `name` ends with NUL and outlives the call. Loading runs only the
    // start code of the library and of GTK, which is already loaded.
    let library = unsafe { dlopen(name.as_ptr(), RTLD_LAZY) };
    if library.is_null() {
        return None;
    }
    // SAFETY: each field has the signature of this function in the header.
    unsafe {
        Some(Library {
            is_supported: symbol(library, c"gtk_layer_is_supported")?,
            protocol_version: symbol(library, c"gtk_layer_get_protocol_version")?,
            init_for_window: symbol(library, c"gtk_layer_init_for_window")?,
            is_layer_window: symbol(library, c"gtk_layer_is_layer_window")?,
            set_namespace: symbol(library, c"gtk_layer_set_namespace")?,
            set_layer: symbol(library, c"gtk_layer_set_layer")?,
            set_monitor: symbol(library, c"gtk_layer_set_monitor")?,
            set_anchor: symbol(library, c"gtk_layer_set_anchor")?,
            set_margin: symbol(library, c"gtk_layer_set_margin")?,
            set_keyboard_mode: symbol(library, c"gtk_layer_set_keyboard_mode")?,
        })
    }
}

/// The library, if the windows are Wayland ones and the desktop has the layer
/// shell.
fn library() -> Option<&'static Library> {
    static LOADED: OnceLock<Option<Library>> = OnceLock::new();
    let display = gdk::Display::default()?;
    if !display.type_().name().starts_with("GdkWayland") {
        return None;
    }
    let library = LOADED.get_or_init(|| load(LIBRARY)).as_ref()?;
    // SAFETY: GTK runs, on this thread, with a Wayland display.
    (unsafe { (library.is_supported)() } != 0).then_some(library)
}

fn pointer(window: &gtk::ApplicationWindow) -> Window {
    window.upcast_ref::<gtk::Window>().to_glib_none().0
}

/// Turn the hidden `window` into a layer surface. Only before its first show.
fn make(
    library: &Library,
    window: &WebviewWindow,
    namespace: &CStr,
    (width, height): (f64, f64),
    layer: c_int,
    keyboard: c_int,
) -> Option<Window> {
    // Plasma reads what a surface is from its name. One it does not know counts
    // as a normal window, which tiling scripts then move and resize.
    let plasma = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|name| name.contains("KDE"));
    let namespace = match layer {
        _ if !plasma => namespace,
        LAYER_OVERLAY => c"on-screen-display",
        _ => c"dock",
    };
    let window = window.gtk_window().ok()?;
    if window.is_realized() {
        tracing::warn!("Neutrafi cannot place a window that was shown before");
        return None;
    }
    // A surface takes the size its widgets ask for.
    window.set_size_request(width as i32, height as i32);
    let window = pointer(&window);
    // SAFETY: `window` is the live GTK window of a Tauri window, not yet
    // realized, on the GTK thread. The library copies `namespace`.
    unsafe {
        (library.init_for_window)(window);
        (library.set_namespace)(window, namespace.as_ptr());
        (library.set_layer)(window, layer);
        (library.set_keyboard_mode)(window, keyboard);
    }
    Some(window)
}

/// Make the hidden tray window one that [`place_popup`] can put beside the
/// panel. Without this it opens where the desktop puts it.
pub fn popup(window: &WebviewWindow, size: (f64, f64)) {
    // Below version 4 a surface cannot take the keys and give them back at a
    // click elsewhere, so the window would not close then.
    // SAFETY: GTK runs, on this thread, with a Wayland display.
    let Some(library) = library().filter(|library| unsafe { (library.protocol_version)() } >= 4)
    else {
        return;
    };
    make(
        library,
        window,
        c"neutrafi-tray",
        size,
        LAYER_TOP,
        KEYBOARD_ON_DEMAND,
    );
}

/// Make the hidden volume display a surface at the bottom centre, above all
/// windows, that never takes the keys. The desktop picks the screen.
pub fn display(window: &WebviewWindow, size: (f64, f64), bottom_gap: f64) {
    let Some(library) = library() else {
        return;
    };
    let Some(window) = make(
        library,
        window,
        c"neutrafi-volume",
        size,
        LAYER_OVERLAY,
        KEYBOARD_NONE,
    ) else {
        return;
    };
    // SAFETY: `window` is the surface made above, on the GTK thread.
    unsafe {
        (library.set_anchor)(window, Edge::Bottom as c_int, 1);
        (library.set_margin)(window, Edge::Bottom as c_int, bottom_gap as c_int);
    }
}

/// Anchor the tray window beside the panel that was clicked at `click`, on that
/// monitor. False when `window` is a normal window, which the caller then moves.
pub fn place_popup(window: &WebviewWindow, click: (i32, i32), size: (f64, f64)) -> bool {
    let (Some(library), Ok(window), Some(display)) =
        (library(), window.gtk_window(), gdk::Display::default())
    else {
        return false;
    };
    let window = pointer(&window);
    // SAFETY: `window` is a live GTK window, on the GTK thread.
    if unsafe { (library.is_layer_window)(window) } == 0 {
        return false;
    }
    let monitors: Vec<gdk::Monitor> = (0..display.n_monitors())
        .filter_map(|index| display.monitor(index))
        .collect();
    let areas: Vec<PxRect> = monitors
        .iter()
        .map(|monitor| {
            let area = monitor.geometry();
            PxRect {
                x: area.x(),
                y: area.y(),
                width: area.width(),
                height: area.height(),
            }
        })
        .collect();
    let found = monitor_at(&areas, click);
    let Some(&area) = areas.get(found.unwrap_or(0)) else {
        return false;
    };
    let (width, height) = (size.0 as i32, size.1 as i32);
    let (edge, along) = beside_click(click, area, width, height, MARGIN);
    let across = match edge {
        Edge::Top | Edge::Bottom => Edge::Left,
        Edge::Left | Edge::Right => Edge::Top,
    };
    // A click on no monitor leaves the choice to the desktop.
    let monitor = found.map_or(std::ptr::null_mut(), |index| {
        monitors[index].to_glib_none().0
    });
    // SAFETY: `window` is the layer surface; `monitor` is null or lives in
    // `monitors` until the end of this function.
    unsafe {
        (library.set_monitor)(window, monitor);
        for other in [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom] {
            let anchored = other == edge || other == across;
            (library.set_anchor)(window, other as c_int, c_int::from(anchored));
        }
        (library.set_margin)(window, edge as c_int, GAP);
        (library.set_margin)(window, across as c_int, along);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{load, LIBRARY};

    #[test]
    fn a_missing_library_is_noticed_and_an_installed_one_has_every_call() {
        assert!(load(c"libneutrafi-not-installed.so.1").is_none());
        // A library without these calls is as good as none.
        assert!(load(c"libc.so.6").is_none());
        if std::path::Path::new("/usr/lib/libgtk-layer-shell.so.0").exists()
            || std::path::Path::new("/usr/lib/x86_64-linux-gnu/libgtk-layer-shell.so.0").exists()
        {
            assert!(load(LIBRARY).is_some());
        }
    }
}
