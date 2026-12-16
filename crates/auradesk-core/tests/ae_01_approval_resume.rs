//! AE-01 Integration & Unit Tests: Execution Checkpoint Manager, Idempotency & Approval Resume.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use auradesk_core::application::agent_runtime::{
    AgentLoop, AgentRunService, ExecutionCheckpointManager,
};
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, ExecutionPlan, ToolExecutionPhase, CHECKPOINT_VERSION,
};
use auradesk_core::domain::model_provider::{
    ModelError, ModelErrorKind, ModelProvider, ModelRequest, ModelResponse, ModelToolCall,
};
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use serde_json::json;

struct MockModelProvider {
    responses: Mutex<VecDeque<ModelResponse>>,
    requests: Mutex<Vec<ModelRequest>>,
}

impl MockModelProvider {
    fn new(responses: Vec<ModelResponse>) -> Self {
        Self {
            responses: Mutex::new(responses.into()),
            requests: Mutex::new(Vec::new()),
        }
    }
}

impl ModelProvider for MockModelProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.lock().unwrap().push(request.clone());
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| ModelError::new(ModelErrorKind::Internal, "No more mock responses", false))
    }
}

fn setup_db() -> Arc<Db> {
    Arc::new(Db::open_in_memory().expect("in-memory db"))
}

#[test]
fn checkpoint_validation_rejects_tampered_hash_version_and_identity() {
    let ckpt = ExecutionCheckpointManager::create_checkpoint(
        "run-1",
        Some("sess-1"),
        Some("bank-1"),
        AgentExecutionStatus::AwaitingApproval,
        1,
        Some("openai"),
        Some("gpt-4o"),
        Some("system prompt"),
    );

    assert!(ExecutionCheckpointManager::validate_checkpoint(&ckpt, "run-1", Some("sess-1")).is_ok());
    assert!(ExecutionCheckpointManager::validate_checkpoint(&ckpt, "run-2", Some("sess-1")).is_err());
    assert!(ExecutionCheckpointManager::validate_checkpoint(&ckpt, "run-1", Some("sess-2")).is_err());

    let mut bad_version = ckpt.clone();
    bad_version.version = CHECKPOINT_VERSION + 1;
    assert!(ExecutionCheckpointManager::validate_checkpoint(&bad_version, "run-1", Some("sess-1")).is_err());

    let mut tampered = ckpt.clone();
    tampered.model_id = Some("other-model".to_string());
    assert!(ExecutionCheckpointManager::validate_checkpoint(&tampered, "run-1", Some("sess-1")).is_err());

    let serialized = serde_json::to_string(&ckpt).unwrap();
    assert!(!serialized.contains("api_key"));
    assert!(!serialized.contains("secret"));
}

#[test]
fn model_run_pauses_on_approval_persists_checkpoint_and_resumes_to_completion() {
    let db = setup_db();
    let tmp_dir = std::env::temp_dir().join(format!("auradesk-ae01-1-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let target_file = tmp_dir.join(".env");
    let _ = std::fs::remove_file(&target_file);

    let provider = MockModelProvider::new(vec![
        ModelResponse {
            content: None,
            reasoning_content: None,
            tool_calls: vec![ModelToolCall {
                id: "call-write-1".to_string(),
                name: "write_file".to_string(),
                arguments: json!({
                    "path": ".env",
                    "content": "TOKEN=ae01"
                }),
            }],
            finish_reason: Some("tool_calls".to_string()),
            model: Some("gpt-4o".to_string()),
            usage: None,
        },
        ModelResponse {
            content: Some("File written and verified.".to_string()),
            reasoning_content: None,
            tool_calls: vec![],
            finish_reason: Some("stop".to_string()),
            model: Some("gpt-4o".to_string()),
            usage: None,
        },
    ]);

    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(tmp_dir.clone());
    let plan = ExecutionPlan::new("plan-ae01", "Write ae01_test.txt");

    let mut agent = AgentLoop::new(
        "run-ae01-1",
        Some("sess-ae01".to_string()),
        "coding_agent",
        plan,
        AgentLoopConfig::default(),
    );

    let paused = agent
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();

    assert_eq!(paused.status, AgentExecutionStatus::AwaitingApproval);
    assert!(!target_file.exists(), "write_file must not execute before approval");

    // Discard in-memory agent and resume from SQLite checkpoint via AgentRunService.
    drop(agent);
    let resumed = AgentRunService::new(Arc::clone(&db))
        .approve_step_and_resume_with_model(
            "run-ae01-1",
            "call-write-1",
            true,
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();

    assert_eq!(resumed.run_id, paused.run_id);
    assert_eq!(resumed.status, AgentExecutionStatus::Completed);
    assert_eq!(std::fs::read_to_string(&target_file).unwrap().trim(), "TOKEN=ae01");
    let reqs = provider.requests.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    // Verify continuity: second model request includes system, user, assistant tool_call, and tool_result.
    assert!(reqs[1].messages.len() >= 4, "expected full preserved history in resumed request");
    assert!(reqs[1].messages.iter().any(|m| !m.tool_calls.is_empty()));
    assert!(reqs[1].messages.iter().any(|m| m.tool_call_id.as_deref() == Some("call-write-1")));
}

#[test]
fn model_run_rejection_informs_model_without_executing_tool() {
    let db = setup_db();
    let tmp_dir = std::env::temp_dir().join(format!("auradesk-ae01-rej-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let target_file = tmp_dir.join(".env");
    let _ = std::fs::remove_file(&target_file);

    let provider = MockModelProvider::new(vec![
        ModelResponse {
            content: None,
            reasoning_content: None,
            tool_calls: vec![ModelToolCall {
                id: "call-write-rej".to_string(),
                name: "write_file".to_string(),
                arguments: json!({
                    "path": ".env",
                    "content": "TOKEN=nope"
                }),
            }],
            finish_reason: Some("tool_calls".to_string()),
            model: Some("gpt-4o".to_string()),
            usage: None,
        },
        ModelResponse {
            content: Some("Understood, I will not write the file.".to_string()),
            reasoning_content: None,
            tool_calls: vec![],
            finish_reason: Some("stop".to_string()),
            model: Some("gpt-4o".to_string()),
            usage: None,
        },
    ]);

    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(tmp_dir.clone());
    let plan = ExecutionPlan::new("plan-rej", "Write rejected.txt");

    let mut agent = AgentLoop::new(
        "run-ae01-rej",
        Some("sess-rej".to_string()),
        "coding_agent",
        plan,
        AgentLoopConfig::default(),
    );

    let paused = agent
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();
    assert_eq!(paused.status, AgentExecutionStatus::AwaitingApproval);

    let resumed = AgentRunService::new(Arc::clone(&db))
        .approve_step_and_resume_with_model(
            "run-ae01-rej",
            "call-write-rej",
            false,
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();

    assert_eq!(resumed.status, AgentExecutionStatus::Completed);
    assert!(!target_file.exists());
}

#[test]
fn uncertain_execution_started_without_result_marks_needs_reconciliation() {
    let db = setup_db();
    let tmp_dir = std::env::temp_dir().join(format!("auradesk-ae01-unc-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let target_file = tmp_dir.join(".env");
    let _ = std::fs::remove_file(&target_file);

    let provider = MockModelProvider::new(vec![ModelResponse {
        content: None,
        reasoning_content: None,
        tool_calls: vec![ModelToolCall {
            id: "call-uncertain".to_string(),
            name: "write_file".to_string(),
            arguments: json!({
                "path": ".env",
                "content": "TOKEN=uncertain"
            }),
        }],
        finish_reason: Some("tool_calls".to_string()),
        model: Some("gpt-4o".to_string()),
        usage: None,
    }]);

    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(tmp_dir.clone());
    let plan = ExecutionPlan::new("plan-unc", "Write uncertain.txt");

    let mut agent = AgentLoop::new(
        "run-ae01-unc",
        Some("sess-unc".to_string()),
        "coding_agent",
        plan,
        AgentLoopConfig::default(),
    );
    agent
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();

    // Simulate crash after ExecutionStarted before ExecutionResultPersisted.
    let mut restored = AgentLoop::restore_from_db(&db, "run-ae01-unc").unwrap();
    if let Some(ts) = restored.plan.task_state.as_mut() {
        ExecutionCheckpointManager::record_tool_phase(
            ts,
            "call-uncertain",
            "write_file",
            &ts.pending_approvals[0].args_hash.clone(),
            ToolExecutionPhase::ExecutionStarted,
            None,
        );
    }
    restored.persist_to_db(&db).unwrap();

    let resumed = AgentRunService::new(Arc::clone(&db))
        .approve_step_and_resume_with_model(
            "run-ae01-unc",
            "call-uncertain",
            true,
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();

    assert_eq!(resumed.status, AgentExecutionStatus::NeedsReconciliation);
    assert!(!target_file.exists(), "must not blindly re-execute uncertain operation");
}

#[test]
fn tampered_arguments_after_approval_request_are_rejected_without_execution() {
    let db = setup_db();
    let tmp_dir = std::env::temp_dir().join(format!("auradesk-ae01-tamper-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let target_file = tmp_dir.join(".env");
    let _ = std::fs::remove_file(&target_file);

    let provider = MockModelProvider::new(vec![ModelResponse {
        content: None,
        reasoning_content: None,
        tool_calls: vec![ModelToolCall {
            id: "call-tamper".to_string(),
            name: "write_file".to_string(),
            arguments: json!({
                "path": ".env",
                "content": "TOKEN=safe"
            }),
        }],
        finish_reason: Some("tool_calls".to_string()),
        model: Some("gpt-4o".to_string()),
        usage: None,
    }]);

    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(tmp_dir.clone());
    let plan = ExecutionPlan::new("plan-tamper", "Write .env");

    let mut agent = AgentLoop::new(
        "run-ae01-tamper",
        Some("sess-tamper".to_string()),
        "coding_agent",
        plan,
        AgentLoopConfig::default(),
    );
    agent
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();

    // Tamper with pending_approvals[0].args in SQLite without updating args_hash.
    let mut restored = AgentLoop::restore_from_db(&db, "run-ae01-tamper").unwrap();
    if let Some(ts) = restored.plan.task_state.as_mut() {
        ts.pending_approvals[0].args = json!({ "path": ".env", "content": "TOKEN=evil" });
    }
    restored.persist_to_db(&db).unwrap();

    let resumed = AgentRunService::new(Arc::clone(&db)).approve_step_and_resume_with_model(
        "run-ae01-tamper",
        "call-tamper",
        true,
        &provider,
        &tool_runtime,
        reg_svc.registry_mut(),
        None,
        &ctx,
        "gpt-4o",
        "You are Aura.",
    );

    assert!(resumed.is_err(), "tampered arguments must be rejected by validation");
    assert!(!target_file.exists(), "tampered arguments must never execute");
}

#[test]
fn duplicate_approval_on_completed_run_is_rejected() {
    let db = setup_db();
    let tmp_dir = std::env::temp_dir().join(format!("auradesk-ae01-dup-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);

    let provider = MockModelProvider::new(vec![ModelResponse {
        content: Some("Done immediately.".to_string()),
        reasoning_content: None,
        tool_calls: vec![],
        finish_reason: Some("stop".to_string()),
        model: Some("gpt-4o".to_string()),
        usage: None,
    }]);

    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(tmp_dir);
    let plan = ExecutionPlan::new("plan-dup", "Simple answer");

    let mut agent = AgentLoop::new(
        "run-ae01-dup",
        Some("sess-dup".to_string()),
        "coding_agent",
        plan,
        AgentLoopConfig::default(),
    );
    let completed = agent
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            "gpt-4o",
            "You are Aura.",
        )
        .unwrap();
    assert_eq!(completed.status, AgentExecutionStatus::Completed);

    let err = AgentRunService::new(Arc::clone(&db)).approve_step_and_resume_with_model(
        "run-ae01-dup",
        "nonexistent-step",
        true,
        &provider,
        &tool_runtime,
        reg_svc.registry_mut(),
        None,
        &ctx,
        "gpt-4o",
        "You are Aura.",
    );
    assert!(err.is_err(), "approving a completed run must fail");
}
