//! Integration tests for ADR-0019 canonical provider configuration across
//! `ai::provider_status`, `ProviderRuntimeResolver`, `ContextEngineService`, and `AgentLoop`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use auradesk::ai::{provider_status, ReqwestProviderTransport};
use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::context_engine::ContextEngineService;
use auradesk_core::application::providers::{CredentialInput, ProviderInput, ProviderRegistry};
use auradesk_core::application::settings::SettingsService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{AgentExecutionStatus, AgentLoopConfig, ExecutionPlan};
use auradesk_core::domain::ai::{ReasoningEffort, ThinkingMode};
use auradesk_core::domain::model_provider::ModelErrorKind;
use auradesk_core::domain::settings_key::SettingsKey;
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::provider_runtime::ProviderRuntimeResolver;
use auradesk_core::infrastructure::secret_store::SecretStore;
use serde_json::{json, Value};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!(
            "auradesk-canon-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct ScopedEnv {
    _guard: MutexGuard<'static, ()>,
    old_xdg: Option<String>,
    old_path: Option<String>,
}

impl ScopedEnv {
    fn isolated(xdg: &std::path::Path) -> Self {
        let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_xdg = std::env::var("XDG_DATA_HOME").ok();
        let old_path = std::env::var("PATH").ok();
        unsafe {
            std::env::set_var("XDG_DATA_HOME", xdg);
            std::env::set_var("PATH", "");
        }
        Self {
            _guard: guard,
            old_xdg,
            old_path,
        }
    }
}

impl Drop for ScopedEnv {
    fn drop(&mut self) {
        unsafe {
            match &self.old_xdg {
                Some(v) => std::env::set_var("XDG_DATA_HOME", v),
                None => std::env::remove_var("XDG_DATA_HOME"),
            }
            match &self.old_path {
                Some(v) => std::env::set_var("PATH", v),
                None => std::env::remove_var("PATH"),
            }
        }
    }
}

fn spawn_capture_server(response_body: Value) -> (String, std::thread::JoinHandle<Value>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            if header_end.is_none() {
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let end = pos + 4;
                    header_end = Some(end);
                    for line in String::from_utf8_lossy(&raw[..end]).lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse::<usize>().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            if let Some(end) = header_end {
                if raw.len() >= end + content_len {
                    break;
                }
            }
        }
        let end = header_end.unwrap_or(raw.len());
        let parsed: Value =
            serde_json::from_slice(&raw[end..raw.len().min(end + content_len)]).unwrap_or(Value::Null);
        let body_str = response_body.to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
            body_str.len()
        );
        stream.write_all(resp.as_bytes()).unwrap();
        parsed
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn provider_status_uses_provider_registry_over_obsolete_legacy_settings() {
    let dir = TempDir::new().unwrap();
    let _env = ScopedEnv::isolated(dir.path());
    let db = Db::open(dir.path()).unwrap();
    let ss = SecretStore::default();

    // Stale legacy settings point to ollama/llama3
    let settings = SettingsService::new(&db);
    settings.set(SettingsKey::AiProvider, json!("ollama")).unwrap();
    settings.set(SettingsKey::AiModel, json!("llama3")).unwrap();

    let reg = ProviderRegistry::new(&db, &ss);
    let p = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "Canonical OpenRouter".to_string(),
            kind: "openrouter".to_string(),
            base_url: None,
            default_model: Some("anthropic/claude-3.7-sonnet".to_string()),
            models: vec!["anthropic/claude-3.7-sonnet".to_string()],
            priority: Some(10),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    reg.add_credential(CredentialInput {
        id: None,
        provider_id: p.id.clone(),
        label: "key".to_string(),
        secret: "or-canonical-key".to_string(),
        priority: Some(10),
        enabled: Some(true),
    })
    .unwrap();
    reg.set_active_provider(Some(&p.id)).unwrap();

    let status = provider_status(&db);
    assert_eq!(status.active_provider, "openrouter");
    assert_eq!(status.model, "anthropic/claude-3.7-sonnet");
    assert!(status.has_api_key);
    assert!(status.ready);
}

#[test]
fn runtime_respects_session_vs_active_provider_system_prompt_and_orphaned_params() {
    let dir = TempDir::new().unwrap();
    let _env = ScopedEnv::isolated(dir.path());
    let db = Db::open(dir.path()).unwrap();
    let ss = SecretStore::default();
    let reg = ProviderRegistry::new(&db, &ss);

    // 1. Missing provider without legacy MiniMax key fails explicitly.
    let err = ProviderRuntimeResolver::resolve(
        &db,
        &ss,
        Arc::new(ReqwestProviderTransport),
        None,
        None,
    )
    .err()
    .unwrap();
    assert_eq!(err.kind, ModelErrorKind::AuthFailed);

    // 2. Register active OpenAI provider (with reasoning model o3-mini) and session-bound Ollama.
    let (oa_base, oa_srv) = spawn_capture_server(json!({
        "model": "o3-mini",
        "choices": [{ "message": { "role": "assistant", "content": "ok-oa" } }]
    }));
    let oa = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "OpenAI".to_string(),
            kind: "openai".to_string(),
            base_url: Some(format!("{oa_base}/v1")),
            default_model: Some("o3-mini".to_string()),
            models: vec!["o3-mini".to_string()],
            priority: Some(10),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    // Without credential -> AuthFailed (no silent fallback)
    let auth_err = ProviderRuntimeResolver::resolve(
        &db,
        &ss,
        Arc::new(ReqwestProviderTransport),
        None,
        None,
    )
    .err()
    .unwrap();
    assert_eq!(auth_err.kind, ModelErrorKind::AuthFailed);

    reg.add_credential(CredentialInput {
        id: None,
        provider_id: oa.id.clone(),
        label: "oa".to_string(),
        secret: "oa-key".to_string(),
        priority: Some(10),
        enabled: Some(true),
    })
    .unwrap();
    reg.set_active_provider(Some(&oa.id)).unwrap();

    // Configure orphaned settings -> must reach ModelRequest when supported
    let settings = SettingsService::new(&db);
    settings
        .set(SettingsKey::AiSystemPrompt, json!("CUSTOM_POLICY_DIRECTIVE"))
        .unwrap();
    settings.set(SettingsKey::AiTemperature, json!(0.25)).unwrap();
    settings.set(SettingsKey::AiMaxTokens, json!(512)).unwrap();
    settings
        .set(SettingsKey::AiThinking, json!("adaptive"))
        .unwrap();

    let resolved = ProviderRuntimeResolver::resolve(
        &db,
        &ss,
        Arc::new(ReqwestProviderTransport),
        None,
        None,
    )
    .unwrap();
    assert_eq!(resolved.kind, "openai");

    let mut cap_reg = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(dir.path().to_path_buf());
    let system_prompt = ContextEngineService::new(&db).resolve_system_prompt();
    assert!(system_prompt.contains("CUSTOM_POLICY_DIRECTIVE"));

    let mut agent = AgentLoop::new(
        "run-oa".to_string(),
        None,
        "coding_agent",
        ExecutionPlan::new("plan-oa", "Check system prompt and params"),
        AgentLoopConfig {
            max_tokens: Some(512),
            temperature: Some(0.25),
            reasoning_effort: Some(ReasoningEffort::High),
            thinking: Some(ThinkingMode::Adaptive),
            ..AgentLoopConfig::default()
        },
    );
    let summary = agent
        .run_with_model_context(
            resolved.provider.as_ref(),
            &tool_runtime,
            cap_reg.registry_mut(),
            Some(&db),
            None,
            &ctx,
            &resolved.model,
            &system_prompt,
        )
        .unwrap();
    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let oa_body = oa_srv.join().unwrap();
    assert_eq!(oa_body["reasoning_effort"], "high");
    assert_eq!(oa_body["max_completion_tokens"], 512);
    // Reasoning o3-mini omits unsupported temperature!
    assert!(oa_body.get("temperature").is_none());
    assert!(oa_body["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("CUSTOM_POLICY_DIRECTIVE"));

    // 3. Session-bound Ollama overrides active OpenAI and omits reasoning_effort cleanly.
    let (ol_base, ol_srv) = spawn_capture_server(json!({
        "model": "llama3.2",
        "message": { "role": "assistant", "content": "ok-ol" },
        "done": true
    }));
    reg.upsert_provider(ProviderInput {
        id: None,
        name: "Local Ollama".to_string(),
        kind: "ollama".to_string(),
        base_url: Some(ol_base),
        default_model: Some("llama3.2".to_string()),
        models: vec!["llama3.2".to_string()],
        priority: Some(50),
        enabled: Some(true),
        supports_tools: Some(true),
        supports_vision: Some(false),
    })
    .unwrap();
    let sess = ChatService::new(&db)
        .create_session(Some("Ollama Session"), Some("llama3.2"), Some("ollama"))
        .unwrap();

    let resolved_sess = ProviderRuntimeResolver::resolve(
        &db,
        &ss,
        Arc::new(ReqwestProviderTransport),
        Some(&sess.id),
        None,
    )
    .unwrap();
    assert_eq!(resolved_sess.kind, "ollama");

    let mut agent_ol = AgentLoop::new(
        "run-ol".to_string(),
        Some(sess.id),
        "coding_agent",
        ExecutionPlan::new("plan-ol", "Say hi"),
        AgentLoopConfig {
            max_tokens: Some(256),
            temperature: Some(0.5),
            reasoning_effort: Some(ReasoningEffort::High),
            ..AgentLoopConfig::default()
        },
    );
    let sum_ol = agent_ol
        .run_with_model_context(
            resolved_sess.provider.as_ref(),
            &tool_runtime,
            cap_reg.registry_mut(),
            Some(&db),
            None,
            &ctx,
            &resolved_sess.model,
            &system_prompt,
        )
        .unwrap();
    assert_eq!(sum_ol.status, AgentExecutionStatus::Completed);
    let ol_body = ol_srv.join().unwrap();
    assert_eq!(ol_body["options"]["num_predict"], 256);
    assert_eq!(ol_body["options"]["temperature"], 0.5);
    assert!(ol_body.get("reasoning_effort").is_none());
}

#[test]
fn minimax_m31_respects_temperature_omission_and_thinking_normalization() {
    let dir = TempDir::new().unwrap();
    let _env = ScopedEnv::isolated(dir.path());
    let db = Db::open(dir.path()).unwrap();
    let ss = SecretStore::default();
    let reg = ProviderRegistry::new(&db, &ss);

    let (mm_base, mm_srv) = spawn_capture_server(json!({
        "model": "MiniMax-M3.1-Flash",
        "choices": [{ "message": { "role": "assistant", "content": "ok-mm" } }]
    }));
    let mm = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "MiniMax".to_string(),
            kind: "minimax".to_string(),
            base_url: Some(format!("{mm_base}/v1")),
            default_model: Some("MiniMax-M3.1-Flash".to_string()),
            models: vec!["MiniMax-M3.1-Flash".to_string()],
            priority: Some(10),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    reg.add_credential(CredentialInput {
        id: None,
        provider_id: mm.id.clone(),
        label: "mm".to_string(),
        secret: "mm-key".to_string(),
        priority: Some(10),
        enabled: Some(true),
    })
    .unwrap();
    reg.set_active_provider(Some(&mm.id)).unwrap();

    let resolved = ProviderRuntimeResolver::resolve(
        &db,
        &ss,
        Arc::new(ReqwestProviderTransport),
        None,
        None,
    )
    .unwrap();
    assert_eq!(resolved.kind, "minimax");

    let mut cap_reg = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(dir.path().to_path_buf());

    let mut agent = AgentLoop::new(
        "run-mm".to_string(),
        None,
        "coding_agent",
        ExecutionPlan::new("plan-mm", "Test MiniMax M3.1 parameter contract"),
        AgentLoopConfig {
            max_tokens: Some(1024),
            temperature: Some(0.5),
            reasoning_effort: Some(ReasoningEffort::XHigh),
            thinking: Some(ThinkingMode::Disabled),
            ..AgentLoopConfig::default()
        },
    );
    let summary = agent
        .run_with_model_context(
            resolved.provider.as_ref(),
            &tool_runtime,
            cap_reg.registry_mut(),
            Some(&db),
            None,
            &ctx,
            &resolved.model,
            "SYSTEM_MM",
        )
        .unwrap();
    assert_eq!(summary.status, AgentExecutionStatus::Completed);

    let mm_body = mm_srv.join().unwrap();
    assert!(mm_body.get("temperature").is_none());
    assert_eq!(mm_body["max_completion_tokens"], 1024);
    assert_eq!(mm_body["reasoning_effort"], "xhigh");
    // MiniMax M3.1-Flash normalizes Disabled -> adaptive to avoid HTTP 400.
    assert_eq!(mm_body["thinking"]["type"], "adaptive");
}
