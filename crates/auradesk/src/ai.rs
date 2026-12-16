//! Multi-provider AI orchestrator for Aura.
//!
//! Supports OpenAI / Codex API, MiniMax, Ollama (local), OpenRouter, Custom
//! OpenAI-compatible endpoints, local CLIs (`hermes`, `codex`), and deterministic
//! offline intent proposals. All conversation turns are persisted in `chat_messages`.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use auradesk_core::application::agents::AgentOrchestratorService;
use auradesk_core::application::chat::{ChatService, DEFAULT_CHAT_SESSION};
use auradesk_core::application::context_engine::ContextEngineService;
use auradesk_core::application::pomodoros::PomodorosService;
use auradesk_core::application::providers::{
    backoff_delay_ms, retry_after_delay_ms, ProviderCandidate, ProviderErrorKind, ProviderRegistry,
    ProviderRequest, MAX_ATTEMPTS_PER_CANDIDATE,
};
use auradesk_core::application::reminders::RemindersService;
use auradesk_core::application::settings::SettingsService;
use auradesk_core::application::tasks::TasksService;
use auradesk_core::domain::ai::{
    build_aura_dynamic_context, build_aura_static_system_prompt, AiProviderKind, NewChatMessage,
    ReasoningEffort, SessionScopeKind, ThinkingMode,
};
use auradesk_core::domain::settings_key::SettingsKey;
use auradesk_core::domain::task::{TaskFilter, TaskStatus};
use auradesk_core::infrastructure::clock::SystemClock;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::secret_store::SecretStore;
use auradesk_core::CoreError;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::hermes::{HermesChatReply, HermesStreamEvent};

static AI_REQ_SEQ: AtomicU64 = AtomicU64::new(1);

/// Default sampling temperature for providers that honour it.
///
/// Low enough to keep the answers deterministic and cheap to re-run, high
/// enough to avoid the repetitive wording that a near-zero temperature
/// produces on reasoning-heavy prompts.
const DEFAULT_TEMPERATURE: f64 = 0.2;

/// Snapshot of the resolved AI provider configuration and local CLI availability.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderStatus {
    pub configured_provider: String,
    pub active_provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub has_api_key: bool,
    pub hermes_cli_available: bool,
    pub codex_cli_available: bool,
    pub ready: bool,
}

#[derive(Debug, Clone)]
struct ResolvedProvider {
    configured: AiProviderKind,
    active: AiProviderKind,
    base_url: Option<String>,
    model: String,
    api_key: Option<String>,
    system_prompt: Option<String>,
    locale: String,
    hermes_cli: bool,
    codex_cli: Option<PathBuf>,
    /// Sampling temperature sent to providers that honour it.
    temperature: f64,
    /// Output token budget, sent as `max_completion_tokens` when supported.
    max_tokens: Option<i64>,
    /// Reasoning effort for thinking-capable models.
    reasoning_effort: Option<ReasoningEffort>,
    /// Thinking block mode.
    thinking: ThinkingMode,
}

fn read_str_setting(settings: &SettingsService, key: SettingsKey) -> Option<String> {
    settings
        .get(key)
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_string))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn find_cli_binary(name: &str, env_override: &str) -> Option<PathBuf> {
    if let Some(ov) = std::env::var_os(env_override).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(ov);
        if p.exists() {
            return Some(p);
        }
    }
    #[cfg(target_os = "windows")]
    let candidates = [
        format!("{name}.exe"),
        format!("{name}.cmd"),
        name.to_string(),
    ];
    #[cfg(not(target_os = "windows"))]
    let candidates = [name.to_string()];

    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            for cand in &candidates {
                let full = dir.join(cand);
                if full.is_file() {
                    return Some(full);
                }
            }
        }
    }
    None
}

fn resolve_provider(db: &Db) -> ResolvedProvider {
    let settings = SettingsService::new(db);
    let configured = read_str_setting(&settings, SettingsKey::AiProvider)
        .map(|s| AiProviderKind::from_str(&s))
        .unwrap_or(AiProviderKind::Auto);
    let custom_base = read_str_setting(&settings, SettingsKey::AiBaseUrl);
    let custom_model = read_str_setting(&settings, SettingsKey::AiModel);
    let setting_key = read_str_setting(&settings, SettingsKey::AiApiKey);
    let system_prompt = read_str_setting(&settings, SettingsKey::AiSystemPrompt);
    let locale =
        read_str_setting(&settings, SettingsKey::AppLocale).unwrap_or_else(|| "pt-BR".to_string());

    let hermes_cli = crate::hermes::check_hermes_status().available;
    let codex_cli = find_cli_binary("codex", "CODEX_BIN");

    let active = match configured {
        AiProviderKind::Auto => {
            if setting_key.is_some() && custom_base.is_some() {
                AiProviderKind::Custom
            } else if std::env::var("MINIMAX_API_KEY")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .is_some()
            {
                AiProviderKind::MiniMax
            } else if setting_key.is_some()
                || std::env::var("OPENAI_API_KEY")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .is_some()
            {
                AiProviderKind::OpenAi
            } else if std::env::var("OPENROUTER_API_KEY")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .is_some()
            {
                AiProviderKind::OpenRouter
            } else if hermes_cli {
                AiProviderKind::HermesCli
            } else if codex_cli.is_some() {
                AiProviderKind::CodexCli
            } else {
                AiProviderKind::Offline
            }
        }
        other => other,
    };

    let base_url = custom_base.or_else(|| active.default_base_url().map(str::to_string));

    let model = custom_model
        .or_else(|| active.default_model().map(str::to_string))
        .unwrap_or_else(|| active.as_str().to_string());

    let api_key = setting_key.or_else(|| {
        active
            .env_api_key_name()
            .and_then(|env_name| std::env::var(env_name).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    });

    let temperature = settings
        .get(SettingsKey::AiTemperature)
        .ok()
        .flatten()
        .and_then(|v| v.as_f64())
        .filter(|n| (0.0..=2.0).contains(n))
        .unwrap_or(DEFAULT_TEMPERATURE);
    let max_tokens = settings
        .get(SettingsKey::AiMaxTokens)
        .ok()
        .flatten()
        .and_then(|v| v.as_i64())
        .filter(|n| *n > 0);
    let reasoning_effort = read_str_setting(&settings, SettingsKey::AiReasoningEffort)
        .and_then(|s| ReasoningEffort::from_str(&s));
    let thinking = read_str_setting(&settings, SettingsKey::AiThinking)
        .and_then(|s| ThinkingMode::from_str(&s))
        .unwrap_or(ThinkingMode::Adaptive);

    ResolvedProvider {
        configured,
        active,
        base_url,
        model,
        api_key,
        system_prompt,
        locale,
        hermes_cli,
        codex_cli,
        temperature,
        max_tokens,
        reasoning_effort,
        thinking,
    }
}

/// Inspect active AI provider readiness without making any network requests.
///
/// Uses [`ProviderRegistry`] as the canonical source of truth whenever at least
/// one provider is registered, falling back to legacy `settings.ai.*` only for
/// unmigrated or CLI/offline setups.
pub fn provider_status(db: &Db) -> AiProviderStatus {
    let secret_store = auradesk_core::infrastructure::secret_store::SecretStore::default();
    let registry = auradesk_core::application::providers::ProviderRegistry::new(db, &secret_store);
    if let Ok(registered) = registry.list() {
        if !registered.is_empty() {
            let active_id = registry.active_provider_id();
            let chosen = active_id
                .as_deref()
                .and_then(|aid| registered.iter().find(|p| p.id == aid && p.enabled))
                .or_else(|| {
                    registered
                        .iter()
                        .filter(|p| p.enabled)
                        .min_by_key(|p| p.priority)
                })
                .unwrap_or(&registered[0]);

            let kind = AiProviderKind::from_str(&chosen.kind);
            let base_url = chosen
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| kind.default_base_url().map(str::to_string));
            let model = chosen
                .default_model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    chosen
                        .models
                        .iter()
                        .map(|m| m.trim())
                        .find(|m| !m.is_empty())
                        .map(str::to_string)
                })
                .or_else(|| kind.default_model().map(str::to_string))
                .unwrap_or_else(|| chosen.kind.clone());

            let has_api_key = chosen
                .credentials
                .iter()
                .filter(|c| c.enabled)
                .any(|c| {
                    secret_store
                        .get_secret(&format!("ai:credential:{}", c.id))
                        .ok()
                        .flatten()
                        .is_some_and(|s| !s.trim().is_empty())
                });
            let hermes_cli = crate::hermes::check_hermes_status().available;
            let codex_cli = find_cli_binary("codex", "CODEX_BIN").is_some();
            let ready = chosen.enabled
                && match kind {
                    AiProviderKind::Ollama => base_url.is_some(),
                    AiProviderKind::Custom => base_url.is_some(),
                    AiProviderKind::HermesCli => hermes_cli,
                    AiProviderKind::CodexCli => codex_cli,
                    AiProviderKind::Offline | AiProviderKind::Auto => true,
                    _ => base_url.is_some() && has_api_key,
                };

            return AiProviderStatus {
                configured_provider: chosen.kind.clone(),
                active_provider: chosen.kind.clone(),
                model,
                base_url,
                has_api_key,
                hermes_cli_available: hermes_cli,
                codex_cli_available: codex_cli,
                ready,
            };
        }
    }

    let r = resolve_provider(db);
    let ready = match r.active {
        AiProviderKind::Ollama => r.base_url.is_some(),
        AiProviderKind::OpenAi
        | AiProviderKind::Anthropic
        | AiProviderKind::Gemini
        | AiProviderKind::MiniMax
        | AiProviderKind::OpenRouter
        | AiProviderKind::Groq
        | AiProviderKind::Custom => r.base_url.is_some() && r.api_key.is_some(),
        AiProviderKind::HermesCli => r.hermes_cli,
        AiProviderKind::CodexCli => r.codex_cli.is_some(),
        AiProviderKind::Offline | AiProviderKind::Auto => true,
    };

    AiProviderStatus {
        configured_provider: r.configured.as_str().to_string(),
        active_provider: r.active.as_str().to_string(),
        model: r.model,
        base_url: r.base_url,
        has_api_key: r.api_key.is_some(),
        hermes_cli_available: r.hermes_cli,
        codex_cli_available: r.codex_cli.is_some(),
        ready,
    }
}

fn build_live_workspace_context(db: &Db) -> String {
    let tasks_svc = TasksService::new(db);
    let all_tasks = tasks_svc.list(&TaskFilter::default()).unwrap_or_default();
    let doing: Vec<&str> = all_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Doing)
        .take(5)
        .map(|t| t.title.as_str())
        .collect();
    let todo_count = all_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Todo)
        .count();
    let done_count = all_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done)
        .count();

    let clock = SystemClock;
    let running_pomo = PomodorosService::with_clock(db, &clock)
        .running_session()
        .ok()
        .flatten();
    let active_reminders = RemindersService::new(db)
        .list(false)
        .map(|v| v.len())
        .unwrap_or(0);

    let mut lines = vec![
        "workspace_snapshot:".to_string(),
        format!(
            "tasks_todo={todo_count} tasks_doing={} tasks_done={done_count}",
            doing.len()
        ),
        format!("active_reminders={active_reminders}"),
    ];
    if !doing.is_empty() {
        lines.push(format!("- Currently in progress: {}.", doing.join("; ")));
    }
    if let Some(pomo) = running_pomo {
        lines.push(format!(
            "- Active Pomodoro: {:?} ({} min planned).",
            pomo.kind, pomo.planned_min
        ));
    }
    lines.join("\n")
}

/// Prevent legacy `hermes_chat_send` from running on project-bound or bot-bound
/// sessions so callers cannot bypass authoritative NEXORA session authorization.
pub fn ensure_legacy_chat_session_allowed(db: &Db, session_id: &str) -> Result<(), CoreError> {
    match ChatService::new(db).get_session_binding(session_id) {
        Ok(binding) if binding.scope_kind != SessionScopeKind::Global => {
            Err(CoreError::validation(
                "session_id",
                format!(
                    "session '{session_id}' is bound to {} context; use agents_run_with_model so NEXORA authorization is enforced",
                    binding.scope_kind.as_str()
                ),
            ))
        }
        _ => Ok(()),
    }
}

/// Send a user message through the configured AI provider (HTTP OpenAI-compatible,
/// Codex CLI, Hermes CLI, or Offline fallback), persisting turns into `chat_messages`
/// for the active session and orchestrating Context Engine compression.
pub fn send_chat_prompt(
    app: &AppHandle,
    db: &Arc<Db>,
    prompt: &str,
    use_cli_hint: bool,
    session_id: Option<&str>,
) -> Result<HermesChatReply, String> {
    let trimmed = prompt.trim();
    if trimmed.is_empty() {
        return Err("prompt cannot be empty".to_string());
    }
    let sid = session_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_CHAT_SESSION)
        .to_string();

    ensure_legacy_chat_session_allowed(db, &sid).map_err(|e| format!("hermes_chat_send: {e}"))?;

    let resolved = resolve_provider(db);
    let chat_svc = ChatService::new(db);
    let _ = chat_svc.append(NewChatMessage {
        session_id: sid.clone(),
        role: "user".to_string(),
        content: trimmed.to_string(),
        provider: None,
        model: None,
        area_id: None,
        reasoning_content: None,
    });
    let _ = AgentOrchestratorService::new(db).plan_goal(Some(&sid), trimmed);

    // HTTP OpenAI-compatible providers (OpenAI / Codex API, MiniMax, Ollama, OpenRouter, Custom)
    if resolved.active.is_http_openai_compatible() {
        let can_call = match resolved.active {
            AiProviderKind::Ollama => resolved.base_url.is_some(),
            _ => resolved.base_url.is_some() && resolved.api_key.is_some(),
        };
        if can_call {
            return spawn_openai_compatible_chat(app, db, trimmed, resolved, sid);
        }
    }

    // Codex CLI adapter
    if resolved.active == AiProviderKind::CodexCli {
        if let Some(bin) = resolved.codex_cli.clone() {
            return spawn_codex_cli_chat(app, db, trimmed, bin, resolved, sid);
        }
    }

    // Retrieve & record context layers even in Hermes/Offline mode so Context Engine tracks session growth.
    let recalled: Vec<(String, String, String)> = crate::hindsight::recall(db, trimmed, None, 6)
        .into_iter()
        .map(|m| (m.id, m.bank, m.content))
        .collect();
    let ws_ctx = build_live_workspace_context(db);
    let base_sys =
        build_aura_static_system_prompt(&resolved.locale, resolved.system_prompt.as_deref());
    let _ = ContextEngineService::new(db).build_context(
        Some(&sid),
        trimmed,
        &base_sys,
        &ws_ctx,
        &recalled,
        &[],
    );

    // Hermes CLI or deterministic offline fallback (preserves full existing proposal workflow)
    let prefer_hermes_cli =
        resolved.active == AiProviderKind::HermesCli || (use_cli_hint && resolved.hermes_cli);
    let reply = crate::hermes::handle_chat_prompt(app, db, trimmed, prefer_hermes_cli, &sid)?;
    if !reply.streaming && !reply.reply_text.trim().is_empty() {
        let _ = ChatService::new(db).append(NewChatMessage {
            session_id: sid,
            role: "assistant".to_string(),
            content: reply.reply_text.clone(),
            provider: Some(reply.mode.clone()),
            model: Some(resolved.model),
            area_id: None,
            reasoning_content: None,
        });
    }
    Ok(reply)
}

fn spawn_openai_compatible_chat(
    app: &AppHandle,
    db: &Arc<Db>,
    prompt: &str,
    resolved: ResolvedProvider,
    session_id: String,
) -> Result<HermesChatReply, String> {
    let req_id = format!("aura-{}", AI_REQ_SEQ.fetch_add(1, Ordering::Relaxed));
    let app_clone = app.clone();
    let db_clone = Arc::clone(db);
    let prompt_owned = prompt.to_string();
    let req_id_clone = req_id.clone();
    let mode_name = resolved.active.as_str().to_string();

    std::thread::spawn(move || {
        let mut live_ctx = build_live_workspace_context(&db_clone);
        let mut tool_outputs = Vec::new();
        if let Some(rag_ctx) = crate::raglight::query_context_for_prompt(&db_clone, &prompt_owned) {
            live_ctx.push_str("\n\n");
            live_ctx.push_str(&rag_ctx);
            tool_outputs.push(rag_ctx);
        }
        let recalled_items = crate::hindsight::recall(&db_clone, &prompt_owned, None, 8);
        let recalled_tuples: Vec<(String, String, String)> = recalled_items
            .iter()
            .map(|m| (m.id.clone(), m.bank.clone(), m.content.clone()))
            .collect();
        if let Some(mem_ctx) = crate::hindsight::recall_context_for_prompt(&db_clone, &prompt_owned)
        {
            live_ctx.push_str("\n\n");
            live_ctx.push_str(&mem_ctx);
        }

        // The system prompt is the *static* prefix of the request. It stays
        // byte-identical between turns so the provider-side prompt cache
        // keeps hitting; everything that changes per turn (workspace
        // snapshot, retrieved memories, RAG hits, compressed summary) goes
        // into the last user message instead.
        let base_sys =
            build_aura_static_system_prompt(&resolved.locale, resolved.system_prompt.as_deref());
        let ctx_pkg = ContextEngineService::new(&db_clone)
            .build_context(
                Some(&session_id),
                &prompt_owned,
                &base_sys,
                &live_ctx,
                &recalled_tuples,
                &tool_outputs,
            )
            .ok();

        let mut dynamic_ctx = live_ctx.clone();
        if let Some(ref pkg) = ctx_pkg {
            if !pkg.session.semantic_summary.trim().is_empty() {
                dynamic_ctx.push_str("\n\nsession_compressed_summary:\n");
                dynamic_ctx.push_str(pkg.session.semantic_summary.trim());
            }
        }
        let dynamic_block = build_aura_dynamic_context(&dynamic_ctx);

        let history = ctx_pkg.map(|p| p.recent_messages).unwrap_or_else(|| {
            ChatService::new(&db_clone)
                .list_recent(Some(&session_id), 14)
                .unwrap_or_default()
        });

        let mut messages = vec![serde_json::json!({
            "role": "system",
            "content": base_sys,
        })];

        for msg in history {
            if msg.role == "user" || msg.role == "assistant" {
                let mut entry = serde_json::json!({
                    "role": msg.role,
                    "content": msg.content,
                });
                // The thinking block is sent back verbatim: the vendor needs
                // the whole assistant message (content + reasoning_content) to
                // continue the chain of thought and to keep the cache valid.
                if msg.role == "assistant" {
                    if let Some(reasoning) = msg
                        .reasoning_content
                        .as_ref()
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                    {
                        entry["reasoning_content"] = serde_json::json!(reasoning);
                    }
                }
                messages.push(entry);
            }
        }

        // The current prompt is always the last message, and it carries the
        // dynamic context block.
        let user_content = format!("{prompt_owned}{dynamic_block}");
        let prompt_is_last = messages
            .last()
            .and_then(|m| m.get("role"))
            .and_then(|r| r.as_str())
            == Some("user")
            && messages
                .last()
                .and_then(|m| m.get("content"))
                .and_then(|c| c.as_str())
                == Some(prompt_owned.as_str());
        if prompt_is_last {
            if let Some(last) = messages.last_mut() {
                last["content"] = serde_json::json!(user_content);
            }
        } else {
            messages.push(serde_json::json!({
                "role": "user",
                "content": user_content,
            }));
        }

        let client = match reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(90))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                emit_stream(
                    &app_clone,
                    &req_id_clone,
                    format!("http_client_error: {e}"),
                    true,
                    true,
                );
                return;
            }
        };

        // The request is tried against every candidate in order: another
        // credential of the same provider first, then the next provider.
        let candidates = build_candidates(&db_clone, &resolved);
        let mut last_error: Option<String> = None;

        'candidate: for candidate in candidates {
            let base = candidate
                .base_url
                .clone()
                .unwrap_or_else(|| "https://api.openai.com/v1".to_string());
            let url = format!("{}/chat/completions", base.trim_end_matches('/'));
            let model = candidate
                .model
                .clone()
                .unwrap_or_else(|| resolved.model.clone());
            let provider_label = candidate.provider_name.clone();
            let mut attempt = 0usize;

            loop {
                attempt += 1;
                let mut req = client.post(&url).json(&build_chat_body(
                    &model,
                    &messages,
                    &candidate.kind,
                    &resolved,
                ));
                if let Some(key) = candidate.secret.as_deref() {
                    req = req.bearer_auth(key);
                }

                match req.send() {
                    Ok(resp) => {
                        let status = resp.status();
                        let retry_after = resp
                            .headers()
                            .get("retry-after")
                            .and_then(|v| v.to_str().ok())
                            .map(str::to_string);
                        let body_text = resp.text().unwrap_or_default();
                        if !status.is_success() {
                            let preview: String = body_text.chars().take(280).collect();
                            let kind =
                                ProviderErrorKind::classify(Some(status.as_u16()), &body_text);
                            last_error = Some(format!(
                                "Provider {provider_label} returned HTTP {status}: {preview}"
                            ));
                            record_candidate_outcome(&db_clone, &candidate, Err(kind));

                            // A malformed request or a refused content is never
                            // repeated: another key would fail the same way.
                            if kind.is_terminal() {
                                emit_stream(
                                    &app_clone,
                                    &req_id_clone,
                                    last_error.clone().unwrap_or_default(),
                                    true,
                                    true,
                                );
                                return;
                            }
                            // The credential was refused: the next candidate is used.
                            if kind.rotates_credential() {
                                continue 'candidate;
                            }
                            // A transient failure: the same candidate is tried again,
                            // with a wait between the attempts.
                            if attempt >= MAX_ATTEMPTS_PER_CANDIDATE {
                                continue 'candidate;
                            }
                            let wait = retry_after_delay_ms(retry_after.as_deref())
                                .unwrap_or_else(|| backoff_delay_ms(attempt - 1));
                            std::thread::sleep(Duration::from_millis(wait));
                            continue;
                        }

                        let parsed: serde_json::Value = match serde_json::from_str(&body_text) {
                            Ok(v) => v,
                            Err(e) => {
                                emit_stream(
                                    &app_clone,
                                    &req_id_clone,
                                    format!("Invalid JSON from {provider_label}: {e}"),
                                    true,
                                    true,
                                );
                                return;
                            }
                        };

                        let content = parsed
                            .pointer("/choices/0/message/content")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();

                        // The thinking block is persisted next to the answer so
                        // the next turn can send it back to the provider.
                        let reasoning_content = parsed
                            .pointer("/choices/0/message/reasoning_content")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);

                        if content.is_empty() {
                            emit_stream(
                                &app_clone,
                                &req_id_clone,
                                format!("Empty response from {provider_label} ({model})."),
                                true,
                                true,
                            );
                            return;
                        }

                        record_candidate_outcome(&db_clone, &candidate, Ok(()));

                        let _ = ChatService::new(&db_clone).append(NewChatMessage {
                            session_id: session_id.clone(),
                            role: "assistant".to_string(),
                            content: content.clone(),
                            provider: Some(provider_label),
                            model: Some(model),
                            area_id: None,
                            reasoning_content: reasoning_content.clone(),
                        });

                        let reply_for_memory = content.clone();
                        emit_stream(&app_clone, &req_id_clone, content, true, false);
                        crate::hindsight::retain_conversation_turn(
                            &db_clone,
                            &prompt_owned,
                            &reply_for_memory,
                        );
                        return;
                    }
                    Err(err) => {
                        // A connection or a timeout failure: the same candidate is
                        // tried again before giving up on it.
                        let kind = ProviderErrorKind::classify(None, &err.to_string());
                        last_error = Some(format!("Request to {provider_label} failed: {err}"));
                        record_candidate_outcome(&db_clone, &candidate, Err(kind));
                        if attempt >= MAX_ATTEMPTS_PER_CANDIDATE {
                            continue 'candidate;
                        }
                        let wait = backoff_delay_ms(attempt - 1);
                        std::thread::sleep(Duration::from_millis(wait));
                        continue;
                    }
                }
            }
        }

        // Every candidate failed: the user is told what happened, and which
        // provider was tried.
        let detail = last_error.unwrap_or_else(|| "no provider available".to_string());
        emit_stream(
            &app_clone,
            &req_id_clone,
            format!("No provider could serve the request. {detail}"),
            true,
            true,
        );
    });

    Ok(HermesChatReply {
        request_id: req_id,
        mode: mode_name,
        reply_text: String::new(),
        proposal: None,
        streaming: true,
    })
}

/// Build the list of candidates that may serve a request.
///
/// The registered providers come first, in the order the user set. When no
/// provider is registered, the single provider of the settings is used, so
/// the behaviour of an existing installation does not change.
/// Build the body of an OpenAI-compatible `/chat/completions` request.
///
/// The parameter set is provider-aware:
///
/// * MiniMax M3/M3.1 always sample with temperature 1 and reject
///   `temperature`/`top_p`, so the sampling parameter is omitted for them.
/// * MiniMax M3.1 accepts `reasoning_effort` and `thinking`; M3.1-Flash
///   always reasons and answers HTTP 400 when `thinking.type` is
///   `disabled`, so the mode falls back to `adaptive` for that model.
/// * The token budget travels as `max_completion_tokens` on MiniMax (the
///   legacy `max_tokens` counts the thinking tokens there) and as
///   `max_tokens` on the other providers.
fn build_chat_body(
    model: &str,
    messages: &[serde_json::Value],
    kind: &str,
    resolved: &ResolvedProvider,
) -> serde_json::Value {
    let lower_model = model.to_ascii_lowercase();
    let is_minimax = kind.trim().eq_ignore_ascii_case("minimax");
    let is_m3 = lower_model.contains("m3");
    let is_m31 = lower_model.contains("m3.1");

    let mut body = serde_json::json!({
        "model": model,
        "messages": messages,
    });

    if !(is_minimax && is_m3) {
        body["temperature"] = serde_json::json!(resolved.temperature);
    }

    if let Some(max_tokens) = resolved.max_tokens {
        if is_minimax && is_m3 {
            body["max_completion_tokens"] = serde_json::json!(max_tokens);
        } else {
            body["max_tokens"] = serde_json::json!(max_tokens);
        }
    }

    if is_minimax && is_m31 {
        if let Some(effort) = resolved.reasoning_effort {
            body["reasoning_effort"] = serde_json::json!(effort.as_str());
        }
        let thinking = match resolved.thinking {
            // M3.1-Flash always reasons: `disabled` is rejected by the API.
            ThinkingMode::Disabled => ThinkingMode::Adaptive,
            other => other,
        };
        body["thinking"] = serde_json::json!({ "type": thinking.as_str() });
    }

    body
}

fn build_candidates(db: &Arc<Db>, resolved: &ResolvedProvider) -> Vec<ProviderCandidate> {
    let secret_store = SecretStore::default();
    let registry = ProviderRegistry::new(db, &secret_store);
    let request = ProviderRequest {
        preferred_model: Some(resolved.model.clone()),
        needs_tools: false,
        preferred_provider_id: registry.active_provider_id(),
    };
    let candidates = registry.resolve_candidates(&request).unwrap_or_default();
    if !candidates.is_empty() {
        return candidates;
    }

    // No registered provider: the legacy single configuration is used.
    vec![ProviderCandidate {
        provider_id: "legacy".to_string(),
        provider_name: resolved.active.as_str().to_string(),
        kind: resolved.active.as_str().to_string(),
        base_url: resolved.base_url.clone(),
        model: Some(resolved.model.clone()),
        credential_id: None,
        credential_label: None,
        secret: resolved.api_key.clone(),
        supports_tools: true,
        priority: 0,
    }]
}

/// Record the outcome of a request against one candidate.
fn record_candidate_outcome(
    db: &Arc<Db>,
    candidate: &ProviderCandidate,
    outcome: Result<(), ProviderErrorKind>,
) {
    if candidate.provider_id == "legacy" {
        return;
    }
    let secret_store = SecretStore::default();
    let registry = ProviderRegistry::new(db, &secret_store);
    let _ = registry.record_outcome(candidate, outcome);
}

fn spawn_codex_cli_chat(
    app: &AppHandle,
    db: &Arc<Db>,
    prompt: &str,
    bin: PathBuf,
    resolved: ResolvedProvider,
    session_id: String,
) -> Result<HermesChatReply, String> {
    let req_id = format!("codex-{}", AI_REQ_SEQ.fetch_add(1, Ordering::Relaxed));
    let app_clone = app.clone();
    let db_clone = Arc::clone(db);
    let prompt_owned = prompt.to_string();
    let req_id_clone = req_id.clone();

    std::thread::spawn(move || {
        let child = Command::new(&bin)
            .args(["exec", &prompt_owned])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();

        match child {
            Ok(mut proc) => {
                let mut acc = String::new();
                if let Some(stdout) = proc.stdout.take() {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        if !acc.is_empty() {
                            acc.push('\n');
                        }
                        acc.push_str(&line);
                        emit_stream(&app_clone, &req_id_clone, format!("{line}\n"), false, false);
                    }
                }
                let _ = proc.wait();
                if !acc.trim().is_empty() {
                    let _ = ChatService::new(&db_clone).append(NewChatMessage {
                        session_id,
                        role: "assistant".to_string(),
                        content: acc,
                        provider: Some("codex_cli".to_string()),
                        model: Some(resolved.model),
                        area_id: None,
                        reasoning_content: None,
                    });
                }
                emit_stream(&app_clone, &req_id_clone, String::new(), true, false);
            }
            Err(e) => {
                emit_stream(
                    &app_clone,
                    &req_id_clone,
                    format!("codex_cli_spawn_error: {e}"),
                    true,
                    true,
                );
            }
        }
    });

    Ok(HermesChatReply {
        request_id: req_id,
        mode: "codex_cli".to_string(),
        reply_text: String::new(),
        proposal: None,
        streaming: true,
    })
}

fn emit_stream(app: &AppHandle, req_id: &str, chunk: String, done: bool, is_error: bool) {
    let _ = app.emit(
        "auradesk://hermes-stream",
        HermesStreamEvent {
            request_id: req_id.to_string(),
            chunk,
            done,
            is_error,
        },
    );
}

/// Concrete HTTP transport for `MiniMaxModelProvider` backed by `reqwest::blocking`.
pub struct ReqwestMiniMaxTransport;

/// Concrete HTTP transport for ADR-0017 multi-provider adapters backed by `reqwest::blocking`.
pub struct ReqwestProviderTransport;

impl auradesk_core::infrastructure::provider_runtime::ProviderHttpTransport
    for ReqwestProviderTransport
{
    fn post_json(
        &self,
        url: &str,
        headers: &[auradesk_core::infrastructure::provider_runtime::HttpRequestHeader],
        body: &serde_json::Value,
    ) -> Result<(u16, serde_json::Value), auradesk_core::domain::model_provider::ModelError> {
        use auradesk_core::domain::model_provider::{ModelError, ModelErrorKind};

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| {
                ModelError::new(ModelErrorKind::Internal, format!("http client: {e}"), false)
            })?;

        let mut req = client.post(url).json(body);
        for h in headers {
            req = req.header(h.name.as_str(), h.value.as_str());
        }

        let resp = req.send().map_err(|e| {
            let kind = if e.is_timeout() {
                ModelErrorKind::Timeout
            } else {
                ModelErrorKind::Unavailable
            };
            ModelError::new(kind, format!("provider request failed: {e}"), true)
        })?;

        let status = resp.status().as_u16();
        let text = resp.text().map_err(|e| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                format!("provider body read failed: {e}"),
                false,
            )
        })?;
        let json_body: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| {
            serde_json::json!({ "error": { "message": text } })
        });
        Ok((status, json_body))
    }

    fn post_json_sse(
        &self,
        url: &str,
        headers: &[auradesk_core::infrastructure::provider_runtime::HttpRequestHeader],
        body: &serde_json::Value,
        cancellation: Option<&auradesk_core::domain::agent_runtime::CancellationHandle>,
        on_line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<u16, auradesk_core::domain::model_provider::ModelError> {
        use std::io::{BufRead, BufReader};
        use auradesk_core::domain::model_provider::{ModelError, ModelErrorKind};

        if cancellation.is_some_and(|c| c.is_cancelled()) {
            return Err(ModelError::new(
                ModelErrorKind::Cancelled,
                "Request cancelled before SSE connection",
                false,
            ));
        }

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .map_err(|e| {
                ModelError::new(ModelErrorKind::Internal, format!("http client: {e}"), false)
            })?;

        let mut req = client.post(url).json(body);
        for h in headers {
            req = req.header(h.name.as_str(), h.value.as_str());
        }

        let resp = req.send().map_err(|e| {
            let kind = if e.is_timeout() {
                ModelErrorKind::Timeout
            } else {
                ModelErrorKind::Unavailable
            };
            ModelError::new(kind, format!("provider stream request failed: {e}"), true)
        })?;

        let status = resp.status().as_u16();
        let reader = BufReader::new(resp);
        for line_res in reader.lines() {
            if cancellation.is_some_and(|c| c.is_cancelled()) {
                return Err(ModelError::new(
                    ModelErrorKind::Cancelled,
                    "Provider stream cancelled mid-flight",
                    false,
                ));
            }
            let line = line_res.map_err(|e| {
                ModelError::new(
                    ModelErrorKind::MalformedResponse,
                    format!("provider stream read failed: {e}"),
                    false,
                )
            })?;
            if !on_line(&line) {
                break;
            }
        }

        Ok(status)
    }
}

impl auradesk_core::infrastructure::model_discovery::ProviderHttpGetTransport
    for ReqwestProviderTransport
{
    fn get_json(
        &self,
        url: &str,
        headers: &[auradesk_core::infrastructure::provider_runtime::HttpRequestHeader],
    ) -> Result<(u16, serde_json::Value), auradesk_core::domain::model_provider::ModelError> {
        use auradesk_core::domain::model_provider::{ModelError, ModelErrorKind};

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| {
                ModelError::new(ModelErrorKind::Internal, format!("http client: {e}"), false)
            })?;

        let mut req = client.get(url);
        for h in headers {
            req = req.header(h.name.as_str(), h.value.as_str());
        }

        let resp = req.send().map_err(|e| {
            let kind = if e.is_timeout() {
                ModelErrorKind::Timeout
            } else {
                ModelErrorKind::Unavailable
            };
            ModelError::new(kind, format!("model discovery request failed: {e}"), true)
        })?;

        let status = resp.status().as_u16();
        let text = resp.text().map_err(|e| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                format!("model discovery body read failed: {e}"),
                false,
            )
        })?;
        let json_body: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                format!("model discovery invalid JSON: {e}"),
                false,
            )
        })?;
        Ok((status, json_body))
    }
}

impl auradesk_core::infrastructure::minimax_provider::MiniMaxTransport for ReqwestMiniMaxTransport {
    fn post_chat_completions(
        &self,
        url: &str,
        api_key: &str,
        body: &serde_json::Value,
    ) -> Result<(u16, serde_json::Value), auradesk_core::domain::model_provider::ModelError> {
        use auradesk_core::domain::model_provider::{ModelError, ModelErrorKind};

        let client = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| ModelError::new(ModelErrorKind::Internal, format!("http client: {e}"), false))?;

        let resp = client
            .post(url)
            .bearer_auth(api_key)
            .json(body)
            .send()
            .map_err(|e| {
                let kind = if e.is_timeout() {
                    ModelErrorKind::Timeout
                } else {
                    ModelErrorKind::Unavailable
                };
                ModelError::new(kind, format!("minimax request failed: {e}"), true)
            })?;

        let status = resp.status().as_u16();
        let json_body: serde_json::Value = resp.json().map_err(|e| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                format!("minimax response json: {e}"),
                false,
            )
        })?;
        Ok((status, json_body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_configured_minimax_provider_and_readiness() {
        let db = Db::open_in_memory().unwrap();
        let settings = SettingsService::new(&db);
        settings
            .set(SettingsKey::AiProvider, serde_json::json!("minimax"))
            .unwrap();
        settings
            .set(SettingsKey::AiApiKey, serde_json::json!("test-secret"))
            .unwrap();

        let status = provider_status(&db);
        assert_eq!(status.active_provider, "minimax");
        assert_eq!(status.model, "MiniMax-M3.1-Flash");
        assert_eq!(
            status.base_url.as_deref(),
            Some("https://api.minimax.io/v1")
        );
        assert!(status.has_api_key);
        assert!(status.ready);
    }

    #[test]
    fn resolves_ollama_without_api_key() {
        let db = Db::open_in_memory().unwrap();
        let settings = SettingsService::new(&db);
        settings
            .set(SettingsKey::AiProvider, serde_json::json!("ollama"))
            .unwrap();

        let status = provider_status(&db);
        assert_eq!(status.active_provider, "ollama");
        assert_eq!(status.model, "llama3.2");
        assert!(status.ready);
    }

    fn resolved_for_tests() -> ResolvedProvider {
        ResolvedProvider {
            configured: AiProviderKind::MiniMax,
            active: AiProviderKind::MiniMax,
            base_url: Some("https://api.minimax.io/v1".to_string()),
            model: "MiniMax-M3.1-Flash".to_string(),
            api_key: Some("secret".to_string()),
            system_prompt: None,
            locale: "pt-BR".to_string(),
            hermes_cli: false,
            codex_cli: None,
            temperature: 0.2,
            max_tokens: Some(4096),
            reasoning_effort: Some(ReasoningEffort::High),
            thinking: ThinkingMode::Adaptive,
        }
    }

    #[test]
    fn minimax_body_omits_temperature_and_sends_thinking_controls() {
        let resolved = resolved_for_tests();
        let messages = vec![serde_json::json!({"role": "user", "content": "oi"})];
        let body = build_chat_body("MiniMax-M3.1-Flash", &messages, "minimax", &resolved);

        // M3/M3.1 always sample with temperature 1 and reject the parameter.
        assert!(body.get("temperature").is_none());
        assert_eq!(body["reasoning_effort"], serde_json::json!("high"));
        assert_eq!(body["thinking"], serde_json::json!({ "type": "adaptive" }));
        // The token budget counts the thinking block on MiniMax.
        assert_eq!(body["max_completion_tokens"], serde_json::json!(4096));
        assert!(body.get("max_tokens").is_none());
    }

    #[test]
    fn minimax_thinking_disabled_falls_back_to_adaptive() {
        let mut resolved = resolved_for_tests();
        resolved.thinking = ThinkingMode::Disabled;
        let messages = vec![serde_json::json!({"role": "user", "content": "oi"})];
        let body = build_chat_body("MiniMax-M3.1-Flash", &messages, "minimax", &resolved);
        assert_eq!(body["thinking"], serde_json::json!({ "type": "adaptive" }));
    }

    #[test]
    fn other_providers_keep_temperature_and_legacy_max_tokens() {
        let mut resolved = resolved_for_tests();
        resolved.active = AiProviderKind::OpenAi;
        let messages = vec![serde_json::json!({"role": "user", "content": "oi"})];
        let body = build_chat_body("gpt-4.1-mini", &messages, "openai", &resolved);

        assert_eq!(body["temperature"], serde_json::json!(0.2));
        assert_eq!(body["max_tokens"], serde_json::json!(4096));
        assert!(body.get("reasoning_effort").is_none());
        assert!(body.get("thinking").is_none());
    }

    #[test]
    fn reads_ai_generation_settings_from_the_settings_table() {
        let db = Db::open_in_memory().unwrap();
        let settings = SettingsService::new(&db);
        settings
            .set(SettingsKey::AiProvider, serde_json::json!("minimax"))
            .unwrap();
        settings
            .set(SettingsKey::AiTemperature, serde_json::json!(0.15))
            .unwrap();
        settings
            .set(SettingsKey::AiMaxTokens, serde_json::json!(2048))
            .unwrap();
        settings
            .set(SettingsKey::AiReasoningEffort, serde_json::json!("xhigh"))
            .unwrap();
        settings
            .set(SettingsKey::AiThinking, serde_json::json!("adaptive"))
            .unwrap();

        let resolved = resolve_provider(&db);
        assert!((resolved.temperature - 0.15).abs() < f64::EPSILON);
        assert_eq!(resolved.max_tokens, Some(2048));
        assert_eq!(resolved.reasoning_effort, Some(ReasoningEffort::XHigh));
        assert_eq!(resolved.thinking, ThinkingMode::Adaptive);
    }

    #[test]
    fn reqwest_minimax_transport_roundtrip_and_errors_against_mock_http_server() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        use auradesk_core::domain::model_provider::{
            ModelErrorKind, ModelMessage, ModelProvider, ModelRequest,
        };
        use auradesk_core::infrastructure::minimax_provider::{
            MiniMaxConfig, MiniMaxModelProvider,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = std::thread::spawn(move || {
            // Serve 3 requests: 200 tool_call+reasoning, 401 auth error, 429 rate limit.
            for (idx, (status_line, body_json)) in [
                (
                    "HTTP/1.1 200 OK",
                    serde_json::json!({
                        "model": "MiniMax-M3.1-Flash",
                        "choices": [{
                            "finish_reason": "tool_calls",
                            "message": {
                                "role": "assistant",
                                "content": "",
                                "reasoning_content": "Need read_file.",
                                "tool_calls": [{
                                    "id": "call_http_1",
                                    "type": "function",
                                    "function": { "name": "read_file", "arguments": "{\"path\":\"a.rs\"}" }
                                }]
                            }
                        }]
                    }),
                ),
                (
                    "HTTP/1.1 401 Unauthorized",
                    serde_json::json!({ "error": { "message": "invalid key" } }),
                ),
                (
                    "HTTP/1.1 429 Too Many Requests",
                    serde_json::json!({ "error": { "message": "rate limited" } }),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap();
                let req_str = String::from_utf8_lossy(&buf[..n]);
                if idx == 0 {
                    assert!(req_str
                        .to_ascii_lowercase()
                        .contains("authorization: bearer test-http-key"));
                    assert!(req_str.contains("POST /v1/chat/completions"));
                }
                let body_str = body_json.to_string();
                let resp = format!(
                    "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                    body_str.len()
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        let mut cfg = MiniMaxConfig::new("test-http-key");
        cfg.base_url = format!("http://{addr}/v1");
        let provider = MiniMaxModelProvider::new(cfg, super::ReqwestMiniMaxTransport);

        let req = ModelRequest {
            model: "MiniMax-M3.1-Flash".to_string(),
            messages: vec![ModelMessage::user("check a.rs")],
            tools: Vec::new(),
            max_tokens: Some(256),
            temperature: None,
            reasoning_effort: None,
            thinking: None,
        };

        let ok = provider.generate(&req).unwrap();
        assert_eq!(ok.reasoning_content.as_deref(), Some("Need read_file."));
        assert_eq!(ok.tool_calls.len(), 1);
        assert_eq!(ok.tool_calls[0].id, "call_http_1");

        assert_eq!(
            provider.generate(&req).unwrap_err().kind,
            ModelErrorKind::AuthFailed
        );
        assert_eq!(
            provider.generate(&req).unwrap_err().kind,
            ModelErrorKind::RateLimited
        );

        server.join().unwrap();
    }
}
