//! AE-05: Planner, DAG validation, Controlled Replanning & VerificationEngine tests.

use auradesk_core::application::planner::{
    CompletionCriterion, GoalComplexityRouter, Planner, VerificationEngine,
};
use auradesk_core::domain::agent_runtime::{
    AgentTaskState, EvidenceEntry, ExecutionPlan, PlanStep, PlanStepStatus,
};
use serde_json::json;

#[test]
fn goal_complexity_router_preserves_fast_path_for_simple_queries() {
    assert!(!GoalComplexityRouter::needs_formal_plan("oi tudo bem?"));
    assert!(!GoalComplexityRouter::needs_formal_plan("What is Rust?"));
    assert!(GoalComplexityRouter::needs_formal_plan(
        "Implement the parser and then run tests to verify."
    ));
}

#[test]
fn planner_rejects_cyclic_and_missing_dependency_dags() {
    let mut s1 = PlanStep::new("s1", 1, "first", "coder", None, json!({}));
    s1.dependencies.push("s2".into());
    let mut s2 = PlanStep::new("s2", 2, "second", "coder", None, json!({}));
    s2.dependencies.push("s1".into());

    let cyclic = Planner::build_plan("p-cyc", "cycle", vec![s1, s2]);
    assert!(cyclic.is_err());

    let mut bad_dep = PlanStep::new("s1", 1, "first", "coder", None, json!({}));
    bad_dep.dependencies.push("nonexistent".into());
    assert!(Planner::build_plan("p-bad", "missing", vec![bad_dep]).is_err());
}

#[test]
fn planner_replans_on_failure_and_preserves_valid_dag() {
    let s1 = PlanStep::new("s1", 1, "run tests", "coder", Some("run_tests".into()), json!({}));
    let mut s2 = PlanStep::new("s2", 2, "summarize", "coder", None, json!({}));
    s2.dependencies.push("s1".into());

    let mut plan = Planner::build_plan("p-replan", "fix and test", vec![s1, s2]).unwrap();
    let recovery = PlanStep::new(
        "s1-fix",
        2,
        "apply fix",
        "coder",
        Some("edit_file".into()),
        json!({}),
    );
    Planner::replan_on_failure(&mut plan, "s1", recovery).unwrap();

    assert_eq!(plan.steps[0].status, PlanStepStatus::Failed);
    assert_eq!(plan.steps[1].id, "s1-fix");
    assert_eq!(plan.steps[2].dependencies, vec!["s1-fix".to_string()]);
}

#[test]
fn verification_engine_blocks_completion_without_real_evidence() {
    let mut s1 = PlanStep::new("s1", 1, "run tests", "coder", Some("run_tests".into()), json!({}));
    s1.status = PlanStepStatus::Completed;
    let plan = Planner::build_plan("p-ver", "verify", vec![s1]).unwrap();

    let criteria = vec![CompletionCriterion {
        id: "c-tests".into(),
        description: "Tests must pass".into(),
        required_evidence_tool: Some("run_tests".into()),
    }];

    // Empty EvidenceLedger must fail even if model produced text.
    let mut ts = AgentTaskState::new("verify");
    let r1 = VerificationEngine::verify(&plan, &ts, &criteria);
    assert!(!r1.passed);

    // Failed run_tests evidence must also fail.
    ts.evidence.push(EvidenceEntry {
        tool_call_id: "tc-1".into(),
        tool_name: "run_tests".into(),
        success: false,
        exit_code: Some(1),
        error_code: Some("EXECUTION_FAILED".into()),
        summary: "failed".into(),
        timestamp: "2026-12-16T00:00:00Z".into(),
    });
    let r2 = VerificationEngine::verify(&plan, &ts, &criteria);
    assert!(!r2.passed);

    // Subsequent passing run_tests evidence satisfies criterion.
    ts.evidence.push(EvidenceEntry {
        tool_call_id: "tc-2".into(),
        tool_name: "run_tests".into(),
        success: true,
        exit_code: Some(0),
        error_code: None,
        summary: "passed".into(),
        timestamp: "2026-12-16T00:00:01Z".into(),
    });
    let r3 = VerificationEngine::verify(&plan, &ts, &criteria);
    assert!(r3.passed);
}
