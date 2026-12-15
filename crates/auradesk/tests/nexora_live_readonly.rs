//! Strictly read-only live validation tests against local NEXORA daemon (`http://127.0.0.1:8919`).
//!
//! Safety guarantees:
//! - Uses `Db::open_in_memory()` only; NEVER opens or touches the user's production SQLite database.
//! - Executes strictly read-only endpoints (`GET /version`, `GET /health`, `POST /memories/recall`,
//!   `POST /aura/recall/episodes`); NEVER calls `retain`, NEVER creates banks, and NEVER prints secrets.
//! - Marked `#[ignore]` so `cargo test` without `--ignored` never depends on an external daemon.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use auradesk::ipc::agents::build_agent_memory_scope;
use auradesk::nexora::{
    BankAccessScope, CircuitBreakerConfig, NexoraClient, NexoraClientConfig, NexoraMemoryAdapter,
    NexoraRuntime, NexoraTimeouts, OutboxWorkerConfig,
};
use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::memories::LocalMemoryService;
use auradesk_core::application::projects::ProjectsService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::memory_port::{
    EpisodeQuery, MemoryOrigin, MemoryPort, MemoryQuery, RecallBudget,
};
use auradesk_core::domain::model_provider::{ModelError, ModelProvider, ModelRequest, ModelResponse};
use auradesk_core::domain::nexora_outbox::OutboxState;
use auradesk_core::domain::project::NewProject;
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::nexora_outbox::NexoraOutboxRepository;
use auradesk_core::CoreError;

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

fn live_client_config() -> NexoraClientConfig {
    NexoraClientConfig {
        base_url: LIVE_NEXORA_URL.to_string(),
        api_key: None,
        timeouts: NexoraTimeouts {
            health_and_version: Duration::from_secs(10),
            recall: Duration::from_secs(10),
            retain: Duration::from_secs(10),
            operation_status: Duration::from_secs(10),
            episode_recall: Duration::from_secs(10),
            reflect: Duration::from_secs(10),
        },
        max_idempotent_retries: 1,
        retry_backoff: Duration::from_millis(50),
        circuit_breaker: CircuitBreakerConfig::default(),
    }
}

#[test]
#[ignore = "opt-in read-only live validation against local NEXORA 127.0.0.1:8919"]
fn live_nexora_version_health_and_readonly_recall_on_aura_main() {
    let client = Arc::new(NexoraClient::new(live_client_config()).expect("valid loopback client"));

    let (ver, health) = tauri::async_runtime::block_on(async {
        let ver = client.version().await.expect("GET /version");
        let health = client.health().await.expect("GET /health");
        (ver, health)
    });

    assert_eq!(ver.api_version, "1.3.0");
    assert_eq!(health.status, "healthy");
    assert_eq!(health.database.as_deref(), Some("connected"));

    let db = Arc::new(Db::open_in_memory().unwrap());
    let adapter = NexoraMemoryAdapter::new(
        Arc::clone(&db),
        Arc::clone(&client),
        BankAccessScope::global_only(),
    );

    let items = adapter
        .recall_with_provenance(
            &MemoryQuery {
                query: "AuraDesk".into(),
                limit: 5,
                bank: Some("aura-main".into()),
            },
            RecallBudget::Low,
        )
        .expect("read-only recall on aura-main");

    assert!(!items.is_empty(), "aura-main must return live recall items");
    for mem in &items {
        assert_eq!(mem.item.origin, MemoryOrigin::Nexora);
        assert_eq!(mem.bank_id.as_deref(), Some("aura-main"));
        assert!(
            !mem.provenance.known,
            "current live metadata is empty; provenance must remain unknown"
        );
    }

    let episodes = adapter
        .recall_episodes(&EpisodeQuery {
            query: "AuraDesk".into(),
            bank: "aura-main".into(),
            limit: 2,
            max_events_per_episode: 5,
        })
        .expect("read-only episode recall on aura-main");

    for ep in &episodes {
        assert_eq!(ep.bank_id, "aura-main");
        if ep.provenance.known {
            let src = ep.provenance.source.as_deref().unwrap_or("");
            assert!(
                !src.starts_with('{'),
                "episode provenance source must not fabricate raw JSON string"
            );
        }
    }
}

#[test]
#[ignore = "opt-in read-only live validation against local NEXORA 127.0.0.1:8919"]
fn live_agent_loop_readonly_flow_and_session_bank_isolation() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let rt = NexoraRuntime::new(
        Arc::clone(&db),
        live_client_config(),
        OutboxWorkerConfig {
            poll_interval: Duration::from_millis(50),
            ..Default::default()
        },
    )
    .expect("construct NexoraRuntime");

    // 1. Single worker startup & duplicate guard (with 0 outbox rows)
    rt.start_once(&tauri::async_runtime::handle())
        .expect("start_once succeeds");
    assert!(rt.worker().health().running);
    assert!(matches!(
        rt.start_once(&tauri::async_runtime::handle()),
        Err(CoreError::Conflict { .. })
    ));

    // 2. Global AgentLoop run with zero writes (no session history -> zero compression retain)
    let ws = TempDirGuard::new("auradesk-live-ro");
    let adapter = rt.build_adapter(
        Arc::clone(&db),
        build_agent_memory_scope(&db, Some("default"), None, None).unwrap(),
        Some("run-live-ro".into()),
    );
    let provider = MockModelProvider::new("Read-only inspection complete.");
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(ws.path());
    let mut agent = AgentLoop::new(
        "run-live-ro",
        None,
        "coding_agent",
        ExecutionPlan::new("plan-live-ro", "AuraDesk"),
        AgentLoopConfig::default(),
    );

    let (summary, requests, db_after) = tauri::async_runtime::block_on(async {
        tauri::async_runtime::spawn_blocking(move || {
            let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
            let res = agent
                .run_with_model_context(
                    &provider,
                    &tool_runtime,
                    reg_svc.registry_mut(),
                    Some(&db),
                    Some(&adapter),
                    &ctx,
                    "MiniMax-M2.5",
                    "System prompt",
                )
                .unwrap();
            (res, provider.captured_requests.into_inner().unwrap(), db)
        })
        .await
        .unwrap()
    });

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let user_prompt = requests[0].messages[1].content.as_deref().unwrap_or("");
    assert!(
        user_prompt.contains("[HISTORICAL_MEMORY"),
        "live NEXORA recall must reach AgentLoop prompt"
    );
    assert!(user_prompt.contains("Nexora"));

    // Confirm zero outbox rows and zero local_memories writes
    let pending = NexoraOutboxRepository::new(&db_after)
        .list_by_state(OutboxState::Pending, 10)
        .unwrap();
    assert!(pending.is_empty());
    let local_rows = LocalMemoryService::new(&db_after)
        .recall(None, "", 10)
        .unwrap();
    assert!(local_rows.is_empty());

    // 3. Project session isolation: least privilege denies implicit read of aura-main
    let proj_id = ProjectsService::new(&db_after)
        .create(NewProject {
            name: "Isolation Check".into(),
            description: None,
            color: None,
            parent_id: None,
            start_date: None,
            target_date: None,
        })
        .unwrap()
        .id;
    let proj_sess = ChatService::new(&db_after)
        .create_project_session(Some("Live Proj Isolation"), &proj_id, false, None, None)
        .unwrap();
    let proj_adapter = rt.build_adapter(
        Arc::clone(&db_after),
        build_agent_memory_scope(&db_after, Some(&proj_sess.id), Some(&proj_id), None).unwrap(),
        Some("run-proj-ro".into()),
    );
    let denied_global = proj_adapter
        .recall_with_provenance(
            &MemoryQuery {
                query: "AuraDesk".into(),
                limit: 3,
                bank: Some("aura-main".into()),
            },
            RecallBudget::Low,
        )
        .unwrap_err();
    assert!(matches!(denied_global, CoreError::Validation { .. }));

    // 4. Bot session isolation (using real V014 persisted bot slugs -> live 'estudos' bank vs 'engenharia')
    let bot_sess = ChatService::new(&db_after)
        .create_bot_session(Some("Live Bot"), "aura-professora", false, None, None, None)
        .unwrap();
    let bot_adapter = rt.build_adapter(
        Arc::clone(&db_after),
        build_agent_memory_scope(&db_after, Some(&bot_sess.id), None, Some("aura-professora"))
            .unwrap(),
        Some("run-bot-ro".into()),
    );
    let _bot_ok = bot_adapter
        .recall_with_provenance(
            &MemoryQuery {
                query: "estudo".into(),
                limit: 3,
                bank: Some("estudos".into()),
            },
            RecallBudget::Low,
        )
        .expect("aura-professora authorized for persisted bank 'estudos'");

    let cross_bot_err = bot_adapter
        .recall_with_provenance(
            &MemoryQuery {
                query: "arquitetura".into(),
                limit: 3,
                bank: Some("engenharia".into()),
            },
            RecallBudget::Low,
        )
        .unwrap_err();
    assert!(matches!(cross_bot_err, CoreError::Validation { .. }));

    let bot_global_err = bot_adapter
        .recall_with_provenance(
            &MemoryQuery {
                query: "AuraDesk".into(),
                limit: 3,
                bank: Some("aura-main".into()),
            },
            RecallBudget::Low,
        )
        .unwrap_err();
    assert!(matches!(bot_global_err, CoreError::Validation { .. }));

    // 5. Controlled shutdown
    rt.shutdown_blocking();
    assert!(!rt.worker().health().running);
}
