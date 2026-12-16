//! AE-02: Background Execution & Recovery tests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use auradesk_core::application::agent_runtime::{
    cancel_active_run, AgentLoop, ExecutionCheckpointManager, ExecutionRuntime,
    ExecutionRuntimeConfig,
};
use auradesk_core::application::capability_registry::CapabilityRegistry;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, AgentTaskState, ExecutionPlan, ToolExecutionPhase,
};
use auradesk_core::domain::model_provider::{
    ModelError, ModelErrorKind, ModelProvider, ModelRequest, ModelResponse,
};
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;

struct SlowMockProvider {
    delay: Duration,
    reply: String,
    calls: Arc<Mutex<usize>>,
}

impl SlowMockProvider {
    fn new(delay: Duration, reply: &str) -> Self {
        Self {
            delay,
            reply: reply.to_string(),
            calls: Arc::new(Mutex::new(0)),
        }
    }
}

impl ModelProvider for SlowMockProvider {
    fn generate(&self, _req: &ModelRequest) -> Result<ModelResponse, ModelError> {
        *self.calls.lock().unwrap() += 1;
        std::thread::sleep(self.delay);
        Ok(ModelResponse {
            content: Some(self.reply.clone()),
            reasoning_content: None,
            tool_calls: vec![],
            finish_reason: Some("stop".to_string()),
            usage: None,
            model: Some("gpt-4o-mini".to_string()),
        })
    }
}

#[test]
fn background_run_returns_immediately_and_blocks_same_session_concurrency() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let rt = ExecutionRuntime::new(ExecutionRuntimeConfig {
        max_concurrent_runs: 2,
    });
    let dir = std::env::temp_dir().join("auradesk_ae02_test_bg");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let tool_rt = Arc::new(ToolRuntimeService::new());

    let agent1 = AgentLoop::new(
        "run-bg-1",
        Some("sess-1".to_string()),
        "coding_agent",
        ExecutionPlan::new("plan-bg-1", "long task"),
        AgentLoopConfig::default(),
    );

    let provider1 = Arc::new(SlowMockProvider::new(Duration::from_millis(120), "done-1"));
    let ctx1 = ctx.clone();
    let (initial, handle1) = rt
        .spawn_run(Arc::clone(&db), agent1, Arc::clone(&tool_rt), move |mut a, trt, d| {
            let mut reg = CapabilityRegistry::new();
            reg.register_p0_coding_tools();
            a.run_with_model_context(
                provider1.as_ref(),
                trt.as_ref(),
                &mut reg,
                Some(&d),
                None,
                &ctx1,
                "gpt-4o-mini",
                "system",
            )
        })
        .unwrap();

    assert_eq!(initial.status, AgentExecutionStatus::Running);

    // Same session must be rejected while active.
    let agent_dup = AgentLoop::new(
        "run-bg-dup",
        Some("sess-1".to_string()),
        "coding_agent",
        ExecutionPlan::new("plan-bg-dup", "dup task"),
        AgentLoopConfig::default(),
    );
    let dup_err = rt
        .spawn_run(Arc::clone(&db), agent_dup, Arc::clone(&tool_rt), |_, _, _| {
            Err(auradesk_core::CoreError::internal("should not run"))
        })
        .err()
        .expect("second concurrent run on same session must fail");
    assert!(dup_err.to_string().contains("already active"));

    // Distinct session must succeed concurrently.
    let agent2 = AgentLoop::new(
        "run-bg-2",
        Some("sess-2".to_string()),
        "coding_agent",
        ExecutionPlan::new("plan-bg-2", "other session task"),
        AgentLoopConfig::default(),
    );
    let provider2 = Arc::new(SlowMockProvider::new(Duration::from_millis(20), "done-2"));
    let ctx2 = ctx.clone();
    let (_init2, handle2) = rt
        .spawn_run(Arc::clone(&db), agent2, Arc::clone(&tool_rt), move |mut a, trt, d| {
            let mut reg = CapabilityRegistry::new();
            reg.register_p0_coding_tools();
            a.run_with_model_context(
                provider2.as_ref(),
                trt.as_ref(),
                &mut reg,
                Some(&d),
                None,
                &ctx2,
                "gpt-4o-mini",
                "system",
            )
        })
        .unwrap();

    let s1 = handle1.join().unwrap().unwrap();
    let s2 = handle2.join().unwrap().unwrap();
    assert_eq!(s1.status, AgentExecutionStatus::Completed);
    assert_eq!(s2.status, AgentExecutionStatus::Completed);
}

#[test]
fn reconcile_orphans_classifies_recoverable_interrupted_and_needs_reconciliation() {
    let db = Db::open_in_memory().unwrap();

    // 1. Orphan with ExecutionStarted tool record -> NeedsReconciliation
    let mut plan1 = ExecutionPlan::new("plan-1", "uncertain");
    let mut ts1 = AgentTaskState::new("uncertain");
    ExecutionCheckpointManager::record_tool_phase(
        &mut ts1,
        "tc-1",
        "write_file",
        "hash1",
        ToolExecutionPhase::ExecutionStarted,
        None,
    );
    ts1.checkpoint = Some(ExecutionCheckpointManager::create_checkpoint(
        "orphan-uncertain",
        Some("sess-a"),
        None,
        AgentExecutionStatus::Running,
        1,
        Some("openai"),
        Some("gpt-4o"),
        Some("sys"),
    ));
    plan1.task_state = Some(ts1);
    let mut loop1 = AgentLoop::new(
        "orphan-uncertain",
        Some("sess-a".to_string()),
        "coding_agent",
        plan1,
        AgentLoopConfig::default(),
    );
    loop1.status = AgentExecutionStatus::Running;
    loop1.persist_to_db(&db).unwrap();

    // 2. Orphan with valid checkpoint and no uncertain tool -> Recoverable
    let mut plan2 = ExecutionPlan::new("plan-2", "recoverable");
    let mut ts2 = AgentTaskState::new("recoverable");
    ts2.checkpoint = Some(ExecutionCheckpointManager::create_checkpoint(
        "orphan-recoverable",
        Some("sess-b"),
        None,
        AgentExecutionStatus::Running,
        2,
        Some("openai"),
        Some("gpt-4o"),
        Some("sys"),
    ));
    plan2.task_state = Some(ts2);
    let mut loop2 = AgentLoop::new(
        "orphan-recoverable",
        Some("sess-b".to_string()),
        "coding_agent",
        plan2,
        AgentLoopConfig::default(),
    );
    loop2.status = AgentExecutionStatus::Running;
    loop2.persist_to_db(&db).unwrap();

    // 3. Orphan without checkpoint -> Interrupted
    let mut loop3 = AgentLoop::new(
        "orphan-interrupted",
        Some("sess-c".to_string()),
        "coding_agent",
        ExecutionPlan::new("plan-3", "interrupted"),
        AgentLoopConfig::default(),
    );
    loop3.status = AgentExecutionStatus::Running;
    loop3.persist_to_db(&db).unwrap();

    let reconciled = ExecutionRuntime::reconcile_orphans(&db).unwrap();
    assert_eq!(reconciled.len(), 3);

    assert_eq!(
        AgentLoop::restore_from_db(&db, "orphan-uncertain").unwrap().status,
        AgentExecutionStatus::NeedsReconciliation
    );
    assert_eq!(
        AgentLoop::restore_from_db(&db, "orphan-recoverable").unwrap().status,
        AgentExecutionStatus::Recoverable
    );
    assert_eq!(
        AgentLoop::restore_from_db(&db, "orphan-interrupted").unwrap().status,
        AgentExecutionStatus::Interrupted
    );
}

#[test]
fn cancel_active_run_interrupts_background_worker() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let rt = ExecutionRuntime::new(ExecutionRuntimeConfig::default());
    let dir = std::env::temp_dir().join("auradesk_ae02_test_cancel");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let tool_rt = Arc::new(ToolRuntimeService::new());

    struct NeverStopProvider;
    impl ModelProvider for NeverStopProvider {
        fn generate(&self, _req: &ModelRequest) -> Result<ModelResponse, ModelError> {
            std::thread::sleep(Duration::from_millis(80));
            Err(ModelError::new(ModelErrorKind::Internal, "cancelled", false))
        }
    }

    let agent = AgentLoop::new(
        "run-cancel-bg",
        Some("sess-cancel".to_string()),
        "coding_agent",
        ExecutionPlan::new("plan-c", "cancel me"),
        AgentLoopConfig::default(),
    );
    let (_init, handle) = rt
        .spawn_run(Arc::clone(&db), agent, Arc::clone(&tool_rt), move |mut a, trt, d| {
            let mut reg = CapabilityRegistry::new();
            a.run_with_model_context(
                &NeverStopProvider,
                trt.as_ref(),
                &mut reg,
                Some(&d),
                None,
                &ctx,
                "gpt-4o",
                "sys",
            )
        })
        .unwrap();

    std::thread::sleep(Duration::from_millis(15));
    assert!(cancel_active_run("run-cancel-bg"));
    let summary = handle.join().unwrap().unwrap();
    assert!(matches!(
        summary.status,
        AgentExecutionStatus::Cancelled | AgentExecutionStatus::Failed
    ));
}
