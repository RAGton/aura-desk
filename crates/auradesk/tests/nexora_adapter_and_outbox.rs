//! Integration tests for `NexoraMemoryAdapter`, `BankAuthorizer`,
//! `NexoraAsyncBridge`, and `NexoraOutboxWorker`.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use auradesk::nexora::{
    BankAccessMode, BankAccessScope, BankAuthorizer, BankCategory, BankOwner, CircuitBreakerConfig,
    ExecutionIdentity, NexoraClient, NexoraClientConfig, NexoraMemoryAdapter, NexoraOutboxWorker,
    NexoraTimeouts, OutboxWorkerConfig, RequesterIdentity,
};
use auradesk_core::application::agents::{AgentOrchestratorService, UpsertBotInput};
use auradesk_core::application::memories::LocalMemoryService;
use auradesk_core::application::projects::ProjectsService;
use auradesk_core::domain::memory_port::{
    EpisodeQuery, MemoryOrigin, MemoryPort, MemoryQuery, RecallBudget, ReflectQuery,
    RetainItemRequest, RetainOperationState,
};
use auradesk_core::domain::nexora_outbox::{OutboxFailureKind, OutboxState};
use auradesk_core::domain::project::NewProject;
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
    delay: Duration,
}

impl ScriptedResponse {
    fn json(status: u16, val: Value) -> Self {
        Self {
            status,
            body: val.to_string(),
            delay: Duration::ZERO,
        }
    }

    fn raw(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.to_string(),
            delay: Duration::ZERO,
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
                    if !resp.delay.is_zero() {
                        thread::sleep(resp.delay);
                    }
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

fn client_for(base_url: &str) -> Arc<NexoraClient> {
    Arc::new(
        NexoraClient::new(NexoraClientConfig {
            base_url: base_url.to_string(),
            api_key: Some("nx_test_key".to_string()),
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
        })
        .unwrap(),
    )
}

fn create_project(db: &Db, name: &str) -> String {
    ProjectsService::new(db)
        .create(NewProject {
            name: name.to_string(),
            description: None,
            color: None,
            parent_id: None,
            start_date: None,
            target_date: None,
        })
        .unwrap()
        .id
}

fn create_bot(db: &Db, name: &str, hindsight_bank: Option<&str>, enabled: bool) -> (String, String) {
    let rec = AgentOrchestratorService::new(db)
        .upsert_bot(UpsertBotInput {
            id: None,
            name: name.to_string(),
            role_kind: Some("custom_bot".to_string()),
            icon: None,
            description: None,
            system_prompt: Some("Custom test bot".to_string()),
            preferred_provider: None,
            preferred_model: None,
            hindsight_bank: hindsight_bank.map(str::to_string),
            skill_ids: None,
            enabled: Some(enabled),
            pinned_in_chat: Some(false),
        })
        .unwrap();
    (rec.id, rec.slug)
}

#[test]
fn bank_authorization_enforces_global_project_bot_and_cross_agent_isolation() {
    let db = Db::open_in_memory().unwrap();
    let proj_a = create_project(&db, "Alpha");
    let proj_b = create_project(&db, "Beta");

    let (_bot_a_id, slug_a) = create_bot(&db, "Financeiro", Some("bot:financeiro"), true);
    let (_bot_b_id, _slug_b) = create_bot(&db, "Video Editor", Some("bot:video-editor"), true);
    let (_bot_no_bank_id, slug_no_bank) = create_bot(&db, "Sem Bank", None, true);
    let (_bot_bad_bind_id, slug_bad_bind) = create_bot(&db, "Evil Bot", Some("aura-main"), true);
    let (_bot_hijack_id, slug_hijack) =
        create_bot(&db, "Hijack Bot", Some("bot:financeiro"), true);

    let auth = BankAuthorizer::new(&db);

    // 1. aura-main authorized
    let g_scope = BankAccessScope::global_only();
    let res = auth
        .resolve_and_authorize("aura-main", &g_scope, BankAccessMode::Read)
        .unwrap();
    assert_eq!(res.category, BankCategory::Global);

    // 2. project:<id> existing & authorized vs nonexistent vs unauthorized
    let p_scope = BankAccessScope::for_project(&proj_a, false);
    assert!(matches!(
        auth.resolve_and_authorize(&format!("project:{proj_a}"), &p_scope, BankAccessMode::Write)
            .unwrap()
            .category,
        BankCategory::Project(_)
    ));
    assert!(matches!(
        auth.resolve_and_authorize("project:missing-999", &p_scope, BankAccessMode::Read),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        auth.resolve_and_authorize(&format!("project:{proj_b}"), &p_scope, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    // Global sharing NOT authorized when allow_global_read == false
    assert!(matches!(
        auth.resolve_and_authorize("aura-main", &p_scope, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));

    // 3. bot:<slug> invalid/colliding bindings rejected
    let no_bank_scope = BankAccessScope::for_bot(&slug_no_bank, false, None);
    assert!(matches!(
        auth.resolve_and_authorize("bot:sem-bank", &no_bank_scope, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    let bad_bind_scope = BankAccessScope::for_bot(&slug_bad_bind, false, None);
    assert!(matches!(
        auth.resolve_and_authorize("aura-main", &bad_bind_scope, BankAccessMode::Write),
        Err(CoreError::Validation { .. })
    ));
    // Two enabled bots sharing bot:financeiro triggers collision check
    let fin_scope = BankAccessScope::for_bot(&slug_a, false, None);
    assert!(matches!(
        auth.resolve_and_authorize("bot:financeiro", &fin_scope, BankAccessMode::Read),
        Err(CoreError::Conflict { .. })
    ));
    assert!(matches!(
        auth.resolve_and_authorize(
            "bot:financeiro",
            &BankAccessScope::for_bot(&slug_hijack, false, None),
            BankAccessMode::Read
        ),
        Err(CoreError::Validation { .. })
    ));

    // Clean up colliding hijack bot via new isolated DB for clean bot tests
    let db2 = Db::open_in_memory().unwrap();
    let proj2 = create_project(&db2, "Gamma");
    let (_, clean_slug) = create_bot(&db2, "Financeiro", Some("bot:financeiro"), true);
    let (_, other_slug) = create_bot(&db2, "Vibe Coder", Some("bot:vibe-coder"), true);
    let auth2 = BankAuthorizer::new(&db2);

    // 4. Bot authorized on own bank, blocked on other bot's bank and unpersisted ghost slug
    let bot_scope_unshared = BankAccessScope::for_bot(&clean_slug, false, None);
    let resolved_bot = auth2
        .resolve_and_authorize("bot:financeiro", &bot_scope_unshared, BankAccessMode::Write)
        .unwrap();
    assert!(matches!(resolved_bot.category, BankCategory::Bot { .. }));

    // Cross-agent blocked
    assert!(matches!(
        auth2.resolve_and_authorize(
            &format!("bot:{other_slug}"),
            &bot_scope_unshared,
            BankAccessMode::Read
        ),
        Err(CoreError::Validation { .. })
    ));
    // Unpersisted slug blocked
    assert!(matches!(
        auth2.resolve_and_authorize("bot:ghost", &bot_scope_unshared, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    // Nonexistent bot scope blocked
    assert!(matches!(
        auth2.resolve_and_authorize(
            "bot:ghost",
            &BankAccessScope::for_bot("ghost", false, None),
            BankAccessMode::Read
        ),
        Err(CoreError::NotFound { .. })
    ));
    // Sharing unauthorized -> denied
    assert!(matches!(
        auth2.resolve_and_authorize("aura-main", &bot_scope_unshared, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));

    // 5. Explicit authorized sharing (bot reads aura-main and project:<id>, writes stay blocked on shared banks)
    let bot_scope_shared = BankAccessScope::for_bot(&clean_slug, true, Some(proj2.clone()));
    assert_eq!(
        auth2
            .resolve_and_authorize("aura-main", &bot_scope_shared, BankAccessMode::Read)
            .unwrap()
            .bank_id,
        "aura-main"
    );
    assert_eq!(
        auth2
            .resolve_and_authorize(
                &format!("project:{proj2}"),
                &bot_scope_shared,
                BankAccessMode::Read
            )
            .unwrap()
            .bank_id,
        format!("project:{proj2}")
    );
    assert!(matches!(
        auth2.resolve_and_authorize("aura-main", &bot_scope_shared, BankAccessMode::Write),
        Err(CoreError::Validation { .. })
    ));
}

#[test]
fn adapter_recall_episode_reflect_retain_errors_and_blocking_runtime_bridge() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let proj_id = create_project(&db, "AuraDesk");

    let srv = MockServer::start(vec![
        // 1. Recall
        ScriptedResponse::json(
            200,
            json!({
                "results": [
                    { "id": "m1", "text": "Fact 1", "context": "ctx", "scores": { "final": 0.9 } },
                    { "id": "m2", "text": "Fact 2", "scores": { "final": 0.8 } }
                ]
            }),
        ),
        // 2. Episode Recall
        ScriptedResponse::json(
            200,
            json!({
                "query": "timeline",
                "bank_id": format!("project:{proj_id}"),
                "candidate_count": 1,
                "total_events": 2,
                "episodes": [{
                    "episode_id": "ep-10",
                    "bank_id": format!("project:{proj_id}"),
                    "title": "Build Phase 1",
                    "retrieval_score": 0.93,
                    "event_count": 2,
                    "confidence": 0.85,
                    "provenance": { "source": "retain_hook" },
                    "events": [
                        { "memory_id": "e1", "text": "Step 1", "occurred_start": "2026-12-14T10:00:00Z", "confidence": 0.9 },
                        { "memory_id": "e2", "text": "Step 2", "occurred_start": "2026-12-14T10:05:00Z" }
                    ]
                }]
            }),
        ),
        // 3. Episode Recall bank mismatch rejected
        ScriptedResponse::json(
            200,
            json!({
                "query": "mismatch",
                "bank_id": "other-bank",
                "candidate_count": 0,
                "total_events": 0,
                "episodes": []
            }),
        ),
        // 4. Reflect
        ScriptedResponse::json(
            200,
            json!({
                "text": "Consolidated reflection",
                "based_on": {
                    "memories": [{ "id": "r1", "text": "Supporting fact" }],
                    "mental_models": [{ "id": "mm1", "text": "Model" }],
                    "directives": []
                }
            }),
        ),
        // 5. HTTP 500 error & 6. Invalid JSON
        ScriptedResponse::raw(500, "internal failure"),
        ScriptedResponse::raw(200, "{broken-json"),
    ]);

    let client = client_for(&srv.base_url);
    let adapter = Arc::new(
        NexoraMemoryAdapter::new(
            Arc::clone(&db),
            client,
            BankAccessScope::for_project(&proj_id, true),
        )
        .with_run_id("run-inc4"),
    );

    // Run adapter from spawn_blocking (exact IPC AgentLoop execution path): zero panic, zero deadlock
    let a_bg = Arc::clone(&adapter);
    let proj_bg = proj_id.clone();
    let recalled = tauri::async_runtime::block_on(async move {
        tauri::async_runtime::spawn_blocking(move || {
            a_bg.recall_with_provenance(
                &MemoryQuery {
                    query: "facts".into(),
                    limit: 1, // truncated client-side to 1
                    bank: Some(format!("project:{proj_bg}")),
                },
                RecallBudget::Low,
            )
        })
        .await
        .unwrap()
    })
    .unwrap();
    assert_eq!(recalled.len(), 1);
    assert_eq!(recalled[0].item.origin, MemoryOrigin::Nexora);
    assert!(recalled[0].item.title.contains(&format!("project:{proj_id}")));
    assert!(!recalled[0].provenance.known);

    // Episode Recall on OS thread
    let eps = adapter
        .recall_episodes(&EpisodeQuery {
            query: "timeline".into(),
            bank: format!("project:{proj_id}"),
            limit: 3,
            max_events_per_episode: 10,
        })
        .unwrap();
    assert_eq!(eps.len(), 1);
    assert_eq!(eps[0].events.len(), 2);
    assert!(eps[0].provenance.known);
    assert_eq!(eps[0].provenance.confidence, Some(0.85));
    assert!(!eps[0].events[1].provenance.known);

    // Bank mismatch rejected
    let mismatch_err = adapter
        .recall_episodes(&EpisodeQuery {
            query: "mismatch".into(),
            bank: format!("project:{proj_id}"),
            limit: 1,
            max_events_per_episode: 5,
        })
        .unwrap_err();
    assert!(matches!(mismatch_err, CoreError::Conflict { .. }));

    // Reflect preserves based_on without writing anything locally
    let refl = adapter
        .reflect(&ReflectQuery {
            query: "synthesize".into(),
            bank: format!("project:{proj_id}"),
            context: None,
            max_tokens: Some(512),
            budget: RecallBudget::Mid,
        })
        .unwrap();
    assert_eq!(refl.memories.len(), 1);
    assert_eq!(refl.mental_model_count, 1);

    // HTTP 500 & Invalid JSON map cleanly
    let q = MemoryQuery {
        query: "err".into(),
        limit: 5,
        bank: Some(format!("project:{proj_id}")),
    };
    assert!(adapter.recall(&q).is_err());
    assert!(adapter.recall(&q).is_err());

    // Direct call from async Tokio worker thread MUST fail cleanly without panic or deadlock
    let a_async = Arc::clone(&adapter);
    let q_async = q.clone();
    let async_guard_err = tauri::async_runtime::block_on(async move {
        tauri::async_runtime::spawn(async move { a_async.recall(&q_async) })
            .await
            .unwrap()
            .unwrap_err()
    });
    assert!(matches!(async_guard_err, CoreError::Internal { .. }));

    // SecretScanner blocks secret BEFORE touching DB or HTTP
    let op_id = "550e8400-e29b-41d4-a716-446655440111".to_string();
    let sec_err = adapter
        .retain_item(&RetainItemRequest {
            bank: format!("project:{proj_id}"),
            content: "secret=sk-proj-Qr7Lm9Np2Xz4Bv8Kw3Jy6Ht5Fc1Gd0Sa2Ve8Ui".into(),
            context: None,
            tags: vec![],
            metadata: BTreeMap::new(),
            operation_id: op_id.clone(),
            timestamp: None,
        })
        .unwrap_err();
    assert!(matches!(sec_err, CoreError::Validation { .. }));

    // Valid retain_item persists to Outbox Pending (zero HTTP yet, zero local_memories)
    let ack = adapter
        .retain_item(&RetainItemRequest {
            bank: format!("project:{proj_id}"),
            content: "Project uses V021 durable outbox.".into(),
            context: Some("architecture".into()),
            tags: vec!["phase1".into()],
            metadata: BTreeMap::new(),
            operation_id: op_id.clone(),
            timestamp: None,
        })
        .unwrap();
    assert_eq!(ack.state, RetainOperationState::Pending);
    assert_eq!(ack.operation_id.as_deref(), Some(op_id.as_str()));

    let local_rows = LocalMemoryService::new(&db).recall(None, "", 50).unwrap();
    assert!(local_rows.is_empty(), "must never write to local_memories");

    // Verify wire RecallRequestDto omitted 'limit'
    let reqs = srv.requests();
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].path, format!("/v1/default/banks/project%3A{proj_id}/memories/recall"));
    let recall_wire: Value = serde_json::from_str(&reqs[0].body).unwrap();
    assert!(recall_wire.get("limit").is_none());
}

#[test]
fn outbox_worker_handles_delivery_reconciliation_restart_exhaustion_and_shutdown() {
    let tmp = TempDirGuard::new("auradesk-inc4-worker");
    let op_happy = "550e8400-e29b-41d4-a716-446655440201".to_string();
    let op_exhaust = "550e8400-e29b-41d4-a716-446655440202".to_string();

    let srv = MockServer::start(vec![
        // Tick 1: op_happy accepted async -> Submitted; op_exhaust fails 503 (attempt 1/2) -> Pending
        ScriptedResponse::json(
            200,
            json!({
                "success": true, "bank_id": "aura-main", "items_count": 1,
                "async": true, "operation_id": op_happy
            }),
        ),
        ScriptedResponse::raw(503, "unavailable"),
        // Tick 2 (after DB reopen / simulated restart):
        // op_happy GET /operations -> completed (clears payload!)
        ScriptedResponse::json(
            200,
            json!({
                "operation_id": op_happy,
                "status": "completed",
                "completed_at": "2026-12-14T21:30:00Z"
            }),
        ),
        // op_exhaust retried with SAME UUID -> fails 503 (attempt 2/2) -> Failed(RetryExhausted), payload kept!
        ScriptedResponse::raw(503, "still unavailable"),
    ]);

    // Phase A: enqueue before crash/restart and run tick 1
    {
        let db = Arc::new(Db::open(tmp.path()).unwrap());
        let client = client_for(&srv.base_url);
        let adapter =
            NexoraMemoryAdapter::new(Arc::clone(&db), Arc::clone(&client), BankAccessScope::global_only());

        adapter
            .retain_item(&RetainItemRequest {
                bank: "aura-main".into(),
                content: "Happy durable fact".into(),
                context: None,
                tags: vec![],
                metadata: BTreeMap::new(),
                operation_id: op_happy.clone(),
                timestamp: None,
            })
            .unwrap();
        adapter
            .retain_item(&RetainItemRequest {
                bank: "aura-main".into(),
                content: "Must survive exhaustion".into(),
                context: None,
                tags: vec![],
                metadata: BTreeMap::new(),
                operation_id: op_exhaust.clone(),
                timestamp: None,
            })
            .unwrap();

        let worker = NexoraOutboxWorker::new(
            Arc::clone(&db),
            client,
            OutboxWorkerConfig {
                max_attempts: 2,
                base_backoff_secs: 0, // immediate due on next pass for test determinism
                ..Default::default()
            },
        );
        let tick1 = tauri::async_runtime::block_on(async { worker.process_once().await }).unwrap();
        assert_eq!(tick1.submitted, 1);
        assert_eq!(tick1.retried, 1);

        let repo = NexoraOutboxRepository::new(&db);
        let happy_mid = repo.get(&op_happy).unwrap().unwrap();
        assert_eq!(happy_mid.state, OutboxState::Submitted);
        assert!(happy_mid.payload_json.is_some(), "submitted keeps payload until confirmed");
    }

    // Phase B: Reopen DB from disk (simulates restart) and run tick 2
    let db2 = Arc::new(Db::open(tmp.path()).unwrap());
    let client2 = client_for(&srv.base_url);
    let worker2 = Arc::new(NexoraOutboxWorker::new(
        Arc::clone(&db2),
        Arc::clone(&client2),
        OutboxWorkerConfig {
            max_attempts: 2,
            base_backoff_secs: 0,
            poll_interval: Duration::from_millis(25),
            ..Default::default()
        },
    ));
    let tick2 = tauri::async_runtime::block_on(async { worker2.process_once().await }).unwrap();
    assert_eq!(tick2.completed, 1);
    assert_eq!(tick2.failed_exhausted, 1);

    let repo2 = NexoraOutboxRepository::new(&db2);
    let happy_done = repo2.get(&op_happy).unwrap().unwrap();
    assert_eq!(happy_done.state, OutboxState::Completed);
    assert_eq!(happy_done.payload_json, None);

    let exhausted_row = repo2.get(&op_exhaust).unwrap().unwrap();
    assert_eq!(exhausted_row.operation_id, op_exhaust);
    assert_eq!(exhausted_row.state, OutboxState::Failed);
    assert_eq!(
        exhausted_row.failure_kind,
        Some(OutboxFailureKind::RetryExhausted)
    );
    assert!(exhausted_row.payload_json.is_some());

    // Verify op_exhaust retried with the EXACT same UUID across restarts
    let reqs = srv.requests();
    let exhaust_posts: Vec<Value> = reqs
        .iter()
        .filter(|r| r.method == "POST")
        .map(|r| serde_json::from_str(&r.body).unwrap())
        .filter(|v: &Value| v["operation_id"] == op_exhaust)
        .collect();
    assert_eq!(exhaust_posts.len(), 2);

    // Controlled worker background start + trigger_now + graceful shutdown
    tauri::async_runtime::block_on(async {
        let handle = Arc::clone(&worker2).start(&tauri::async_runtime::handle());
        handle.trigger_now();
        thread::sleep(Duration::from_millis(35));
        handle.shutdown().await;
    });
}

#[test]
fn aura_principal_denied_unrestricted_bot_access_and_allowed_only_with_explicit_read_grant() {
    let db = Db::open_in_memory().unwrap();
    let (_, fin_slug) = create_bot(&db, "Financeiro", Some("bot:financeiro"), true);
    let (_, video_slug) = create_bot(&db, "Video Editor", Some("bot:video-editor"), true);
    let auth = BankAuthorizer::new(&db);

    // 1. AuraPrincipal on aura-main -> Global owner
    let aura_scope = BankAccessScope::global_only()
        .with_requester(RequesterIdentity::AuraPrincipal)
        .with_session_id("sess-1");
    assert_eq!(aura_scope.executor, ExecutionIdentity::AuraPrincipal);
    let g = auth
        .resolve_and_authorize("aura-main", &aura_scope, BankAccessMode::Write)
        .unwrap();
    assert_eq!(g.owner, BankOwner::Global);

    // 2. AuraPrincipal CANNOT read or write specialized bot banks without explicit sharing
    assert!(matches!(
        auth.resolve_and_authorize("bot:financeiro", &aura_scope, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        auth.resolve_and_authorize("bot:financeiro", &aura_scope, BankAccessMode::Write),
        Err(CoreError::Validation { .. })
    ));

    // 3. AuraPrincipal WITH explicit read grant can read that bot bank (owner stays Bot), write stays denied
    let aura_shared = aura_scope.clone().with_shared_bot_read("bot:financeiro");
    let fin = auth
        .resolve_and_authorize("bot:financeiro", &aura_shared, BankAccessMode::Read)
        .unwrap();
    assert!(matches!(fin.owner, BankOwner::Bot { ref slug, .. } if slug == &fin_slug));
    assert!(matches!(
        auth.resolve_and_authorize("bot:financeiro", &aura_shared, BankAccessMode::Write),
        Err(CoreError::Validation { .. })
    ));

    // 4. Another bot CANNOT cross-access bot:video-editor even if shared_bot_read was tampered
    let fin_bot_scope =
        BankAccessScope::for_bot(&fin_slug, false, None).with_shared_bot_read("bot:video-editor");
    assert!(matches!(
        auth.resolve_and_authorize(
            &format!("bot:{video_slug}"),
            &fin_bot_scope,
            BankAccessMode::Read
        ),
        Err(CoreError::Validation { .. })
    ));
}

#[test]
fn recall_extracts_real_nexora_aura_metadata_provenance_and_structural_bank_id() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let srv = MockServer::start(vec![ScriptedResponse::json(
        200,
        json!({
            "results": [
                {
                    "id": "m-rich",
                    "text": "User prefers NixOS flakes",
                    "type": "world",
                    "metadata": {
                        "aura_provenance_kind": "declared",
                        "aura_provenance_confidence": "0.95",
                        "aura_memory_kind": "preference"
                    },
                    "scores": { "final": 0.94 }
                },
                {
                    "id": "m-plain",
                    "text": "Legacy or plain fact",
                    "metadata": null,
                    "scores": { "final": 0.72 }
                }
            ]
        }),
    )]);

    let client = client_for(&srv.base_url);
    let adapter =
        NexoraMemoryAdapter::new(db, client, BankAccessScope::global_only());

    let recalled = adapter
        .recall_with_provenance(
            &MemoryQuery {
                query: "NixOS".into(),
                limit: 5,
                bank: Some("aura-main".into()),
            },
            RecallBudget::Mid,
        )
        .unwrap();

    assert_eq!(recalled.len(), 2);

    // Rich NEXORA metadata preserved without fabrication
    assert_eq!(recalled[0].bank_id.as_deref(), Some("aura-main"));
    assert!(recalled[0].provenance.known);
    assert_eq!(recalled[0].provenance.source.as_deref(), Some("declared"));
    assert_eq!(recalled[0].provenance.confidence, Some(0.95));
    assert_eq!(
        recalled[0].provenance.memory_kind.as_deref(),
        Some("preference")
    );

    // Absent metadata stays explicitly unknown
    assert_eq!(recalled[1].bank_id.as_deref(), Some("aura-main"));
    assert!(!recalled[1].provenance.known);
    assert_eq!(recalled[1].provenance.confidence, None);
    assert_eq!(recalled[1].provenance.source, None);
}

#[test]
fn outbox_worker_prevents_duplicate_start_runs_periodic_cleanup_and_preserves_pending_on_shutdown() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let repo = NexoraOutboxRepository::new(&db);

    // Seed 1 expired completed row (backdated 45 days) and 1 future-backoff pending row
    let done = repo
        .enqueue(auradesk_core::domain::nexora_outbox::NewOutboxOperation {
            bank_id: "aura-main".into(),
            run_id: None,
            payload_json: json!({"items":[{"content":"old"}],"async":true}).to_string(),
            operation_id: None,
        })
        .unwrap();
    repo.mark_submitted(&done.operation_id).unwrap();
    repo.mark_completed(&done.operation_id).unwrap();
    {
        let conn = db.writer();
        conn.execute(
            "UPDATE nexora_retain_outbox SET completed_at = '2026-01-01T00:00:00Z' WHERE operation_id = ?1",
            [&done.operation_id],
        )
        .unwrap();
    }

    let pending = repo
        .enqueue(auradesk_core::domain::nexora_outbox::NewOutboxOperation {
            bank_id: "aura-main".into(),
            run_id: None,
            payload_json: json!({"items":[{"content":"keep me"}],"async":true}).to_string(),
            operation_id: None,
        })
        .unwrap();
    // Defer pending retry far in the future so worker won't send HTTP during shutdown test
    repo.record_retryable_failure(&pending.operation_id, "offline", 5, 3600)
        .unwrap();

    let srv = MockServer::start(vec![]);
    let worker = Arc::new(NexoraOutboxWorker::new(
        Arc::clone(&db),
        client_for(&srv.base_url),
        OutboxWorkerConfig {
            poll_interval: Duration::from_millis(25),
            cleanup_interval: Duration::from_secs(60),
            ..Default::default()
        },
    ));

    tauri::async_runtime::block_on(async {
        let handle = Arc::clone(&worker)
            .try_start(&tauri::async_runtime::handle())
            .expect("first start succeeds");

        // Duplicate start MUST fail with Conflict
        let dup_err = Arc::clone(&worker)
            .try_start(&tauri::async_runtime::handle())
            .err()
            .expect("duplicate start must fail");
        assert!(matches!(dup_err, CoreError::Conflict { .. }));

        thread::sleep(Duration::from_millis(45));
        let h_running = worker.health();
        assert!(h_running.running);
        assert!(h_running.ticks_completed >= 1);
        assert_eq!(
            h_running.last_cleanup_report.map(|r| r.completed_deleted),
            Some(1)
        );

        handle.shutdown().await;
    });

    assert!(!worker.health().running);
    assert!(repo.get(&done.operation_id).unwrap().is_none());
    let kept = repo.get(&pending.operation_id).unwrap().unwrap();
    assert_eq!(kept.state, OutboxState::Pending);
    assert!(kept.payload_json.is_some());
}

#[test]
fn episode_provenance_handles_empty_live_shape_without_fabrication() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let srv = MockServer::start(vec![ScriptedResponse::json(
        200,
        json!({
            "query": "AuraDesk",
            "bank_id": "aura-main",
            "candidate_count": 2,
            "total_events": 1,
            "episodes": [
                {
                    "episode_id": "ep-empty-prov",
                    "bank_id": "aura-main",
                    "title": "Empty Provenance",
                    "retrieval_score": 0.72,
                    "event_count": 1,
                    "confidence": null,
                    "provenance": { "kinds": [], "source_document_ids": [], "confidence": null },
                    "events": [
                        {
                            "memory_id": "ev-1",
                            "text": "Observation",
                            "provenance": null,
                            "confidence": null,
                            "memory_kind": null
                        }
                    ]
                },
                {
                    "episode_id": "ep-real-prov",
                    "bank_id": "aura-main",
                    "title": "Known Provenance",
                    "retrieval_score": 0.88,
                    "event_count": 0,
                    "confidence": null,
                    "provenance": {
                        "kinds": ["user_explicit"],
                        "source_document_ids": ["doc-1"],
                        "confidence": 0.9
                    },
                    "events": []
                }
            ]
        }),
    )]);

    let adapter = NexoraMemoryAdapter::new(
        Arc::clone(&db),
        client_for(&srv.base_url),
        BankAccessScope::global_only(),
    );

    let episodes = adapter
        .recall_episodes(&EpisodeQuery {
            query: "AuraDesk".into(),
            bank: "aura-main".into(),
            limit: 5,
            max_events_per_episode: 5,
        })
        .unwrap();

    assert_eq!(episodes.len(), 2);

    // Live NEXORA empty provenance object MUST remain unknown (no stringified JSON fabrication)
    assert!(!episodes[0].provenance.known);
    assert_eq!(episodes[0].provenance.source, None);
    assert_eq!(episodes[0].provenance.confidence, None);
    assert!(!episodes[0].events[0].provenance.known);

    // Non-empty kinds + nested confidence MUST populate provenance cleanly
    assert!(episodes[1].provenance.known);
    assert_eq!(episodes[1].provenance.source.as_deref(), Some("user_explicit"));
    assert_eq!(episodes[1].provenance.confidence, Some(0.9));
}
