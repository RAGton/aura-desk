//! Tauri IPC commands for autonomous agent run control.
//!
//! Exposes the operations the Control Center needs on a running agent: stop
//! it, approve or reject a single gated step, and read the persisted event
//! audit trail.

use auradesk_core::application::agent_runtime::AgentRunService;
use auradesk_core::domain::agent_runtime::{AgentEventRecord, AgentExecutionSummary};
use tauri::State;

use crate::runtime::{db_from, AppState};

/// Number of events returned by `agents_events_list` when the caller does not
/// ask for a specific amount.
const DEFAULT_EVENT_LIMIT: usize = 100;

/// Cancel a running or approval-gated run and persist the outcome.
#[tauri::command]
pub async fn agents_run_cancel(
    state: State<'_, AppState>,
    run_id: String,
) -> Result<AgentExecutionSummary, String> {
    let db = db_from(&state);
    tauri::async_runtime::spawn_blocking(move || {
        AgentRunService::new(db)
            .cancel(&run_id)
            .map_err(|e| format!("agents_run_cancel: {e}"))
    })
    .await
    .map_err(|e| format!("agents_run_cancel join: {e}"))?
}

/// Approve or reject a single gated step of a run.
///
/// Only the given step is decided; the other gated steps keep waiting for
/// their own decision. Rejecting marks the run as failed.
#[tauri::command]
pub async fn agents_step_approve(
    state: State<'_, AppState>,
    run_id: String,
    step_id: String,
    approve: bool,
) -> Result<AgentExecutionSummary, String> {
    let db = db_from(&state);
    tauri::async_runtime::spawn_blocking(move || {
        AgentRunService::new(db)
            .approve_step(&run_id, &step_id, approve)
            .map_err(|e| format!("agents_step_approve: {e}"))
    })
    .await
    .map_err(|e| format!("agents_step_approve join: {e}"))?
}

/// List the persisted agent events, newest first.
#[tauri::command]
pub async fn agents_events_list(
    state: State<'_, AppState>,
    run_id: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<AgentEventRecord>, String> {
    let db = db_from(&state);
    tauri::async_runtime::spawn_blocking(move || {
        AgentRunService::new(db)
            .list_events(run_id.as_deref(), limit.unwrap_or(DEFAULT_EVENT_LIMIT))
            .map_err(|e| format!("agents_events_list: {e}"))
    })
    .await
    .map_err(|e| format!("agents_events_list join: {e}"))?
}
