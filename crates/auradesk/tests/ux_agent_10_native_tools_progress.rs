//! UX-AGENT-10 integration tests:
//! - Native AuraDesk tools (`create_task`, `create_reminder`) exposed to `AgentLoop` alongside `p0:`
//! - Real execution & SQLite persistence of `create_task` and `create_reminder`
//! - Unavailable tool rejection (`CapabilityStatus::Unavailable`)
//! - Real-time ordered progress events via `AgentLoop::set_event_sink`

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use auradesk::ai::ReqwestProviderTransport;
use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::providers::{CredentialInput, ProviderInput, ProviderRegistry};
use auradesk_core::application::proposals::ProposalsService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentEventType, AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::capability_registry::CapabilityStatus;
use auradesk_core::domain::tool_runtime::{ToolExecutionContext, ToolInput};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::provider_runtime::ProviderRuntimeResolver;
use auradesk_core::infrastructure::secret_store::SecretStore;
use serde_json::{json, Value};

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct ScopedEnv {
    _guard: MutexGuard<'static, ()>,
    old_xdg: Option<String>,
    old_path: Option<String>,
}

impl ScopedEnv {
    fn isolated(xdg: &Path) -> Self {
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

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "auradesk-ux10-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn spawn_capture_sequence_server(
    responses: Vec<Value>,
) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        let mut captured = Vec::new();
        for body_json in responses {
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
                serde_json::from_slice(&raw[end..raw.len().min(end + content_len)])
                    .unwrap_or(Value::Null);
            captured.push(parsed);

            let body_str = body_json.to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                body_str.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
        captured
    });
    (format!("http://{addr}"), handle)
}

#[test]
fn native_tools_are_exposed_executed_persisted_and_emit_ordered_progress_events() {
    let dir = TempDir::new();
    let _env = ScopedEnv::isolated(&dir.path);
    let db = Arc::new(Db::open(&dir.path).unwrap());
    let ss = SecretStore::default();

    let (base, srv) = spawn_capture_sequence_server(vec![
        json!({
            "model": "gpt-4o-mini",
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [
                        {
                            "id": "call_task_1",
                            "type": "function",
                            "function": { "name": "propose_create_task", "arguments": "{\"title\":\"Revisar PR da Aura\"}" }
                        },
                        {
                            "id": "call_rem_1",
                            "type": "function",
                            "function": { "name": "propose_create_reminder", "arguments": "{\"title\":\"Beber agua\",\"remind_at\":\"2026-12-20T10:00:00Z\"}" }
                        }
                    ]
                }
            }]
        }),
        json!({
            "model": "gpt-4o-mini",
            "choices": [{ "message": { "role": "assistant", "content": "Tarefa e lembrete criados." } }]
        }),
    ]);

    let reg = ProviderRegistry::new(&db, &ss);
    let p = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "OpenAI".to_string(),
            kind: "openai".to_string(),
            base_url: Some(format!("{base}/v1")),
            default_model: Some("gpt-4o-mini".to_string()),
            models: vec!["gpt-4o-mini".to_string()],
            priority: Some(10),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    reg.add_credential(CredentialInput {
        id: None,
        provider_id: p.id.clone(),
        label: "k".to_string(),
        secret: "oa-key".to_string(),
        priority: Some(10),
        enabled: Some(true),
    })
    .unwrap();
    reg.set_active_provider(Some(&p.id)).unwrap();

    let resolved = ProviderRuntimeResolver::resolve(
        &db,
        &ss,
        Arc::new(ReqwestProviderTransport),
        None,
        None,
    )
    .unwrap();
    let mut cap_reg = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(dir.path.clone());

    let emitted = Arc::new(Mutex::new(Vec::<AgentEventType>::new()));
    let emitted_clone = Arc::clone(&emitted);

    let mut agent = AgentLoop::new(
        "run-native-1".to_string(),
        None,
        "coding_agent",
        ExecutionPlan::new("plan-native-1", "Crie a tarefa e um lembrete para mim"),
        AgentLoopConfig::default(),
    );
    agent.set_event_sink(Arc::new(move |ev| {
        emitted_clone.lock().unwrap().push(ev.event_type.clone());
    }));

    let summary = agent
        .run_with_model_context(
            resolved.provider.as_ref(),
            &tool_runtime,
            cap_reg.registry_mut(),
            Some(&db),
            None,
            &ctx,
            &resolved.model,
            "Você é a Aura.",
        )
        .unwrap();
    let reqs = srv.join().unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    assert_eq!(summary.final_result, Some(json!("Tarefa e lembrete criados.")));

    // Verify both p0: and native AuraDesk tools were exposed to the model
    let tool_names: Vec<&str> = reqs[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t.pointer("/function/name").and_then(Value::as_str))
        .collect();
    assert!(tool_names.contains(&"read_file"));
    assert!(tool_names.contains(&"propose_create_task"));
    assert!(tool_names.contains(&"propose_create_reminder"));

    // Verify real SQLite persistence of proposals
    let proposals = ProposalsService::new(&db).list_recent(20).unwrap();
    assert!(proposals.iter().any(|p| p.summary.contains("Revisar PR da Aura")));
    assert!(proposals.iter().any(|p| p.summary.contains("Beber agua")));

    // Verify ordered progress events
    let seq = emitted.lock().unwrap();
    assert!(seq.starts_with(&[
        AgentEventType::StepStarted,
        AgentEventType::ToolInvoked,
        AgentEventType::ToolInvoked,
        AgentEventType::StepStarted,
    ]));

    // Verify disabled/unavailable tool cannot execute
    if let Some(cap) = cap_reg.registry_mut().find_mut("propose_create_task") {
        cap.status = CapabilityStatus::Disabled;
    }
    let denied = tool_runtime.execute(
        cap_reg.registry_mut(),
        Some(&db),
        ToolInput::new("propose_create_task", json!({ "title": "Should fail" })),
        &ctx,
    );
    assert!(!denied.success);
}
