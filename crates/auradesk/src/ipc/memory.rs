//! Tauri IPC commands for the unified memory layer.
//!
//! The three commands are the only entry points the frontend needs to reach
//! Hindsight, the LightRAG knowledge index and the local SQLite mirror: one
//! search, one detail and one neighbor list. Every call blocks on the
//! services, so they run off the async runtime.

use tauri::State;

use crate::memory::{MemoryDetail, MemoryNeighbor, MemorySearchRequest, MemorySearchResponse};
use crate::runtime::{db_from, AppState};

/// Searches the memory stores and answers with one normalized page.
///
/// A store that cannot be reached is reported in `offlineSources`; the
/// results of the stores that answered are returned anyway.
#[tauri::command]
pub async fn memory_search(
    state: State<'_, AppState>,
    request: MemorySearchRequest,
) -> Result<MemorySearchResponse, String> {
    let db = db_from(&state);
    let response =
        tauri::async_runtime::spawn_blocking(move || crate::memory::search(&db, &request))
            .await
            .map_err(|e| format!("memory_search join: {e}"))?;
    Ok(response)
}

/// Reads one memory out of the store the caller names.
#[tauri::command]
pub async fn memory_detail(
    state: State<'_, AppState>,
    source: String,
    bank: Option<String>,
    memory_id: String,
) -> Result<MemoryDetail, String> {
    let db = db_from(&state);
    tauri::async_runtime::spawn_blocking(move || {
        crate::memory::detail(&db, &source, bank.as_deref(), &memory_id)
    })
    .await
    .map_err(|e| format!("memory_detail join: {e}"))?
}

/// Lists the memories that link back to one memory.
#[tauri::command]
pub async fn memory_neighbors(
    state: State<'_, AppState>,
    source: String,
    bank: Option<String>,
    memory_id: String,
) -> Result<Vec<MemoryNeighbor>, String> {
    let db = db_from(&state);
    tauri::async_runtime::spawn_blocking(move || {
        crate::memory::neighbors(&db, &source, bank.as_deref(), &memory_id)
    })
    .await
    .map_err(|e| format!("memory_neighbors join: {e}"))?
}
