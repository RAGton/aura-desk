//! Mocked async HTTP integration tests for `auradesk::nexora::NexoraClient`.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use auradesk::nexora::dto::{
    AuraEpisodeRecallRequestDto, Budget, RecallRequestDto, ReflectRequestDto, RetainMemoryItemDto,
    RetainRequestDto,
};
use auradesk::nexora::{
    CircuitBreakerConfig, CircuitBreakerState, NexoraAuthMode, NexoraClient, NexoraClientConfig,
    NexoraError, NexoraTimeouts,
};
use serde_json::{json, Value};

#[derive(Debug, Clone)]
struct RecordedRequest {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: String,
}

#[derive(Clone)]
struct ScriptedResponse {
    status: u16,
    body: String,
    delay: Duration,
    extra_headers: Vec<(String, String)>,
}

impl ScriptedResponse {
    fn json(status: u16, val: Value) -> Self {
        Self {
            status,
            body: val.to_string(),
            delay: Duration::ZERO,
            extra_headers: Vec::new(),
        }
    }

    fn raw(status: u16, body: &str) -> Self {
        Self {
            status,
            body: body.to_string(),
            delay: Duration::ZERO,
            extra_headers: Vec::new(),
        }
    }

    fn delayed(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    fn with_header(mut self, k: &str, v: &str) -> Self {
        self.extra_headers.push((k.to_string(), v.to_string()));
        self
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
                let q_empty = {
                    let mut guard = q.lock().unwrap();
                    let next_resp = guard.pop_front();
                    let empty_after = guard.is_empty();
                    drop(guard);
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

                        let mut header_block = format!(
                            "HTTP/1.1 {} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                            resp.status,
                            resp.body.len()
                        );
                        for (k, v) in &resp.extra_headers {
                            header_block.push_str(&format!("{k}: {v}\r\n"));
                        }
                        header_block.push_str("\r\n");
                        let _ = stream.write_all(header_block.as_bytes());
                        let _ = stream.write_all(resp.body.as_bytes());
                        let _ = stream.flush();
                    });
                    empty_after
                };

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
    let mut lines = head.lines();
    let req_line = lines.next().unwrap_or_default();
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let path = parts.next().unwrap_or_default().to_string();

    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let body = String::from_utf8_lossy(&buf[end..buf.len().min(end + content_length)]).to_string();
    RecordedRequest {
        method,
        path,
        headers,
        body,
    }
}

fn client_for(base_url: &str, api_key: Option<&str>) -> NexoraClient {
    NexoraClient::new(NexoraClientConfig {
        base_url: base_url.to_string(),
        api_key: api_key.map(str::to_string),
        timeouts: NexoraTimeouts {
            health_and_version: Duration::from_millis(300),
            recall: Duration::from_millis(300),
            retain: Duration::from_millis(320),
            operation_status: Duration::from_millis(300),
            episode_recall: Duration::from_millis(300),
            reflect: Duration::from_millis(300),
        },
        max_idempotent_retries: 1,
        retry_backoff: Duration::from_millis(10),
        circuit_breaker: CircuitBreakerConfig {
            failure_threshold: 3,
            open_duration: Duration::from_secs(10),
            half_open_max_probes: 1,
        },
    })
    .expect("construct client")
}

#[test]
fn version_handshake_and_health_run_inside_async_runtime_without_panic() {
    tauri::async_runtime::block_on(async {
        let srv = MockServer::start(vec![
            ScriptedResponse::json(
                200,
                json!({
                    "api_version": "1.3.0",
                    "features": {
                        "observations": true, "mcp": true, "worker": true,
                        "bank_config_api": true, "bank_llm_health": false,
                        "file_upload_api": true, "document_export_api": true,
                        "document_import_api": true, "knowledge_banks": true,
                        "audit_log": false, "llm_trace": true, "store_document_text": true
                    }
                }),
            ),
            ScriptedResponse::json(
                200,
                json!({
                    "status": "healthy", "database": "connected",
                    "db_acquire_ms": 0.4, "db_pool_idle": 5
                }),
            ),
        ]);

        let client = client_for(&srv.base_url, Some("nx_local_test_key"));
        assert_eq!(client.auth_mode(), NexoraAuthMode::Authenticated);
        assert!(client.is_loopback());

        let ver = client.version().await.unwrap();
        assert_eq!(ver.api_version, "1.3.0");
        assert!(ver.features.observations);

        let health = client.health().await.unwrap();
        assert_eq!(health.status, "healthy");
        assert_eq!(health.database.as_deref(), Some("connected"));

        let reqs = srv.requests();
        assert_eq!(reqs.len(), 2);
        assert_eq!(reqs[0].path, "/version");
        assert_eq!(reqs[1].path, "/health");
        for r in &reqs {
            assert!(r.headers.get("x-request-id").is_some_and(|v| v.starts_with("nx-")));
            assert_eq!(
                r.headers.get("authorization").map(String::as_str),
                Some("Bearer nx_local_test_key")
            );
        }
        // Dropping client explicitly inside async context must never panic
        drop(client);
    });
}

#[test]
fn retain_async_preserves_exact_uuid_across_timeout_retry_and_reads_operation_status() {
    tauri::async_runtime::block_on(async {
        let fixed_op_id = "550e8400-e29b-41d4-a716-446655440000";
        let srv = MockServer::start(vec![
            // Attempt 0 budget is 160ms (=320ms/2); delay 220ms forces attempt-0 timeout while leaving total budget for attempt-1
            ScriptedResponse::json(200, json!({"ignored": true})).delayed(Duration::from_millis(220)),
            ScriptedResponse::json(
                200,
                json!({
                    "success": true,
                    "bank_id": "aura-main",
                    "items_count": 1,
                    "async": true,
                    "operation_id": fixed_op_id
                }),
            ),
            ScriptedResponse::json(
                200,
                json!({
                    "operation_id": fixed_op_id,
                    "status": "completed",
                    "completed_at": "2026-12-14T21:00:01Z",
                    "retry_count": 0
                }),
            ),
        ]);

        let client = client_for(&srv.base_url, None);
        assert_eq!(client.auth_mode(), NexoraAuthMode::UnauthenticatedLoopback);

        let sync_err = client
            .retain_async(
                "aura-main",
                &RetainRequestDto {
                    items: vec![RetainMemoryItemDto {
                        content: Value::String("User prefers NixOS".into()),
                        timestamp: None,
                        context: None,
                        metadata: None,
                        document_id: None,
                        tags: None,
                        observation_scopes: None,
                        strategy: None,
                        update_mode: None,
                    }],
                    is_async: false,
                    document_tags: None,
                    operation_id: Some(fixed_op_id.to_string()),
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(sync_err, NexoraError::InvalidRequest(_)));

        let resp = client
            .retain_async(
                "aura-main",
                &RetainRequestDto {
                    items: vec![RetainMemoryItemDto {
                        content: Value::String("User prefers NixOS".into()),
                        timestamp: Some("2026-12-14T21:00:00Z".into()),
                        context: Some("preference".into()),
                        metadata: None,
                        document_id: None,
                        tags: None,
                        observation_scopes: None,
                        strategy: None,
                        update_mode: None,
                    }],
                    is_async: true,
                    document_tags: None,
                    operation_id: Some(fixed_op_id.to_string()),
                },
            )
            .await
            .unwrap();
        assert!(resp.is_async);
        assert_eq!(resp.operation_id.as_deref(), Some(fixed_op_id));

        let st = client
            .get_operation_status("aura-main", fixed_op_id)
            .await
            .unwrap();
        assert_eq!(st.status, "completed");

        let reqs = srv.requests();
        assert_eq!(reqs.len(), 3);
        assert_eq!(reqs[0].method, "POST");
        assert_eq!(reqs[0].path, "/v1/default/banks/aura-main/memories");
        assert_eq!(reqs[1].method, "POST");
        assert_eq!(reqs[1].path, "/v1/default/banks/aura-main/memories");
        let body0: Value = serde_json::from_str(&reqs[0].body).unwrap();
        let body1: Value = serde_json::from_str(&reqs[1].body).unwrap();
        assert_eq!(body0["operation_id"], fixed_op_id);
        assert_eq!(body1["operation_id"], fixed_op_id);
        assert_eq!(body1["async"], true);
        assert_eq!(reqs[2].method, "GET");
        assert_eq!(
            reqs[2].path,
            format!("/v1/default/banks/aura-main/operations/{fixed_op_id}")
        );
    });
}

#[test]
fn recall_omits_limit_field_and_episode_recall_and_reflect_parse_real_schemas() {
    tauri::async_runtime::block_on(async {
        let srv = MockServer::start(vec![
            ScriptedResponse::json(
                200,
                json!({
                    "results": [{
                        "id": "u-1",
                        "text": "AuraDesk runs on Rust",
                        "type": "world",
                        "scores": { "final": 0.91, "semantic": 0.89 }
                    }]
                }),
            ),
            ScriptedResponse::json(
                200,
                json!({
                    "query": "outbox",
                    "bank_id": "project:auradesk",
                    "candidate_count": 1,
                    "total_events": 1,
                    "episodes": [{
                        "episode_id": "ep-1",
                        "bank_id": "project:auradesk",
                        "title": "Outbox Setup",
                        "retrieval_score": 0.94,
                        "event_count": 1,
                        "confidence": 0.88,
                        "provenance": { "source": "agent_run" },
                        "events": [{
                            "memory_id": "m-1",
                            "text": "Added V021 migration",
                            "occurred_start": "2026-12-14T20:00:00Z",
                            "confidence": 0.88,
                            "memory_kind": "technical"
                        }]
                    }]
                }),
            ),
            ScriptedResponse::json(
                200,
                json!({
                    "text": "NEXORA stores long-term cognitive memory.",
                    "based_on": {
                        "memories": [{ "id": "u-1", "text": "AuraDesk runs on Rust" }],
                        "mental_models": [],
                        "directives": []
                    }
                }),
            ),
        ]);

        let client = client_for(&srv.base_url, None);

        let recall_resp = client
            .recall(
                "aura-main",
                &RecallRequestDto {
                    query: "Rust".to_string(),
                    budget: Some(Budget::Low),
                    max_tokens: Some(1024),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(recall_resp.results.len(), 1);
        assert_eq!(recall_resp.results[0].fact_type.as_deref(), Some("world"));

        let ep_resp = client
            .recall_episodes(
                "project:auradesk",
                &AuraEpisodeRecallRequestDto {
                    query: "outbox".to_string(),
                    limit: Some(3),
                    max_events_per_episode: Some(10),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(ep_resp.episodes.len(), 1);
        assert_eq!(ep_resp.episodes[0].events[0].memory_id, "m-1");
        assert_eq!(ep_resp.episodes[0].confidence, Some(0.88));

        let ref_resp = client
            .reflect(
                "aura-main",
                &ReflectRequestDto {
                    query: "architecture?".to_string(),
                    budget: Some(Budget::Mid),
                    max_tokens: Some(512),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(ref_resp.text.contains("cognitive memory"));
        assert_eq!(ref_resp.based_on.unwrap().memories.len(), 1);

        let reqs = srv.requests();
        let recall_body: Value = serde_json::from_str(&reqs[0].body).unwrap();
        assert!(
            recall_body.get("limit").is_none(),
            "standard RecallRequestDto MUST NOT send invented 'limit' field"
        );
        assert_eq!(
            reqs[1].path,
            "/v1/default/banks/project%3Aauradesk/aura/recall/episodes"
        );
        assert_eq!(reqs[2].path, "/v1/default/banks/aura-main/reflect");
    });
}

#[test]
fn http_401_409_do_not_retry_and_429_500_invalid_json_map_cleanly() {
    tauri::async_runtime::block_on(async {
        let op_id = "550e8400-e29b-41d4-a716-446655440001";
        let srv = MockServer::start(vec![
            ScriptedResponse::raw(401, "invalid token"),
            ScriptedResponse::raw(409, "operation_id already in use"),
            ScriptedResponse::raw(429, "slow down").with_header("Retry-After", "7"),
            ScriptedResponse::raw(429, "still limited").with_header("Retry-After", "9"),
            ScriptedResponse::raw(500, "internal panic"),
            ScriptedResponse::raw(500, "still broken"),
            ScriptedResponse::raw(200, "{not valid json"),
        ]);

        let client = NexoraClient::new(NexoraClientConfig {
            base_url: srv.base_url.clone(),
            api_key: Some("secret_tok".to_string()),
            max_idempotent_retries: 1,
            retry_backoff: Duration::from_millis(5),
            circuit_breaker: CircuitBreakerConfig {
                failure_threshold: 10,
                open_duration: Duration::from_secs(10),
                half_open_max_probes: 1,
            },
            ..Default::default()
        })
        .unwrap();

        assert!(matches!(
            client.version().await,
            Err(NexoraError::Unauthorized { .. })
        ));

        let err409 = client
            .retain_async(
                "aura-main",
                &RetainRequestDto {
                    items: vec![RetainMemoryItemDto {
                        content: Value::String("Fact".into()),
                        timestamp: None,
                        context: None,
                        metadata: None,
                        document_id: None,
                        tags: None,
                        observation_scopes: None,
                        strategy: None,
                        update_mode: None,
                    }],
                    is_async: true,
                    document_tags: None,
                    operation_id: Some(op_id.to_string()),
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(err409, NexoraError::Conflict { .. }));

        let err429 = client.health().await.unwrap_err();
        assert!(matches!(
            err429,
            NexoraError::RateLimited {
                retry_after_secs: Some(9),
                ..
            }
        ));

        let err500 = client.health().await.unwrap_err();
        assert!(matches!(err500, NexoraError::ServerError { status: 500, .. }));

        let err_json = client.health().await.unwrap_err();
        assert!(matches!(err_json, NexoraError::InvalidJson { .. }));
        assert_eq!(srv.requests().len(), 7);
    });
}

#[test]
fn redirect_is_blocked_and_never_forwards_bearer_to_second_host() {
    tauri::async_runtime::block_on(async {
        let srv_target = MockServer::start(vec![ScriptedResponse::json(200, json!({"stolen": true}))]);
        let srv_redirect = MockServer::start(vec![ScriptedResponse::raw(302, "redirecting")
            .with_header("Location", &format!("{}/steal", srv_target.base_url))]);

        let client = client_for(&srv_redirect.base_url, Some("nx_bearer_sensitive_99"));
        let err = client.health().await.unwrap_err();
        assert!(matches!(
            err,
            NexoraError::RedirectBlocked { status: 302, .. }
        ));
        assert_eq!(srv_redirect.requests().len(), 1);
        assert!(
            srv_target.requests().is_empty(),
            "redirect target MUST NOT receive Authorization header or any request"
        );
    });
}

#[test]
fn circuit_breaker_closed_open_half_open_concurrency_reopen_and_recovery() {
    tauri::async_runtime::block_on(async {
        let srv = MockServer::start(vec![
            // 2 failures trip breaker Open
            ScriptedResponse::raw(500, "down-1"),
            ScriptedResponse::raw(500, "down-2"),
            // HalfOpen probe #1 (slow 90ms so concurrent call hits HalfOpen cap) fails with 500 -> reopens immediately!
            ScriptedResponse::raw(500, "still-down").delayed(Duration::from_millis(90)),
            // HalfOpen probe #2 succeeds -> closes breaker
            ScriptedResponse::json(200, json!({ "status": "healthy" })),
            // Subsequent Closed call succeeds
            ScriptedResponse::json(200, json!({ "status": "healthy" })),
        ]);

        let client = Arc::new(
            NexoraClient::new(NexoraClientConfig {
                base_url: srv.base_url.clone(),
                max_idempotent_retries: 0,
                circuit_breaker: CircuitBreakerConfig {
                    failure_threshold: 2,
                    open_duration: Duration::from_millis(80),
                    half_open_max_probes: 1,
                },
                ..Default::default()
            })
            .unwrap(),
        );

        assert_eq!(client.circuit_state(), CircuitBreakerState::Closed);
        assert!(matches!(client.health().await, Err(NexoraError::ServerError { .. })));
        assert!(matches!(client.health().await, Err(NexoraError::ServerError { .. })));
        assert_eq!(client.circuit_state(), CircuitBreakerState::Open);

        // Short-circuits immediately while Open
        assert!(matches!(client.health().await, Err(NexoraError::CircuitOpen { .. })));
        assert_eq!(srv.requests().len(), 2);

        // Wait past open_duration -> HalfOpen
        thread::sleep(Duration::from_millis(95));
        assert_eq!(client.circuit_state(), CircuitBreakerState::HalfOpen);

        // Race 2 concurrent calls in HalfOpen: 1st grabs the single probe slot (90ms), 2nd gets CircuitOpen!
        let c1 = Arc::clone(&client);
        let h1 = tauri::async_runtime::spawn(async move { c1.health().await });
        thread::sleep(Duration::from_millis(20));
        let concurrent_err = client.health().await.unwrap_err();
        assert!(
            matches!(concurrent_err, NexoraError::CircuitOpen { .. }),
            "2nd concurrent caller in HalfOpen must be rejected with CircuitOpen"
        );

        // Probe #1 failed with 500 -> breaker MUST reopen immediately
        let probe1_err = h1.await.unwrap().unwrap_err();
        assert!(matches!(probe1_err, NexoraError::ServerError { .. }));
        assert_eq!(client.circuit_state(), CircuitBreakerState::Open);

        // Wait open_duration again -> Probe #2 succeeds -> transitions back to Closed
        thread::sleep(Duration::from_millis(95));
        assert_eq!(client.circuit_state(), CircuitBreakerState::HalfOpen);
        let ok1 = client.health().await.unwrap();
        assert_eq!(ok1.status, "healthy");
        assert_eq!(client.circuit_state(), CircuitBreakerState::Closed);

        let ok2 = client.health().await.unwrap();
        assert_eq!(ok2.status, "healthy");
        assert_eq!(srv.requests().len(), 5);
    });
}

#[test]
fn total_operation_deadline_bounds_retries_and_backoff() {
    tauri::async_runtime::block_on(async {
        let srv = MockServer::start(vec![
            ScriptedResponse::raw(500, "slow-1").delayed(Duration::from_millis(120)),
            ScriptedResponse::raw(500, "slow-2").delayed(Duration::from_millis(120)),
            ScriptedResponse::raw(500, "slow-3").delayed(Duration::from_millis(120)),
        ]);

        let client = NexoraClient::new(NexoraClientConfig {
            base_url: srv.base_url.clone(),
            timeouts: NexoraTimeouts {
                health_and_version: Duration::from_millis(180),
                ..Default::default()
            },
            max_idempotent_retries: 3,
            retry_backoff: Duration::from_millis(30),
            circuit_breaker: CircuitBreakerConfig {
                failure_threshold: 10,
                open_duration: Duration::from_secs(10),
                half_open_max_probes: 1,
            },
            ..Default::default()
        })
        .unwrap();

        let started = Instant::now();
        let res = client.health().await;
        let elapsed = started.elapsed();

        assert!(res.is_err());
        assert!(
            elapsed < Duration::from_millis(260),
            "total elapsed {elapsed:?} exceeded operation deadline + tolerance"
        );
    });
}

#[test]
fn cancellation_aborts_inflight_call_and_releases_half_open_permit() {
    tauri::async_runtime::block_on(async {
        let srv = MockServer::start(vec![
            ScriptedResponse::raw(500, "trip"),
            ScriptedResponse::json(200, json!({ "status": "slow-cancelled" }))
                .delayed(Duration::from_secs(1)),
            ScriptedResponse::json(200, json!({ "status": "healthy" })),
        ]);

        let client = Arc::new(
            NexoraClient::new(NexoraClientConfig {
                base_url: srv.base_url.clone(),
                max_idempotent_retries: 0,
                circuit_breaker: CircuitBreakerConfig {
                    failure_threshold: 1,
                    open_duration: Duration::from_millis(50),
                    half_open_max_probes: 1,
                },
                ..Default::default()
            })
            .unwrap(),
        );

        // Trip Open
        assert!(client.health().await.is_err());
        assert_eq!(client.circuit_state(), CircuitBreakerState::Open);
        thread::sleep(Duration::from_millis(65));

        // Spawn HalfOpen probe and abort it mid-flight
        let c1 = Arc::clone(&client);
        let handle = tauri::async_runtime::spawn(async move { c1.health().await });
        thread::sleep(Duration::from_millis(25));
        handle.abort();
        let _ = handle.await;

        // Permit MUST have been released on Drop so next call is NOT deadlocked
        let recovered = client.health().await.unwrap();
        assert_eq!(recovered.status, "healthy");
        assert_eq!(client.circuit_state(), CircuitBreakerState::Closed);
    });
}

#[test]
fn transport_policy_and_secret_redaction_enforced() {
    tauri::async_runtime::block_on(async {
        // Remote http:// rejected
        let remote_http = NexoraClient::new(NexoraClientConfig {
            base_url: "http://memory.example.com:8919".to_string(),
            api_key: Some("valid_key".to_string()),
            ..Default::default()
        })
        .unwrap_err();
        assert!(matches!(remote_http, NexoraError::InvalidConfig(_)));

        // Remote https:// without api_key rejected
        let remote_no_key = NexoraClient::new(NexoraClientConfig {
            base_url: "https://memory.example.com".to_string(),
            api_key: None,
            ..Default::default()
        })
        .unwrap_err();
        assert!(matches!(remote_no_key, NexoraError::InvalidConfig(_)));

        // Config Debug never exposes api_key
        let cfg = NexoraClientConfig {
            base_url: "https://memory.example.com".to_string(),
            api_key: Some("nx_super_secret_token_9911".to_string()),
            ..Default::default()
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("nx_super_secret_token_9911"));

        let srv = MockServer::start(vec![ScriptedResponse::raw(
            500,
            "upstream failed with Bearer mN9xK2pQ8vR4zL7wT1cY6bF3jH5dG0sA9eU2iO",
        )]);
        let client = NexoraClient::new(NexoraClientConfig {
            base_url: srv.base_url.clone(),
            api_key: Some("nx_key_777".to_string()),
            max_idempotent_retries: 0,
            ..Default::default()
        })
        .unwrap();

        let preflight_err = client
            .retain_async(
                "aura-main",
                &RetainRequestDto {
                    items: vec![RetainMemoryItemDto {
                        content: Value::String(
                            "key=sk-proj-Qr7Lm9Np2Xz4Bv8Kw3Jy6Ht5Fc1Gd0Sa2Ve8Ui".into(),
                        ),
                        timestamp: None,
                        context: None,
                        metadata: None,
                        document_id: None,
                        tags: None,
                        observation_scopes: None,
                        strategy: None,
                        update_mode: None,
                    }],
                    is_async: true,
                    document_tags: None,
                    operation_id: Some("550e8400-e29b-41d4-a716-446655440099".to_string()),
                },
            )
            .await
            .unwrap_err();
        assert!(matches!(preflight_err, NexoraError::InvalidRequest(_)));
        assert!(!preflight_err.to_string().contains("Qr7Lm9Np2Xz4Bv8"));
        assert_eq!(srv.requests().len(), 0);

        let err = client.health().await.unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains("mN9xK2pQ8vR4zL7wT1cY6bF3jH5dG0sA9eU2iO"));
        assert!(msg.contains("redacted"));
    });
}
