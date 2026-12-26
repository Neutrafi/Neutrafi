//! The commands of the UI. rust/ui/src/lib/syncApi.ts says what each one does.

use super::contract::{DeletedItem, KeepOrDelete, OutputOffer, ServerInfo, SyncState, TakeSound};
use super::signing_in::{TerminalCode, TerminalStep};
use super::worker::Worker;
use super::Control;
use crate::{offload, CommandError};
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

type Sync<'a> = State<'a, Arc<Control>>;
type Done<T = ()> = Result<T, CommandError>;

/// Run on the thread of the sign-in, without keeping an async task waiting.
async fn ask<T: Send + 'static>(
    control: &Arc<Control>,
    job: impl FnOnce(&mut Worker) -> Done<T> + Send + 'static,
) -> Done<T> {
    let control = Arc::clone(control);
    offload(move || control.ask(job)).await
}

#[tauri::command]
pub(crate) async fn sync_state(sync: Sync<'_>) -> Done<SyncState> {
    let control = Arc::clone(&sync);
    offload(move || Ok::<_, CommandError>(control.state())).await
}

#[tauri::command]
pub(crate) async fn sync_check_server(sync: Sync<'_>, address: String) -> Done<ServerInfo> {
    sync.check_server(&address).await
}

#[tauri::command]
pub(crate) async fn sync_sign_in(sync: Sync<'_>, address: String) -> Done {
    sync.sign_in(&address).await
}

#[tauri::command]
pub(crate) async fn sync_open_browser_again(sync: Sync<'_>) -> Done {
    let control = Arc::clone(&sync);
    offload(move || control.open_browser_again()).await
}

#[tauri::command]
pub(crate) fn sync_cancel_sign_in(sync: Sync<'_>) {
    sync.cancel_sign_in();
}

#[tauri::command]
pub(crate) async fn sync_sign_out(sync: Sync<'_>) -> Done {
    ask(&sync, Worker::sign_out).await
}

#[tauri::command]
pub(crate) async fn sync_sign_out_computer(sync: Sync<'_>, id: String) -> Done {
    ask(&sync, move |worker| worker.sign_out_computer(&id)).await
}

#[tauri::command]
pub(crate) async fn sync_delete_account(sync: Sync<'_>) -> Done {
    ask(&sync, Worker::delete_account).await
}

#[tauri::command]
pub(crate) async fn sync_join_ask(sync: Sync<'_>) -> Done {
    ask(&sync, Worker::join_ask).await
}

#[tauri::command]
pub(crate) async fn sync_join_answer(sync: Sync<'_>, same: bool) -> Done {
    ask(&sync, move |worker| worker.join_answer(same)).await
}

#[tauri::command]
pub(crate) async fn sync_use_recovery_key(sync: Sync<'_>, key: String) -> Done {
    ask(&sync, move |worker| worker.use_recovery_key(&key)).await
}

#[tauri::command]
pub(crate) async fn sync_start_new(sync: Sync<'_>) -> Done {
    ask(&sync, Worker::start_new).await
}

#[tauri::command]
pub(crate) async fn sync_request_look(sync: Sync<'_>, id: String) -> Done {
    ask(&sync, move |worker| worker.request_look(&id)).await
}

#[tauri::command]
pub(crate) async fn sync_request_answer(sync: Sync<'_>, id: String, same: bool) -> Done {
    ask(&sync, move |worker| worker.request_answer(&id, same)).await
}

#[tauri::command]
pub(crate) async fn sync_recovery_key(sync: Sync<'_>) -> Done<String> {
    ask(&sync, |worker| worker.recovery_key()).await
}

/// False when the person closed the dialog.
#[tauri::command]
pub(crate) async fn sync_save_recovery_key(window: WebviewWindow, sync: Sync<'_>) -> Done<bool> {
    let control = Arc::clone(&sync);
    offload(move || {
        let key = control.ask(|worker| worker.recovery_key())?;
        let dialog = window.dialog().file().set_parent(&window);
        let chosen = dialog
            .set_title("Save the recovery key")
            .set_file_name("Neutrafi recovery key.txt")
            .blocking_save_file();
        let Some(chosen) = chosen else {
            return Ok(false);
        };
        let path = chosen.into_path();
        let path = path.map_err(|error| not_saved(&error.to_string()))?;
        write_recovery_key(&path, &key)?;
        control.ask(Worker::recovery_key_saved)?;
        Ok::<_, CommandError>(true)
    })
    .await
}

fn not_saved(reason: &str) -> CommandError {
    CommandError::new(
        "sync.failed",
        format!("The recovery key could not be saved: {reason}"),
    )
}

/// Only this user can read the file, where the system knows such a thing.
pub(super) fn write_recovery_key(path: &Path, key: &str) -> Done {
    let text = format!(
        "Neutrafi recovery key\n\n{key}\n\nWith this key and your sign-in you can read your synced data on a new computer.\nKeep it in a safe place. Nobody can make it again, also not the person who runs the server.\n"
    );
    super::folder::write_private(path, text.as_bytes())
        .map_err(|error| not_saved(&error.to_string()))
}

#[tauri::command]
pub(crate) async fn sync_recovery_key_saved(sync: Sync<'_>) -> Done {
    ask(&sync, Worker::recovery_key_saved).await
}

#[tauri::command]
pub(crate) async fn sync_first_contact(sync: Sync<'_>, app_settings: bool) -> Done {
    ask(&sync, move |worker| worker.first_contact(app_settings)).await
}

/// The state says how it goes.
#[tauri::command]
pub(crate) fn sync_now(sync: Sync<'_>) -> Done {
    sync.now()
}

#[tauri::command]
pub(crate) async fn sync_set_kinds(sync: Sync<'_>, your_sound: bool, app_settings: bool) -> Done {
    ask(&sync, move |worker| {
        worker.set_kinds(your_sound, app_settings)
    })
    .await
}

#[tauri::command]
pub(crate) async fn sync_answer(sync: Sync<'_>, id: String, answer: KeepOrDelete) -> Done {
    ask(&sync, move |worker| worker.answer(&id, answer)).await
}

#[tauri::command]
pub(crate) async fn sync_close_notice(sync: Sync<'_>, id: String) -> Done {
    ask(&sync, move |worker| worker.close_notice(&id)).await
}

#[tauri::command]
pub(crate) async fn sync_go_back(sync: Sync<'_>, id: String) -> Done {
    ask(&sync, move |worker| worker.go_back(&id)).await
}

#[tauri::command]
pub(crate) async fn sync_deleted(sync: Sync<'_>) -> Done<Vec<DeletedItem>> {
    ask(&sync, Worker::deleted).await
}

#[tauri::command]
pub(crate) async fn sync_restore_deleted(sync: Sync<'_>, id: String) -> Done {
    ask(&sync, move |worker| worker.restore_deleted(&id)).await
}

/// Also without an account: a backup file brings sounds of outputs, too.
#[tauri::command]
pub(crate) async fn sync_output_offers(sync: Sync<'_>) -> Done<Vec<OutputOffer>> {
    let control = Arc::clone(&sync);
    offload(move || control.host.output_offers(&control.computers())).await
}

#[tauri::command]
pub(crate) async fn sync_take_output_sounds(sync: Sync<'_>, take: Vec<TakeSound>) -> Done {
    let control = Arc::clone(&sync);
    offload(move || {
        let computers = control.computers();
        control.host.take_output_sounds(&computers, &take)
    })
    .await
}

// --- For the command line ---

/// `neutrafi sync status`. Like the page, it holds no key and no token.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SyncReport {
    #[serde(flatten)]
    state: SyncState,
    /// How a sign-in in a terminal goes. Null without one.
    terminal_sign_in: Option<TerminalStep>,
}

pub(crate) async fn report(app: &AppHandle) -> Done<SyncReport> {
    let control = Arc::clone(&app.state::<Arc<Control>>());
    offload(move || {
        Ok::<_, CommandError>(SyncReport {
            // First: a sign-in that ends in between is in the state below.
            terminal_sign_in: control.terminal_step(),
            state: control.state(),
        })
    })
    .await
}

pub(crate) async fn sign_in_terminal(app: &AppHandle, address: &str) -> Done<TerminalCode> {
    let control = Arc::clone(&app.state::<Arc<Control>>());
    control.sign_in_terminal(address).await
}
