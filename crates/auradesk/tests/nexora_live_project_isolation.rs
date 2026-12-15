//! Live end-to-end project shared-context and isolation test against local NEXORA daemon (`http://127.0.0.1:8919`).
//!
//! Exercises the real AuraDesk stack:
//! `ProjectsService -> ChatService -> build_agent_memory_scope -> BankAuthorizer -> NexoraRuntime -> NexoraMemoryAdapter -> NexoraOutboxWorker -> ContextEngineService -> AgentLoop`.
//!
//! Safety guarantees:
//! - Uses `Db::open_in_memory()` only (never opens production SQLite).
//! - Never accesses PostgreSQL directly.
//! - Creates only two identifiable test banks (`project:<proj_x>`, `project:<proj_y>`) via official HTTP API
//!   (`PUT /v1/default/banks/{bank_id}`) and never writes to `aura-main` or existing production banks.
//! - Marked `#[ignore]` so default `cargo test` never hits the network.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auradesk::ipc::agents::build_agent_memory_scope;
use auradesk::nexora::{
    CircuitBreakerConfig, NexoraClient, NexoraClientConfig, NexoraRuntime, NexoraTimeouts,
    OutboxWorkerConfig,
};
use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::projects::ProjectsService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::memory_port::{
    MemoryOrigin, MemoryPort, MemoryQuery, RecallBudget, RetainItemRequest,
};
use auradesk_core::domain::model_provider::{ModelError, ModelProvider, ModelRequest, ModelResponse};
use auradesk_core::domain::nexora_outbox::OutboxState;
use auradesk_core::domain::project::NewProject;
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::nexora_outbox::NexoraOutboxRepository;
use auradesk_core::CoreError;
use serde_json::json;

const LIVE_NEXORA_URL: &str = "http://127.0.0.1:8919";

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

struct RecordingModelProvider {
    captured_requests: Mutex<Vec<ModelRequest>>,
    reply: String,
}

impl RecordingModelProvider {
    fn new(reply: &str) -> Self {
        Self {
            captured_requests: Mutex::new(Vec::new()),
            reply: reply.to_string(),
        }
    }
}

impl ModelProvider for RecordingModelProvider {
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

fn live_client_config() -> NexoraClientConfig {
    NexoraClientConfig {
        base_url: LIVE_NEXORA_URL.to_string(),
        api_key: None,
        timeouts: NexoraTimeouts {
            health_and_version: Duration::from_secs(10),
            recall: Duration::from_secs(15),
            retain: Duration::from_secs(30),
            operation_status: Duration::from_secs(10),
            episode_recall: Duration::from_secs(15),
            reflect: Duration::from_secs(45),
        },
        max_idempotent_retries: 1,
        retry_backoff: Duration::from_millis(100),
        circuit_breaker: CircuitBreakerConfig::default(),
    }
}

async fn provision_test_bank(bank_id: &str, name: &str) {
    let http = reqwest::Client::new();
    let encoded: String = url::form_urlencoded::byte_serialize(bank_id.as_bytes()).collect();
    let url = format!("{LIVE_NEXORA_URL}/v1/default/banks/{encoded}");
    let resp = http
        .put(&url)
        .json(&json!({ "name": name }))
        .send()
        .await
        .expect("PUT /v1/default/banks/{bank_id}");
    assert!(
        resp.status().is_success(),
        "failed to provision test bank {bank_id}: HTTP {}",
        resp.status()
    );
}

#[test]
#[ignore = "opt-in live project shared-context & isolation validation against 127.0.0.1:8919"]
fn live_project_shared_context_chat_a_to_chat_b_isolated_from_project_y_and_global() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let projects = ProjectsService::new(&db);
    let proj_x = projects
        .create(NewProject {
            name: "UX04-TEST-PROJ-X".into(),
            description: Some("UX-AGENT-04 live project shared context test".into()),
            color: None,
            parent_id: None,
            start_date: None,
            target_date: None,
        })
        .unwrap()
        .id;
    let proj_y = projects
        .create(NewProject {
            name: "UX04-TEST-PROJ-Y".into(),
            description: Some("UX-AGENT-04 live cross-project isolation test".into()),
            color: None,
            parent_id: None,
            start_date: None,
            target_date: None,
        })
        .unwrap()
        .id;

    let bank_x = format!("project:{proj_x}");
    let bank_y = format!("project:{proj_y}");
    println!("UX04 test banks: bank_x={bank_x}, bank_y={bank_y}");

    tauri::async_runtime::block_on(async {
        provision_test_bank(&bank_x, "UX04-TEST-PROJ-X").await;
        provision_test_bank(&bank_y, "UX04-TEST-PROJ-Y").await;
    });

    let chat = ChatService::new(&db);
    let chat_a = chat
        .create_project_session(Some("UX04 Chat A"), &proj_x, false, None, None)
        .unwrap();
    let chat_b = chat
        .create_project_session(Some("UX04 Chat B"), &proj_x, false, None, None)
        .unwrap();
    let chat_c = chat
        .create_project_session(Some("UX04 Chat C"), &proj_y, false, None, None)
        .unwrap();
    let chat_global = chat
        .create_session(Some("UX04 Chat Global"), None, None)
        .unwrap();

    let rt = NexoraRuntime::new(
        Arc::clone(&db),
        live_client_config(),
        OutboxWorkerConfig {
            poll_interval: Duration::from_millis(50),
            ..Default::default()
        },
    )
    .expect("construct NexoraRuntime");
    rt.start_once(&tauri::async_runtime::handle())
        .expect("start_once succeeds");

    let op_id = uuid::Uuid::new_v4().to_string();
    let sentinel = "UX04-SENTINEL-HELIOS-7443: No Projeto X, o servico Helios opera no protocolo Quasar-7 na porta 7443.";

    // Step 1: Chat A retains sentinel knowledge into Project X (`project:<proj_x>`).
    let scope_a = build_agent_memory_scope(&db, Some(&chat_a.id), None, None).unwrap();
    let adapter_a = rt.build_adapter(Arc::clone(&db), scope_a, Some("run-ux04-chat-a".into()));
    let ack = adapter_a
        .retain_item(&RetainItemRequest {
            bank: bank_x.clone(),
            content: sentinel.to_string(),
            context: Some("UX04 Chat A retain in Project X".into()),
            tags: vec!["ux04-test".into(), "project-x".into()],
            metadata: BTreeMap::from([("source".into(), "ux04-chat-a".into())]),
            operation_id: op_id.clone(),
            timestamp: None,
        })
        .expect("Chat A retain_item in Project X");
    println!("Chat A retain_item ack: {ack:?}");

    // Wait for outbox worker + live NEXORA operation completion (up to 90s for LLM extraction).
    let outbox_repo = NexoraOutboxRepository::new(&db);
    let client = Arc::new(NexoraClient::new(live_client_config()).unwrap());
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut remote_op_id: Option<String> = None;
    loop {
        if let Some(row) = outbox_repo.get_by_operation_id(&op_id).unwrap() {
            if let Some(id) = row.remote_operation_id.clone() {
                remote_op_id = Some(id);
            }
            if row.state == OutboxState::Succeeded {
                println!(
                    "Outbox row succeeded: operation_id={}, remote_operation_id={:?}",
                    row.operation_id, row.remote_operation_id
                );
                break;
            }
            if row.state == OutboxState::FailedPermanent {
                panic!("Outbox row failed permanently: {:?}", row.last_error);
            }
        }
        assert!(Instant::now() < deadline, "timed out waiting for outbox retain");
        std::thread::sleep(Duration::from_millis(200));
    }

    if let Some(ref rid) = remote_op_id {
        tauri::async_runtime::block_on(async {
            loop {
                let st = client
                    .get_operation_status(&bank_x, rid)
                    .await
                    .expect("get_operation_status");
                if st.status == "completed" {
                    println!("NEXORA remote operation completed: {rid}");
                    break;
                }
                if st.status == "failed" {
                    panic!("NEXORA remote operation failed: {st:?}");
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for NEXORA operation {rid} (last status={})",
                    st.status
                );
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        });
    }

    // Step 2: Chat B (separate session in Project X, empty chat_messages) recalls Project X knowledge via NEXORA + ContextEngine + AgentLoop.
    let scope_b = build_agent_memory_scope(&db, Some(&chat_b.id), None, None).unwrap();
    let adapter_b = rt.build_adapter(Arc::clone(&db), scope_b, Some("run-ux04-chat-b".into()));
    let recalled_b = adapter_b
        .recall_with_provenance(
            &MemoryQuery {
                query: "Helios Quasar-7 7443".into(),
                limit: 5,
                bank: Some(bank_x.clone()),
            },
            RecallBudget::Mid,
        )
        .expect("Chat B recall on Project X");
    println!(
        "Chat B recalled {} item(s) from bank_x: {:?}",
        recalled_b.len(),
        recalled_b.iter().map(|m| (&m.bank_id, &m.item.content)).collect::<Vec<_>>()
    );
    assert!(
        recalled_b.iter().any(|m| {
            m.item.origin == MemoryOrigin::Nexora
                && m.bank_id.as_deref() == Some(bank_x.as_str())
                && (m.item.content.contains("7443") || m.item.content.contains("Quasar-7") || m.item.content.contains("Helios"))
        }),
        "Chat B in Project X must recover the Helios/Quasar-7/7443 fact from bank {bank_x}"
    );

    let ws_b = TempDirGuard::new("auradesk-ux04-b");
    let provider_b = RecordingModelProvider::new("Resposta Chat B usando contexto do Projeto X.");
    let tool_runtime = ToolRuntimeService::new();
    let ctx_b = ToolExecutionContext::new(ws_b.path());
    let mut agent_b = AgentLoop::new(
        "run-ux04-chat-b",
        Some(chat_b.id.clone()),
        "coding_agent",
        ExecutionPlan::new("plan-ux04-b", "Qual porta e protocolo usa o servico Helios?"),
        AgentLoopConfig::default(),
    );
    let (summary_b, reqs_b, db_after_b) = tauri::async_runtime::block_on(async {
        tauri::async_runtime::spawn_blocking(move || {
            let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
            let res = agent_b
                .run_with_model_context(
                    &provider_b,
                    &tool_runtime,
                    reg_svc.registry_mut(),
                    Some(&db),
                    Some(&adapter_b),
                    &ctx_b,
                    "MiniMax-M3.1-Flash",
                    "System prompt",
                )
                .unwrap();
            (res, provider_b.captured_requests.into_inner().unwrap(), db)
        })
        .await
        .unwrap()
    });
    assert_eq!(summary_b.status, AgentExecutionStatus::Completed);
    let prompt_b = reqs_b[0].messages[1].content.as_deref().unwrap_or("");
    assert!(
        prompt_b.contains("[HISTORICAL_MEMORY")
            && (prompt_b.contains("7443") || prompt_b.contains("Quasar-7") || prompt_b.contains("Helios")),
        "Chat B AgentLoop prompt must receive selective Project X memory from NEXORA"
    );

    // Step 3: Chat C (Project Y) MUST NOT recover Project X knowledge and MUST be blocked from bank_x.
    let scope_c = build_agent_memory_scope(&db_after_b, Some(&chat_c.id), None, None).unwrap();
    let adapter_c = rt.build_adapter(
        Arc::clone(&db_after_b),
        scope_c,
        Some("run-ux04-chat-c".into()),
    );
    let recalled_c = adapter_c
        .recall_with_provenance(
            &MemoryQuery {
                query: "Helios Quasar-7 7443".into(),
                limit: 5,
                bank: Some(bank_y.clone()),
            },
            RecallBudget::Mid,
        )
        .expect("Chat C recall on Project Y");
    assert!(
        !recalled_c.iter().any(|m| {
            m.item.content.contains("7443")
                || m.item.content.contains("Quasar-7")
                || m.item.content.contains("UX04-SENTINEL-HELIOS")
        }),
        "Chat C in Project Y must NOT recall Project X facts"
    );

    let cross_project_err = adapter_c
        .recall_with_provenance(
            &MemoryQuery {
                query: "Helios".into(),
                limit: 3,
                bank: Some(bank_x.clone()),
            },
            RecallBudget::Low,
        )
        .unwrap_err();
    assert!(
        matches!(cross_project_err, CoreError::Validation { .. }),
        "Chat C in Project Y must be denied cross-project read on bank_x: {cross_project_err:?}"
    );

    let ws_c = TempDirGuard::new("auradesk-ux04-c");
    let provider_c = RecordingModelProvider::new("Sem dados do Projeto X.");
    let ctx_c = ToolExecutionContext::new(ws_c.path());
    let mut agent_c = AgentLoop::new(
        "run-ux04-chat-c",
        Some(chat_c.id.clone()),
        "coding_agent",
        ExecutionPlan::new("plan-ux04-c", "Qual porta e protocolo usa o servico Helios?"),
        AgentLoopConfig::default(),
    );
    let (summary_c, reqs_c, db_after_c) = tauri::async_runtime::block_on(async {
        tauri::async_runtime::spawn_blocking(move || {
            let mut reg_svc = CapabilityRegistryService::load_unified(&db_after_b).unwrap();
            let res = agent_c
                .run_with_model_context(
                    &provider_c,
                    &tool_runtime,
                    reg_svc.registry_mut(),
                    Some(&db_after_b),
                    Some(&adapter_c),
                    &ctx_c,
                    "MiniMax-M3.1-Flash",
                    "System prompt",
                )
                .unwrap();
            (
                res,
                provider_c.captured_requests.into_inner().unwrap(),
                db_after_b,
            )
        })
        .await
        .unwrap()
    });
    assert_eq!(summary_c.status, AgentExecutionStatus::Completed);
    let prompt_c = reqs_c[0].messages[1].content.as_deref().unwrap_or("");
    assert!(
        !prompt_c.contains("7443") && !prompt_c.contains("Quasar-7"),
        "Chat C AgentLoop prompt must NOT receive Project X facts"
    );

    // Step 4: Global <-> Project isolation.
    let scope_global =
        build_agent_memory_scope(&db_after_c, Some(&chat_global.id), None, None).unwrap();
    let adapter_global = rt.build_adapter(
        Arc::clone(&db_after_c),
        scope_global,
        Some("run-ux04-global".into()),
    );
    let global_read_proj_err = adapter_global
        .recall_with_provenance(
            &MemoryQuery {
                query: "Helios".into(),
                limit: 3,
                bank: Some(bank_x.clone()),
            },
            RecallBudget::Low,
        )
        .unwrap_err();
    assert!(
        matches!(global_read_proj_err, CoreError::Validation { .. }),
        "Global session must be denied access to project bank_x: {global_read_proj_err:?}"
    );

    let scope_a_again = build_agent_memory_scope(&db_after_c, Some(&chat_a.id), None, None).unwrap();
    let adapter_a_again = rt.build_adapter(
        Arc::clone(&db_after_c),
        scope_a_again,
        Some("run-ux04-proj-global-check".into()),
    );
    let proj_read_global_err = adapter_a_again
        .recall_with_provenance(
            &MemoryQuery {
                query: "AuraDesk".into(),
                limit: 3,
                bank: Some("aura-main".into()),
            },
            RecallBudget::Low,
        )
        .unwrap_err();
    assert!(
        matches!(proj_read_global_err, CoreError::Validation { .. }),
        "Project session with allow_global_read=false must be denied access to aura-main: {proj_read_global_err:?}"
    );

    rt.shutdown_blocking();
    println!("UX04_LIVE_PROJECT_ISOLATION_OK bank_x={bank_x} bank_y={bank_y}");
}
