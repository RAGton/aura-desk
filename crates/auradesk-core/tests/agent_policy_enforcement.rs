//! Acceptance tests for the execution-time enforcement of the persisted
//! agent tool policies.
//!
//! The `agent_tool_policies` table used to be decorative: a tool set to
//! `deny` still executed. These tests pin the closed behaviour down.
//!
//! Run with: cargo test -p auradesk-core --test agent_policy_enforcement

use std::sync::Arc;

use auradesk_core::application::agent_runtime::{AgentLoop, AgentRunService, RegistryToolExecutor};
use auradesk_core::application::agents::AgentOrchestratorService;
use auradesk_core::application::capability_registry::{
    CapabilityRegistry, CapabilityRegistryService,
};
use auradesk_core::domain::agent_runtime::{
    AgentEventType, AgentExecutionStatus, AgentLoopConfig, ExecutionPlan, PlanStep, PlanStepStatus,
};
use auradesk_core::domain::capability_registry::{
    ApprovalPolicy, CapabilityPermission, CapabilitySource, CapabilitySourceKind, CapabilityStatus,
    ToolUsageMetrics, UnifiedCapability,
};
use auradesk_core::infrastructure::db::Db;
use serde_json::json;

/// Number of proposals stored in the database. A proposal is the observable
/// side effect of the `propose_*` tools, so it proves whether a tool ran.
fn proposal_count(db: &Db) -> i64 {
    let conn = db.reader();
    conn.query_row("SELECT COUNT(*) FROM ia_proposals", [], |r| r.get(0))
        .unwrap()
}

fn plan_with_proposal_step(run_id: &str) -> ExecutionPlan {
    let mut plan = ExecutionPlan::new(format!("plan-{run_id}"), "proposta de tarefa");
    plan.add_step(PlanStep::new(
        "step-1",
        1,
        "propor nova tarefa",
        "orchestrator",
        Some("propose_create_task".to_string()),
        json!({ "title": "tarefa controlada por politica" }),
    ));
    plan
}

#[test]
fn deny_policy_prevents_the_tool_from_running() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let orchestrator = AgentOrchestratorService::new(&db);
    orchestrator
        .set_tool_policy("propose_create_task", "deny", true)
        .unwrap();

    let mut agent = AgentLoop::new(
        "run-deny",
        None,
        "orchestrator",
        plan_with_proposal_step("deny"),
        AgentLoopConfig::default(),
    );

    let mut registry = CapabilityRegistryService::load_unified(&db).unwrap();
    let mut executor =
        RegistryToolExecutor::with_shared_db(registry.registry_mut(), Arc::clone(&db));

    let summary = agent.run(&mut executor).unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Failed);
    let step = agent.plan.get_step("step-1").unwrap();
    assert_eq!(step.status, PlanStepStatus::Failed);
    assert!(
        step.error
            .as_deref()
            .unwrap_or_default()
            .contains("agent_policy_denied"),
        "the failure must name the policy decision, got: {:?}",
        step.error
    );
    assert_eq!(
        proposal_count(&db),
        0,
        "the denied tool must never reach its handler"
    );
}

#[test]
fn disabled_policy_row_denies_the_tool() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    {
        let conn = db.writer();
        conn.execute(
            "INSERT INTO agent_tool_policies (tool_name, agent_role, permission, risk_level, enabled, updated_at)
             VALUES ('propose_create_task', 'orchestrator', 'allow', 'write', 0, datetime('now'))",
            [],
        )
        .unwrap();
    }

    let mut agent = AgentLoop::new(
        "run-disabled",
        None,
        "orchestrator",
        plan_with_proposal_step("disabled"),
        AgentLoopConfig::default(),
    );

    let mut registry = CapabilityRegistryService::load_unified(&db).unwrap();
    let mut executor =
        RegistryToolExecutor::with_shared_db(registry.registry_mut(), Arc::clone(&db));

    agent.run(&mut executor).unwrap();

    let step = agent.plan.get_step("step-1").unwrap();
    assert_eq!(step.status, PlanStepStatus::Failed);
    assert!(
        step.error
            .as_deref()
            .unwrap_or_default()
            .contains("agent_policy_denied"),
        "a disabled policy must deny the tool, got: {:?}",
        step.error
    );
    assert_eq!(proposal_count(&db), 0);
}

#[test]
fn require_approval_policy_gates_the_tool_until_the_step_is_approved() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let orchestrator = AgentOrchestratorService::new(&db);
    orchestrator
        .set_tool_policy("propose_create_task", "require_approval", true)
        .unwrap();

    let mut agent = AgentLoop::new(
        "run-gate",
        None,
        "orchestrator",
        plan_with_proposal_step("gate"),
        AgentLoopConfig::default(),
    );

    let mut registry = CapabilityRegistryService::load_unified(&db).unwrap();
    let mut executor =
        RegistryToolExecutor::with_shared_db(registry.registry_mut(), Arc::clone(&db));

    let summary = agent.run(&mut executor).unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::AwaitingApproval);
    assert_eq!(
        agent.plan.get_step("step-1").unwrap().status,
        PlanStepStatus::AwaitingApproval
    );
    assert!(
        agent
            .events
            .iter()
            .any(|e| e.event_type == AgentEventType::AwaitingApproval),
        "the gate must be reported in the event stream"
    );
    assert_eq!(
        proposal_count(&db),
        0,
        "a gated tool must not run before the explicit approval"
    );

    // The run is persisted so it can be approved from the outside.
    agent.persist_to_db(&db).unwrap();

    let summary = AgentRunService::new(Arc::clone(&db))
        .approve_step("run-gate", "step-1", true)
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    assert_eq!(
        proposal_count(&db),
        1,
        "the approved tool must have produced its proposal"
    );
}

#[test]
fn rejecting_a_step_fails_the_run_and_leaves_the_other_steps_untouched() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let orchestrator = AgentOrchestratorService::new(&db);
    orchestrator
        .set_tool_policy("propose_create_task", "require_approval", true)
        .unwrap();
    orchestrator
        .set_tool_policy("propose_create_reminder", "require_approval", true)
        .unwrap();

    let mut plan = ExecutionPlan::new("plan-reject", "duas propostas");
    plan.add_step(PlanStep::new(
        "step-1",
        1,
        "primeira proposta",
        "orchestrator",
        Some("propose_create_task".to_string()),
        json!({ "title": "primeira" }),
    ));
    let mut step2 = PlanStep::new(
        "step-2",
        2,
        "segunda proposta",
        "orchestrator",
        Some("propose_create_reminder".to_string()),
        json!({ "title": "segunda" }),
    );
    step2.dependencies.push("step-1".to_string());
    plan.add_step(step2);

    let mut agent = AgentLoop::new(
        "run-reject",
        None,
        "orchestrator",
        plan,
        AgentLoopConfig::default(),
    );

    let mut registry = CapabilityRegistryService::load_unified(&db).unwrap();
    let mut executor =
        RegistryToolExecutor::with_shared_db(registry.registry_mut(), Arc::clone(&db));

    agent.run(&mut executor).unwrap();
    assert_eq!(agent.status, AgentExecutionStatus::AwaitingApproval);
    agent.persist_to_db(&db).unwrap();

    let summary = AgentRunService::new(Arc::clone(&db))
        .approve_step("run-reject", "step-1", false)
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Failed);
    assert!(
        summary
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("agent_step_rejected"),
        "the rejection must be reported, got: {:?}",
        summary.error
    );

    let restored = AgentLoop::restore_from_db(&db, "run-reject").unwrap();
    assert_eq!(
        restored.plan.get_step("step-1").unwrap().status,
        PlanStepStatus::Failed
    );
    assert_eq!(
        restored.plan.get_step("step-2").unwrap().status,
        PlanStepStatus::Pending,
        "the other gated step must keep waiting for its own decision"
    );
    assert!(!restored.plan.get_step("step-2").unwrap().policy_approved);
    assert_eq!(proposal_count(&db), 0);
}

#[test]
fn a_gated_step_can_be_approved_by_its_plan_position() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let orchestrator = AgentOrchestratorService::new(&db);
    orchestrator
        .set_tool_policy("propose_create_task", "require_approval", true)
        .unwrap();

    let mut agent = AgentLoop::new(
        "run-position",
        None,
        "orchestrator",
        plan_with_proposal_step("position"),
        AgentLoopConfig::default(),
    );

    let mut registry = CapabilityRegistryService::load_unified(&db).unwrap();
    let mut executor =
        RegistryToolExecutor::with_shared_db(registry.registry_mut(), Arc::clone(&db));

    agent.run(&mut executor).unwrap();
    assert_eq!(agent.status, AgentExecutionStatus::AwaitingApproval);
    agent.persist_to_db(&db).unwrap();

    // The Control Center knows the step by its position in the plan preview
    // (1), while the runtime addresses it by its id (step-1). Both must
    // resolve to the same step.
    let summary = AgentRunService::new(Arc::clone(&db))
        .approve_step("run-position", "1", true)
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    assert_eq!(proposal_count(&db), 1);
}

#[test]
fn blocked_capability_is_refused_even_without_a_policy_row() {
    let mut registry = CapabilityRegistry::new();
    registry.register(UnifiedCapability {
        id: "native:blocked_tool".to_string(),
        name: "blocked_tool".to_string(),
        description: "tool that the operator blocked at registration".to_string(),
        source: CapabilitySource {
            kind: CapabilitySourceKind::Native,
            identifier: "blocked".to_string(),
            display_name: "blocked".to_string(),
            uri: None,
        },
        input_schema: json!({}),
        output_schema: None,
        status: CapabilityStatus::Available,
        permission: CapabilityPermission::Blocked,
        timeout_ms: 10_000,
        approval_policy: ApprovalPolicy::AlwaysAllow,
        metrics: ToolUsageMetrics::default(),
        tags: Vec::new(),
    });

    let mut plan = ExecutionPlan::new("plan-blocked", "ferramenta bloqueada");
    plan.add_step(PlanStep::new(
        "step-1",
        1,
        "chamar ferramenta bloqueada",
        "orchestrator",
        Some("blocked_tool".to_string()),
        json!({}),
    ));

    let mut agent = AgentLoop::new(
        "run-blocked",
        None,
        "orchestrator",
        plan,
        AgentLoopConfig::default(),
    );

    let mut executor = RegistryToolExecutor::new(&mut registry);
    let summary = agent.run(&mut executor).unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Failed);
    let step = agent.plan.get_step("step-1").unwrap();
    assert_eq!(step.status, PlanStepStatus::Failed);
    assert!(
        step.error
            .as_deref()
            .unwrap_or_default()
            .contains("agent_policy_denied"),
        "a blocked capability must be refused, got: {:?}",
        step.error
    );
}
