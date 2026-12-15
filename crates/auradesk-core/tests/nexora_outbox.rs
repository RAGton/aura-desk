//! Integration and concurrency tests for `NexoraOutboxRepository` (`V021__nexora_retain_outbox`).

use std::collections::HashSet;
use std::sync::Arc;
use std::thread;

use auradesk_core::domain::nexora_outbox::{
    NewOutboxOperation, OutboxCleanupPolicy, OutboxFailureKind, OutboxState,
};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::nexora_outbox::NexoraOutboxRepository;
use auradesk_core::CoreError;
use chrono::{Duration, Utc};
use uuid::Uuid;

struct TempDirGuard(std::path::PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp test dir");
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

fn sample_payload(label: &str) -> String {
    serde_json::json!({
        "items": [{ "content": format!("User prefers {label}"), "context": "unit_test" }],
        "async": true
    })
    .to_string()
}

#[test]
fn migration_v021_applies_and_preserves_v020_and_local_memories() {
    let db = Db::open_in_memory().expect("open in-memory db");
    let conn = db.reader();

    let v020_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM _migrations WHERE name = 'V020__chat_reasoning_content'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let v021_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM _migrations WHERE name = 'V021__nexora_retain_outbox'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(v020_count, 1);
    assert_eq!(v021_count, 1);

    let table_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'nexora_retain_outbox'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(table_exists, 1);
    drop(conn);

    let repo = NexoraOutboxRepository::new(&db);
    let entry = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: Some("run-1".to_string()),
            payload_json: sample_payload("rust"),
            operation_id: None,
        })
        .unwrap();
    let _ = repo.mark_submitted(&entry.operation_id).unwrap();
    let _ = repo.mark_completed(&entry.operation_id).unwrap();

    let local_count: i64 = db
        .reader()
        .query_row("SELECT COUNT(*) FROM local_memories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(local_count, 0, "outbox must never write to local_memories");
}

#[test]
fn happy_path_clears_payload_on_completed() {
    let db = Db::open_in_memory().unwrap();
    let repo = NexoraOutboxRepository::new(&db);

    let enqueued = repo
        .enqueue(NewOutboxOperation {
            bank_id: "project:auradesk".to_string(),
            run_id: Some("run-42".to_string()),
            payload_json: sample_payload("nix"),
            operation_id: None,
        })
        .unwrap();
    let op_uuid = Uuid::parse_str(&enqueued.operation_id).expect("valid UUID v4");
    assert_eq!(op_uuid.get_version_num(), 4);
    assert_eq!(enqueued.state, OutboxState::Pending);
    assert!(enqueued.payload_json.is_some());

    let submitted = repo.mark_submitted(&enqueued.operation_id).unwrap();
    assert_eq!(submitted.operation_id, enqueued.operation_id);
    assert_eq!(submitted.state, OutboxState::Submitted);
    assert_eq!(submitted.attempts, 1);
    assert!(submitted.payload_json.is_some());

    let completed = repo.mark_completed(&enqueued.operation_id).unwrap();
    assert_eq!(completed.operation_id, enqueued.operation_id);
    assert_eq!(completed.state, OutboxState::Completed);
    assert_eq!(completed.payload_json, None, "completed MUST clear payload");
    assert!(completed.completed_at.is_some());
}

#[test]
fn invalid_transitions_rejected() {
    let db = Db::open_in_memory().unwrap();
    let repo = NexoraOutboxRepository::new(&db);

    let entry = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: sample_payload("strict"),
            operation_id: None,
        })
        .unwrap();

    // pending -> completed is illegal (accepted != persisted; must go via submitted)
    let err = repo.mark_completed(&entry.operation_id).unwrap_err();
    assert!(matches!(err, CoreError::Conflict { .. }));

    // Duplicate operation_id is rejected
    let dup = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: sample_payload("dup"),
            operation_id: Some(entry.operation_id.clone()),
        })
        .unwrap_err();
    assert!(matches!(dup, CoreError::Conflict { .. }));

    // Reach completed, then reject backward/duplicate transitions
    repo.mark_submitted(&entry.operation_id).unwrap();
    repo.mark_completed(&entry.operation_id).unwrap();

    assert!(matches!(
        repo.mark_submitted(&entry.operation_id).unwrap_err(),
        CoreError::Conflict { .. }
    ));
    assert!(matches!(
        repo.mark_completed(&entry.operation_id).unwrap_err(),
        CoreError::Conflict { .. }
    ));
    assert!(matches!(
        repo.mark_failed_permanent(&entry.operation_id, "late err")
            .unwrap_err(),
        CoreError::Conflict { .. }
    ));
}

#[test]
fn retryable_failures_keep_same_uuid_and_preserve_payload_on_exhaustion() {
    let db = Db::open_in_memory().unwrap();
    let repo = NexoraOutboxRepository::new(&db);

    let fixed_uuid = Uuid::new_v4().hyphenated().to_string();
    let payload = sample_payload("retry-stability");
    let enqueued = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: payload.clone(),
            operation_id: Some(fixed_uuid.clone()),
        })
        .unwrap();
    assert_eq!(enqueued.operation_id, fixed_uuid);

    // Attempt 1 fails with timeout -> back to Pending with same UUID & payload
    let r1 = repo
        .record_retryable_failure(&fixed_uuid, "timeout 5s", 3, 10)
        .unwrap();
    assert_eq!(r1.operation_id, fixed_uuid);
    assert_eq!(r1.state, OutboxState::Pending);
    assert_eq!(r1.attempts, 1);
    assert_eq!(r1.payload_json.as_deref(), Some(payload.as_str()));

    // Attempt 2 submits then gets 404 on poll -> back to Pending with same UUID & payload
    let s2 = repo.mark_submitted(&fixed_uuid).unwrap();
    assert_eq!(s2.attempts, 2);
    let r2 = repo
        .record_retryable_failure(&fixed_uuid, "server 404 on poll", 3, 20)
        .unwrap();
    assert_eq!(r2.operation_id, fixed_uuid);
    assert_eq!(r2.state, OutboxState::Pending);
    assert_eq!(r2.attempts, 2);
    assert_eq!(r2.payload_json.as_deref(), Some(payload.as_str()));

    // Attempt 3 hits max_attempts -> Failed(RetryExhausted), payload MUST remain preserved
    let r3 = repo
        .record_retryable_failure(&fixed_uuid, "http 503", 3, 30)
        .unwrap();
    assert_eq!(r3.operation_id, fixed_uuid);
    assert_eq!(r3.state, OutboxState::Failed);
    assert_eq!(r3.failure_kind, Some(OutboxFailureKind::RetryExhausted));
    assert_eq!(r3.attempts, 3);
    assert_eq!(
        r3.payload_json.as_deref(),
        Some(payload.as_str()),
        "retry_exhausted MUST keep payload for manual recovery"
    );

    // Controlled discard refuses RetryExhausted
    let discard_err = repo.discard_failed_payload(&fixed_uuid).unwrap_err();
    assert!(matches!(discard_err, CoreError::Conflict { .. }));
}

#[test]
fn permanent_failure_preserves_metadata_and_allows_controlled_discard() {
    let db = Db::open_in_memory().unwrap();
    let repo = NexoraOutboxRepository::new(&db);

    let payload = sample_payload("perm-fail");
    let enqueued = repo
        .enqueue(NewOutboxOperation {
            bank_id: "project:alpha".to_string(),
            run_id: Some("run-9".to_string()),
            payload_json: payload.clone(),
            operation_id: None,
        })
        .unwrap();

    let failed = repo
        .mark_failed_permanent(&enqueued.operation_id, "http 409 uuid conflict")
        .unwrap();
    assert_eq!(failed.state, OutboxState::Failed);
    assert_eq!(failed.failure_kind, Some(OutboxFailureKind::Permanent));
    assert_eq!(failed.payload_json.as_deref(), Some(payload.as_str()));
    assert_eq!(failed.last_error.as_deref(), Some("http 409 uuid conflict"));

    let discarded = repo
        .discard_failed_payload(&enqueued.operation_id)
        .unwrap();
    assert_eq!(discarded.operation_id, enqueued.operation_id);
    assert_eq!(discarded.bank_id, "project:alpha");
    assert_eq!(discarded.state, OutboxState::Failed);
    assert_eq!(discarded.failure_kind, Some(OutboxFailureKind::Permanent));
    assert_eq!(
        discarded.last_error.as_deref(),
        Some("http 409 uuid conflict")
    );
    assert!(discarded.completed_at.is_some());
    assert_eq!(discarded.payload_json, None);

    // Cannot manually requeue once payload was explicitly discarded
    let requeue_err = repo
        .requeue_for_manual_recovery(&enqueued.operation_id)
        .unwrap_err();
    assert!(matches!(requeue_err, CoreError::Conflict { .. }));
}

#[test]
fn manual_recovery_reuses_exact_same_uuid() {
    let db = Db::open_in_memory().unwrap();
    let repo = NexoraOutboxRepository::new(&db);

    let payload = sample_payload("recover-me");
    let enqueued = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: payload.clone(),
            operation_id: None,
        })
        .unwrap();

    let exhausted = repo
        .record_retryable_failure(&enqueued.operation_id, "offline", 1, 5)
        .unwrap();
    assert_eq!(exhausted.state, OutboxState::Failed);
    assert_eq!(exhausted.failure_kind, Some(OutboxFailureKind::RetryExhausted));

    let requeued = repo
        .requeue_for_manual_recovery(&enqueued.operation_id)
        .unwrap();
    assert_eq!(requeued.operation_id, enqueued.operation_id);
    assert_eq!(requeued.state, OutboxState::Pending);
    assert_eq!(requeued.failure_kind, None);
    assert_eq!(requeued.attempts, 0);
    assert_eq!(requeued.payload_json.as_deref(), Some(payload.as_str()));
}

#[test]
fn persistence_and_recovery_across_db_restart() {
    let tmp = TempDirGuard::new("auradesk-outbox-restart");

    let (pending_due_id, pending_future_id, submitted_id, exhausted_id, completed_id);
    {
        let db = Db::open(tmp.path()).unwrap();
        let repo = NexoraOutboxRepository::new(&db);

        pending_due_id = repo
            .enqueue(NewOutboxOperation {
                bank_id: "aura-main".to_string(),
                run_id: None,
                payload_json: sample_payload("due"),
                operation_id: None,
            })
            .unwrap()
            .operation_id;

        let pf = repo
            .enqueue(NewOutboxOperation {
                bank_id: "aura-main".to_string(),
                run_id: None,
                payload_json: sample_payload("future"),
                operation_id: None,
            })
            .unwrap();
        pending_future_id = repo
            .record_retryable_failure(&pf.operation_id, "429", 5, 3600)
            .unwrap()
            .operation_id;

        let sub = repo
            .enqueue(NewOutboxOperation {
                bank_id: "project:core".to_string(),
                run_id: Some("run-sub".to_string()),
                payload_json: sample_payload("inflight"),
                operation_id: None,
            })
            .unwrap();
        submitted_id = repo.mark_submitted(&sub.operation_id).unwrap().operation_id;

        let ex = repo
            .enqueue(NewOutboxOperation {
                bank_id: "aura-main".to_string(),
                run_id: None,
                payload_json: sample_payload("exhausted"),
                operation_id: None,
            })
            .unwrap();
        exhausted_id = repo
            .record_retryable_failure(&ex.operation_id, "unreachable", 1, 5)
            .unwrap()
            .operation_id;

        let done = repo
            .enqueue(NewOutboxOperation {
                bank_id: "aura-main".to_string(),
                run_id: None,
                payload_json: sample_payload("done"),
                operation_id: None,
            })
            .unwrap();
        repo.mark_submitted(&done.operation_id).unwrap();
        completed_id = repo.mark_completed(&done.operation_id).unwrap().operation_id;
    }

    // Reopen DB from disk (simulates AuraDesk restart)
    let reopened = Db::open(tmp.path()).unwrap();
    let repo = NexoraOutboxRepository::new(&reopened);
    let plan = repo.load_recovery_plan(Utc::now(), 50).unwrap();

    assert_eq!(plan.pending_due.len(), 1);
    assert_eq!(plan.pending_due[0].operation_id, pending_due_id);
    assert!(plan.pending_due[0].payload_json.is_some());

    assert_eq!(plan.submitted_in_flight.len(), 1);
    assert_eq!(plan.submitted_in_flight[0].operation_id, submitted_id);
    assert!(plan.submitted_in_flight[0].payload_json.is_some());

    assert_eq!(plan.retry_exhausted_manual.len(), 1);
    assert_eq!(plan.retry_exhausted_manual[0].operation_id, exhausted_id);
    assert!(plan.retry_exhausted_manual[0].payload_json.is_some());

    // Future backoff row and completed row remain preserved accurately
    let future_row = repo.get(&pending_future_id).unwrap().unwrap();
    assert_eq!(future_row.state, OutboxState::Pending);
    let done_row = repo.get(&completed_id).unwrap().unwrap();
    assert_eq!(done_row.state, OutboxState::Completed);
    assert_eq!(done_row.payload_json, None);
}

#[test]
fn concurrent_enqueue_and_transition_uuid_integrity() {
    let tmp = TempDirGuard::new("auradesk-outbox-conc");
    let db = Arc::new(Db::open(tmp.path()).unwrap());

    // 8 threads x 10 concurrent enqueues = 80 distinct valid UUID v4 records
    let mut handles = Vec::new();
    for t in 0..8 {
        let db_ref = Arc::clone(&db);
        handles.push(thread::spawn(move || {
            let repo = NexoraOutboxRepository::new(&db_ref);
            let mut ids = Vec::with_capacity(10);
            for i in 0..10 {
                let entry = repo
                    .enqueue(NewOutboxOperation {
                        bank_id: "aura-main".to_string(),
                        run_id: Some(format!("t{t}-i{i}")),
                        payload_json: sample_payload(&format!("c-{t}-{i}")),
                        operation_id: None,
                    })
                    .unwrap();
                ids.push(entry.operation_id);
            }
            ids
        }));
    }

    let mut all_ids = HashSet::new();
    for h in handles {
        for id in h.join().unwrap() {
            let parsed = Uuid::parse_str(&id).expect("valid UUID");
            assert_eq!(parsed.get_version_num(), 4);
            assert!(all_ids.insert(id), "duplicate UUID generated");
        }
    }
    assert_eq!(all_ids.len(), 80);

    // 8 threads racing mark_submitted on the exact same operation_id:
    // exactly 1 succeeds and 7 get CoreError::Conflict, preserving UUID & attempts == 1.
    let target_id = all_ids.iter().next().unwrap().clone();
    let mut race_handles = Vec::new();
    for _ in 0..8 {
        let db_ref = Arc::clone(&db);
        let op_id = target_id.clone();
        race_handles.push(thread::spawn(move || {
            NexoraOutboxRepository::new(&db_ref).mark_submitted(&op_id)
        }));
    }

    let mut ok_count = 0;
    let mut conflict_count = 0;
    for h in race_handles {
        match h.join().unwrap() {
            Ok(entry) => {
                assert_eq!(entry.operation_id, target_id);
                assert_eq!(entry.attempts, 1);
                ok_count += 1;
            }
            Err(CoreError::Conflict { .. }) => conflict_count += 1,
            Err(other) => panic!("unexpected error in race: {other:?}"),
        }
    }
    assert_eq!(ok_count, 1);
    assert_eq!(conflict_count, 7);
}

#[test]
fn cleanup_policy_purges_only_expired_completed_and_permanent_failed() {
    let db = Db::open_in_memory().unwrap();
    let repo = NexoraOutboxRepository::new(&db);

    let old_iso = (Utc::now() - Duration::days(45)).to_rfc3339();

    let c_old = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: sample_payload("c_old"),
            operation_id: None,
        })
        .unwrap();
    repo.mark_submitted(&c_old.operation_id).unwrap();
    repo.mark_completed(&c_old.operation_id).unwrap();

    let c_fresh = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: sample_payload("c_fresh"),
            operation_id: None,
        })
        .unwrap();
    repo.mark_submitted(&c_fresh.operation_id).unwrap();
    repo.mark_completed(&c_fresh.operation_id).unwrap();

    let p_old = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: sample_payload("p_old"),
            operation_id: None,
        })
        .unwrap();
    repo.mark_failed_permanent(&p_old.operation_id, "bad input")
        .unwrap();

    let ex_old = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: sample_payload("ex_old"),
            operation_id: None,
        })
        .unwrap();
    repo.record_retryable_failure(&ex_old.operation_id, "offline", 1, 5)
        .unwrap();

    let pend_old = repo
        .enqueue(NewOutboxOperation {
            bank_id: "aura-main".to_string(),
            run_id: None,
            payload_json: sample_payload("pend_old"),
            operation_id: None,
        })
        .unwrap();

    // Backdate selected rows 45 days to simulate age beyond both TTLs
    {
        let conn = db.writer();
        for id in [
            &c_old.operation_id,
            &p_old.operation_id,
            &ex_old.operation_id,
            &pend_old.operation_id,
        ] {
            conn.execute(
                "UPDATE nexora_retain_outbox SET updated_at = ?2, completed_at = COALESCE(completed_at, ?2) WHERE operation_id = ?1",
                rusqlite::params![id, old_iso],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE nexora_retain_outbox SET completed_at = ?2 WHERE operation_id = ?1",
            rusqlite::params![c_old.operation_id, old_iso],
        )
        .unwrap();
    }

    let report = repo
        .purge_expired(&OutboxCleanupPolicy::default(), Utc::now())
        .unwrap();
    assert_eq!(report.completed_deleted, 1);
    assert_eq!(report.permanent_failed_deleted, 1);

    assert!(repo.get(&c_old.operation_id).unwrap().is_none());
    assert!(repo.get(&p_old.operation_id).unwrap().is_none());
    assert!(repo.get(&c_fresh.operation_id).unwrap().is_some());
    let ex_kept = repo.get(&ex_old.operation_id).unwrap().unwrap();
    assert!(
        ex_kept.payload_json.is_some(),
        "retry_exhausted MUST survive cleanup with payload intact"
    );
    let pend_kept = repo.get(&pend_old.operation_id).unwrap().unwrap();
    assert!(
        pend_kept.payload_json.is_some(),
        "pending MUST survive cleanup with payload intact"
    );
}
