//! Agent Runtime domain models and execution primitives (Issue #22).
//!
//! Provides the core abstractions for autonomous agent execution:
//! serializable plans, dependency-tracked steps, stateful loops,
//! cancellation tokens, structured events, and evaluation metrics.

#![allow(missing_docs)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use crate::domain::model_provider::ModelMessage;
use crate::domain::tool_runtime::ToolRisk;
use serde_json::Value;

/// Status of an individual step in an execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatus {
    /// Step waiting for prerequisites or scheduled turn.
    Pending,
    /// Currently in execution.
    Running,
    /// Successfully finished with output.
    Completed,
    /// Failed execution with an error.
    Failed,
    /// Blocked by missing dependency, permission, or rejected proposal.
    Blocked,
    /// Awaiting interactive user approval (*Propose -> Approve*).
    AwaitingApproval,
    /// Skipped due to plan optimization or failed prerequisite.
    Skipped,
}

impl PlanStepStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Blocked | Self::Skipped
        )
    }

    pub fn is_successful(&self) -> bool {
        matches!(self, Self::Completed | Self::Skipped)
    }
}

/// An individual, executable step inside an `ExecutionPlan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    /// Unique identifier for the step (e.g., "step-1", "step-2").
    pub id: String,
    /// Step sequence index (1-based).
    pub order: usize,
    /// Human-readable explanation of what this step achieves.
    pub title: String,
    /// Agent role assigned to execute this step (e.g. "orchestrator", "coder", "researcher").
    pub agent_role: String,
    /// Tool name to invoke, if this step calls a tool.
    pub tool_name: Option<String>,
    /// Tool input arguments object.
    pub tool_args: Value,
    /// List of step IDs that must be completed before this step can run.
    pub dependencies: Vec<String>,
    /// Current execution status.
    pub status: PlanStepStatus,
    /// Result payload produced by the step.
    pub output: Option<Value>,
    /// Error message if step failed.
    pub error: Option<String>,
    /// Retry attempt counter.
    pub retry_count: usize,
    /// Whether this step requires explicit user approval before execution.
    pub requires_approval: bool,
    /// Set once a human explicitly approved this step. The tool policy gate
    /// consults it so an approved step is not re-gated on the next loop
    /// iteration, while a bulk approval of other steps cannot unlock it.
    #[serde(default)]
    pub policy_approved: bool,
    /// ISO timestamp when execution started.
    pub started_at: Option<String>,
    /// ISO timestamp when execution completed or failed.
    pub completed_at: Option<String>,
}

impl PlanStep {
    /// Create a new pending step.
    pub fn new(
        id: impl Into<String>,
        order: usize,
        title: impl Into<String>,
        agent_role: impl Into<String>,
        tool_name: Option<String>,
        tool_args: Value,
    ) -> Self {
        Self {
            id: id.into(),
            order,
            title: title.into(),
            agent_role: agent_role.into(),
            tool_name,
            tool_args,
            dependencies: Vec::new(),
            status: PlanStepStatus::Pending,
            output: None,
            error: None,
            retry_count: 0,
            requires_approval: false,
            policy_approved: false,
            started_at: None,
            completed_at: None,
        }
    }

    /// Mark step as running.
    pub fn mark_running(&mut self) {
        self.status = PlanStepStatus::Running;
        self.started_at = Some(Utc::now().to_rfc3339());
    }

    /// Mark step as successfully completed.
    pub fn mark_completed(&mut self, output: Value) {
        self.status = PlanStepStatus::Completed;
        self.output = Some(output);
        self.error = None;
        self.completed_at = Some(Utc::now().to_rfc3339());
    }

    /// Mark step as failed.
    pub fn mark_failed(&mut self, err: impl Into<String>) {
        self.status = PlanStepStatus::Failed;
        self.error = Some(err.into());
        self.completed_at = Some(Utc::now().to_rfc3339());
    }
}

/// A complete, serializable execution plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionPlan {
    /// Unique plan ID.
    pub id: String,
    /// High-level goal provided by user.
    pub goal: String,
    /// Context summary summarizing intent and constraints.
    pub context_summary: String,
    /// Ordered steps forming the plan DAG.
    pub steps: Vec<PlanStep>,
    /// Execution plan task state & evidence ledger for model-driven runs.
    #[serde(default)]
    pub task_state: Option<AgentTaskState>,
    /// Created timestamp in ISO 8601.
    pub created_at: String,
    /// Updated timestamp in ISO 8601.
    pub updated_at: String,
}

impl ExecutionPlan {
    /// Create a new plan with a given goal.
    pub fn new(id: impl Into<String>, goal: impl Into<String>) -> Self {
        let now = Utc::now().to_rfc3339();
        Self {
            id: id.into(),
            goal: goal.into(),
            context_summary: String::new(),
            steps: Vec::new(),
            task_state: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    /// Add a step to the plan.
    pub fn add_step(&mut self, step: PlanStep) {
        self.steps.push(step);
        self.updated_at = Utc::now().to_rfc3339();
    }

    /// Check if all steps in the plan are in a terminal state.
    pub fn is_all_terminal(&self) -> bool {
        self.steps.iter().all(|s| s.status.is_terminal())
    }

    /// Check if all steps completed successfully.
    pub fn is_successful(&self) -> bool {
        !self.steps.is_empty() && self.steps.iter().all(|s| s.status.is_successful())
    }

    /// Retrieve step by id.
    pub fn get_step(&self, id: &str) -> Option<&PlanStep> {
        self.steps.iter().find(|s| s.id == id)
    }

    /// Resolve a step reference to the canonical step id.
    ///
    /// The runtime addresses a step by its unique id (`step-1`), but a caller
    /// that only knows the plan preview knows its position (`1`). Both forms
    /// are accepted and the canonical id is always the one returned.
    pub fn resolve_step_id(&self, reference: &str) -> Option<&str> {
        if let Some(step) = self.steps.iter().find(|s| s.id == reference) {
            return Some(step.id.as_str());
        }
        let ordinal = reference.trim().parse::<usize>().ok()?;
        self.steps
            .iter()
            .find(|s| s.order == ordinal)
            .map(|s| s.id.as_str())
    }

    /// Retrieve mutable step by id.
    pub fn get_step_mut(&mut self, id: &str) -> Option<&mut PlanStep> {
        self.steps.iter_mut().find(|s| s.id == id)
    }

    /// Find all steps that are currently runnable (Pending, with all dependencies Completed).
    pub fn find_runnable_steps(&self) -> Vec<String> {
        let mut runnable = Vec::new();
        for step in &self.steps {
            if step.status != PlanStepStatus::Pending {
                continue;
            }

            let deps_satisfied = step.dependencies.iter().all(|dep_id| {
                self.steps
                    .iter()
                    .any(|s| s.id == *dep_id && s.status == PlanStepStatus::Completed)
            });

            if deps_satisfied {
                runnable.push(step.id.clone());
            }
        }
        runnable
    }
}

/// Overall execution status of an agent run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentExecutionStatus {
    /// Initial plan formulated.
    Planned,
    /// Loop is actively executing steps.
    Running,
    /// Paused for later resumption.
    Paused,
    /// Blocked awaiting interactive user approval.
    AwaitingApproval,
    /// Successfully finished all steps.
    Completed,
    /// Finished with unrecoverable failure.
    Failed,
    /// Stopped mid-flight via cancellation token.
    Cancelled,
    /// Interrupted unexpectedly (e.g. app restart) and not yet verified for resume.
    Interrupted,
    /// Interrupted cleanly with a valid checkpoint ready for safe resumption.
    Recoverable,
    /// External operation outcome is uncertain and requires reconciliation.
    NeedsReconciliation,
}

impl AgentExecutionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
            Self::Recoverable => "recoverable",
            Self::NeedsReconciliation => "needs_reconciliation",
        }
    }
}

/// Structured event types emitted during agent execution (telemetry for Control Center).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentEventType {
    RunStarted,
    PlanCreated,
    StepStarted,
    ToolInvoked,
    ToolResult,
    StepCompleted,
    StepFailed,
    AwaitingApproval,
    Resumed,
    Cancelled,
    RunCompleted,
    RunFailed,
}

impl AgentEventType {
    /// Stable snake_case name persisted in `agent_events.event_type`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RunStarted => "run_started",
            Self::PlanCreated => "plan_created",
            Self::StepStarted => "step_started",
            Self::ToolInvoked => "tool_invoked",
            Self::ToolResult => "tool_result",
            Self::StepCompleted => "step_completed",
            Self::StepFailed => "step_failed",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Resumed => "resumed",
            Self::Cancelled => "cancelled",
            Self::RunCompleted => "run_completed",
            Self::RunFailed => "run_failed",
        }
    }

    /// Rebuild an event type from its persisted name. Unknown names are
    /// rejected so a corrupted row cannot be silently misread.
    pub fn from_db(raw: &str) -> Option<Self> {
        Some(match raw {
            "run_started" => Self::RunStarted,
            "plan_created" => Self::PlanCreated,
            "step_started" => Self::StepStarted,
            "tool_invoked" => Self::ToolInvoked,
            "tool_result" => Self::ToolResult,
            "step_completed" => Self::StepCompleted,
            "step_failed" => Self::StepFailed,
            "awaiting_approval" => Self::AwaitingApproval,
            "resumed" => Self::Resumed,
            "cancelled" => Self::Cancelled,
            "run_completed" => Self::RunCompleted,
            "run_failed" => Self::RunFailed,
            _ => return None,
        })
    }
}

/// Structured telemetry event emitted by the `AgentLoop`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentExecutionEvent {
    pub id: String,
    pub run_id: String,
    pub event_type: AgentEventType,
    pub step_id: Option<String>,
    pub payload: Value,
    pub timestamp: String,
}

impl AgentExecutionEvent {
    pub fn new(
        run_id: impl Into<String>,
        event_type: AgentEventType,
        step_id: Option<String>,
        payload: Value,
    ) -> Self {
        Self {
            // A uuid keeps the id unique even when two events are emitted
            // within the same clock tick; the id is the `agent_events` key.
            id: format!("evt-{}", uuid::Uuid::new_v4()),
            run_id: run_id.into(),
            event_type,
            step_id,
            payload,
            // Fixed nanosecond precision keeps the timestamp sortable as text,
            // which is how the event trail is ordered in the database.
            timestamp: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true),
        }
    }
}

/// Persisted projection of an `AgentExecutionEvent`, as returned by the
/// event audit trail endpoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEventRecord {
    /// Event identifier (primary key of `agent_events`).
    pub id: String,
    /// Run the event belongs to.
    pub run_id: String,
    /// Conversation session the run was started from, when known.
    pub session_id: Option<String>,
    /// Agent role that produced the event.
    pub agent_role: Option<String>,
    /// Stable event type name.
    pub event_type: String,
    /// Step the event refers to, when the event is step scoped.
    pub step_id: Option<String>,
    /// Tool the event refers to, when the event is tool scoped.
    pub tool_name: Option<String>,
    /// Event payload.
    pub detail: Value,
    /// ISO timestamp of the event.
    pub created_at: String,
}

/// Stage of the `OBSERVE -> PLAN -> ACT -> VERIFY -> REPLAN` cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentCycleStage {
    Observe,
    Plan,
    Act,
    Verify,
    Replan,
    Completed,
    Blocked,
    Failed,
}

/// Pending human approval bound to an exact tool call and argument hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingToolApproval {
    pub tool_call_id: String,
    pub tool_name: String,
    pub args: Value,
    pub args_hash: String,
    pub risk: ToolRisk,
    pub reason: String,
    #[serde(default)]
    pub approved: bool,
}

/// Structured evidence entry derived from an actual tool execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceEntry {
    pub tool_call_id: String,
    pub tool_name: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub error_code: Option<String>,
    pub summary: String,
    pub timestamp: String,
}

/// Persistent execution state and evidence ledger for model-driven runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTaskState {
    pub objective: String,
    pub stage: AgentCycleStage,
    pub iteration: usize,
    pub total_tool_calls: usize,
    #[serde(default)]
    pub messages: Vec<ModelMessage>,
    #[serde(default)]
    pub pending_approvals: Vec<PendingToolApproval>,
    #[serde(default)]
    pub approved_fingerprints: Vec<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceEntry>,
    #[serde(default)]
    pub observations: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub verifications: Vec<String>,
    #[serde(default)]
    pub unverified: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
    pub termination_reason: Option<String>,
    pub final_answer: Option<String>,
    /// Idempotency & lifecycle records for tool calls.
    #[serde(default)]
    pub tool_records: Vec<ToolExecutionRecord>,
    /// Versioned execution checkpoint snapshot for safe resume.
    #[serde(default)]
    pub checkpoint: Option<ExecutionCheckpoint>,
}

/// Current supported version for [`ExecutionCheckpoint`].
pub const CHECKPOINT_VERSION: u32 = 1;

/// Lifecycle phase of a tool call for idempotency and reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecutionPhase {
    ApprovalRequested,
    ApprovalGranted,
    ExecutionStarted,
    ExecutionCompleted,
    ExecutionResultPersisted,
    Rejected,
    NeedsReconciliation,
}

/// Per-tool-call idempotency record bound to a stable `tool_call_id` and `args_hash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecutionRecord {
    pub tool_call_id: String,
    pub tool_name: String,
    pub args_hash: String,
    pub phase: ToolExecutionPhase,
    #[serde(default)]
    pub result_json: Option<String>,
    pub updated_at: String,
}

/// Versioned, integrity-checked snapshot for resuming a paused `AgentRun`.
///
/// Never stores API keys, tokens, or credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionCheckpoint {
    pub version: u32,
    pub run_id: String,
    pub session_id: Option<String>,
    pub bank_scope: Option<String>,
    pub status: AgentExecutionStatus,
    pub iteration: usize,
    pub provider_kind: Option<String>,
    pub model_id: Option<String>,
    pub system_prompt: Option<String>,
    pub timestamp: String,
    pub integrity_hash: String,
}

impl AgentTaskState {
    /// Initialize task state for a model-driven run.
    pub fn new(objective: impl Into<String>) -> Self {
        Self {
            objective: objective.into(),
            stage: AgentCycleStage::Observe,
            iteration: 0,
            total_tool_calls: 0,
            messages: Vec::new(),
            pending_approvals: Vec::new(),
            approved_fingerprints: Vec::new(),
            evidence: Vec::new(),
            observations: Vec::new(),
            actions: Vec::new(),
            verifications: Vec::new(),
            unverified: Vec::new(),
            errors: Vec::new(),
            termination_reason: None,
            final_answer: None,
            tool_records: Vec::new(),
            checkpoint: None,
        }
    }

    /// Format a traceable Evidence Ledger (`OBSERVATIONS / ACTIONS / VERIFICATION / UNVERIFIED`).
    pub fn format_evidence_ledger(&self) -> String {
        let mut out = format!("TASK: {}\n\nOBSERVATIONS:\n", self.objective);
        if self.observations.is_empty() {
            out.push_str("- (none)\n");
        } else {
            for item in &self.observations {
                out.push_str(&format!("- {item}\n"));
            }
        }
        out.push_str("\nACTIONS:\n");
        if self.actions.is_empty() {
            out.push_str("- (none)\n");
        } else {
            for item in &self.actions {
                out.push_str(&format!("- {item}\n"));
            }
        }
        out.push_str("\nVERIFICATION:\n");
        if self.verifications.is_empty() {
            out.push_str("- (none)\n");
        } else {
            for item in &self.verifications {
                out.push_str(&format!("- {item}\n"));
            }
        }
        if !self.unverified.is_empty() {
            out.push_str("\nUNVERIFIED:\n");
            for item in &self.unverified {
                out.push_str(&format!("- {item}\n"));
            }
        }
        out
    }
}

fn default_max_tool_calls() -> usize {
    20
}
fn default_total_deadline_ms() -> u64 {
    120_000
}
fn default_max_history_messages() -> usize {
    40
}
fn default_max_no_progress_repeats() -> usize {
    2
}
fn default_tool_output_max_tokens() -> usize {
    8_000
}
fn default_context_token_budget() -> usize {
    16_000
}

/// Runtime configuration for the `AgentLoop`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLoopConfig {
    /// Maximum iterations permitted before halting loop. Default: 10.
    pub max_iterations: usize,
    /// Timeout per step in milliseconds. Default: 30_000 (30s).
    pub timeout_per_step_ms: u64,
    /// Automatically retry recoverable tool errors. Default: true.
    pub auto_retry_errors: bool,
    /// Maximum retries per step. Default: 2.
    pub max_retries_per_step: usize,
    /// Enforce proposal gating for mutation tools. Default: true.
    pub require_approval_for_mutations: bool,
    /// Maximum tool calls across a model-driven run. Default: 20.
    #[serde(default = "default_max_tool_calls")]
    pub max_tool_calls: usize,
    /// Total wall-clock deadline for a model-driven run in ms. Default: 120_000.
    #[serde(default = "default_total_deadline_ms")]
    pub total_deadline_ms: u64,
    /// Maximum conversation messages retained in the model request. Default: 40.
    #[serde(default = "default_max_history_messages")]
    pub max_history_messages: usize,
    /// Optional token budget forwarded to the `ModelProvider`.
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Maximum repeated identical tool calls before halting as no-progress. Default: 2.
    #[serde(default = "default_max_no_progress_repeats")]
    pub max_no_progress_repeats: usize,
    /// Optional reasoning effort forwarded to `ModelRequest.reasoning_effort`.
    #[serde(default)]
    pub reasoning_effort: Option<crate::domain::ai::ReasoningEffort>,
    /// Optional sampling temperature forwarded to `ModelRequest.temperature`.
    #[serde(default)]
    pub temperature: Option<f32>,
    /// Optional thinking mode forwarded to `ModelRequest.thinking`.
    #[serde(default)]
    pub thinking: Option<crate::domain::ai::ThinkingMode>,
    /// Optional visibility profile restricting which tools are exposed to the model.
    #[serde(default)]
    pub tool_profile: Option<crate::domain::capability_registry::ToolProfile>,
    /// Token budget per tool output before truncation with explicit notice (0 = disabled).
    #[serde(default = "default_tool_output_max_tokens")]
    pub tool_output_max_tokens: usize,
    /// Layered token budget for `AgentLoop` message history compaction (`AE-06`).
    #[serde(default = "default_context_token_budget")]
    pub context_token_budget: usize,
}

impl Default for AgentLoopConfig {
    fn default() -> Self {
        Self {
            max_iterations: 10,
            timeout_per_step_ms: 30_000,
            auto_retry_errors: true,
            max_retries_per_step: 2,
            require_approval_for_mutations: true,
            max_tool_calls: default_max_tool_calls(),
            total_deadline_ms: default_total_deadline_ms(),
            max_history_messages: default_max_history_messages(),
            max_tokens: None,
            max_no_progress_repeats: default_max_no_progress_repeats(),
            reasoning_effort: None,
            temperature: None,
            thinking: None,
            tool_profile: None,
            tool_output_max_tokens: default_tool_output_max_tokens(),
            context_token_budget: default_context_token_budget(),
        }
    }
}

/// Thread-safe cancellation token used to stop an executing agent loop immediately.
#[derive(Debug, Clone, Default)]
pub struct CancellationHandle {
    cancelled: Arc<AtomicBool>,
}

impl CancellationHandle {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Signal cancellation to the running agent loop.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Check whether cancellation has been requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Access the underlying atomic bool.
    pub fn token(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancelled)
    }
}

/// Structured per-stage timing telemetry for an agent execution (milliseconds, no private content).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentExecutionMetrics {
    /// Time spent assembling ContextEngine layers (ms).
    pub context_build_time_ms: u64,
    /// Time spent querying NEXORA / MemoryPort (ms).
    pub memory_retrieval_time_ms: u64,
    /// Time spent resolving the active/session provider and credentials (ms).
    pub provider_resolve_time_ms: u64,
    /// Cumulative HTTP latency spent waiting for `ModelProvider::generate` (ms).
    pub provider_latency_ms: u64,
    /// Cumulative time spent executing tools via `ToolRuntimeService` (ms).
    pub tool_execution_time_ms: u64,
    /// Time spent persisting run state and chat messages to SQLite (ms).
    pub persistence_time_ms: u64,
    /// Time to first streamed token (ms), `None` when using non-streaming `ModelProvider::generate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_to_first_token_ms: Option<u64>,
    /// Elapsed time until the first assistant response arrived from the model (ms).
    pub time_to_first_response_ms: u64,
    /// Total end-to-end execution duration (ms).
    pub total_execution_time_ms: u64,
}

/// High-level summary returned upon completion of an agent run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentExecutionSummary {
    pub run_id: String,
    pub status: AgentExecutionStatus,
    pub goal: String,
    pub completed_steps: usize,
    pub total_steps: usize,
    pub final_result: Option<Value>,
    pub error: Option<String>,
    pub events_count: usize,
    /// Pending tool approvals awaiting operator decision when `status == AwaitingApproval`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_approvals: Vec<PendingToolApproval>,
    /// Structured per-stage latency telemetry (when captured).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<AgentExecutionMetrics>,
}
