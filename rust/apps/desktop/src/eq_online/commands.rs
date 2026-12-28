//! Tauri commands for online headphone corrections. Every source is checked
//! against `SOURCES`, and nothing reaches the network unless search is on.
use super::{
    correction_link, corrections, match_device, search, sources, Cache, CorrectionItem, Hit,
    HttpFetch, Memory, SourceInfo, SOURCES,
};
use crate::host_commands::open_target;
use crate::{config, offload, CommandError};
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};

fn cache(app: &AppHandle) -> Result<Cache, CommandError> {
    let root = app
        .path()
        .app_cache_dir()
        .map_err(|error| CommandError::internal(format!("no cache folder: {error}")))?;
    Ok(Cache::new(root.join("eq-online")))
}

fn memory() -> &'static Memory {
    static MEMORY: OnceLock<Memory> = OnceLock::new();
    MEMORY.get_or_init(Memory::default)
}

fn online_search_on(app: &AppHandle) -> bool {
    config::manager(app).config().eq.online_search
}

/// Online sources with the headphone count in the saved list. Never uses the network.
#[tauri::command]
pub async fn eq_online_sources(app: AppHandle) -> Result<Vec<SourceInfo>, CommandError> {
    let cache = cache(&app)?;
    offload(move || Ok::<_, CommandError>(sources(SOURCES, &cache, memory()))).await
}

#[tauri::command]
pub async fn eq_online_search(
    app: AppHandle,
    source_id: String,
    query: String,
) -> Result<Vec<Hit>, CommandError> {
    let enabled = online_search_on(&app);
    let cache = cache(&app)?;
    offload(move || {
        search(
            SOURCES,
            enabled,
            &HttpFetch,
            &cache,
            memory(),
            &source_id,
            &query,
        )
    })
    .await
}

/// Match a device name against the saved list. Never uses the network.
#[tauri::command]
pub async fn eq_online_match(
    app: AppHandle,
    source_id: String,
    device_name: String,
) -> Result<Option<Hit>, CommandError> {
    let cache = cache(&app)?;
    offload(move || {
        Ok::<_, CommandError>(match_device(
            SOURCES,
            &cache,
            memory(),
            &source_id,
            &device_name,
        ))
    })
    .await
}

/// Opens the link of one correction. The interface names the correction; the
/// address comes from the saved list, never from the caller.
#[tauri::command]
pub async fn eq_online_open_link(
    app: AppHandle,
    correction_id: String,
) -> Result<(), CommandError> {
    let cache = cache(&app)?;
    offload(move || {
        let link = correction_link(SOURCES, &cache, memory(), &correction_id)?;
        open_target(&link)
    })
    .await
}

#[tauri::command]
pub async fn eq_online_corrections(
    app: AppHandle,
    source_id: String,
    headphone_id: String,
) -> Result<Vec<CorrectionItem>, CommandError> {
    let enabled = online_search_on(&app);
    let cache = cache(&app)?;
    offload(move || {
        corrections(
            SOURCES,
            enabled,
            &HttpFetch,
            &cache,
            memory(),
            &source_id,
            &headphone_id,
        )
    })
    .await
}
