//! Sync in the running app: the events and windows of Tauri.

use super::contract::{OutputOffer, SyncState, TakeSound};
use super::store::{self, FileStore, Remember};
use super::{Control, Host, Signal};
use crate::config::CONFIG_EVENT;
use crate::correction_commands::{CorrectionControl, CORRECTION_EVENT};
use crate::device_commands::DEVICE_EVENT;
use crate::mic_library::MICROPHONES_EVENT;
use crate::tray::PROFILE_EVENT;
use crate::{AppState, CommandError};
use nf_sync::engine::{LocalStore, ThisComputer};
use nf_sync::payload::{DocRef, Document};
use std::sync::{Arc, PoisonError};
use tauri::{App, AppHandle, Emitter, Listener, Manager, Window, WindowEvent};

const SYNC_EVENT: &str = "sync:changed";

struct TauriHost(AppHandle);

impl TauriHost {
    fn sounds<T>(&self, read: impl FnOnce(&CorrectionControl) -> T) -> T {
        let state = self.0.state::<AppState>();
        // Nothing panics while the control is held half changed.
        let control = state
            .correction
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        read(&control)
    }
}

impl Host for TauriHost {
    fn this_computer(&self) -> Result<ThisComputer, String> {
        store::this_computer(&self.0)
    }

    fn files(
        &self,
        device_id: Option<&str>,
        remember: Remember,
    ) -> Result<Box<dyn LocalStore + Send>, String> {
        let files = FileStore::new(&self.0, device_id.map(str::to_owned), remember)?;
        Ok(Box::new(files))
    }

    fn outputs_using(&self, doc: &DocRef) -> Vec<String> {
        self.sounds(|control| store::outputs_using(control, doc))
    }

    fn plays(&self, doc: &DocRef) -> bool {
        self.sounds(|control| store::plays_now(control, doc))
    }

    fn is_new_output(&self, output_id: &str) -> bool {
        self.sounds(|control| control.sound_of(output_id).is_new())
    }

    fn output_offers(&self, computers: &[Document]) -> Result<Vec<OutputOffer>, CommandError> {
        store::output_offers(&self.0, computers)
    }

    fn take_output_sounds(
        &self,
        computers: &[Document],
        take: &[TakeSound],
    ) -> Result<(), CommandError> {
        store::take_output_sounds(&self.0, computers, take)
    }

    fn open_browser(&self, page: &str) -> Result<(), CommandError> {
        crate::host_commands::open_target(page)
    }

    fn window_is_open(&self) -> bool {
        let main = self.0.get_webview_window("main");
        main.is_some_and(|main| {
            main.is_visible().unwrap_or(false) && !main.is_minimized().unwrap_or(false)
        })
    }

    fn publish(&self, state: &SyncState) {
        let _ = self.0.emit(SYNC_EVENT, state);
    }
}

/// Before anything can ask for sync. Nothing runs until [`resume`].
pub(crate) fn install(app: &App) -> tauri::Result<()> {
    let handle = app.handle();
    let host = Box::new(TauriHost(handle.clone()));
    let control = Control::new(host, &app.path().app_data_dir()?);
    app.manage(Arc::clone(&control));
    let signals = [
        (PROFILE_EVENT, Signal::Changed),
        (CORRECTION_EVENT, Signal::Changed),
        (CONFIG_EVENT, Signal::Changed),
        (MICROPHONES_EVENT, Signal::Changed),
        (DEVICE_EVENT, Signal::Outputs),
    ];
    for (event, signal) in signals {
        let control = Arc::clone(&control);
        handle.listen_any(event, move |_| control.signal(signal));
    }
    Ok(())
}

/// Not before a second copy of the app has left: two of them would both write
/// the state of the sync.
pub(crate) fn resume(app: &App) {
    app.state::<Arc<Control>>().resume();
}

pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() == "main" && matches!(event, WindowEvent::Focused(true)) {
        if let Some(control) = window.try_state::<Arc<Control>>() {
            control.signal(Signal::Focus);
        }
    }
}
