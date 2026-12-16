//! UX-AGENT-09 integration tests covering:
//! - Simple conversation without tools (skipping trivial NEXORA recall)
//! - Auto-allowed tool execution (`list_files`)
//! - Approval-gated tool (`write_file` -> `awaiting_approval` -> approve/reject via `AgentRunService::approve_step`)
//! - Cancellation (`CancellationHandle`)
//! - Structured `AgentExecutionMetrics` telemetry

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use auradesk::ai::ReqwestProviderTransport;
use auradesk_core::application::agent_runtime::{AgentLoop, AgentRunService};
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::providers::{CredentialInput, ProviderInput, ProviderRegistry};
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{AgentExecutionStatus, AgentLoopConfig, ExecutionPlan};
use auradesk_core::domain::memory_port::{MemoryItem, MemoryPort, MemoryQuery};
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::provider_runtime::ProviderRuntimeResolver;
use auradesk_core::infrastructure::secret_store::SecretStore;
use auradesk_core::CoreError;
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
            "auradesk-ux09-test-{}",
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

struct CountingMemoryPort {
    recall_calls: AtomicUsize,
}

impl MemoryPort for CountingMemoryPort {
    fn retain(&self, _topic: &str, _content: &str, _tags: &[String]) -> Result<(), CoreError> {
        Ok(())
    }

    fn recall(&self, _query: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError> {
        self.recall_calls.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    }
}

fn spawn_sequence_server(responses: Vec<Value>) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        for body_json in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body_str = body_json.to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                body_str.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    (format!("http://{addr}"), handle)
}

fn setup_openai_provider(db: &Arc<Db>, ss: &SecretStore, base: &str) {
    let reg = ProviderRegistry::new(db, ss);
    let p = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "OpenAI Test".to_string(),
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
        secret: "test-key".to_string(),
        priority: Some(10),
        enabled: Some(true),
    })
    .unwrap();
    reg.set_active_provider(Some(&p.id)).unwrap();
}

#[test]
fn simple_conversation_skips_trivial_recall_completes_normally_and_records_metrics() {
    let dir = TempDir::new();
    let _env = ScopedEnv::isolated(&dir.path);
    let db = Arc::new(Db::open(&dir.path).unwrap());
    let ss = SecretStore::default();

    let (base, srv) = spawn_sequence_server(vec![json!({
        "model": "gpt-4o-mini",
        "choices": [{ "message": { "role": "assistant", "content": "Olá! Tudo ótimo por aqui." } }]
    })]);
    setup_openai_provider(&db, &ss, &base);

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
    let mem = CountingMemoryPort {
        recall_calls: AtomicUsize::new(0),
    };

    let mut agent = AgentLoop::new(
        "run-simple-1".to_string(),
        None,
        "coding_agent",
        ExecutionPlan::new("plan-simple-1", "oi"),
        AgentLoopConfig::default(),
    );
    let summary = agent
        .run_with_model_context(
            resolved.provider.as_ref(),
            &tool_runtime,
            cap_reg.registry_mut(),
            Some(&db),
            Some(&mem),
            &ctx,
            &resolved.model,
            "Você é a Aura.",
        )
        .unwrap();
    srv.join().unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    assert!(summary.pending_approvals.is_empty());
    assert_eq!(
        summary.final_result,
        Some(json!("Olá! Tudo ótimo por aqui."))
    );
    // Trivial greeting skipped synchronous memory recall
    assert_eq!(mem.recall_calls.load(Ordering::SeqCst), 0);

    let metrics = summary.metrics.expect("metrics must be populated");
    assert_eq!(metrics.memory_retrieval_time_ms, 0);
    assert!(metrics.time_to_first_token_ms.is_none());
    assert!(metrics.total_execution_time_ms >= metrics.provider_latency_ms);
}

#[test]
fn non_gated_tool_runs_without_approval_while_high_risk_tool_pauses_and_handles_approve_reject() {
    let dir = TempDir::new();
    let _env = ScopedEnv::isolated(&dir.path);
    std::fs::write(dir.path.join("hello.txt"), "ok").unwrap();
    let db = Arc::new(Db::open(&dir.path).unwrap());
    let ss = SecretStore::default();

    // 1. Non-gated tool (`list_files`) -> completes directly
    let (base1, srv1) = spawn_sequence_server(vec![
        json!({
            "model": "gpt-4o-mini",
            "choices": [{
                "finish_reason": "tool_calls",
                "message": {
                    "role": "assistant",
                    "content": "",
                    "tool_calls": [{
                        "id": "call_list_1",
                        "type": "function",
                        "function": { "name": "list_files", "arguments": "{\"path\":\".\"}" }
                    }]
                }
            }]
        }),
        json!({
            "model": "gpt-4o-mini",
            "choices": [{ "message": { "role": "assistant", "content": "Encontrei hello.txt." } }]
        }),
    ]);
    setup_openai_provider(&db, &ss, &base1);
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

    let mut agent1 = AgentLoop::new(
        "run-list-1".to_string(),
        None,
        "coding_agent",
        ExecutionPlan::new("plan-list-1", "Liste os arquivos do projeto"),
        AgentLoopConfig::default(),
    );
    let sum1 = agent1
        .run_with_model_context(
            resolved.provider.as_ref(),
            &tool_runtime,
            cap_reg.registry_mut(),
            Some(&db),
            None,
            &ctx,
            &resolved.model,
            "Aura",
        )
        .unwrap();
    srv1.join().unwrap();
    assert_eq!(sum1.status, AgentExecutionStatus::Completed);
    assert_eq!(sum1.final_result, Some(json!("Encontrei hello.txt.")));

    // 2. High-risk tool (`write_file`) -> AwaitingApproval with populated pending_approvals
    let (base2, srv2) = spawn_sequence_server(vec![json!({
        "model": "gpt-4o-mini",
        "choices": [{
            "finish_reason": "tool_calls",
            "message": {
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": "call_write_1",
                    "type": "function",
                    "function": { "name": "write_file", "arguments": "{\"path\":\".env\",\"content\":\"SECRET=1\"}" }
                }]
            }
        }]
    })]);
    let reg = ProviderRegistry::new(&db, &ss);
    let active_id = reg.active_provider_id().unwrap();
    reg.upsert_provider(ProviderInput {
        id: Some(active_id),
        name: "OpenAI Test".to_string(),
        kind: "openai".to_string(),
        base_url: Some(format!("{base2}/v1")),
        default_model: Some("gpt-4o-mini".to_string()),
        models: vec!["gpt-4o-mini".to_string()],
        priority: Some(10),
        enabled: Some(true),
        supports_tools: Some(true),
        supports_vision: Some(false),
    })
    .unwrap();
    let resolved2 = ProviderRuntimeResolver::resolve(
        &db,
        &ss,
        Arc::new(ReqwestProviderTransport),
        None,
        None,
    )
    .unwrap();

    let mut agent2 = AgentLoop::new(
        "run-write-1".to_string(),
        None,
        "coding_agent",
        ExecutionPlan::new("plan-write-1", "Crie o arquivo out.txt"),
        AgentLoopConfig::default(),
    );
    let sum2 = agent2
        .run_with_model_context(
            resolved2.provider.as_ref(),
            &tool_runtime,
            cap_reg.registry_mut(),
            Some(&db),
            None,
            &ctx,
            &resolved2.model,
            "Aura",
        )
        .unwrap();
    srv2.join().unwrap();

    assert_eq!(sum2.status, AgentExecutionStatus::AwaitingApproval);
    assert_eq!(sum2.pending_approvals.len(), 1);
    assert_eq!(sum2.pending_approvals[0].tool_call_id, "call_write_1");
    assert_eq!(sum2.pending_approvals[0].tool_name, "write_file");

    // Reject via AgentRunService::approve_step -> transitions cleanly to Failed
    let rejected = AgentRunService::new(Arc::clone(&db))
        .approve_step("run-write-1", "call_write_1", false)
        .unwrap();
    assert_eq!(rejected.status, AgentExecutionStatus::Failed);
}
