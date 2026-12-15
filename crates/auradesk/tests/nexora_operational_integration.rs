//! Operational end-to-end integration tests for Increment 4E-B:
//! `NexoraRuntime` (AppState lifecycle), `ipc::agents::build_agent_memory_scope`,
//! `AgentLoop -> ContextEngine -> NexoraMemoryAdapter -> NexoraOutboxWorker -> NexoraClient`.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use auradesk::ipc::agents::build_agent_memory_scope;
use auradesk::nexora::{
    CircuitBreakerConfig, ExecutionIdentity, NexoraClientConfig, NexoraRuntime, NexoraTimeouts,
    OutboxWorkerConfig,
};
use auradesk_core::application::agents::{AgentOrchestratorService, UpsertBotInput};
use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::context_engine::ContextEngineService;
use auradesk_core::application::memories::LocalMemoryService;
use auradesk_core::application::projects::ProjectsService;
use auradesk_core::application::settings::SettingsService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::memory_port::{MemoryPort, RetainItemRequest};
use auradesk_core::domain::model_provider::{
    ModelError, ModelProvider, ModelRequest, ModelResponse,
};
use auradesk_core::domain::nexora_outbox::OutboxState;
use auradesk_core::domain::project::NewProject;
use auradesk_core::domain::settings_key::SettingsKey;
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::nexora_outbox::NexoraOutboxRepository;
use auradesk_core::CoreError;
use serde_json::{json, Value};

struct TempDirGuard(std::path::PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    body: String,
}

#[derive(Clone)]
struct ScriptedResponse {
    status: u16,
    body: String,
}

impl ScriptedResponse {
    fn json(status: u16, val: Value) -> Self {
        Self {
            status,
            body: val.to_string(),
        }
    }

    fn raw(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.to_string(),
        }
    }
}

struct MockServer {
    base_url: String,
    recorded: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl MockServer {
    fn start(responses: Vec<ScriptedResponse>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock listener");
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let recorded = Arc::new(Mutex::new(Vec::new()));

        let q = Arc::clone(&queue);
        let rec = Arc::clone(&recorded);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };
                let (next_resp, q_empty) = {
                    let mut guard = q.lock().unwrap();
                    let next = guard.pop_front();
                    (next, guard.is_empty())
                };
                let Some(resp) = next_resp else {
                    break;
                };
                let rec_conn = Arc::clone(&rec);
                thread::spawn(move || {
                    let req = read_http_request(&mut stream);
                    rec_conn.lock().unwrap().push(req);
                    let head = format!(
                        "HTTP/1.1 {} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp.status,
                        resp.body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(resp.body.as_bytes());
                    let _ = stream.flush();
                });
                if q_empty {
                    break;
                }
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            recorded,
        }
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.recorded.lock().unwrap().clone()
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> RecordedRequest {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let mut header_end = None;
    let mut content_length = 0usize;

    while let Ok(n) = stream.read(&mut chunk) {
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none() {
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head_str = String::from_utf8_lossy(&buf[..pos]);
                for line in head_str.lines().skip(1) {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("content-length") {
                            content_length = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if buf.len() >= end + content_length {
                break;
            }
        }
    }

    let end = header_end.unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let req_line = head.lines().next().unwrap_or_default();
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();
    let body = String::from_utf8_lossy(&buf[end..buf.len().min(end + content_length)]).to_string();
    RecordedRequest { method, path, body }
}

struct MockModelProvider {
    captured_requests: Mutex<Vec<ModelRequest>>,
    reply: String,
}

impl MockModelProvider {
    fn new(reply: &str) -> Self {
        Self {
            captured_requests: Mutex::new(Vec::new()),
            reply: reply.to_string(),
        }
    }
}

impl ModelProvider for MockModelProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        self.captured_requests.lock().unwrap().push(request.clone());
        Ok(ModelResponse {
            model: Some("mock-minimax".to_string()),
            content: Some(self.reply.clone()),
            reasoning_content: None,
            tool_calls: Vec::new(),
            finish_reason: Some("stop".to_string()),
            usage: Default::default(),
        })
    }
}

fn client_cfg(base_url: &str) -> NexoraClientConfig {
    NexoraClientConfig {
        base_url: base_url.to_string(),
        api_key: Some("nx_op_test".to_string()),
        timeouts: NexoraTimeouts {
            health_and_version: Duration::from_millis(250),
            recall: Duration::from_millis(250),
            retain: Duration::from_millis(250),
            operation_status: Duration::from_millis(250),
            episode_recall: Duration::from_millis(250),
            reflect: Duration::from_millis(250),
        },
        max_idempotent_retries: 0,
        retry_backoff: Duration::from_millis(5),
        circuit_breaker: CircuitBreakerConfig {
            failure_threshold: 5,
            open_duration: Duration::from_secs(10),
            half_open_max_probes: 1,
        },
    }
}

#[test]
fn nexora_runtime_initializes_from_db_enforces_single_worker_and_shuts_down() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    SettingsService::new(&db)
        .set(
            SettingsKey::HindsightBaseUrl,
            Value::String("http://127.0.0.1:18919".to_string()),
        )
        .unwrap();

    let runtime = NexoraRuntime::from_db_settings(Arc::clone(&db));
    assert_eq!(runtime.client().base_url(), "http://127.0.0.1:18919");

    // Start once succeeds; duplicate start_once returns Conflict
    runtime.start_once(&tauri::async_runtime::handle()).unwrap();
    assert!(runtime.worker().health().running);
    let dup = runtime.start_once(&tauri::async_runtime::handle());
    assert!(matches!(dup, Err(CoreError::Conflict { .. })));

    // Clean blocking shutdown stops worker
    runtime.shutdown_blocking();
    assert!(!runtime.worker().health().running);
}

#[test]
fn outbox_survives_nexora_outage_and_recovers_after_runtime_restart() {
    let tmp = TempDirGuard::new("auradesk-op-restart");
    let op_id = "550e8400-e29b-41d4-a716-446655440501".to_string();

    // Server A: outage (503) during first boot
    let srv_outage = MockServer::start(vec![ScriptedResponse::raw(503, "nexora down")]);
    {
        let db = Arc::new(Db::open(tmp.path()).unwrap());
        let rt = NexoraRuntime::new(
            Arc::clone(&db),
            client_cfg(&srv_outage.base_url),
            OutboxWorkerConfig {
                max_attempts: 5,
                base_backoff_secs: 0,
                poll_interval: Duration::from_millis(20),
                ..Default::default()
            },
        )
        .unwrap();

        let adapter = rt.build_adapter(
            Arc::clone(&db),
            build_agent_memory_scope(&db, Some("default"), None, None).unwrap(),
            Some("run-outage".into()),
        );
        adapter
            .retain_item(&RetainItemRequest {
                bank: "aura-main".into(),
                content: "Must survive NEXORA 503 and restart".into(),
                context: Some("resilience".into()),
                tags: vec![],
                metadata: BTreeMap::new(),
                operation_id: op_id.clone(),
                timestamp: None,
            })
            .unwrap();

        let tick = tauri::async_runtime::block_on(async { rt.worker().process_once().await })
            .unwrap();
        assert_eq!(tick.retried, 1);
        let row = NexoraOutboxRepository::new(&db)
            .get(&op_id)
            .unwrap()
            .unwrap();
        assert_eq!(row.state, OutboxState::Pending);
        assert!(row.payload_json.is_some());
    }

    // Server B: NEXORA online after AuraDesk restart -> submits then completes
    let srv_online = MockServer::start(vec![
        ScriptedResponse::json(
            200,
            json!({
                "success": true, "bank_id": "aura-main", "items_count": 1,
                "async": true, "operation_id": op_id
            }),
        ),
        ScriptedResponse::json(
            200,
            json!({
                "operation_id": op_id,
                "status": "completed",
                "completed_at": "2026-12-14T22:00:00Z"
            }),
        ),
    ]);

    let db2 = Arc::new(Db::open(tmp.path()).unwrap());
    let rt2 = Arc::new(
        NexoraRuntime::new(
            Arc::clone(&db2),
            client_cfg(&srv_online.base_url),
            OutboxWorkerConfig {
                max_attempts: 5,
                base_backoff_secs: 0,
                poll_interval: Duration::from_millis(20),
                ..Default::default()
            },
        )
        .unwrap(),
    );
    rt2.start_once(&tauri::async_runtime::handle()).unwrap();
    thread::sleep(Duration::from_millis(90));
    rt2.shutdown_blocking();

    let done = NexoraOutboxRepository::new(&db2)
        .get(&op_id)
        .unwrap()
        .unwrap();
    assert_eq!(done.state, OutboxState::Completed);
    assert_eq!(done.payload_json, None);
}

#[test]
fn agent_loop_uses_nexora_adapter_context_compression_retains_without_local_memories() {
    let ws = TempDirGuard::new("auradesk-op-agent");
    let db = Arc::new(Db::open_in_memory().unwrap());

    // Create a project and authorize run on it
    let proj_id = ProjectsService::new(&db)
        .create(NewProject {
            name: "Operational".into(),
            description: None,
            color: None,
            parent_id: None,
            start_date: None,
            target_date: None,
        })
        .unwrap()
        .id;

    // Seed enough chat turns with durable preference/decision markers so ContextEngine
    // triggers autonomous compression (>= 72% of 2048 min budget and > 6 messages).
    let chat = ChatService::new(&db);
    let session = chat
        .create_project_session(Some("Op Session"), &proj_id, false, None, None)
        .unwrap();
    for i in 0..10 {
        let padding = "architecture verification evidence ".repeat(160);
        chat.append_message(
            Some(&session.id),
            if i % 2 == 0 { "user" } else { "assistant" },
            &format!("I prefer using NEXORA outbox for durable facts (#{i}): {padding}"),
        )
        .unwrap();
    }

    let srv = MockServer::start(vec![
        // 1. Authorized Recall called by AgentLoop OBSERVE
        ScriptedResponse::json(
            200,
            json!({
                "results": [{
                    "id": "nx-fact-1",
                    "text": "NEXORA is the official memory engine",
                    "context": "decision",
                    "scores": { "final": 0.96 }
                }]
            }),
        ),
        // 2+ ContextEngine compression retain(s) delivered by worker
        ScriptedResponse::json(
            200,
            json!({
                "success": true,
                "bank_id": format!("project:{proj_id}"),
                "items_count": 1,
                "async": true,
                "operation_id": "550e8400-e29b-41d4-a716-446655440900"
            }),
        ),
    ]);

    let rt = Arc::new(
        NexoraRuntime::new(
            Arc::clone(&db),
            client_cfg(&srv.base_url),
            OutboxWorkerConfig::default(),
        )
        .unwrap(),
    );

    let scope = build_agent_memory_scope(&db, Some(&session.id), Some(&proj_id), None).unwrap();
    let adapter = rt.build_adapter(Arc::clone(&db), scope, Some("run-op-1".into()));

    let provider = MockModelProvider::new("Task inspected and completed.");
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(ws.path());
    let mut agent = AgentLoop::new(
        "run-op-1",
        Some(session.id.clone()),
        "coding_agent",
        ExecutionPlan::new("plan-op-1", "Summarize NEXORA memory architecture"),
        AgentLoopConfig::default(),
    );

    // Execute via spawn_blocking (identical to ipc::agents::agents_run_with_model)
    let summary = tauri::async_runtime::block_on(async {
        tauri::async_runtime::spawn_blocking(move || {
            let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
            agent.run_with_model_context(
                &provider,
                &tool_runtime,
                reg_svc.registry_mut(),
                Some(&db),
                Some(&adapter),
                &ctx,
                "MiniMax-M2.5",
                "System prompt",
            )
            .map(|res| (res, provider.captured_requests.into_inner().unwrap(), db))
        })
        .await
        .unwrap()
    });

    let (exec_summary, requests, db_after) = summary.unwrap();
    assert_eq!(exec_summary.status, AgentExecutionStatus::Completed);

    // Recall arrived in AgentLoop OBSERVE message with Nexora origin
    let first_user_msg = requests[0].messages[1].content.as_deref().unwrap_or("");
    assert!(first_user_msg.contains("NEXORA is the official memory engine"));
    assert!(first_user_msg.contains("Nexora"));

    // ContextEngine routed extracted fact to Outbox (NOT local_memories!)
    let outbox_rows = NexoraOutboxRepository::new(&db_after)
        .list_by_state(OutboxState::Pending, 50)
        .unwrap();
    assert!(
        !outbox_rows.is_empty(),
        "ContextEngine autonomous compression must enqueue cognitive facts to nexora_retain_outbox"
    );
    assert_eq!(outbox_rows[0].bank_id, format!("project:{proj_id}"));

    // Proof of ZERO writes to local_memories
    let local_rows = LocalMemoryService::new(&db_after)
        .recall(None, "", 50)
        .unwrap();
    assert!(
        local_rows.is_empty(),
        "integrated AgentLoop + ContextEngine MUST NOT write to local_memories"
    );

    // Verify Recall wire call hit project bank without 'limit'
    let reqs = srv.requests();
    assert!(!reqs.is_empty());
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(
        reqs[0].path,
        format!("/v1/default/banks/project%3A{proj_id}/memories/recall")
    );
    let wire: Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert!(wire.get("limit").is_none());

    // Direct ContextEngineService & AgentOrchestratorService smoke check
    let _ = AgentOrchestratorService::new(&db_after).list_bots().unwrap();
    let _ = ContextEngineService::new(&db_after);
}

#[test]
fn agent_loop_degrades_gracefully_on_denied_bank_or_offline_nexora_and_builds_scopes_correctly() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let chat = ChatService::new(&db);
    let proj_id = ProjectsService::new(&db)
        .create(NewProject {
            name: "Proj 1".into(),
            description: None,
            color: None,
            parent_id: None,
            start_date: None,
            target_date: None,
        })
        .unwrap()
        .id;
    let bot = AgentOrchestratorService::new(&db)
        .upsert_bot(UpsertBotInput {
            id: None,
            name: "Financeiro".into(),
            role_kind: Some("custom_bot".into()),
            icon: None,
            description: None,
            system_prompt: Some("Finance".into()),
            preferred_provider: None,
            preferred_model: None,
            hindsight_bank: Some("bot:financeiro".into()),
            skill_ids: None,
            enabled: Some(true),
            pinned_in_chat: Some(false),
        })
        .unwrap();

    let s1 = chat.create_session(Some("G"), None, None).unwrap();
    let s2 = chat
        .create_bot_session(Some("B"), &bot.slug, false, Some(&proj_id), None, None)
        .unwrap();
    let s3 = chat
        .create_project_session(Some("P"), &proj_id, false, None, None)
        .unwrap();

    // Scope resolution checks against authoritative persisted session bindings
    let s_global = build_agent_memory_scope(&db, Some(&s1.id), None, None).unwrap();
    assert_eq!(s_global.executor, ExecutionIdentity::AuraPrincipal);
    assert_eq!(s_global.session_id.as_deref(), Some(s1.id.as_str()));
    assert!(s_global.enforce_session_binding);

    let s_bot =
        build_agent_memory_scope(&db, Some(&s2.id), Some(&proj_id), Some("financeiro")).unwrap();
    assert_eq!(
        s_bot.executor,
        ExecutionIdentity::Bot {
            bot_ref: bot.id.clone()
        }
    );
    assert!(!s_bot.allow_global_read);
    assert!(s_bot.allow_project_read);
    assert!(!s_bot.allow_project_write);
    assert!(s_bot.enforce_session_binding);

    let s_proj = build_agent_memory_scope(&db, Some(&s3.id), Some(&proj_id), None).unwrap();
    assert_eq!(s_proj.executor, ExecutionIdentity::AuraPrincipal);
    assert!(s_proj.allow_project_read);
    assert!(s_proj.allow_project_write);
    assert!(!s_proj.allow_global_read);
    assert!(!s_proj.allow_global_write);
    assert!(s_proj.enforce_session_binding);

    // Unknown session or unpersisted bot fails BEFORE AgentLoop runs
    assert!(matches!(
        build_agent_memory_scope(&db, Some("s-missing"), None, None),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&s1.id), Some(&proj_id), None),
        Err(CoreError::Validation { .. })
    ));

    // Closed port / offline NEXORA -> AgentLoop completes gracefully without crashing
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_port = listener.local_addr().unwrap().port();
    drop(listener);

    let rt = NexoraRuntime::new(
        Arc::clone(&db),
        client_cfg(&format!("http://127.0.0.1:{dead_port}")),
        OutboxWorkerConfig::default(),
    )
    .unwrap();

    let offline_scope = build_agent_memory_scope(&db, Some("default"), None, None).unwrap();
    let adapter = rt.build_adapter(Arc::clone(&db), offline_scope, Some("run-offline".into()));

    let ws = TempDirGuard::new("auradesk-op-offline");
    let provider = MockModelProvider::new("Completed even with unavailable memory.");
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(ws.path());
    let mut agent = AgentLoop::new(
        "run-offline",
        Some("default".into()),
        "coding_agent",
        ExecutionPlan::new("plan-off", "Answer without memory"),
        AgentLoopConfig::default(),
    );

    let res = tauri::async_runtime::block_on(async {
        tauri::async_runtime::spawn_blocking(move || {
            let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
            agent.run_with_model_context(
                &provider,
                &tool_runtime,
                reg_svc.registry_mut(),
                Some(&db),
                Some(&adapter),
                &ctx,
                "MiniMax-M2.5",
                "System",
            )
        })
        .await
        .unwrap()
    })
    .unwrap();

    assert_eq!(res.status, AgentExecutionStatus::Completed);
}
