//! Tauri IPC commands for autonomous agent run control.
//!
//! Exposes the operations the Control Center needs on a running agent: stop
//! it, approve or reject a single gated step, and read the persisted event
//! audit trail.

use std::sync::atomic::{AtomicU64, Ordering};

use auradesk_core::application::agent_runtime::{AgentLoop, AgentRunService};
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentEventRecord, AgentExecutionSummary, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::ai::{build_aura_system_prompt, NewChatMessage};
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::minimax_provider::{MiniMaxConfig, MiniMaxModelProvider};
use auradesk_core::CoreError;
use tauri::State;

use crate::ai::ReqwestMiniMaxTransport;
use crate::nexora::{BankAccessScope, BankAuthorizer};
use crate::runtime::{db_from, AppState};

/// Number of events returned by `agents_events_list` when the caller does not
/// ask for a specific amount.
const DEFAULT_EVENT_LIMIT: usize = 100;
static AGENT_RUN_SEQ: AtomicU64 = AtomicU64::new(1);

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

/// Build backend-enforced [`BankAccessScope`] authoritatively from the persisted `chat_sessions` row.
///
/// Validates `session_id` before any memory operation and rejects mismatched `project_id` / `bot_ref`
/// overrides rather than trusting client-supplied identity or bank names.
pub fn build_agent_memory_scope(
    db: &Db,
    session_id: Option<&str>,
    project_id: Option<&str>,
    bot_ref: Option<&str>,
) -> Result<BankAccessScope, CoreError> {
    let sid = session_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            CoreError::validation(
                "session_id",
                "session_id is required to authorize agent memory access",
            )
        })?;
    BankAuthorizer::new(db).scope_for_session(sid, project_id, bot_ref)
}

/// Execute a model-driven agent run (`OBSERVE -> PLAN -> ACT -> VERIFY -> REPLAN`)
/// using `CapabilityRegistry`, `ToolRuntimeService`, `NexoraMemoryAdapter`, and `MiniMaxModelProvider`.
#[tauri::command]
pub async fn agents_run_with_model(
    state: State<'_, AppState>,
    goal: String,
    workspace_root: Option<String>,
    session_id: Option<String>,
    model: Option<String>,
    project_id: Option<String>,
    bot_ref: Option<String>,
    reasoning_effort: Option<String>,
) -> Result<AgentExecutionSummary, String> {
    let db = db_from(&state);
    let nexora = std::sync::Arc::clone(&state.nexora);
    tauri::async_runtime::spawn_blocking(move || {
        let resolved_root = workspace_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")));

        let scope = build_agent_memory_scope(
            &db,
            session_id.as_deref(),
            project_id.as_deref(),
            bot_ref.as_deref(),
        )
        .map_err(|e| format!("agents_run_with_model auth: {e}"))?;

        let secret_store = auradesk_core::infrastructure::secret_store::SecretStore::default();
        let registry =
            auradesk_core::application::providers::ProviderRegistry::new(&db, &secret_store);
        let resolved_candidate = registry
            .resolve_candidates(&auradesk_core::application::providers::ProviderRequest {
                preferred_model: model.clone(),
                needs_tools: true,
                preferred_provider_id: registry.active_provider_id(),
            })
            .ok()
            .and_then(|c| c.into_iter().next());

        let api_key = resolved_candidate
            .as_ref()
            .and_then(|c| c.secret.clone())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                secret_store
                    .get_secret("ai.minimax.api_key")
                    .ok()
                    .flatten()
                    .filter(|s| !s.trim().is_empty())
            })
            .or_else(|| std::env::var("MINIMAX_API_KEY").ok())
            .unwrap_or_default();
        let mut cfg = MiniMaxConfig::new(api_key);
        if let Some(base_url) = resolved_candidate
            .as_ref()
            .and_then(|c| c.base_url.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cfg.base_url = base_url.to_string();
        }
        let model_name = model
            .filter(|m| !m.trim().is_empty())
            .or_else(|| resolved_candidate.as_ref().and_then(|c| c.model.clone()))
            .unwrap_or_else(|| cfg.default_model.clone());
        let provider = MiniMaxModelProvider::new(cfg, ReqwestMiniMaxTransport);

        let effective_effort = reasoning_effort
            .as_deref()
            .and_then(auradesk_core::domain::ai::ReasoningEffort::from_str)
            .or_else(|| {
                auradesk_core::application::settings::SettingsService::new(&db)
                    .get(auradesk_core::domain::settings_key::SettingsKey::AiReasoningEffort)
                    .ok()
                    .flatten()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .and_then(|s| auradesk_core::domain::ai::ReasoningEffort::from_str(&s))
            });

        let mut reg_svc = CapabilityRegistryService::load_unified(&db)
            .map_err(|e| format!("agents_run_with_model registry: {e}"))?;
        let tool_runtime = ToolRuntimeService::new();
        let ctx = ToolExecutionContext::new(resolved_root);
        let run_id = format!(
            "run-{}-{}",
            chrono::Utc::now().timestamp_millis(),
            AGENT_RUN_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let memory = nexora.build_adapter(
            std::sync::Arc::clone(&db),
            scope,
            Some(run_id.clone()),
        );
        let plan = ExecutionPlan::new(format!("plan-{run_id}"), &goal);
        let chat_sid = session_id.clone();
        let mut agent = AgentLoop::new(
            run_id,
            session_id,
            "coding_agent",
            plan,
            AgentLoopConfig {
                reasoning_effort: effective_effort,
                ..AgentLoopConfig::default()
            },
        );
        let system_prompt = build_aura_system_prompt("pt-BR", "", None);

        let summary = agent
            .run_with_model_context(
                &provider,
                &tool_runtime,
                reg_svc.registry_mut(),
                Some(&db),
                Some(&memory),
                &ctx,
                &model_name,
                &system_prompt,
            )
            .map_err(|e| format!("agents_run_with_model: {e}"))?;

        if let Some(sid) = chat_sid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let chat = ChatService::new(&db);
            let _ = chat.append(NewChatMessage {
                session_id: sid.to_string(),
                role: "user".to_string(),
                content: goal,
                provider: Some("agent_engine".to_string()),
                model: Some(model_name.clone()),
                area_id: None,
                reasoning_content: None,
            });
            if let Some(reply_text) = extract_summary_reply_text(&summary) {
                let _ = chat.append(NewChatMessage {
                    session_id: sid.to_string(),
                    role: "assistant".to_string(),
                    content: reply_text,
                    provider: Some("agent_engine".to_string()),
                    model: Some(model_name),
                    area_id: None,
                    reasoning_content: None,
                });
            }
        }

        Ok(summary)
    })
    .await
    .map_err(|e| format!("agents_run_with_model join: {e}"))?
}

fn extract_summary_reply_text(summary: &AgentExecutionSummary) -> Option<String> {
    if let Some(val) = summary.final_result.as_ref() {
        if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
        if let Some(obj) = val.as_object() {
            for key in ["answer", "content", "summary", "text"] {
                if let Some(s) = obj
                    .get(key)
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Some(s.to_string());
                }
            }
        }
    }
    summary
        .error
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
