//! Planner, DAG Validation, Controlled Replanning, and VerificationEngine (`AE-05`, `DEC-05`).
//!
//! Separated from `AgentLoop`: builds and validates `ExecutionPlan` DAGs,
//! handles controlled replanning on step failure, and verifies completion
//! against `EvidenceLedger` before allowing `Completed`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::domain::agent_runtime::{
    AgentTaskState, ExecutionPlan, PlanStep, PlanStepStatus,
};
use crate::CoreError;

/// Lightweight router deciding whether a goal needs a formal multi-step
/// `ExecutionPlan` or can use the fast reactive path (`DEC-05`).
pub struct GoalComplexityRouter;

impl GoalComplexityRouter {
    /// Returns `true` for multi-step goals (sequential conjunctions, numbered
    /// steps, or explicit build/test/refactor workflows) and `false` for simple queries.
    pub fn needs_formal_plan(goal: &str) -> bool {
        let lower = goal.trim().to_ascii_lowercase();
        if lower.chars().count() < 24 {
            return false;
        }
        let multi_step_markers = [
            " and then ",
            " then ",
            " e depois ",
            " depois ",
            "step 1",
            "1.",
            "2.",
            "implement ",
            "refactor ",
            "migrate ",
            "audit ",
        ];
        multi_step_markers.iter().any(|m| lower.contains(m))
    }
}

/// Explicit completion criterion verified against `EvidenceLedger`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionCriterion {
    /// Criterion identifier.
    pub id: String,
    /// Human-readable description.
    pub description: String,
    /// Optional tool name whose successful `EvidenceEntry` satisfies this criterion.
    pub required_evidence_tool: Option<String>,
}

/// Outcome of [`VerificationEngine::verify`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationReport {
    /// True only when all plan steps and completion criteria are satisfied.
    pub passed: bool,
    /// Unsatisfied criteria or unfinished plan steps.
    pub missing_criteria: Vec<String>,
    /// Concise summary for `AgentTaskState` / audit.
    pub summary: String,
}

/// Builds, validates, and replans `ExecutionPlan` DAGs.
pub struct Planner;

impl Planner {
    /// Construct and validate a formal [`ExecutionPlan`] DAG.
    pub fn build_plan(
        plan_id: impl Into<String>,
        goal: impl Into<String>,
        steps: Vec<PlanStep>,
    ) -> Result<ExecutionPlan, CoreError> {
        let mut plan = ExecutionPlan::new(plan_id, goal);
        for step in steps {
            plan.add_step(step);
        }
        Self::validate_dag(&plan)?;
        Ok(plan)
    }

    /// Validate that all step IDs are unique, dependencies exist, and the graph is acyclic.
    pub fn validate_dag(plan: &ExecutionPlan) -> Result<(), CoreError> {
        let mut by_id: HashMap<&str, &PlanStep> = HashMap::new();
        for step in &plan.steps {
            if step.id.trim().is_empty() {
                return Err(CoreError::validation("plan", "PlanStep id cannot be empty"));
            }
            if by_id.insert(step.id.as_str(), step).is_some() {
                return Err(CoreError::validation(
                    "plan",
                    format!("Duplicate PlanStep id '{}'", step.id),
                ));
            }
        }
        for step in &plan.steps {
            for dep in &step.dependencies {
                if !by_id.contains_key(dep.as_str()) {
                    return Err(CoreError::validation(
                        "plan",
                        format!("Step '{}' depends on unknown step '{}'", step.id, dep),
                    ));
                }
                if dep == &step.id {
                    return Err(CoreError::validation(
                        "plan",
                        format!("Step '{}' cannot depend on itself", step.id),
                    ));
                }
            }
        }

        // 3-color DFS cycle detection: 0 = unvisited, 1 = visiting, 2 = visited.
        let mut state: HashMap<&str, u8> = HashMap::new();
        for step in &plan.steps {
            if Self::has_cycle(step.id.as_str(), &by_id, &mut state)? {
                return Err(CoreError::validation(
                    "plan",
                    format!("Cyclic dependency detected involving step '{}'", step.id),
                ));
            }
        }
        Ok(())
    }

    fn has_cycle<'a>(
        node: &'a str,
        by_id: &HashMap<&'a str, &'a PlanStep>,
        state: &mut HashMap<&'a str, u8>,
    ) -> Result<bool, CoreError> {
        match state.get(node).copied().unwrap_or(0) {
            1 => return Ok(true),
            2 => return Ok(false),
            _ => {}
        }
        state.insert(node, 1);
        if let Some(step) = by_id.get(node) {
            for dep in &step.dependencies {
                if Self::has_cycle(dep.as_str(), by_id, state)? {
                    return Ok(true);
                }
            }
        }
        state.insert(node, 2);
        Ok(false)
    }

    /// Perform controlled replanning when `failed_step_id` fails, inserting a
    /// `recovery_step` and rewiring downstream pending steps that depended on it.
    pub fn replan_on_failure(
        plan: &mut ExecutionPlan,
        failed_step_id: &str,
        mut recovery_step: PlanStep,
    ) -> Result<(), CoreError> {
        let Some(pos) = plan.steps.iter().position(|s| s.id == failed_step_id) else {
            return Err(CoreError::not_found("plan_step", failed_step_id));
        };
        plan.steps[pos].status = PlanStepStatus::Failed;

        // Rewire pending steps that depended on `failed_step_id` to depend on `recovery_step`.
        let recovery_id = recovery_step.id.clone();
        if !recovery_step.dependencies.contains(&failed_step_id.to_string()) {
            // Recovery step runs after the failed attempt is recorded, without
            // blocking on its success (remove failed dep if present, keep others).
            recovery_step.dependencies.retain(|d| d != failed_step_id);
        }
        for step in &mut plan.steps {
            if step.status == PlanStepStatus::Pending {
                for dep in &mut step.dependencies {
                    if dep == failed_step_id {
                        *dep = recovery_id.clone();
                    }
                }
            }
        }
        plan.steps.insert(pos + 1, recovery_step);
        for (idx, step) in plan.steps.iter_mut().enumerate() {
            step.order = idx + 1;
        }
        Self::validate_dag(plan)
    }
}

/// Validates completion against `ExecutionPlan` steps, `CompletionCriterion`s,
/// and `AgentTaskState` (`EvidenceLedger`).
pub struct VerificationEngine;

impl VerificationEngine {
    /// Verify that a run has real evidence satisfying all plan steps and criteria.
    ///
    /// A non-empty model text response alone does NOT pass when plan steps are
    /// incomplete or required verification evidence is missing/failed.
    pub fn verify(
        plan: &ExecutionPlan,
        task_state: &AgentTaskState,
        criteria: &[CompletionCriterion],
    ) -> VerificationReport {
        let mut missing = Vec::new();

        for step in &plan.steps {
            if !step.status.is_successful() {
                missing.push(format!(
                    "step '{}' ({}) is {:?}, not completed",
                    step.id, step.title, step.status
                ));
            }
        }

        let successful_tools: HashSet<&str> = task_state
            .evidence
            .iter()
            .filter(|e| e.success)
            .map(|e| e.tool_name.as_str())
            .collect();

        for crit in criteria {
            if let Some(ref req_tool) = crit.required_evidence_tool {
                if !successful_tools.contains(req_tool.as_str()) {
                    missing.push(format!(
                        "criterion '{}' missing successful evidence from tool '{}'",
                        crit.id, req_tool
                    ));
                }
            } else if task_state.evidence.is_empty() && task_state.verifications.is_empty() {
                missing.push(format!(
                    "criterion '{}' has no recorded evidence in EvidenceLedger",
                    crit.id
                ));
            }
        }

        // If any verification tool ran and failed without a later successful run, block completion.
        let mut latest_verif_success: HashMap<&str, bool> = HashMap::new();
        for ev in &task_state.evidence {
            if matches!(
                ev.tool_name.as_str(),
                "run_tests" | "run_checks" | "inspect_result"
            ) {
                latest_verif_success.insert(ev.tool_name.as_str(), ev.success);
            }
        }
        for (tool, ok) in latest_verif_success {
            if !ok {
                missing.push(format!("latest verification '{}' failed", tool));
            }
        }

        let passed = missing.is_empty();
        let summary = if passed {
            "All plan steps and verification criteria satisfied".to_string()
        } else {
            format!("Verification blocked: {}", missing.join("; "))
        };
        VerificationReport {
            passed,
            missing_criteria: missing,
            summary,
        }
    }
}
