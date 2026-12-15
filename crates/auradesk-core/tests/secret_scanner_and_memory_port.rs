//! Unit and contract tests for `SecretScanner` and the evolved `MemoryPort`.

use std::collections::BTreeMap;

use auradesk_core::domain::memory_port::{
    Episode, EpisodeEvent, EpisodeQuery, MemoryItem, MemoryOrigin, MemoryPort, MemoryProvenance,
    MemoryQuery, NoopMemoryPort, OperationStatus, RecallBudget, RecalledMemory, ReflectEvidence,
    ReflectQuery, ReflectResult, RetainAck, RetainItemRequest, RetainOperationState,
};
use auradesk_core::domain::secret_scanner::{SecretKind, SecretScanResult, SecretScanner};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::CoreError;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

struct LegacyRecallOnlyPort;

impl MemoryPort for LegacyRecallOnlyPort {
    fn recall(&self, query: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError> {
        Ok(vec![MemoryItem {
            id: "legacy-1".to_string(),
            title: "Legacy memory".to_string(),
            content: format!("matched {}", query.query),
            origin: MemoryOrigin::Hindsight,
            score: 0.9,
            created_at: None,
        }])
    }
}

#[test]
fn detects_valid_jwt_and_ignores_malformed_jwt_like_string() {
    let scanner = SecretScanner::new();
    let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(r#"{"sub":"1234567890","name":"ragton"}"#);
    let valid_jwt = format!("{header}.{payload}.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c");

    let res = scanner.scan(&format!("Authorization token: {valid_jwt}"));
    match res {
        SecretScanResult::SensitiveDetected { findings } => {
            assert!(findings.iter().any(|f| f.kind == SecretKind::Jwt));
        }
        other => panic!("expected SensitiveDetected for valid JWT, got {other:?}"),
    }

    // Malformed header (base64 of non-JSON) must NOT trigger JWT detection
    let bad_header = URL_SAFE_NO_PAD.encode("not-a-json-header");
    let bad_payload = URL_SAFE_NO_PAD.encode("also-not-json-body");
    let malformed = format!("{bad_header}.{bad_payload}.fakeSignatureSegment12345");
    assert_eq!(scanner.scan(&malformed), SecretScanResult::Safe);

    // Ensure raw JWT secret never leaks in ensure_safe error message
    let err = scanner.ensure_safe(&valid_jwt).unwrap_err();
    let msg = err.to_string();
    assert!(!msg.contains(&valid_jwt));
    assert!(!msg.contains("SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c"));
}

#[test]
fn detects_bearer_token_and_ignores_placeholder_bearer() {
    let scanner = SecretScanner::new();
    let real_bearer = "Bearer mN9xK2pQ8vR4zL7wT1cY6bF3jH5dG0sA9eU2iO";
    match scanner.scan(&format!("Header: {real_bearer}")) {
        SecretScanResult::SensitiveDetected { findings } => {
            let f = findings
                .iter()
                .find(|f| f.kind == SecretKind::BearerToken)
                .expect("bearer finding");
            assert!(f.entropy_bits_per_char.unwrap_or(0.0) >= 3.2);
        }
        other => panic!("expected SensitiveDetected for Bearer token, got {other:?}"),
    }

    let err_msg = scanner.ensure_safe(real_bearer).unwrap_err().to_string();
    assert!(!err_msg.contains("mN9xK2pQ8vR4zL7wT1cY6bF3jH5dG0sA9eU2iO"));

    // Documentation placeholders must remain safe
    assert_eq!(
        scanner.scan("Use `Authorization: Bearer <your_token_example_here>` in curl"),
        SecretScanResult::Safe
    );
}

#[test]
fn detects_private_keys_and_provider_api_keys_without_leaking_values() {
    let scanner = SecretScanner::new();

    let samples = [
        ("-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjE=", SecretKind::PrivateKey),
        ("-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA", SecretKind::PrivateKey),
        (concat!("MINIMAX=sk-", "proj-Qr7Lm9Np2Xz4Bv8Kw3Jy6Ht5Fc1Gd0Sa2Ve8Ui"), SecretKind::ApiKey),
        (concat!("aws_id=AK", "IAZ9K2M7Q4R8T3W6NP"), SecretKind::ProviderCredential),
        (concat!("gh_pat=gh", "p_k9M2pQ8rT4vW7zN3xJ6bL1cH5dF0sA9eU2iO"), SecretKind::ProviderCredential),
        (concat!("gcp=AIza", "SyDaGmWKa4JsXZ-HjGw7ISLn_3namBGtExA"), SecretKind::ProviderCredential),
        (concat!("stripe=sk_", "live_51NxYzAbCdEfGhIjKlMnOpQrStUvWxYz012"), SecretKind::ProviderCredential),
        ("db=postgres://auradesk:X9kP2mQ8rT4vW7zN@127.0.0.1:5432/nexora", SecretKind::ConnectionCredential),
    ];

    for (sample, expected_kind) in samples {
        match scanner.scan(sample) {
            SecretScanResult::SensitiveDetected { findings } => {
                assert!(
                    findings.iter().any(|f| f.kind == expected_kind),
                    "expected {expected_kind:?} for sample"
                );
            }
            other => panic!("expected detection for {expected_kind:?}, got {other:?}"),
        }

        let err_str = scanner.ensure_safe(sample).unwrap_err().to_string();
        assert!(!err_str.contains("Qr7Lm9Np2Xz4Bv8"));
        assert!(!err_str.contains("X9kP2mQ8rT4vW7zN"));
        assert!(!err_str.contains(concat!("gh", "p_k9M2pQ8r")));
    }
}

#[test]
fn technical_text_config_examples_and_entropy_false_positives_remain_safe() {
    let scanner = SecretScanner::new();

    let safe_texts = [
        // Normal technical prose mentioning sensitive keywords
        "The password reset flow validates JWT signatures via JWKS before rotating sessions.",
        "handler: password_reset=reset-flow-handler",
        // Config placeholders / env references
        "api_key = \"your_api_key_here\"",
        "MINIMAX_API_KEY=${MINIMAX_API_KEY}",
        "DATABASE_URL=postgres://user:changeme@localhost:5432/dev",
        // High-entropy strings WITHOUT secret markers (must NOT false-positive on entropy alone)
        "Installed revision ca2ba748f05753d07c5f299fda143a6efb6690ff vs HEAD 3bc16e4edd64d0dd527b8f404b8c2961f893c0c1",
        "Nix store path: /nix/store/i5nxx7p2s465khzi0gklv2iq2ckhsgnx-source",
        "operation_id: 550e8400-e29b-41d4-a716-446655440000",
    ];

    for text in safe_texts {
        assert_eq!(
            scanner.scan(text),
            SecretScanResult::Safe,
            "false positive triggered on: {text}"
        );
    }
}

#[test]
fn documents_known_false_negative_boundary_and_scan_error_limit() {
    // Low-entropy / short unmarked literal stays outside heuristic scope (known boundary)
    let scanner = SecretScanner::new();
    assert_eq!(scanner.scan("note: mysecret"), SecretScanResult::Safe);

    // Input exceeding max_scan_bytes returns explicit ScanError (never silently Safe)
    let tiny_scanner = SecretScanner::with_max_bytes(16);
    match tiny_scanner.scan("0123456789abcdef0123456789") {
        SecretScanResult::ScanError { reason } => {
            assert!(reason.contains("exceeds max_scan_bytes"));
        }
        other => panic!("expected ScanError, got {other:?}"),
    }
    assert!(matches!(
        tiny_scanner.ensure_safe("0123456789abcdef0123456789"),
        Err(CoreError::Internal { .. })
    ));
}

#[test]
fn memory_origin_and_provenance_preserve_backward_compatible_serde() {
    // Old origins + new Nexora origin deserialize/serialize cleanly
    for (json_val, expected) in [
        ("\"hindsight\"", MemoryOrigin::Hindsight),
        ("\"lightrag\"", MemoryOrigin::Lightrag),
        ("\"local\"", MemoryOrigin::Local),
        ("\"nexora\"", MemoryOrigin::Nexora),
    ] {
        let parsed: MemoryOrigin = serde_json::from_str(json_val).unwrap();
        assert_eq!(parsed, expected);
        assert_eq!(serde_json::to_string(&parsed).unwrap(), json_val);
    }

    // Unknown provenance is never fabricated
    let unknown = MemoryProvenance::unknown();
    assert!(!unknown.known);
    assert_eq!(unknown.confidence, None);
    assert_eq!(unknown.source, None);
    assert_eq!(unknown.memory_kind, None);

    // Deserializing RecalledMemory from legacy payload without provenance defaults to unknown
    let legacy_json = serde_json::json!({
        "item": {
            "id": "m-1",
            "title": "Pref",
            "content": "Uses NixOS",
            "origin": "hindsight",
            "score": 0.85,
            "createdAt": null
        }
    });
    let recalled: RecalledMemory = serde_json::from_value(legacy_json).unwrap();
    assert_eq!(recalled.item.origin, MemoryOrigin::Hindsight);
    assert!(!recalled.provenance.known);
    assert_eq!(recalled.provenance.confidence, None);
}

#[test]
fn retain_episode_and_reflect_contracts_roundtrip() {
    let mut metadata = BTreeMap::new();
    metadata.insert("project".to_string(), "auradesk".to_string());

    let req = RetainItemRequest {
        bank: "project:auradesk".to_string(),
        content: "NEXORA handles intake classification.".to_string(),
        context: Some("architecture_note".to_string()),
        tags: vec!["nexora".to_string()],
        metadata,
        operation_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
        timestamp: Some("2026-12-14T20:00:00Z".to_string()),
    };
    let req_roundtrip: RetainItemRequest =
        serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
    assert_eq!(req_roundtrip, req);

    let ack = RetainAck {
        bank_id: "project:auradesk".to_string(),
        operation_id: Some(req.operation_id.clone()),
        accepted_async: true,
        state: RetainOperationState::Submitted,
    };
    let ack_rt: RetainAck = serde_json::from_str(&serde_json::to_string(&ack).unwrap()).unwrap();
    assert_eq!(ack_rt, ack);

    let op_status = OperationStatus {
        operation_id: req.operation_id.clone(),
        status: "completed".to_string(),
        completed_at: Some("2026-12-14T20:00:02Z".to_string()),
        error_message: None,
        retry_count: Some(0),
    };
    let op_rt: OperationStatus =
        serde_json::from_str(&serde_json::to_string(&op_status).unwrap()).unwrap();
    assert_eq!(op_rt, op_status);

    let ep = Episode {
        episode_id: "ep-1".to_string(),
        bank_id: "project:auradesk".to_string(),
        title: Some("Outbox V021".to_string()),
        summary: None,
        goal: Some("Durable retain".to_string()),
        outcome: Some("Verified".to_string()),
        started_at: Some("2026-12-14T19:00:00Z".to_string()),
        ended_at: None,
        events: vec![EpisodeEvent {
            memory_id: "u-1".to_string(),
            text: "Created V021".to_string(),
            fact_type: Some("experience".to_string()),
            occurred_start: Some("2026-12-14T19:00:00Z".to_string()),
            provenance: MemoryProvenance::unknown(),
        }],
        provenance: MemoryProvenance {
            source: Some("retain_hook".to_string()),
            confidence: Some(0.92),
            memory_kind: Some("technical".to_string()),
            known: true,
        },
        retrieval_score: 0.95,
    };
    let ep_rt: Episode = serde_json::from_str(&serde_json::to_string(&ep).unwrap()).unwrap();
    assert_eq!(ep_rt, ep);

    let reflect = ReflectResult {
        text: "Consolidated summary".to_string(),
        memories: vec![ReflectEvidence {
            id: Some("u-1".to_string()),
            text: "Created V021".to_string(),
            fact_type: Some("experience".to_string()),
            occurred_start: None,
        }],
        mental_model_count: 1,
        directive_count: 0,
    };
    let ref_rt: ReflectResult =
        serde_json::from_str(&serde_json::to_string(&reflect).unwrap()).unwrap();
    assert_eq!(ref_rt, reflect);
}

#[test]
fn unsupported_operations_fail_explicitly_and_legacy_port_remains_compatible() {
    let db = Db::open_in_memory().unwrap();
    let noop = NoopMemoryPort;
    let legacy = LegacyRecallOnlyPort;

    // Legacy recall continues to work
    let items = legacy
        .recall(&MemoryQuery {
            query: "nix".to_string(),
            limit: 5,
            bank: Some("aura-main".to_string()),
        })
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(noop.recall(&MemoryQuery { query: "x".into(), limit: 1, bank: None }).unwrap().len(), 0);

    // Unsupported writes/extended ops MUST fail explicitly (never silently drop retain)
    for port in [&noop as &dyn MemoryPort, &legacy as &dyn MemoryPort] {
        assert!(matches!(
            port.retain("title", "content", &[]),
            Err(CoreError::Validation { .. })
        ));
        assert!(matches!(
            port.retain_item(&RetainItemRequest {
                bank: "aura-main".to_string(),
                content: "c".to_string(),
                context: None,
                tags: vec![],
                metadata: BTreeMap::new(),
                operation_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
                timestamp: None,
            }),
            Err(CoreError::Validation { .. })
        ));
        assert!(matches!(
            port.get_operation_status("aura-main", "550e8400-e29b-41d4-a716-446655440000"),
            Err(CoreError::Validation { .. })
        ));
        assert!(matches!(
            port.recall_episodes(&EpisodeQuery {
                query: "q".to_string(),
                bank: "aura-main".to_string(),
                limit: 3,
                max_events_per_episode: 10,
            }),
            Err(CoreError::Validation { .. })
        ));
        assert!(matches!(
            port.reflect(&ReflectQuery {
                query: "q".to_string(),
                bank: "aura-main".to_string(),
                context: None,
                max_tokens: Some(512),
                budget: RecallBudget::Mid,
            }),
            Err(CoreError::Validation { .. })
        ));
    }

    // Confirm zero writes to local_memories
    let local_count: i64 = db
        .reader()
        .query_row("SELECT COUNT(*) FROM local_memories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(local_count, 0);
}
