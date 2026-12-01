//! Context Engine and chat session configuration IPC commands.
//!
//! Exposes the real 7-layer context build (the same assembly used by the
//! assistant turn) plus the session knobs that are otherwise only reachable
//! through raw SQL: title, token budget, model and provider.

use auradesk_core::application::chat::{ChatService, DEFAULT_CHAT_SESSION};
use auradesk_core::application::context_engine::{ContextEngineService, ContextPackage};
use auradesk_core::domain::ai::{ChatMessage, ChatSession};
use tauri::State;

use crate::runtime::{db_from, AppState};

/// Build the real context package for a session.
///
/// Uses the canonical system prompt of the session and empty workspace and
/// tool inputs, so the returned layers, token totals, budget, usage and
/// compression flag describe the context exactly as the engine assembles it.
#[tauri::command]
pub fn context_engine_build(
    state: State<'_, AppState>,
    session_id: Option<String>,
    user_prompt: Option<String>,
) -> Result<ContextPackage, String> {
    let db = db_from(&state);
    let engine = ContextEngineService::new(&db);
    let requested = session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_CHAT_SESSION);
    let effective_sid = ChatService::new(&db)
        .get_session(requested)
        .map_err(|e| format!("context_engine_build: {e}"))?
        .map(|s| s.id)
        .unwrap_or_else(|| requested.to_string());
    let system_prompt = engine.resolve_system_prompt();

    engine
        .build_context(
            Some(effective_sid.as_str()),
            user_prompt.as_deref().unwrap_or_default(),
            &system_prompt,
            "",
            &[],
            &[],
        )
        .map_err(|e| format!("context_engine_build: {e}"))
}

/// Update the mutable configuration of a session.
///
/// Only the provided fields change; the token budget is clamped to the range
/// accepted by the core service.
#[tauri::command]
pub fn chat_sessions_update(
    state: State<'_, AppState>,
    session_id: String,
    title: Option<String>,
    token_budget: Option<u64>,
    model: Option<String>,
    provider: Option<String>,
) -> Result<ChatSession, String> {
    let db = db_from(&state);
    ChatService::new(&db)
        .update_session(
            &session_id,
            title.as_deref(),
            token_budget,
            model.as_deref(),
            provider.as_deref(),
        )
        .map_err(|e| format!("chat_sessions_update: {e}"))
}

/// Append a chat message to a session without going through the AI path.
#[tauri::command]
pub fn chat_append(
    state: State<'_, AppState>,
    session_id: Option<String>,
    role: String,
    content: String,
) -> Result<ChatMessage, String> {
    let db = db_from(&state);
    ChatService::new(&db)
        .append_message(session_id.as_deref(), &role, &content)
        .map_err(|e| format!("chat_append: {e}"))
}
