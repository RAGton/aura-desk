//! Tauri IPC commands for autonomous agent run control.
//!
//! Exposes the operations the Control Center needs on a running agent: stop
//! it, approve or reject a single gated step, and read the persisted event
//! audit trail.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use auradesk_core::application::agent_runtime::{
    AgentLoop, AgentRunService, ExecutionRuntime,
};
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::context_engine::ContextEngineService;
use auradesk_core::application::settings::SettingsService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentEventRecord, AgentExecutionSummary, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::ai::{NewChatMessage, ReasoningEffort, ThinkingMode};
use auradesk_core::domain::settings_key::SettingsKey;
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::provider_runtime::ProviderRuntimeResolver;
use auradesk_core::CoreError;
use tauri::{Emitter, State};

use crate::ai::ReqwestProviderTransport;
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
        AgentRunService::new(std::sync::Arc::clone(&db))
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
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    run_id: String,
    step_id: String,
    approve: bool,
) -> Result<AgentExecutionSummary, String> {
    let db = db_from(&state);
    let nexora = std::sync::Arc::clone(&state.nexora);
    tauri::async_runtime::spawn_blocking(move || {
        let restored = AgentLoop::restore_from_db(&db, &run_id)
            .map_err(|e| format!("agents_step_approve restore: {e}"))?;
        let is_model_pending = restored.plan.steps.is_empty()
            && restored
                .plan
                .task_state
                .as_ref()
                .is_some_and(|ts| ts.pending_approvals.iter().any(|p| p.tool_call_id == step_id));

        if !is_model_pending {
            return AgentRunService::new(db)
                .approve_step(&run_id, &step_id, approve)
                .map_err(|e| format!("agents_step_approve: {e}"));
        }

        let ckpt_model = restored
            .plan
            .task_state
            .as_ref()
            .and_then(|ts| ts.checkpoint.as_ref())
            .and_then(|c| c.model_id.clone());
        let ckpt_prompt = restored
            .plan
            .task_state
            .as_ref()
            .and_then(|ts| ts.checkpoint.as_ref())
            .and_then(|c| c.system_prompt.clone())
            .unwrap_or_else(|| ContextEngineService::new(&db).resolve_system_prompt());

        let scope = build_agent_memory_scope(&db, restored.session_id.as_deref(), None, None)
            .map_err(|e| format!("agents_step_approve auth: {e}"))?;
        let secret_store = auradesk_core::infrastructure::secret_store::SecretStore::default();
        let resolved_provider = ProviderRuntimeResolver::resolve(
            &db,
            &secret_store,
            std::sync::Arc::new(ReqwestProviderTransport),
            restored.session_id.as_deref(),
            ckpt_model.as_deref(),
        )
        .map_err(|e| format!("agents_step_approve provider ({:?}): {}", e.kind, e.message))?;

        let mut reg_svc = CapabilityRegistryService::load_unified(&db)
            .map_err(|e| format!("agents_step_approve registry: {e}"))?;
        let tool_runtime = ToolRuntimeService::new();
        let resolved_root = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let ctx = ToolExecutionContext::new(resolved_root);
        let memory = nexora.build_adapter(std::sync::Arc::clone(&db), scope, Some(run_id.clone()));

        let app_progress = app.clone();
        let event_sink = std::sync::Arc::new(move |ev: &auradesk_core::domain::agent_runtime::AgentExecutionEvent| {
            let _ = app_progress.emit("auradesk://agent-progress", ev);
        });
        let app_stream = app;
        let stream_sink = std::sync::Arc::new(move |ev: auradesk_core::domain::model_provider::ModelStreamEvent| {
            let _ = app_stream.emit("auradesk://agent-stream", ev);
        });

        AgentRunService::new(std::sync::Arc::clone(&db))
            .approve_step_and_resume_with_model_and_sinks(
                &run_id,
                &step_id,
                approve,
                resolved_provider.provider.as_ref(),
                &tool_runtime,
                reg_svc.registry_mut(),
                Some(&memory),
                &ctx,
                &resolved_provider.model,
                &ckpt_prompt,
                Some(event_sink),
                Some(stream_sink),
            )
            .map_err(|e| format!("agents_step_approve resume: {e}"))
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
        AgentRunService::new(std::sync::Arc::clone(&db))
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
    app: tauri::AppHandle,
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
        let ipc_started = std::time::Instant::now();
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

        let resolve_start = std::time::Instant::now();
        let secret_store = auradesk_core::infrastructure::secret_store::SecretStore::default();
        let resolved_provider = ProviderRuntimeResolver::resolve(
            &db,
            &secret_store,
            std::sync::Arc::new(ReqwestProviderTransport),
            session_id.as_deref(),
            model.as_deref(),
        )
        .map_err(|e| format!("agents_run_with_model provider ({:?}): {}", e.kind, e.message))?;
        let provider_resolve_ms = resolve_start.elapsed().as_millis() as u64;
        let model_name = resolved_provider.model.clone();
        let provider_kind = resolved_provider.kind.clone();
        let provider = resolved_provider.provider;

        let settings = SettingsService::new(&db);
        let effective_effort = reasoning_effort
            .as_deref()
            .and_then(ReasoningEffort::from_str)
            .or_else(|| {
                settings
                    .get(SettingsKey::AiReasoningEffort)
                    .ok()
                    .flatten()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .and_then(|s| ReasoningEffort::from_str(&s))
            });
        let effective_temperature = settings
            .get(SettingsKey::AiTemperature)
            .ok()
            .flatten()
            .and_then(|v| v.as_f64())
            .filter(|n| (0.0..=2.0).contains(n))
            .map(|n| n as f32);
        let effective_max_tokens = settings
            .get(SettingsKey::AiMaxTokens)
            .ok()
            .flatten()
            .and_then(|v| v.as_u64())
            .filter(|n| *n > 0)
            .and_then(|n| u32::try_from(n).ok());
        let effective_thinking = settings
            .get(SettingsKey::AiThinking)
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(str::to_string))
            .and_then(|s| ThinkingMode::from_str(&s));

        let mut reg_svc = CapabilityRegistryService::load_unified(&db)
            .map_err(|e| format!("agents_run_with_model registry: {e}"))?;
        let _session_lock = ExecutionRuntime::global()
            .acquire_session_lock(session_id.as_deref())
            .map_err(|e| format!("agents_run_with_model lock: {e}"))?;
        let _concurrency_slot = ExecutionRuntime::global()
            .acquire_concurrency_slot()
            .map_err(|e| format!("agents_run_with_model slot: {e}"))?;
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
                max_tokens: effective_max_tokens,
                temperature: effective_temperature,
                reasoning_effort: effective_effort,
                thinking: effective_thinking,
                ..AgentLoopConfig::default()
            },
        );
        let app_handle = app.clone();
        agent.set_event_sink(std::sync::Arc::new(move |ev| {
            let _ = app_handle.emit("auradesk://agent-progress", ev);
        }));
        let app_stream = app.clone();
        agent.set_stream_sink(std::sync::Arc::new(move |ev| {
            let _ = app_stream.emit("auradesk://agent-stream", ev);
        }));
        let system_prompt = ContextEngineService::new(&db).resolve_system_prompt();

        let mut summary = agent
            .run_with_model_context(
                provider.as_ref(),
                &tool_runtime,
                reg_svc.registry_mut(),
                Some(&db),
                Some(&memory),
                &ctx,
                &model_name,
                &system_prompt,
            )
            .map_err(|e| format!("agents_run_with_model: {e}"))?;

        let persist_chat_start = std::time::Instant::now();
        if let Some(sid) = chat_sid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let chat = ChatService::new(&db);
            let _ = chat.append(NewChatMessage {
                session_id: sid.to_string(),
                role: "user".to_string(),
                content: goal,
                provider: Some(provider_kind.clone()),
                model: Some(model_name.clone()),
                area_id: None,
                reasoning_content: None,
            });
            if let Some(reply_text) = extract_summary_reply_text(&summary) {
                let _ = chat.append(NewChatMessage {
                    session_id: sid.to_string(),
                    role: "assistant".to_string(),
                    content: reply_text,
                    provider: Some(provider_kind),
                    model: Some(model_name),
                    area_id: None,
                    reasoning_content: None,
                });
            }
        }
        let persist_chat_ms = persist_chat_start.elapsed().as_millis() as u64;
        if let Some(ref mut metrics) = summary.metrics {
            metrics.provider_resolve_time_ms = provider_resolve_ms;
            metrics.persistence_time_ms = metrics.persistence_time_ms.saturating_add(persist_chat_ms);
            metrics.total_execution_time_ms = ipc_started.elapsed().as_millis() as u64;
            crate::logging::log_info(format!(
                "agents_run_with_model metrics: run_id={} status={} total_ms={} resolve_ms={} ctx_ms={} mem_ms={} provider_ms={} tool_ms={} persist_ms={}",
                summary.run_id,
                summary.status.as_str(),
                metrics.total_execution_time_ms,
                metrics.provider_resolve_time_ms,
                metrics.context_build_time_ms,
                metrics.memory_retrieval_time_ms,
                metrics.provider_latency_ms,
                metrics.tool_execution_time_ms,
                metrics.persistence_time_ms,
            ));
        }

        Ok(summary)
    })
    .await
    .map_err(|e| format!("agents_run_with_model join: {e}"))?
}

/// Start a model-driven agent run in a decoupled background worker and return
/// the initial `AgentExecutionSummary` (`run_id`) immediately without blocking IPC.
#[tauri::command]
pub async fn agents_run_start_background(
    app: tauri::AppHandle,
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
        .map_err(|e| format!("agents_run_start_background auth: {e}"))?;

        let settings = SettingsService::new(&db);
        let effective_effort = reasoning_effort
            .as_deref()
            .and_then(ReasoningEffort::from_str)
            .or_else(|| {
                settings
                    .get(SettingsKey::AiReasoningEffort)
                    .ok()
                    .flatten()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .and_then(|s| ReasoningEffort::from_str(&s))
            });
        let effective_temperature = settings
            .get(SettingsKey::AiTemperature)
            .ok()
            .flatten()
            .and_then(|v| v.as_f64())
            .filter(|n| (0.0..=2.0).contains(n))
            .map(|n| n as f32);
        let effective_max_tokens = settings
            .get(SettingsKey::AiMaxTokens)
            .ok()
            .flatten()
            .and_then(|v| v.as_u64())
            .filter(|n| *n > 0)
            .and_then(|n| u32::try_from(n).ok());
        let effective_thinking = settings
            .get(SettingsKey::AiThinking)
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(str::to_string))
            .and_then(|s| ThinkingMode::from_str(&s));

        let run_id = format!(
            "run-{}-{}",
            chrono::Utc::now().timestamp_millis(),
            AGENT_RUN_SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let plan = ExecutionPlan::new(format!("plan-{run_id}"), &goal);
        let mut agent = AgentLoop::new(
            run_id.clone(),
            session_id.clone(),
            "coding_agent",
            plan,
            AgentLoopConfig {
                max_tokens: effective_max_tokens,
                temperature: effective_temperature,
                reasoning_effort: effective_effort,
                thinking: effective_thinking,
                ..AgentLoopConfig::default()
            },
        );
        let app_handle = app.clone();
        agent.set_event_sink(std::sync::Arc::new(move |ev| {
            let _ = app_handle.emit("auradesk://agent-progress", ev);
        }));
        let app_stream = app.clone();
        agent.set_stream_sink(std::sync::Arc::new(move |ev| {
            let _ = app_stream.emit("auradesk://agent-stream", ev);
        }));

        let tool_runtime = Arc::new(ToolRuntimeService::new());
        let chat_sid = session_id.clone();
        let model_override = model;
        let (initial_summary, _handle) = ExecutionRuntime::global()
            .spawn_run(Arc::clone(&db), agent, tool_runtime, move |mut agent, tool_rt, db| {
                let secret_store = auradesk_core::infrastructure::secret_store::SecretStore::default();
                let resolved_provider = ProviderRuntimeResolver::resolve(
                    &db,
                    &secret_store,
                    std::sync::Arc::new(ReqwestProviderTransport),
                    chat_sid.as_deref(),
                    model_override.as_deref(),
                )
                .map_err(|e| CoreError::internal(format!("provider ({:?}): {}", e.kind, e.message)))?;
                let model_name = resolved_provider.model;
                let provider_kind = resolved_provider.kind;
                let provider = resolved_provider.provider;

                let mut reg_svc = CapabilityRegistryService::load_unified(&db)?;
                let ctx = ToolExecutionContext::new(resolved_root);
                let memory = nexora.build_adapter(Arc::clone(&db), scope, Some(agent.run_id.clone()));
                let system_prompt = ContextEngineService::new(&db).resolve_system_prompt();

                let summary = agent.run_with_model_context(
                    provider.as_ref(),
                    tool_rt.as_ref(),
                    reg_svc.registry_mut(),
                    Some(&db),
                    Some(&memory),
                    &ctx,
                    &model_name,
                    &system_prompt,
                )?;

                if let Some(sid) = chat_sid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    let chat = ChatService::new(&db);
                    let _ = chat.append(NewChatMessage {
                        session_id: sid.to_string(),
                        role: "user".to_string(),
                        content: goal,
                        provider: Some(provider_kind.clone()),
                        model: Some(model_name.clone()),
                        area_id: None,
                        reasoning_content: None,
                    });
                    if let Some(reply_text) = extract_summary_reply_text(&summary) {
                        let _ = chat.append(NewChatMessage {
                            session_id: sid.to_string(),
                            role: "assistant".to_string(),
                            content: reply_text,
                            provider: Some(provider_kind),
                            model: Some(model_name),
                            area_id: None,
                            reasoning_content: None,
                        });
                    }
                }
                Ok(summary)
            })
            .map_err(|e| format!("agents_run_start_background: {e}"))?;

        Ok(initial_summary)
    })
    .await
    .map_err(|e| format!("agents_run_start_background join: {e}"))?
}

/// Restore the current persisted summary for a run (`run_id`).
#[tauri::command]
pub async fn agents_run_get(
    state: State<'_, AppState>,
    run_id: String,
) -> Result<AgentExecutionSummary, String> {
    let db = db_from(&state);
    tauri::async_runtime::spawn_blocking(move || {
        AgentLoop::restore_from_db(&db, &run_id)
            .map(|l| l.summary())
            .map_err(|e| format!("agents_run_get: {e}"))
    })
    .await
    .map_err(|e| format!("agents_run_get join: {e}"))?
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
