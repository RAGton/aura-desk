//! Agent Runtime application orchestrator, execution loop and persistence (Issue #22).
//!
//! Independent of Tauri and UI frameworks: runs headless across desktop shell,
//! background automations, CLI, and MCP server.

#![allow(missing_docs)]

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use rusqlite::params;
use serde_json::{json, Value};

use sha2::{Digest, Sha256};

use crate::application::agents::AgentPlanStep;
use crate::application::capability_registry::{
    CapabilityRegistry, CapabilityRegistryService, CapabilityVisibilityResolver, ToolPolicyService,
};
use crate::application::context_engine::{estimate_tokens, ContextEngineService};
use crate::application::memories::LocalMemoryService;
use crate::application::planner::{Planner, VerificationEngine};
use crate::application::settings::SettingsService;
use crate::application::tool_runtime::ToolRuntimeService;
use crate::capabilities::{dispatch_capability, find_capability};
use crate::domain::agent_runtime::{
    AgentCycleStage, AgentEventRecord, AgentEventType, AgentExecutionEvent, AgentExecutionMetrics,
    AgentExecutionStatus, AgentExecutionSummary, AgentLoopConfig, AgentTaskState,
    CancellationHandle, EvidenceEntry, ExecutionCheckpoint, ExecutionPlan, PendingToolApproval,
    PlanStep, PlanStepStatus, ToolExecutionPhase, ToolExecutionRecord, CHECKPOINT_VERSION,
};
use crate::domain::capability_registry::ToolExecutionDecision;
use crate::domain::memory_port::{MemoryPort, MemoryQuery};
use crate::domain::model_provider::{
    ModelErrorKind, ModelMessage, ModelProvider, ModelRequest, ModelRole, ModelStreamEvent,
    ModelToolSpec,
};
use crate::domain::settings_key::SettingsKey;
use crate::domain::tool_runtime::{
    ToolConcurrencyPolicy, ToolExecutionContext, ToolInput, ToolOutputTruncator, ToolResult,
    TruncationStrategy, ERR_APPROVAL_REQUIRED,
};
use crate::infrastructure::db::Db;
use crate::CoreError;

/// Prefix of the error message produced when a tool call exceeds its
/// deadline. The loop uses it to tell a timeout apart from a tool failure.
const STEP_TIMEOUT_PREFIX: &str = "agent_step_timeout";

/// Trait abstracting tool dispatch for the agent loop.
/// Enables mock testing without I/O or full registry integration in production.
pub trait AgentToolExecutor {
    fn execute(&mut self, tool_name: &str, args: Value) -> Result<Value, CoreError>;

    /// Resolve the effective decision for `tool_name` before it runs.
    ///
    /// The loop consults this for every tool call so a denied tool is never
    /// dispatched and an approval-gated tool waits for a human decision.
    fn preflight(&mut self, _tool_name: &str) -> Result<ToolExecutionDecision, CoreError> {
        Ok(ToolExecutionDecision::Allow)
    }

    /// Execute a tool under a deadline.
    ///
    /// `budget_ms` is the time the agent loop allows for the step. An
    /// implementation that owns the resources of its handler should run the
    /// call on a worker thread so a hung tool cannot hang the whole run; the
    /// default runs the call inline and therefore cannot interrupt it.
    fn execute_with_deadline(
        &mut self,
        tool_name: &str,
        args: Value,
        budget_ms: u64,
    ) -> Result<Value, CoreError> {
        let _ = budget_ms;
        self.execute(tool_name, args)
    }
}

/// Simple closure-based or map-based mock executor for testing.
///
/// The handler sits behind a shared mutex so the deadline-aware path can run
/// it on a worker thread. A call that is still running when its deadline
/// expires is abandoned and the executor reports the tool as busy instead of
/// blocking the next step.
pub struct MockToolExecutor<F>
where
    F: FnMut(&str, Value) -> Result<Value, CoreError>,
{
    handler: Arc<Mutex<F>>,
}

impl<F> MockToolExecutor<F>
where
    F: FnMut(&str, Value) -> Result<Value, CoreError>,
{
    pub fn new(handler: F) -> Self {
        Self {
            handler: Arc::new(Mutex::new(handler)),
        }
    }
}

impl<F> AgentToolExecutor for MockToolExecutor<F>
where
    F: FnMut(&str, Value) -> Result<Value, CoreError> + Send + 'static,
{
    fn execute(&mut self, tool_name: &str, args: Value) -> Result<Value, CoreError> {
        let mut handler = self
            .handler
            .try_lock()
            .map_err(|e| mock_lock_error(tool_name, &e))?;
        (handler)(tool_name, args)
    }

    fn execute_with_deadline(
        &mut self,
        tool_name: &str,
        args: Value,
        budget_ms: u64,
    ) -> Result<Value, CoreError> {
        let handler = Arc::clone(&self.handler);
        let tool = tool_name.to_string();
        let (tx, rx) = std::sync::mpsc::channel();

        // The worker is detached on purpose: a handler that never returns
        // must not keep the agent run waiting for it.
        std::thread::spawn(move || {
            let outcome = match handler.try_lock() {
                Ok(mut handler) => handler(&tool, args),
                Err(e) => Err(mock_lock_error(&tool, &e)),
            };
            let _ = tx.send(outcome);
        });

        match rx.recv_timeout(Duration::from_millis(budget_ms)) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(CoreError::internal(format!(
                "{STEP_TIMEOUT_PREFIX}: {tool_name}"
            ))),
        }
    }
}

/// Map a lock failure of the mock handler to an error the loop can report.
fn mock_lock_error<T>(tool_name: &str, err: &std::sync::TryLockError<T>) -> CoreError {
    match err {
        std::sync::TryLockError::Poisoned(_) => {
            CoreError::internal(format!("agent_executor_poisoned: {tool_name}"))
        }
        std::sync::TryLockError::WouldBlock => {
            CoreError::internal(format!("agent_executor_busy: {tool_name}"))
        }
    }
}

/// Active execution entry tracked for cancellation and child-process cleanup.
#[derive(Clone)]
struct ActiveRunEntry {
    cancellation: CancellationHandle,
    #[allow(dead_code)]
    session_id: Option<String>,
    tool_runtime: Option<Arc<ToolRuntimeService>>,
}

/// Runs that are currently executing, so a run blocked in another thread can
/// still be cancelled from the UI.
static ACTIVE_RUNS: OnceLock<Mutex<HashMap<String, ActiveRunEntry>>> = OnceLock::new();

fn active_runs() -> &'static Mutex<HashMap<String, ActiveRunEntry>> {
    ACTIVE_RUNS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Register a running agent loop so it can be cancelled from another thread.
pub fn register_active_run(run_id: &str, handle: CancellationHandle) {
    if let Ok(mut runs) = active_runs().lock() {
        runs.insert(
            run_id.to_string(),
            ActiveRunEntry {
                cancellation: handle,
                session_id: None,
                tool_runtime: None,
            },
        );
    }
}

/// Register a running agent loop with its session and `ToolRuntimeService`
/// so cancellation also terminates spawned child processes.
pub fn register_active_run_with_runtime(
    run_id: &str,
    handle: CancellationHandle,
    session_id: Option<String>,
    tool_runtime: Option<Arc<ToolRuntimeService>>,
) {
    if let Ok(mut runs) = active_runs().lock() {
        runs.insert(
            run_id.to_string(),
            ActiveRunEntry {
                cancellation: handle,
                session_id,
                tool_runtime,
            },
        );
    }
}

/// Returns whether `run_id` is currently active in memory.
pub fn is_run_active(run_id: &str) -> bool {
    active_runs()
        .lock()
        .map(|runs| runs.contains_key(run_id))
        .unwrap_or(false)
}

/// Forget a finished agent run.
pub fn unregister_active_run(run_id: &str) {
    if let Ok(mut runs) = active_runs().lock() {
        runs.remove(run_id);
    }
}

/// Signal cancellation to a run that is currently executing and terminate any
/// managed child processes associated with its `ToolRuntimeService`.
/// Returns whether a running loop was found for that id.
pub fn cancel_active_run(run_id: &str) -> bool {
    let entry = active_runs()
        .lock()
        .ok()
        .and_then(|runs| runs.get(run_id).cloned());
    if let Some(entry) = entry {
        entry.cancellation.cancel();
        if let Some(rt) = entry.tool_runtime {
            rt.terminate_all_processes();
        }
        return true;
    }
    false
}

/// Production tool executor backed by the Unified `CapabilityRegistry` (Issue #25).
pub struct RegistryToolExecutor<'a> {
    registry: &'a mut CapabilityRegistry,
    db: Option<&'a Db>,
    shared_db: Option<Arc<Db>>,
}

impl<'a> RegistryToolExecutor<'a> {
    pub fn new(registry: &'a mut CapabilityRegistry) -> Self {
        Self {
            registry,
            db: None,
            shared_db: None,
        }
    }

    pub fn with_db(registry: &'a mut CapabilityRegistry, db: &'a Db) -> Self {
        Self {
            registry,
            db: Some(db),
            shared_db: None,
        }
    }

    /// Variant that owns a shared handle to the database.
    ///
    /// The deadline-aware path needs a database handle that outlives the
    /// borrow of the caller, because the tool call runs on a worker thread.
    pub fn with_shared_db(registry: &'a mut CapabilityRegistry, db: Arc<Db>) -> Self {
        Self {
            registry,
            db: None,
            shared_db: Some(db),
        }
    }

    /// Tightest deadline that applies to a tool: the loop budget and the
    /// capability timeout, whichever is smaller.
    fn effective_deadline_ms(&self, tool_name: &str, budget_ms: u64) -> u64 {
        match self.registry.find(tool_name) {
            Some(capability) if capability.timeout_ms > 0 && capability.timeout_ms < budget_ms => {
                capability.timeout_ms
            }
            _ => budget_ms,
        }
    }
}

fn map_tool_to_native_capability(tool_name: &str) -> &str {
    match tool_name {
        "tasks.list" => "list_tasks",
        "tasks.today_overview" => "today_overview",
        "kanban.board" => "get_kanban_board",
        "pomodoro.status" => "pomodoro_status",
        "reminders.list" => "list_reminders",
        "projects.list" => "list_projects",
        "plan.today" => "get_today_plan",
        "proposals.list_pending" => "list_pending_proposals",
        other => other,
    }
}

/// Dispatch an agent tool call against the database.
///
/// The agent tool names are mapped onto the native capability
/// implementations; the remaining names are handled by the services that own
/// them.
fn dispatch_agent_tool(db: &Db, tool_name: &str, input: Value) -> Result<Value, CoreError> {
    let mapped = map_tool_to_native_capability(tool_name);
    if find_capability(mapped).is_some() {
        return dispatch_capability(db, mapped, input);
    }

    match tool_name {
        "memory.hindsight_recall" | "hindsight_recall" => {
            let query = input
                .get("query")
                .or_else(|| input.get("goal"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let limit = input.get("limit").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
            let items = LocalMemoryService::new(db).recall(None, query, limit)?;
            Ok(json!({
                "source": "local_memories",
                "count": items.len(),
                "items": items
            }))
        }
        "context.compress_session" | "context_compress_session" => {
            let session_id = input.get("sessionId").and_then(|v| v.as_str());
            let inspection = ContextEngineService::new(db).inspect_session(session_id)?;
            Ok(serde_json::to_value(&inspection)
                .map_err(|e| CoreError::internal(format!("serialize context: {e}")))?)
        }
        "research.knowledge_query" | "lightrag_query" => {
            let folders = SettingsService::new(db)
                .get(SettingsKey::RaglightFolders)
                .ok()
                .flatten()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default();
            let query = input
                .get("query")
                .or_else(|| input.get("goal"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let local_hits = LocalMemoryService::new(db).recall(None, query, 5)?;
            Ok(json!({
                "source": "offline_index_context",
                "configuredFolders": folders,
                "localMemories": local_hits
            }))
        }
        _ => Err(CoreError::validation(
            "capability",
            format!("tool '{tool_name}' requires an active external runtime or desktop bridge"),
        )),
    }
}

impl<'a> AgentToolExecutor for RegistryToolExecutor<'a> {
    fn execute(&mut self, tool_name: &str, args: Value) -> Result<Value, CoreError> {
        // The handle is read field by field so the borrow stays disjoint
        // from the registry, which is mutated while the tool runs.
        let db_opt = self.db.or(self.shared_db.as_deref());
        let res = self.registry.execute_isolated(tool_name, args, |input| {
            let Some(db) = db_opt else {
                return Ok(json!({ "dispatched": tool_name }));
            };

            dispatch_agent_tool(db, tool_name, input)
        });

        if res.success {
            Ok(res.output)
        } else {
            Err(CoreError::internal(
                res.error.unwrap_or_else(|| "tool execution failed".into()),
            ))
        }
    }

    /// Resolve the effective decision from the persisted operator policy and
    /// the capability registration metadata.
    fn preflight(&mut self, tool_name: &str) -> Result<ToolExecutionDecision, CoreError> {
        let capability = self.registry.find(tool_name).cloned();
        let Some(db) = self.db.or(self.shared_db.as_deref()) else {
            return Ok(
                crate::application::capability_registry::decide_tool_execution(
                    None,
                    capability.as_ref(),
                ),
            );
        };
        ToolPolicyService::new(db).resolve_decision(tool_name, capability.as_ref())
    }

    /// Run the tool call on a worker thread so a hung tool cannot hang the
    /// agent run.
    fn execute_with_deadline(
        &mut self,
        tool_name: &str,
        args: Value,
        budget_ms: u64,
    ) -> Result<Value, CoreError> {
        let deadline_ms = self.effective_deadline_ms(tool_name, budget_ms);
        let Some(shared_db) = self.shared_db.clone() else {
            // Without an owned database handle the call cannot move to a
            // worker thread, so the deadline is enforced after the fact.
            let start = Instant::now();
            let outcome = self.execute(tool_name, args);
            let elapsed_ms = start.elapsed().as_millis() as u64;
            if elapsed_ms > deadline_ms {
                return Err(CoreError::internal(format!(
                    "{STEP_TIMEOUT_PREFIX}: {tool_name}"
                )));
            }
            return outcome;
        };

        let tool = tool_name.to_string();
        let worker_tool = tool.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let outcome = dispatch_agent_tool(&shared_db, &worker_tool, args);
            let _ = tx.send(outcome);
        });

        let start = Instant::now();
        let outcome = match rx.recv_timeout(Duration::from_millis(deadline_ms)) {
            Ok(outcome) => outcome,
            Err(_) => {
                // The worker is detached: it may still be running, but the
                // run must not wait for it.
                let err = CoreError::internal(format!("{STEP_TIMEOUT_PREFIX}: {tool}"));
                self.registry.record_execution(
                    tool_name,
                    false,
                    start.elapsed().as_millis() as u64,
                    Some(err.to_string()),
                );
                return Err(err);
            }
        };

        let latency_ms = start.elapsed().as_millis() as u64;
        match &outcome {
            Ok(_) => self
                .registry
                .record_execution(tool_name, true, latency_ms, None),
            Err(e) => {
                self.registry
                    .record_execution(tool_name, false, latency_ms, Some(e.to_string()))
            }
        }
        outcome
    }
}

/// Stateful agent loop coordinating planning, tool invocation, error recovery,
/// event emission, and cancellation.
pub struct AgentLoop {
    pub run_id: String,
    pub session_id: Option<String>,
    pub agent_role: String,
    pub plan: ExecutionPlan,
    pub status: AgentExecutionStatus,
    pub config: AgentLoopConfig,
    pub events: Vec<AgentExecutionEvent>,
    pub tool_calls: Vec<Value>,
    /// Fingerprint of every tool call already executed in this run.
    ///
    /// A model that keeps re-issuing the exact same call is the classic
    /// agent loop: the run burns its budget without making progress. The
    /// fingerprint (`tool` + canonical `args`) makes the check idempotent —
    /// the same side effect is never executed twice.
    seen_tool_calls: HashSet<String>,
    cancellation: CancellationHandle,
    /// Structured per-stage timing telemetry populated during `run_with_model`.
    pub metrics: Option<AgentExecutionMetrics>,
    event_sink: Option<Arc<dyn Fn(&AgentExecutionEvent) + Send + Sync>>,
    stream_sink: Option<Arc<dyn Fn(ModelStreamEvent) + Send + Sync>>,
}

impl AgentLoop {
    /// Create an agent loop with a prepared execution plan.
    pub fn new(
        run_id: impl Into<String>,
        session_id: Option<String>,
        agent_role: impl Into<String>,
        plan: ExecutionPlan,
        config: AgentLoopConfig,
    ) -> Self {
        let id_str = run_id.into();
        let role_str = agent_role.into();
        let mut events = Vec::new();

        events.push(AgentExecutionEvent::new(
            &id_str,
            AgentEventType::RunStarted,
            None,
            json!({ "goal": plan.goal, "role": role_str, "stepCount": plan.steps.len() }),
        ));

        Self {
            run_id: id_str,
            session_id,
            agent_role: role_str,
            plan,
            status: AgentExecutionStatus::Planned,
            config,
            events,
            tool_calls: Vec::new(),
            seen_tool_calls: HashSet::new(),
            cancellation: CancellationHandle::new(),
            metrics: None,
            event_sink: None,
            stream_sink: None,
        }
    }

    /// Register a real-time progress sink invoked whenever an [`AgentExecutionEvent`] is emitted.
    pub fn set_event_sink(&mut self, sink: Arc<dyn Fn(&AgentExecutionEvent) + Send + Sync>) {
        self.event_sink = Some(sink);
    }

    /// Register a real-time stream sink invoked for incremental model chunks (`auradesk://agent-stream`).
    pub fn set_stream_sink(&mut self, sink: Arc<dyn Fn(ModelStreamEvent) + Send + Sync>) {
        self.stream_sink = Some(sink);
    }

    fn push_event(&mut self, event: AgentExecutionEvent) {
        if let Some(ref sink) = self.event_sink {
            sink(&event);
        }
        self.events.push(event);
    }

    /// Retrieve a cancellation handle to stop the execution loop from another thread.
    pub fn cancel_handle(&self) -> CancellationHandle {
        self.cancellation.clone()
    }

    /// Check if cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    /// Signal cancellation directly.
    pub fn cancel(&mut self) {
        self.cancellation.cancel();
        self.status = AgentExecutionStatus::Cancelled;
        self.events.push(AgentExecutionEvent::new(
            &self.run_id,
            AgentEventType::Cancelled,
            None,
            json!({ "reason": "user_cancelled" }),
        ));
    }

    /// Pause execution cleanly for later resumption.
    pub fn pause(&mut self) {
        if self.status == AgentExecutionStatus::Running
            || self.status == AgentExecutionStatus::Planned
        {
            self.status = AgentExecutionStatus::Paused;
        }
    }

    /// Resume a paused or approval-gated run.
    pub fn resume(&mut self) {
        if self.status == AgentExecutionStatus::Paused
            || self.status == AgentExecutionStatus::AwaitingApproval
        {
            self.status = AgentExecutionStatus::Running;
            self.events.push(AgentExecutionEvent::new(
                &self.run_id,
                AgentEventType::Resumed,
                None,
                json!({}),
            ));
        }
    }

    /// Approve any gated steps waiting on user confirmation so resumption can proceed.
    pub fn approve_pending_steps(&mut self) {
        for step in &mut self.plan.steps {
            if step.status == PlanStepStatus::AwaitingApproval
                || (step.status == PlanStepStatus::Pending && step.requires_approval)
            {
                step.requires_approval = false;
                step.status = PlanStepStatus::Pending;
            }
        }
    }

    /// Execute a single step iteration of the agent loop.
    ///
    /// Returns `Ok(true)` if more work remains, or `Ok(false)` if the loop completed,
    /// paused, awaited approval, or was cancelled.
    pub fn step<E: AgentToolExecutor>(&mut self, executor: &mut E) -> Result<bool, CoreError> {
        // 1. Check cancellation token
        if self.is_cancelled() {
            self.status = AgentExecutionStatus::Cancelled;
            self.events.push(AgentExecutionEvent::new(
                &self.run_id,
                AgentEventType::Cancelled,
                None,
                json!({ "reason": "token_cancelled" }),
            ));
            return Ok(false);
        }

        self.status = AgentExecutionStatus::Running;

        // 2. Discover runnable steps whose dependencies have all completed
        let runnable_step_ids = self.plan.find_runnable_steps();

        // If no steps can run right now:
        if runnable_step_ids.is_empty() {
            if self.plan.is_all_terminal() {
                if self.plan.is_successful() {
                    self.status = AgentExecutionStatus::Completed;
                    self.events.push(AgentExecutionEvent::new(
                        &self.run_id,
                        AgentEventType::RunCompleted,
                        None,
                        json!({ "completedSteps": self.plan.steps.len() }),
                    ));
                } else {
                    self.status = AgentExecutionStatus::Failed;
                    self.events.push(AgentExecutionEvent::new(
                        &self.run_id,
                        AgentEventType::RunFailed,
                        None,
                        json!({ "reason": "one_or_more_steps_failed" }),
                    ));
                }
                return Ok(false);
            }

            // Steps remain but none are runnable -> dependency deadlock
            self.status = AgentExecutionStatus::Failed;
            self.events.push(AgentExecutionEvent::new(
                &self.run_id,
                AgentEventType::RunFailed,
                None,
                json!({ "reason": "dependency_deadlock_unreachable_prerequisites" }),
            ));
            return Ok(false);
        }

        // 3. Execute runnable steps
        for step_id in runnable_step_ids {
            // Check cancellation between steps
            if self.is_cancelled() {
                self.status = AgentExecutionStatus::Cancelled;
                return Ok(false);
            }

            let (tool_name, tool_args, requires_approval, policy_approved, title, order) =
                match self.plan.get_step(&step_id) {
                    Some(step) => (
                        step.tool_name.clone(),
                        step.tool_args.clone(),
                        step.requires_approval,
                        step.policy_approved,
                        step.title.clone(),
                        step.order,
                    ),
                    None => continue,
                };

            // Gate step if it requires user approval
            if requires_approval {
                if let Some(s) = self.plan.get_step_mut(&step_id) {
                    s.status = PlanStepStatus::AwaitingApproval;
                }
                self.status = AgentExecutionStatus::AwaitingApproval;
                self.events.push(AgentExecutionEvent::new(
                    &self.run_id,
                    AgentEventType::AwaitingApproval,
                    Some(step_id.clone()),
                    json!({
                        "stepTitle": title,
                        "tool": tool_name,
                        "args": tool_args
                    }),
                ));
                return Ok(false);
            }

            // The persisted tool policy is consulted before the tool runs: a
            // denied tool never reaches its handler and a gated tool waits
            // for an explicit human decision on this step.
            if let Some(tool) = tool_name.clone() {
                match executor.preflight(&tool)? {
                    ToolExecutionDecision::Deny => {
                        self.fail_step(
                            &step_id,
                            &format!("agent_policy_denied: {tool}"),
                            "policy_denied",
                        );
                        continue;
                    }
                    ToolExecutionDecision::RequireApproval if !policy_approved => {
                        if let Some(s) = self.plan.get_step_mut(&step_id) {
                            s.requires_approval = true;
                            s.status = PlanStepStatus::AwaitingApproval;
                        }
                        self.status = AgentExecutionStatus::AwaitingApproval;
                        self.events.push(AgentExecutionEvent::new(
                            &self.run_id,
                            AgentEventType::AwaitingApproval,
                            Some(step_id.clone()),
                            json!({
                                "stepTitle": title,
                                "tool": tool,
                                "args": tool_args,
                                "reason": "tool_policy_requires_approval"
                            }),
                        ));
                        return Ok(false);
                    }
                    ToolExecutionDecision::Allow | ToolExecutionDecision::RequireApproval => {}
                }
            }

            if let Some(s) = self.plan.get_step_mut(&step_id) {
                s.mark_running();
            }
            self.events.push(AgentExecutionEvent::new(
                &self.run_id,
                AgentEventType::StepStarted,
                Some(step_id.clone()),
                json!({ "title": title, "order": order }),
            ));

            if let Some(tool) = tool_name {
                let tool_str = tool.clone();
                let args_val = tool_args.clone();

                // Anti-loop guard: an identical call (same tool, same
                // arguments) is never executed twice in the same run. The
                // step is failed as a duplicate instead of repeating a side
                // effect that already happened. Only successful calls are
                // fingerprinted, so a failing tool can still be retried.
                let fingerprint = format!(
                    "{tool_str}|{}",
                    serde_json::to_string(&args_val).unwrap_or_default()
                );
                if self.seen_tool_calls.contains(&fingerprint) {
                    self.fail_step(
                        &step_id,
                        &format!("duplicate_tool_call: {tool_str}"),
                        "duplicate_tool_call",
                    );
                    continue;
                }

                self.events.push(AgentExecutionEvent::new(
                    &self.run_id,
                    AgentEventType::ToolInvoked,
                    Some(step_id.clone()),
                    json!({ "tool": tool_str, "args": args_val }),
                ));

                let outcome = executor.execute_with_deadline(
                    &tool_str,
                    args_val.clone(),
                    self.config.timeout_per_step_ms,
                );

                self.tool_calls.push(json!({
                    "stepId": step_id,
                    "tool": tool_str,
                    "args": args_val,
                    "success": outcome.is_ok(),
                    "timestamp": Utc::now().to_rfc3339()
                }));

                match outcome {
                    Ok(val) => {
                        // The call really happened: from now on an identical
                        // call in this run is refused as a duplicate.
                        self.seen_tool_calls.insert(fingerprint);
                        self.events.push(AgentExecutionEvent::new(
                            &self.run_id,
                            AgentEventType::ToolResult,
                            Some(step_id.clone()),
                            json!({ "tool": tool_str, "success": true, "output": val }),
                        ));

                        if let Some(s) = self.plan.get_step_mut(&step_id) {
                            s.mark_completed(val);
                            self.events.push(AgentExecutionEvent::new(
                                &self.run_id,
                                AgentEventType::StepCompleted,
                                Some(step_id.clone()),
                                json!({ "stepId": step_id }),
                            ));
                        }
                    }
                    Err(e) => {
                        let err_msg = e.to_string();
                        let timed_out = err_msg.contains(STEP_TIMEOUT_PREFIX);

                        self.events.push(AgentExecutionEvent::new(
                            &self.run_id,
                            AgentEventType::ToolResult,
                            Some(step_id.clone()),
                            json!({ "tool": tool_str, "success": false, "error": err_msg }),
                        ));

                        // The audit trail always shows why the step did not
                        // finish: a timeout is recorded as a failed attempt
                        // with its own reason.
                        //
                        // A timeout is never retried: the worker that ran the
                        // tool is detached and may still be running, so a
                        // retry could execute the tool a second time and
                        // duplicate its effect.
                        let will_retry = !timed_out
                            && self.config.auto_retry_errors
                            && self
                                .plan
                                .get_step(&step_id)
                                .map(|s| s.retry_count < self.config.max_retries_per_step)
                                .unwrap_or(false);

                        if timed_out {
                            self.events.push(AgentExecutionEvent::new(
                                &self.run_id,
                                AgentEventType::StepFailed,
                                Some(step_id.clone()),
                                json!({
                                    "stepId": step_id,
                                    "error": err_msg,
                                    "reason": "timeout",
                                    "timeoutMs": self.config.timeout_per_step_ms
                                }),
                            ));
                        } else if !will_retry {
                            self.events.push(AgentExecutionEvent::new(
                                &self.run_id,
                                AgentEventType::StepFailed,
                                Some(step_id.clone()),
                                json!({ "stepId": step_id, "error": err_msg }),
                            ));
                        }

                        if let Some(s) = self.plan.get_step_mut(&step_id) {
                            if will_retry {
                                s.retry_count += 1;
                                s.status = PlanStepStatus::Pending; // Retry on next loop iteration
                            } else {
                                s.mark_failed(err_msg.clone());
                            }
                        }
                    }
                }
            } else {
                // Synthesis or internal reasoning step without external tool
                if let Some(s) = self.plan.get_step_mut(&step_id) {
                    s.mark_completed(json!({ "synthesized": true }));
                    self.events.push(AgentExecutionEvent::new(
                        &self.run_id,
                        AgentEventType::StepCompleted,
                        Some(step_id.clone()),
                        json!({ "stepId": step_id, "mode": "reasoning" }),
                    ));
                }
            }
        }

        // Check if all terminal after this step
        if self.plan.is_all_terminal() {
            if self.plan.is_successful() {
                self.status = AgentExecutionStatus::Completed;
                self.events.push(AgentExecutionEvent::new(
                    &self.run_id,
                    AgentEventType::RunCompleted,
                    None,
                    json!({ "completedSteps": self.plan.steps.len() }),
                ));
            } else {
                self.status = AgentExecutionStatus::Failed;
                self.events.push(AgentExecutionEvent::new(
                    &self.run_id,
                    AgentEventType::RunFailed,
                    None,
                    json!({ "reason": "step_failure" }),
                ));
            }
            return Ok(false);
        }

        Ok(true)
    }

    /// Fail a step permanently and report it in the event stream.
    ///
    /// Used for decisions that cannot change while the run is going, such as
    /// a tool the operator denied: retrying would only produce the same
    /// refusal.
    fn fail_step(&mut self, step_id: &str, reason: &str, reason_code: &str) {
        if let Some(s) = self.plan.get_step_mut(step_id) {
            s.mark_failed(reason.to_string());
        }
        self.events.push(AgentExecutionEvent::new(
            &self.run_id,
            AgentEventType::StepFailed,
            Some(step_id.to_string()),
            json!({ "stepId": step_id, "error": reason, "reason": reason_code }),
        ));
    }

    /// Approve or reject a single gated step.
    ///
    /// Approval unlocks exactly this step: the tool policy gate consults
    /// `policy_approved`, so approving one step can never release the other
    /// gated steps of the same run. A rejection fails the step and the run.
    pub fn approve_step(&mut self, step_id: &str, approve: bool) -> Result<(), CoreError> {
        // The step can be addressed by its canonical id (`step-1`) or by its
        // position in the plan preview (`1`): both resolve to the same step.
        let resolved_id = self
            .plan
            .resolve_step_id(step_id)
            .ok_or_else(|| CoreError::not_found("agent_step", step_id))?
            .to_string();
        let step_id = resolved_id.as_str();

        let step = self
            .plan
            .get_step(step_id)
            .ok_or_else(|| CoreError::not_found("agent_step", step_id))?;
        if step.status.is_terminal() {
            return Err(CoreError::validation(
                "agent_step",
                format!("step already finished: {step_id}"),
            ));
        }

        if !approve {
            let reason = format!("agent_step_rejected: {step_id}");
            self.fail_step(step_id, &reason, "rejected_by_user");
            self.status = AgentExecutionStatus::Failed;
            self.events.push(AgentExecutionEvent::new(
                &self.run_id,
                AgentEventType::RunFailed,
                None,
                json!({ "reason": "step_rejected", "stepId": step_id }),
            ));
            return Ok(());
        }

        if let Some(s) = self.plan.get_step_mut(step_id) {
            s.policy_approved = true;
            s.requires_approval = false;
            s.status = PlanStepStatus::Pending;
        }
        self.events.push(AgentExecutionEvent::new(
            &self.run_id,
            AgentEventType::Resumed,
            Some(step_id.to_string()),
            json!({ "stepId": step_id, "reason": "approved_by_user" }),
        ));
        Ok(())
    }

    /// Snapshot of the current run state.
    pub fn summary(&self) -> AgentExecutionSummary {
        let completed_count = self
            .plan
            .steps
            .iter()
            .filter(|s| s.status == PlanStepStatus::Completed)
            .count();

        let final_result = self
            .plan
            .steps
            .last()
            .and_then(|s| s.output.clone())
            .or_else(|| {
                self.plan
                    .task_state
                    .as_ref()
                    .and_then(|ts| ts.final_answer.as_ref().map(|a| json!(a)))
            });
        let error = self
            .plan
            .steps
            .iter()
            .find_map(|s| s.error.clone())
            .or_else(|| {
                if self.status == AgentExecutionStatus::Failed {
                    self.plan.task_state.as_ref().and_then(|ts| {
                        ts.errors
                            .last()
                            .cloned()
                            .or_else(|| ts.termination_reason.clone())
                    })
                } else {
                    None
                }
            });

        let pending_approvals = self
            .plan
            .task_state
            .as_ref()
            .map(|ts| {
                ts.pending_approvals
                    .iter()
                    .filter(|p| !p.approved)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        AgentExecutionSummary {
            run_id: self.run_id.clone(),
            status: self.status,
            goal: self.plan.goal.clone(),
            completed_steps: completed_count,
            total_steps: self.plan.steps.len(),
            final_result,
            error,
            events_count: self.events.len(),
            pending_approvals,
            metrics: self.metrics.clone(),
        }
    }

    /// Run loop continuously until completion, pause, approval gate, or cancellation.
    pub fn run<E: AgentToolExecutor>(
        &mut self,
        executor: &mut E,
    ) -> Result<AgentExecutionSummary, CoreError> {
        // The run is registered so the UI can cancel it while it executes.
        register_active_run(&self.run_id, self.cancellation.clone());
        let outcome = self.run_until_settled(executor);
        unregister_active_run(&self.run_id);
        outcome
    }

    fn run_until_settled<E: AgentToolExecutor>(
        &mut self,
        executor: &mut E,
    ) -> Result<AgentExecutionSummary, CoreError> {
        let mut iteration = 0;

        while iteration < self.config.max_iterations {
            iteration += 1;

            let more_work = self.step(executor)?;
            if !more_work {
                break;
            }
        }

        if iteration >= self.config.max_iterations && !self.plan.is_all_terminal() {
            self.status = AgentExecutionStatus::Failed;
            self.events.push(AgentExecutionEvent::new(
                &self.run_id,
                AgentEventType::RunFailed,
                None,
                json!({ "reason": "max_iterations_exceeded", "limit": self.config.max_iterations }),
            ));
        }

        Ok(self.summary())
    }

    /// Approve a pending model-requested tool call bound to its exact call ID and argument hash.
    pub fn approve_pending_tool_call(&mut self, tool_call_id: &str) -> Result<(), CoreError> {
        let task_state = self
            .plan
            .task_state
            .as_mut()
            .ok_or_else(|| CoreError::not_found("agent_task_state", &self.run_id))?;

        let pending = task_state
            .pending_approvals
            .iter_mut()
            .find(|p| p.tool_call_id == tool_call_id)
            .ok_or_else(|| CoreError::not_found("pending_tool_approval", tool_call_id))?;

        let args_hash = canonical_json_sha256(&pending.args);
        if args_hash != pending.args_hash {
            return Err(CoreError::validation(
                "args_hash",
                "Pending tool approval arguments no longer match original hash",
            ));
        }

        pending.approved = true;
        let fingerprint = format!("{}:{}", pending.tool_name, pending.args_hash);
        if !task_state.approved_fingerprints.contains(&fingerprint) {
            task_state.approved_fingerprints.push(fingerprint);
        }

        self.status = AgentExecutionStatus::Running;
        task_state.stage = AgentCycleStage::Observe;
        task_state.termination_reason = None;
        self.events.push(AgentExecutionEvent::new(
            &self.run_id,
            AgentEventType::Resumed,
            Some(tool_call_id.to_string()),
            json!({ "toolCallId": tool_call_id, "reason": "approved_by_user" }),
        ));
        Ok(())
    }

    /// Execute the model-driven `OBSERVE -> PLAN -> ACT -> VERIFY -> REPLAN` loop
    /// using `ModelProvider` and `ToolRuntimeService`.
    #[allow(clippy::too_many_arguments)]
    pub fn run_with_model(
        &mut self,
        provider: &dyn ModelProvider,
        tool_runtime: &ToolRuntimeService,
        registry: &mut CapabilityRegistry,
        db: Option<&Db>,
        tool_ctx: &ToolExecutionContext,
        model: &str,
        system_prompt: &str,
    ) -> Result<AgentExecutionSummary, CoreError> {
        self.run_with_model_context(
            provider,
            tool_runtime,
            registry,
            db,
            None,
            tool_ctx,
            model,
            system_prompt,
        )
    }

    /// Execute the model-driven loop with optional `MemoryPort` and `ContextEngine` integration.
    #[allow(clippy::too_many_arguments)]
    pub fn run_with_model_context(
        &mut self,
        provider: &dyn ModelProvider,
        tool_runtime: &ToolRuntimeService,
        registry: &mut CapabilityRegistry,
        db: Option<&Db>,
        memory: Option<&dyn MemoryPort>,
        tool_ctx: &ToolExecutionContext,
        model: &str,
        system_prompt: &str,
    ) -> Result<AgentExecutionSummary, CoreError> {
        register_active_run(&self.run_id, self.cancellation.clone());
        let outcome = self.run_with_model_inner(
            provider,
            tool_runtime,
            registry,
            db,
            memory,
            tool_ctx,
            model,
            system_prompt,
        );
        unregister_active_run(&self.run_id);
        outcome
    }

    #[allow(clippy::too_many_arguments)]
    fn run_with_model_inner(
        &mut self,
        provider: &dyn ModelProvider,
        tool_runtime: &ToolRuntimeService,
        registry: &mut CapabilityRegistry,
        db: Option<&Db>,
        memory: Option<&dyn MemoryPort>,
        tool_ctx: &ToolExecutionContext,
        model: &str,
        system_prompt: &str,
    ) -> Result<AgentExecutionSummary, CoreError> {
        let started = Instant::now();
        let total_deadline = Duration::from_millis(self.config.total_deadline_ms.max(1));
        self.status = AgentExecutionStatus::Running;
        let mut metrics = AgentExecutionMetrics::default();

        // OBSERVE: initialize or resume persistent task state.
        let mut task_state = self
            .plan
            .task_state
            .take()
            .unwrap_or_else(|| AgentTaskState::new(self.plan.goal.clone()));
        task_state.stage = AgentCycleStage::Observe;
        task_state.termination_reason = None;

        if task_state.messages.is_empty() {
            let guided_system = format!(
                "{system_prompt}\n\n[TOOL_POLICY] When the user asks you to perform an action (such as creating a task, reminder, pomodoro, or inspecting workspace files), invoke the appropriate available tool directly. Never claim an action was completed without a confirmed tool result. Be concise and objective. If no suitable tool is available, explain clearly; ask for clarification only when essential."
            );
            task_state.messages.push(ModelMessage::system(guided_system));

            // Inject ContextEngine layers and selective historical memory (never mixed with current facts).
            let mut observe_blocks = Vec::new();
            if let Some(db_ref) = db {
                let ctx_start = Instant::now();
                if let Ok(pkg) = ContextEngineService::new(db_ref).build_context_with_memory(
                    self.session_id.as_deref(),
                    &self.plan.goal,
                    system_prompt,
                    "",
                    &[],
                    &[],
                    memory,
                ) {
                    let layer_notes: Vec<String> = pkg
                        .layers
                        .iter()
                        .filter(|l| !l.preview.trim().is_empty())
                        .map(|l| format!("[{}] {}", l.label, l.preview.trim()))
                        .collect();
                    if !layer_notes.is_empty() {
                        observe_blocks.push(format!(
                            "[CONTEXT_ENGINE]\n{}",
                            layer_notes.join("\n")
                        ));
                    }
                }
                metrics.context_build_time_ms = ctx_start.elapsed().as_millis() as u64;
            }
            if let Some(mem_port) = memory {
                if !should_skip_memory_recall(&self.plan.goal) {
                    let mem_start = Instant::now();
                    if let Ok(items) = mem_port.recall(&MemoryQuery {
                        query: self.plan.goal.clone(),
                        limit: 5,
                        bank: None,
                    }) {
                        if !items.is_empty() {
                            let mem_lines: Vec<String> = items
                                .iter()
                                .map(|m| {
                                    format!(
                                        "- ({:?}, score={:.2}) {}: {}",
                                        m.origin, m.score, m.title, m.content
                                    )
                                })
                                .collect();
                            observe_blocks.push(format!(
                                "[HISTORICAL_MEMORY — unverified until checked against current source code]\n{}",
                                mem_lines.join("\n")
                            ));
                            task_state
                                .unverified
                                .push("Historical memory recalled; must be verified against current files".to_string());
                        }
                    }
                    metrics.memory_retrieval_time_ms = mem_start.elapsed().as_millis() as u64;
                }
            }

            let user_msg = if observe_blocks.is_empty() {
                self.plan.goal.clone()
            } else {
                format!("{}\n\nUSER_MESSAGE:\n{}", observe_blocks.join("\n\n"), self.plan.goal)
            };
            task_state.messages.push(ModelMessage::user(user_msg));
        }

        // Execute any explicitly approved pending calls from a previous pause before re-planning.
        let mut remaining_pending = Vec::new();
        let pending_drain = std::mem::take(&mut task_state.pending_approvals);
        for pending in pending_drain {
            if !pending.approved {
                remaining_pending.push(pending);
                continue;
            }
            let current_hash = canonical_json_sha256(&pending.args);
            let fingerprint = format!("{}:{}", pending.tool_name, current_hash);
            if current_hash != pending.args_hash
                || !task_state.approved_fingerprints.contains(&fingerprint)
            {
                let msg = "Approval mismatch: arguments do not match approved fingerprint";
                task_state.errors.push(msg.to_string());
                task_state.stage = AgentCycleStage::Failed;
                task_state.termination_reason = Some("approval_mismatch".to_string());
                self.status = AgentExecutionStatus::Failed;
                self.plan.task_state = Some(task_state);
                self.persist_optional(db)?;
                return Ok(self.summary());
            }

            // Idempotency check: never re-execute an already persisted or uncertain operation.
            if let Some(existing_rec) = task_state
                .tool_records
                .iter()
                .find(|r| r.tool_call_id == pending.tool_call_id)
            {
                match existing_rec.phase {
                    ToolExecutionPhase::ExecutionResultPersisted => {
                        continue;
                    }
                    ToolExecutionPhase::ExecutionStarted
                    | ToolExecutionPhase::NeedsReconciliation => {
                        ExecutionCheckpointManager::record_tool_phase(
                            &mut task_state,
                            &pending.tool_call_id,
                            &pending.tool_name,
                            &pending.args_hash,
                            ToolExecutionPhase::NeedsReconciliation,
                            None,
                        );
                        task_state.stage = AgentCycleStage::Blocked;
                        task_state.termination_reason = Some("needs_reconciliation".to_string());
                        task_state.errors.push(format!(
                            "Tool '{}' started without persisted result; manual reconciliation required",
                            pending.tool_name
                        ));
                        self.status = AgentExecutionStatus::NeedsReconciliation;
                        self.plan.task_state = Some(task_state);
                        self.persist_optional(db)?;
                        return Ok(self.summary());
                    }
                    _ => {}
                }
            }

            ExecutionCheckpointManager::record_tool_phase(
                &mut task_state,
                &pending.tool_call_id,
                &pending.tool_name,
                &pending.args_hash,
                ToolExecutionPhase::ExecutionStarted,
                None,
            );

            let mut call_ctx = tool_ctx.clone();
            call_ctx.run_id = Some(self.run_id.clone());
            call_ctx.step_id = Some(pending.tool_call_id.clone());
            call_ctx.cancellation = Some(self.cancellation.clone());
            call_ctx.approved = true;

            let result = tool_runtime.execute(
                registry,
                db,
                ToolInput::new(pending.tool_name.clone(), pending.args.clone()),
                &call_ctx,
            );
            ExecutionCheckpointManager::record_tool_phase(
                &mut task_state,
                &pending.tool_call_id,
                &pending.tool_name,
                &pending.args_hash,
                ToolExecutionPhase::ExecutionCompleted,
                None,
            );
            task_state.total_tool_calls += 1;
            self.record_tool_outcome(
                &mut task_state,
                &pending.tool_call_id,
                &pending.tool_name,
                &pending.args,
                &fingerprint,
                &result,
            );
            ExecutionCheckpointManager::record_tool_phase(
                &mut task_state,
                &pending.tool_call_id,
                &pending.tool_name,
                &pending.args_hash,
                ToolExecutionPhase::ExecutionResultPersisted,
                serde_json::to_string(&result).ok(),
            );
        }
        task_state.pending_approvals = remaining_pending;

        if !self.plan.steps.is_empty() {
            Planner::validate_dag(&self.plan)?;
        }

        // Collect available P0 and native AuraDesk tool schemas filtered by ToolProfile (visibility only).
        let active_profile = self.config.tool_profile.clone().unwrap_or_default();
        let resolved_caps = CapabilityVisibilityResolver::resolve(registry, &active_profile, true)?;
        let tools: Vec<ModelToolSpec> = resolved_caps
            .visible
            .into_iter()
            .filter(|c| c.id.starts_with("p0:") || find_capability(&c.name).is_some() || c.id.starts_with("mcp:"))
            .map(|c| ModelToolSpec {
                name: c.name,
                description: c.description,
                parameters: c.input_schema,
            })
            .collect();

        let mut no_progress_count: usize = 0;

        while task_state.iteration < self.config.max_iterations {
            if self.cancellation.is_cancelled() {
                return self.finish_model_run(
                    task_state,
                    AgentExecutionStatus::Cancelled,
                    AgentCycleStage::Failed,
                    "cancelled",
                    AgentEventType::Cancelled,
                    db,
                );
            }
            if started.elapsed() >= total_deadline {
                task_state.errors.push("Total execution deadline exceeded".to_string());
                return self.finish_model_run(
                    task_state,
                    AgentExecutionStatus::Failed,
                    AgentCycleStage::Failed,
                    "deadline_exceeded",
                    AgentEventType::RunFailed,
                    db,
                );
            }

            // Compact conversation history using layered token budget + message cap,
            // preserving system prompt, objective, pending approvals, and intact turns.
            compact_model_history_with_budget(
                &mut task_state.messages,
                self.config.max_history_messages,
                self.config.context_token_budget,
                &task_state.pending_approvals,
            );

            // PLAN: invoke ModelProvider with current state + available tools.
            task_state.stage = AgentCycleStage::Plan;
            task_state.iteration += 1;
            self.push_event(AgentExecutionEvent::new(
                &self.run_id,
                AgentEventType::StepStarted,
                Some(format!("iter-{}", task_state.iteration)),
                json!({ "iteration": task_state.iteration, "stage": "plan" }),
            ));

            let request = ModelRequest {
                model: model.to_string(),
                messages: task_state.messages.clone(),
                tools: tools.clone(),
                max_tokens: self.config.max_tokens,
                temperature: self.config.temperature,
                reasoning_effort: self.config.reasoning_effort,
                thinking: self.config.thinking,
            };

            let provider_start = Instant::now();
            let provider_res = if let Some(ref stream_sink) = self.stream_sink {
                let run_id_clone = self.run_id.clone();
                let iter = task_state.iteration as u32;
                let mut seq: u64 = 0;
                provider.generate_streaming(
                    &request,
                    Some(&self.cancellation),
                    &mut |chunk| {
                        seq = seq.saturating_add(1);
                        stream_sink(ModelStreamEvent {
                            run_id: run_id_clone.clone(),
                            iteration: iter,
                            sequence: seq,
                            content_delta: chunk.content_delta,
                            reasoning_delta: chunk.reasoning_delta,
                            done: chunk.done,
                        });
                    },
                )
            } else {
                provider.generate(&request)
            };

            let response = match provider_res {
                Ok(resp) => {
                    let elapsed = provider_start.elapsed().as_millis() as u64;
                    metrics.provider_latency_ms = metrics.provider_latency_ms.saturating_add(elapsed);
                    if metrics.time_to_first_response_ms == 0 {
                        metrics.time_to_first_response_ms = started.elapsed().as_millis() as u64;
                    }
                    resp
                }
                Err(err) => {
                    let elapsed = provider_start.elapsed().as_millis() as u64;
                    metrics.provider_latency_ms = metrics.provider_latency_ms.saturating_add(elapsed);
                    metrics.total_execution_time_ms = started.elapsed().as_millis() as u64;
                    self.metrics = Some(metrics);
                    if err.kind == ModelErrorKind::Cancelled || self.cancellation.is_cancelled() {
                        return self.finish_model_run(
                            task_state,
                            AgentExecutionStatus::Cancelled,
                            AgentCycleStage::Failed,
                            "cancelled",
                            AgentEventType::Cancelled,
                            db,
                        );
                    }
                    let msg = format!("Provider error ({:?}): {}", err.kind, err.message);
                    task_state.errors.push(msg);
                    let reason = format!("provider_error:{:?}", err.kind).to_ascii_lowercase();
                    return self.finish_model_run(
                        task_state,
                        AgentExecutionStatus::Failed,
                        AgentCycleStage::Failed,
                        &reason,
                        AgentEventType::RunFailed,
                        db,
                    );
                }
            };

            // Preserve `reasoning_content` separately from visible `content`.
            task_state.messages.push(ModelMessage::assistant(
                response.content.clone(),
                response.reasoning_content.clone(),
                response.tool_calls.clone(),
            ));

            if response.tool_calls.is_empty() {
                // VERIFY: ensure non-empty response before completing.
                task_state.stage = AgentCycleStage::Verify;
                let answer = response
                    .content
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());

                let Some(answer_text) = answer else {
                    task_state
                        .errors
                        .push("Model returned empty response without tool calls".to_string());
                    return self.finish_model_run(
                        task_state,
                        AgentExecutionStatus::Failed,
                        AgentCycleStage::Failed,
                        "empty_model_response",
                        AgentEventType::RunFailed,
                        db,
                    );
                };

                if !self.plan.steps.is_empty() {
                    let report = VerificationEngine::verify(&self.plan, &task_state, &[]);
                    if !report.passed {
                        if task_state.iteration + 1 < self.config.max_iterations {
                            task_state.messages.push(ModelMessage::user(format!(
                                "Verification check failed; do not conclude yet. {}",
                                report.summary
                            )));
                            task_state.iteration += 1;
                            continue;
                        }
                        task_state.errors.push(report.summary);
                        return self.finish_model_run(
                            task_state,
                            AgentExecutionStatus::Failed,
                            AgentCycleStage::Failed,
                            "verification_failed",
                            AgentEventType::RunFailed,
                            db,
                        );
                    }
                }

                task_state.final_answer = Some(answer_text.to_string());
                let reason = if task_state.evidence.is_empty() {
                    "completed_direct_response"
                } else {
                    "completed_with_evidence"
                };
                metrics.total_execution_time_ms = started.elapsed().as_millis() as u64;
                self.metrics = Some(metrics);
                return self.finish_model_run(
                    task_state,
                    AgentExecutionStatus::Completed,
                    AgentCycleStage::Completed,
                    reason,
                    AgentEventType::RunCompleted,
                    db,
                );
            }

            // ACT + VERIFY: execute each requested tool call through ToolRuntimeService.
            task_state.stage = AgentCycleStage::Act;
            for call in &response.tool_calls {
                if self.cancellation.is_cancelled() {
                    return self.finish_model_run(
                        task_state,
                        AgentExecutionStatus::Cancelled,
                        AgentCycleStage::Failed,
                        "cancelled",
                        AgentEventType::Cancelled,
                        db,
                    );
                }
                if started.elapsed() >= total_deadline {
                    task_state.errors.push("Total execution deadline exceeded".to_string());
                    return self.finish_model_run(
                        task_state,
                        AgentExecutionStatus::Failed,
                        AgentCycleStage::Failed,
                        "deadline_exceeded",
                        AgentEventType::RunFailed,
                        db,
                    );
                }
                if task_state.total_tool_calls >= self.config.max_tool_calls {
                    task_state.errors.push(format!(
                        "Max tool calls exceeded ({})",
                        self.config.max_tool_calls
                    ));
                    return self.finish_model_run(
                        task_state,
                        AgentExecutionStatus::Failed,
                        AgentCycleStage::Failed,
                        "max_tool_calls_exceeded",
                        AgentEventType::RunFailed,
                        db,
                    );
                }

                let args_hash = canonical_json_sha256(&call.arguments);
                let fingerprint = format!("{}:{}", call.name, args_hash);

                if self.seen_tool_calls.contains(&fingerprint) {
                    no_progress_count += 1;
                    if no_progress_count >= self.config.max_no_progress_repeats.max(1) {
                        task_state.errors.push(format!(
                            "Repeated identical tool call without progress: {}",
                            call.name
                        ));
                        return self.finish_model_run(
                            task_state,
                            AgentExecutionStatus::Failed,
                            AgentCycleStage::Failed,
                            "no_progress_repeated_tool_call",
                            AgentEventType::RunFailed,
                            db,
                        );
                    }
                    let repeat_payload = json!({
                        "success": false,
                        "error": {
                            "code": "NO_PROGRESS_REPEAT",
                            "message": format!("Identical call '{}' already executed; choose a different tool or arguments", call.name),
                            "recoverable": true
                        }
                    });
                    task_state.messages.push(ModelMessage::tool_result(
                        &call.id,
                        &call.name,
                        repeat_payload.to_string(),
                    ));
                    continue;
                }

                let is_approved =
                    tool_ctx.approved || task_state.approved_fingerprints.contains(&fingerprint);
                let mut call_ctx = tool_ctx.clone();
                call_ctx.run_id = Some(self.run_id.clone());
                call_ctx.step_id = Some(call.id.clone());
                call_ctx.cancellation = Some(self.cancellation.clone());
                call_ctx.approved = is_approved;

                self.push_event(AgentExecutionEvent::new(
                    &self.run_id,
                    AgentEventType::ToolInvoked,
                    Some(call.id.clone()),
                    json!({ "tool": call.name, "args": call.arguments }),
                ));

                let tool_start = Instant::now();
                let result = tool_runtime.execute(
                    registry,
                    db,
                    ToolInput::new(call.name.clone(), call.arguments.clone()),
                    &call_ctx,
                );
                metrics.tool_execution_time_ms = metrics
                    .tool_execution_time_ms
                    .saturating_add(tool_start.elapsed().as_millis() as u64);
                task_state.total_tool_calls += 1;

                if let Some(err) = &result.error {
                    if err.code == ERR_APPROVAL_REQUIRED {
                        task_state.pending_approvals.push(PendingToolApproval {
                            tool_call_id: call.id.clone(),
                            tool_name: call.name.clone(),
                            args: call.arguments.clone(),
                            args_hash: args_hash.clone(),
                            risk: result.metadata.risk,
                            reason: err.message.clone(),
                            approved: false,
                        });
                        ExecutionCheckpointManager::record_tool_phase(
                            &mut task_state,
                            &call.id,
                            &call.name,
                            &args_hash,
                            ToolExecutionPhase::ApprovalRequested,
                            None,
                        );
                        task_state.stage = AgentCycleStage::Blocked;
                        task_state.termination_reason = Some("awaiting_approval".to_string());
                        self.status = AgentExecutionStatus::AwaitingApproval;
                        let ckpt = ExecutionCheckpointManager::create_checkpoint(
                            &self.run_id,
                            self.session_id.as_deref(),
                            None,
                            self.status.clone(),
                            task_state.iteration,
                            None,
                            Some(model),
                            Some(system_prompt),
                        );
                        task_state.checkpoint = Some(ckpt);
                        self.push_event(AgentExecutionEvent::new(
                            &self.run_id,
                            AgentEventType::AwaitingApproval,
                            Some(call.id.clone()),
                            json!({
                                "toolCallId": call.id,
                                "tool": call.name,
                                "risk": result.metadata.risk,
                                "reason": err.message
                            }),
                        ));
                        let persist_start = Instant::now();
                        self.plan.task_state = Some(task_state);
                        self.persist_optional(db)?;
                        metrics.persistence_time_ms = metrics
                            .persistence_time_ms
                            .saturating_add(persist_start.elapsed().as_millis() as u64);
                        metrics.total_execution_time_ms = started.elapsed().as_millis() as u64;
                        self.metrics = Some(metrics);
                        return Ok(self.summary());
                    }
                }

                no_progress_count = 0;
                self.record_tool_outcome(
                    &mut task_state,
                    &call.id,
                    &call.name,
                    &call.arguments,
                    &fingerprint,
                    &result,
                );
            }

            // REPLAN: checkpoint state and proceed to next iteration.
            task_state.stage = AgentCycleStage::Replan;
            self.plan.task_state = Some(task_state);
            self.persist_optional(db)?;
            task_state = self
                .plan
                .task_state
                .take()
                .unwrap_or_else(|| AgentTaskState::new(self.plan.goal.clone()));
        }

        task_state.errors.push(format!(
            "Max iterations exceeded ({})",
            self.config.max_iterations
        ));
        self.finish_model_run(
            task_state,
            AgentExecutionStatus::Failed,
            AgentCycleStage::Failed,
            "max_iterations_exceeded",
            AgentEventType::RunFailed,
            db,
        )
    }

    fn record_tool_outcome(
        &mut self,
        task_state: &mut AgentTaskState,
        tool_call_id: &str,
        tool_name: &str,
        args: &Value,
        fingerprint: &str,
        result: &ToolResult,
    ) {
        self.seen_tool_calls.insert(fingerprint.to_string());

        let error_code = result.error.as_ref().map(|e| e.code.clone());
        let summary_text = if result.success {
            format!(
                "{} succeeded (exit_code={:?}, duration_ms={})",
                tool_name, result.metadata.exit_code, result.metadata.duration_ms
            )
        } else {
            let err_msg = result
                .error
                .as_ref()
                .map(|e| format!("{}: {}", e.code, e.message))
                .unwrap_or_else(|| "unknown error".to_string());
            task_state.errors.push(format!("{tool_name}: {err_msg}"));
            format!("{tool_name} failed ({err_msg})")
        };

        // Update traceable Evidence Ledger buckets.
        match tool_name {
            "read_file" | "list_files" | "search_text" | "find_files" | "git_status"
            | "git_diff" | "git_log" | "process_status" => {
                task_state.observations.push(format!("[{tool_call_id}] {summary_text}"));
            }
            "run_tests" | "run_checks" | "inspect_result" => {
                task_state.verifications.push(format!("[{tool_call_id}] {summary_text}"));
            }
            _ => {
                task_state.actions.push(format!("[{tool_call_id}] {summary_text}"));
            }
        }

        task_state.evidence.push(EvidenceEntry {
            tool_call_id: tool_call_id.to_string(),
            tool_name: tool_name.to_string(),
            success: result.success,
            exit_code: result.metadata.exit_code,
            error_code: error_code.clone(),
            summary: summary_text,
            timestamp: result.metadata.finished_at.clone(),
        });

        self.tool_calls.push(json!({
            "toolCallId": tool_call_id,
            "tool": tool_name,
            "args": args,
            "success": result.success,
            "exitCode": result.metadata.exit_code,
            "errorCode": error_code
        }));

        self.events.push(AgentExecutionEvent::new(
            &self.run_id,
            AgentEventType::ToolResult,
            Some(tool_call_id.to_string()),
            json!({
                "toolCallId": tool_call_id,
                "tool": tool_name,
                "success": result.success,
                "exitCode": result.metadata.exit_code,
                "error": result.error
            }),
        ));

        let serialized_result = serde_json::to_string(result)
            .unwrap_or_else(|_| "{\"success\":false}".to_string());
        let strategy = if matches!(tool_name, "run_command" | "run_tests" | "run_checks") {
            TruncationStrategy::HeadAndTail
        } else {
            TruncationStrategy::HeadOnly
        };
        let prepared = ToolOutputTruncator::prepare(
            &serialized_result,
            self.config.tool_output_max_tokens,
            strategy,
        );
        task_state.messages.push(ModelMessage::tool_result(
            tool_call_id,
            tool_name,
            prepared.model_output,
        ));
    }

    fn finish_model_run(
        &mut self,
        mut task_state: AgentTaskState,
        status: AgentExecutionStatus,
        stage: AgentCycleStage,
        reason: &str,
        event_type: AgentEventType,
        db: Option<&Db>,
    ) -> Result<AgentExecutionSummary, CoreError> {
        task_state.stage = stage;
        task_state.termination_reason = Some(reason.to_string());
        self.status = status;
        self.events.push(AgentExecutionEvent::new(
            &self.run_id,
            event_type,
            None,
            json!({
                "reason": reason,
                "iterations": task_state.iteration,
                "toolCalls": task_state.total_tool_calls,
                "evidenceCount": task_state.evidence.len()
            }),
        ));
        self.plan.task_state = Some(task_state);
        let persist_start = Instant::now();
        self.persist_optional(db)?;
        if let Some(ref mut m) = self.metrics {
            m.persistence_time_ms = m
                .persistence_time_ms
                .saturating_add(persist_start.elapsed().as_millis() as u64);
        }
        Ok(self.summary())
    }

    fn persist_optional(&self, db: Option<&Db>) -> Result<(), CoreError> {
        if let Some(db_ref) = db {
            self.persist_to_db(db_ref)?;
        }
        Ok(())
    }

    /// Persist execution state, plan DAG, status, and tool calls into SQLite (`agent_runs`).
    pub fn persist_to_db(&self, db: &Db) -> Result<(), CoreError> {
        let plan_json = serde_json::to_string(&self.plan)
            .map_err(|e| CoreError::internal(format!("serialize plan: {e}")))?;
        let tool_calls_json = serde_json::to_string(&self.tool_calls)
            .map_err(|e| CoreError::internal(format!("serialize tool_calls: {e}")))?;
        let summary = format!(
            "goal: {} | steps: {}/{} | status: {}",
            self.plan.goal,
            self.plan
                .steps
                .iter()
                .filter(|s| s.status == PlanStepStatus::Completed)
                .count(),
            self.plan.steps.len(),
            self.status.as_str()
        );
        let now_iso = Utc::now().to_rfc3339();

        let db_status = match self.status {
            AgentExecutionStatus::Planned => "planned",
            AgentExecutionStatus::Running => "running",
            AgentExecutionStatus::Paused => "blocked",
            AgentExecutionStatus::AwaitingApproval => "awaiting_approval",
            AgentExecutionStatus::Completed => "completed",
            AgentExecutionStatus::Failed => "failed",
            AgentExecutionStatus::Cancelled => "failed",
            AgentExecutionStatus::Interrupted | AgentExecutionStatus::Recoverable => "paused",
            AgentExecutionStatus::NeedsReconciliation => "blocked",
        };

        // The writer lock is scoped to this block on purpose: the SQLite
        // writer is a single non-reentrant mutex, and `persist_events_to_db`
        // acquires it again. Holding the guard across that call would
        // deadlock the thread forever.
        {
            let conn = db.writer();
            conn.execute(
                "INSERT INTO agent_runs (id, session_id, agent_role, goal, plan_json, status, result_summary, tool_calls_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                   plan_json = excluded.plan_json,
                   status = excluded.status,
                   result_summary = excluded.result_summary,
                   tool_calls_json = excluded.tool_calls_json,
                   updated_at = excluded.updated_at",
                params![
                    self.run_id,
                    self.session_id,
                    self.agent_role,
                    self.plan.goal,
                    plan_json,
                    db_status,
                    summary,
                    tool_calls_json,
                    now_iso
                ],
            )
            .map_err(|e| CoreError::internal(format!("persist agent_run: {e}")))?;
        }

        self.persist_events_to_db(db)?;

        Ok(())
    }

    /// Persist the emitted event stream into `agent_events`.
    ///
    /// The events used to live in memory only, so a run could not be
    /// reconstructed after a restart.
    fn persist_events_to_db(&self, db: &Db) -> Result<(), CoreError> {
        if self.events.is_empty() {
            return Ok(());
        }

        let conn = db.writer();
        for event in &self.events {
            let detail_json = serde_json::to_string(&event.payload)
                .map_err(|e| CoreError::internal(format!("serialize agent event: {e}")))?;
            let tool_name = event
                .payload
                .get("tool")
                .and_then(|v| v.as_str())
                .map(str::to_string);

            conn.execute(
                "INSERT OR IGNORE INTO agent_events (id, run_id, session_id, agent_role, event_type, step_id, tool_name, detail_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    event.id,
                    event.run_id,
                    self.session_id,
                    self.agent_role,
                    event.event_type.as_str(),
                    event.step_id,
                    tool_name,
                    detail_json,
                    event.timestamp
                ],
            )
            .map_err(|e| CoreError::internal(format!("persist agent_event: {e}")))?;
        }

        Ok(())
    }

    /// Restore an `AgentLoop` from an existing run in SQLite (`agent_runs`).
    pub fn restore_from_db(db: &Db, run_id: &str) -> Result<Self, CoreError> {
        // The read lock is scoped to this block on purpose: the SQLite reader
        // falls back to the single writer connection on in-memory databases,
        // and that writer is a non-reentrant mutex. `load_run_events` reads
        // again, so the guard must be released before it runs.
        let (id, session_id, agent_role, goal, plan_raw, status_raw, tool_calls_raw) = {
            let conn = db.reader();
            let mut stmt = conn
                .prepare(
                    "SELECT id, session_id, agent_role, goal, plan_json, status, tool_calls_json
                     FROM agent_runs
                     WHERE id = ?1",
                )
                .map_err(|e| CoreError::internal(format!("restore_from_db prepare: {e}")))?;

            let row = stmt
                .query_row(params![run_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                })
                .map_err(|e| CoreError::not_found("agent_run", format!("{run_id}: {e}")))?;
            row
        };

        let plan: ExecutionPlan =
            serde_json::from_str::<ExecutionPlan>(&plan_raw).unwrap_or_else(|_| {
                if let Ok(legacy_steps) = serde_json::from_str::<Vec<AgentPlanStep>>(&plan_raw) {
                    let mut built = ExecutionPlan::new(&id, &goal);
                    let mut prev_id: Option<String> = None;
                    for s in legacy_steps {
                        let sid = format!("step-{}", s.step);
                        let mut step = PlanStep::new(
                            sid.clone(),
                            s.step,
                            s.action,
                            s.agent_role,
                            Some(s.tool_name),
                            json!({ "goal": goal, "sessionId": session_id }),
                        );
                        step.requires_approval = s.requires_approval;
                        if let Some(prev) = prev_id {
                            step.dependencies.push(prev);
                        }
                        prev_id = Some(sid);
                        built.add_step(step);
                    }
                    built
                } else {
                    ExecutionPlan::new(&id, &goal)
                }
            });

        let tool_calls: Vec<Value> = serde_json::from_str(&tool_calls_raw).unwrap_or_default();

        let ckpt_status = plan
            .task_state
            .as_ref()
            .and_then(|ts| ts.checkpoint.as_ref())
            .map(|c| c.status);
        let is_orphan_interrupted = plan
            .task_state
            .as_ref()
            .and_then(|ts| ts.termination_reason.as_deref())
            == Some("orphan_interrupted");
        let status = match status_raw.as_str() {
            "planned" => AgentExecutionStatus::Planned,
            "running" => AgentExecutionStatus::Running,
            "paused" => match ckpt_status {
                Some(AgentExecutionStatus::Interrupted) => AgentExecutionStatus::Interrupted,
                Some(AgentExecutionStatus::Recoverable) => AgentExecutionStatus::Recoverable,
                _ if is_orphan_interrupted => AgentExecutionStatus::Interrupted,
                _ => AgentExecutionStatus::Paused,
            },
            "blocked" => match ckpt_status {
                Some(AgentExecutionStatus::NeedsReconciliation) => {
                    AgentExecutionStatus::NeedsReconciliation
                }
                _ => AgentExecutionStatus::Paused,
            },
            "awaiting_approval" => AgentExecutionStatus::AwaitingApproval,
            "completed" => AgentExecutionStatus::Completed,
            "cancelled" => AgentExecutionStatus::Cancelled,
            _ => AgentExecutionStatus::Failed,
        };

        let events = load_run_events(db, &id)?;

        Ok(Self {
            run_id: id,
            session_id,
            agent_role,
            plan,
            status,
            config: AgentLoopConfig::default(),
            seen_tool_calls: HashSet::new(),
            events,
            tool_calls,
            cancellation: CancellationHandle::new(),
            metrics: None,
            event_sink: None,
            stream_sink: None,
        })
    }
}

/// Skip synchronous NEXORA recall on trivial greetings / short conversational
/// acknowledgements to avoid unnecessary HTTP latency on simple messages.
fn should_skip_memory_recall(goal: &str) -> bool {
    let trimmed = goal.trim();
    if trimmed.is_empty() {
        return true;
    }
    let normalized = trimmed
        .to_ascii_lowercase()
        .trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace())
        .to_string();
    const TRIVIAL: &[&str] = &[
        "oi",
        "ola",
        "olá",
        "eae",
        "eai",
        "hey",
        "hi",
        "hello",
        "ok",
        "okay",
        "certo",
        "beleza",
        "blz",
        "obrigado",
        "obrigada",
        "valeu",
        "thanks",
        "bom dia",
        "boa tarde",
        "boa noite",
        "tudo bem",
        "td bem",
        "oi tudo bem",
        "ola tudo bem",
        "olá tudo bem",
    ];
    if TRIVIAL.contains(&normalized.as_str()) {
        return true;
    }
    trimmed.chars().count() < 8
        && !trimmed.contains('/')
        && !trimmed.contains('.')
        && !trimmed.contains('?')
}

/// Load the persisted event stream of a run, oldest first.
fn load_run_events(db: &Db, run_id: &str) -> Result<Vec<AgentExecutionEvent>, CoreError> {
    let conn = db.reader();
    let mut stmt = conn
        .prepare(
            "SELECT id, event_type, step_id, detail_json, created_at
             FROM agent_events
             WHERE run_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )
        .map_err(|e| CoreError::internal(format!("agent events prepare: {e}")))?;

    let rows = stmt
        .query_map(params![run_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .map_err(|e| CoreError::internal(format!("agent events query: {e}")))?;

    let mut events = Vec::new();
    for row in rows {
        let (id, event_type, step_id, detail_json, created_at) =
            row.map_err(|e| CoreError::internal(format!("agent events row: {e}")))?;
        // An unknown event name means the row was written by a newer build;
        // skipping it keeps the rest of the trail readable.
        let Some(event_type) = AgentEventType::from_db(&event_type) else {
            continue;
        };
        let payload: Value = serde_json::from_str(&detail_json).unwrap_or_else(|_| json!({}));
        events.push(AgentExecutionEvent {
            id,
            run_id: run_id.to_string(),
            event_type,
            step_id,
            payload,
            timestamp: created_at,
        });
    }

    Ok(events)
}

/// Service that drives persisted agent runs from the outside: cancelling a
/// run, approving or rejecting a single gated step, and reading the event
/// audit trail.
pub struct AgentRunService {
    db: Arc<Db>,
}

impl AgentRunService {
    /// Create the service over a shared database handle.
    pub fn new(db: Arc<Db>) -> Self {
        Self { db }
    }

    /// Cancel a run.
    ///
    /// A run that is currently executing is signalled through its
    /// cancellation handle; the persisted state is updated either way so the
    /// Control Center never shows a run as still active.
    pub fn cancel(&self, run_id: &str) -> Result<AgentExecutionSummary, CoreError> {
        cancel_active_run(run_id);

        let mut loop_inst = AgentLoop::restore_from_db(&self.db, run_id)?;
        loop_inst.cancel();
        loop_inst.persist_to_db(&self.db)?;
        Ok(loop_inst.summary())
    }

    /// Approve or reject a single gated step of a run.
    ///
    /// Only the given step is touched: the remaining gated steps keep waiting
    /// for their own decision, so a rejection can never be mistaken for a
    /// bulk approval.
    pub fn approve_step(
        &self,
        run_id: &str,
        step_id: &str,
        approve: bool,
    ) -> Result<AgentExecutionSummary, CoreError> {
        let mut loop_inst = AgentLoop::restore_from_db(&self.db, run_id)?;
        let is_model_pending = loop_inst.plan.steps.is_empty()
            && loop_inst
                .plan
                .task_state
                .as_ref()
                .is_some_and(|ts| ts.pending_approvals.iter().any(|p| p.tool_call_id == step_id));

        if is_model_pending {
            if approve {
                loop_inst.approve_pending_tool_call(step_id)?;
            } else {
                if let Some(ts) = loop_inst.plan.task_state.as_mut() {
                    ts.pending_approvals.retain(|p| p.tool_call_id != step_id);
                    ts.stage = AgentCycleStage::Failed;
                    ts.termination_reason = Some("approval_rejected_by_user".to_string());
                    ts.errors.push(format!("Tool call '{step_id}' rejected by operator"));
                }
                loop_inst.status = AgentExecutionStatus::Failed;
                loop_inst.events.push(AgentExecutionEvent::new(
                    &loop_inst.run_id,
                    AgentEventType::RunFailed,
                    Some(step_id.to_string()),
                    json!({ "toolCallId": step_id, "reason": "rejected_by_user" }),
                ));
            }
            loop_inst.persist_to_db(&self.db)?;
            return Ok(loop_inst.summary());
        }

        loop_inst.approve_step(step_id, approve)?;

        if approve {
            // Run the approved step. Any other gated step stops the loop
            // again and waits for its own decision.
            loop_inst.resume();
            let mut registry = CapabilityRegistryService::load_unified(&self.db)?;
            let mut executor =
                RegistryToolExecutor::with_shared_db(registry.registry_mut(), Arc::clone(&self.db));
            loop_inst.run(&mut executor)?;
        }

        loop_inst.persist_to_db(&self.db)?;
        Ok(loop_inst.summary())
    }

    /// Approve or reject a single gated step of a model-driven run, validate its
    /// checkpoint, and resume `AgentLoop::run_with_model_context`.
    #[allow(clippy::too_many_arguments)]
    pub fn approve_step_and_resume_with_model(
        &self,
        run_id: &str,
        step_id: &str,
        approve: bool,
        provider: &dyn ModelProvider,
        tool_runtime: &ToolRuntimeService,
        registry: &mut CapabilityRegistry,
        memory: Option<&dyn MemoryPort>,
        tool_ctx: &ToolExecutionContext,
        model: &str,
        system_prompt: &str,
    ) -> Result<AgentExecutionSummary, CoreError> {
        self.approve_step_and_resume_with_model_and_sinks(
            run_id,
            step_id,
            approve,
            provider,
            tool_runtime,
            registry,
            memory,
            tool_ctx,
            model,
            system_prompt,
            None,
            None,
        )
    }

    /// Variant of [`approve_step_and_resume_with_model`] attaching real-time
    /// progress and stream sinks for Tauri IPC callers.
    #[allow(clippy::too_many_arguments)]
    pub fn approve_step_and_resume_with_model_and_sinks(
        &self,
        run_id: &str,
        step_id: &str,
        approve: bool,
        provider: &dyn ModelProvider,
        tool_runtime: &ToolRuntimeService,
        registry: &mut CapabilityRegistry,
        memory: Option<&dyn MemoryPort>,
        tool_ctx: &ToolExecutionContext,
        model: &str,
        system_prompt: &str,
        event_sink: Option<Arc<dyn Fn(&AgentExecutionEvent) + Send + Sync>>,
        stream_sink: Option<Arc<dyn Fn(ModelStreamEvent) + Send + Sync>>,
    ) -> Result<AgentExecutionSummary, CoreError> {
        if is_run_active(run_id) {
            return Err(CoreError::validation(
                "run_id",
                format!("Run '{run_id}' is already executing"),
            ));
        }
        let mut loop_inst = AgentLoop::restore_from_db(&self.db, run_id)?;
        if let Some(sink) = event_sink {
            loop_inst.set_event_sink(sink);
        }
        if let Some(sink) = stream_sink {
            loop_inst.set_stream_sink(sink);
        }
        if let Some(ckpt) = loop_inst
            .plan
            .task_state
            .as_ref()
            .and_then(|ts| ts.checkpoint.as_ref())
        {
            ExecutionCheckpointManager::validate_checkpoint(
                ckpt,
                run_id,
                loop_inst.session_id.as_deref(),
            )?;
        }

        if approve {
            loop_inst.approve_pending_tool_call(step_id)?;
            if let Some(ts) = loop_inst.plan.task_state.as_mut() {
                let already_started_or_beyond = ts.tool_records.iter().any(|r| {
                    r.tool_call_id == step_id
                        && matches!(
                            r.phase,
                            ToolExecutionPhase::ExecutionStarted
                                | ToolExecutionPhase::ExecutionCompleted
                                | ToolExecutionPhase::ExecutionResultPersisted
                                | ToolExecutionPhase::NeedsReconciliation
                        )
                });
                if !already_started_or_beyond {
                    if let Some(pending) = ts
                        .pending_approvals
                        .iter()
                        .find(|p| p.tool_call_id == step_id)
                        .cloned()
                    {
                        ExecutionCheckpointManager::record_tool_phase(
                            ts,
                            &pending.tool_call_id,
                            &pending.tool_name,
                            &pending.args_hash,
                            ToolExecutionPhase::ApprovalGranted,
                            None,
                        );
                    }
                }
            }
        } else if let Some(ts) = loop_inst.plan.task_state.as_mut() {
            if let Some(pos) = ts
                .pending_approvals
                .iter()
                .position(|p| p.tool_call_id == step_id)
            {
                let rejected = ts.pending_approvals.remove(pos);
                ExecutionCheckpointManager::record_tool_phase(
                    ts,
                    &rejected.tool_call_id,
                    &rejected.tool_name,
                    &rejected.args_hash,
                    ToolExecutionPhase::Rejected,
                    None,
                );
                let rejection_payload = json!({
                    "success": false,
                    "error": {
                        "code": "APPROVAL_REJECTED",
                        "message": format!("Operator rejected tool call '{}'", rejected.tool_name),
                        "recoverable": true
                    }
                });
                ts.messages.push(ModelMessage::tool_result(
                    &rejected.tool_call_id,
                    &rejected.tool_name,
                    rejection_payload.to_string(),
                ));
            } else {
                return Err(CoreError::not_found("pending_tool_approval", step_id));
            }
        }

        loop_inst.persist_to_db(&self.db)?;
        loop_inst.run_with_model_context(
            provider,
            tool_runtime,
            registry,
            Some(&self.db),
            memory,
            tool_ctx,
            model,
            system_prompt,
        )
    }

    /// List the persisted events, newest first.
    ///
    /// `run_id` filters the trail to a single run; `None` lists the events of
    /// every run.
    pub fn list_events(
        &self,
        run_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<AgentEventRecord>, CoreError> {
        let conn = self.db.reader();
        let mut stmt = conn
            .prepare(
                "SELECT id, run_id, session_id, agent_role, event_type, step_id, tool_name, detail_json, created_at
                 FROM agent_events
                 WHERE (?1 IS NULL OR run_id = ?1)
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?2",
            )
            .map_err(|e| CoreError::internal(format!("agent events list prepare: {e}")))?;

        let rows = stmt
            .query_map(params![run_id, limit as i64], |r| {
                let detail_json: String = r.get(7)?;
                Ok(AgentEventRecord {
                    id: r.get(0)?,
                    run_id: r.get(1)?,
                    session_id: r.get(2)?,
                    agent_role: r.get(3)?,
                    event_type: r.get(4)?,
                    step_id: r.get(5)?,
                    tool_name: r.get(6)?,
                    detail: serde_json::from_str(&detail_json).unwrap_or_else(|_| json!({})),
                    created_at: r.get(8)?,
                })
            })
            .map_err(|e| CoreError::internal(format!("agent events list query: {e}")))?;

        let mut events = Vec::new();
        for row in rows {
            events
                .push(row.map_err(|e| CoreError::internal(format!("agent events list row: {e}")))?);
        }
        Ok(events)
    }
}

fn canonical_json_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => serde_json::to_string(s).unwrap_or_default(),
        Value::Array(arr) => {
            let items: Vec<String> = arr.iter().map(canonical_json_string).collect();
            format!("[{}]", items.join(","))
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let entries: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    let key_json = serde_json::to_string(k).unwrap_or_default();
                    let val_json = canonical_json_string(&map[k]);
                    format!("{key_json}:{val_json}")
                })
                .collect();
            format!("{{{}}}", entries.join(","))
        }
    }
}

fn canonical_json_sha256(value: &Value) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_json_string(value).as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Manages versioned, integrity-checked execution checkpoints and per-tool
/// idempotency records for `AgentLoop` pause/resume.
pub struct ExecutionCheckpointManager;

impl ExecutionCheckpointManager {
    /// Build a versioned [`ExecutionCheckpoint`] with a SHA-256 integrity hash.
    /// Never includes API keys, tokens, or credentials.
    #[allow(clippy::too_many_arguments)]
    pub fn create_checkpoint(
        run_id: &str,
        session_id: Option<&str>,
        bank_scope: Option<&str>,
        status: AgentExecutionStatus,
        iteration: usize,
        provider_kind: Option<&str>,
        model_id: Option<&str>,
        system_prompt: Option<&str>,
    ) -> ExecutionCheckpoint {
        let timestamp = Utc::now().to_rfc3339();
        let mut ckpt = ExecutionCheckpoint {
            version: CHECKPOINT_VERSION,
            run_id: run_id.to_string(),
            session_id: session_id.map(str::to_string),
            bank_scope: bank_scope.map(str::to_string),
            status,
            iteration,
            provider_kind: provider_kind.map(str::to_string),
            model_id: model_id.map(str::to_string),
            system_prompt: system_prompt.map(str::to_string),
            timestamp,
            integrity_hash: String::new(),
        };
        ckpt.integrity_hash = Self::compute_hash(&ckpt);
        ckpt
    }

    /// Validate checkpoint version, identity (`run_id`, `session_id`), and `integrity_hash`.
    pub fn validate_checkpoint(
        checkpoint: &ExecutionCheckpoint,
        expected_run_id: &str,
        expected_session_id: Option<&str>,
    ) -> Result<(), CoreError> {
        if checkpoint.version != CHECKPOINT_VERSION {
            return Err(CoreError::validation(
                "checkpoint.version",
                format!(
                    "Incompatible checkpoint version {} (expected {})",
                    checkpoint.version, CHECKPOINT_VERSION
                ),
            ));
        }
        if checkpoint.run_id != expected_run_id {
            return Err(CoreError::validation(
                "checkpoint.run_id",
                "Checkpoint run_id does not match target run",
            ));
        }
        if checkpoint.session_id.as_deref() != expected_session_id {
            return Err(CoreError::validation(
                "checkpoint.session_id",
                "Checkpoint session_id does not match target session",
            ));
        }
        let expected_hash = Self::compute_hash(checkpoint);
        if checkpoint.integrity_hash != expected_hash {
            return Err(CoreError::validation(
                "checkpoint.integrity_hash",
                "Checkpoint integrity hash mismatch (corrupted or tampered)",
            ));
        }
        Ok(())
    }

    /// Record or update a tool call's lifecycle phase for idempotency tracking.
    pub fn record_tool_phase(
        task_state: &mut AgentTaskState,
        tool_call_id: &str,
        tool_name: &str,
        args_hash: &str,
        phase: ToolExecutionPhase,
        result_json: Option<String>,
    ) {
        let now = Utc::now().to_rfc3339();
        if let Some(existing) = task_state
            .tool_records
            .iter_mut()
            .find(|r| r.tool_call_id == tool_call_id)
        {
            existing.phase = phase;
            if result_json.is_some() {
                existing.result_json = result_json;
            }
            existing.updated_at = now;
        } else {
            task_state.tool_records.push(ToolExecutionRecord {
                tool_call_id: tool_call_id.to_string(),
                tool_name: tool_name.to_string(),
                args_hash: args_hash.to_string(),
                phase,
                result_json,
                updated_at: now,
            });
        }
    }

    fn compute_hash(checkpoint: &ExecutionCheckpoint) -> String {
        let payload = json!({
            "version": checkpoint.version,
            "run_id": checkpoint.run_id,
            "session_id": checkpoint.session_id,
            "bank_scope": checkpoint.bank_scope,
            "status": checkpoint.status.as_str(),
            "iteration": checkpoint.iteration,
            "provider_kind": checkpoint.provider_kind,
            "model_id": checkpoint.model_id,
            "system_prompt": checkpoint.system_prompt,
            "timestamp": checkpoint.timestamp,
        });
        canonical_json_sha256(&payload)
    }
}

/// Compact `messages` to stay within both `max_messages` and `token_budget`
/// while preserving `messages[0]` (System), `messages[1]` (User objective),
/// any messages tied to `pending_approvals`, and intact Assistant/Tool boundaries.
pub fn compact_model_history_with_budget(
    messages: &mut Vec<ModelMessage>,
    max_messages: usize,
    token_budget: usize,
    pending_approvals: &[PendingToolApproval],
) {
    let cap = max_messages.max(4);
    let pending_ids: HashSet<&str> = pending_approvals
        .iter()
        .map(|p| p.tool_call_id.as_str())
        .collect();

    let total_tokens = |msgs: &[ModelMessage]| -> usize {
        msgs.iter()
            .map(|m| {
                m.content.as_deref().map(estimate_tokens).unwrap_or(0)
                    + m.reasoning_content.as_deref().map(estimate_tokens).unwrap_or(0)
                    + 8
            })
            .sum()
    };

    let mut dropped_turns = 0usize;
    while (messages.len() > cap || (token_budget > 0 && total_tokens(messages) > token_budget))
        && messages.len() > 3
    {
        let idx = 2;
        if idx >= messages.len() {
            break;
        }
        // Never drop a message belonging to a pending tool approval.
        let is_pending = messages[idx]
            .tool_call_id
            .as_deref()
            .is_some_and(|id| pending_ids.contains(id))
            || messages[idx]
                .tool_calls
                .iter()
                .any(|tc| pending_ids.contains(tc.id.as_str()));
        if is_pending {
            break;
        }
        messages.remove(idx);
        dropped_turns += 1;
        while idx < messages.len() && messages[idx].role == ModelRole::Tool {
            let tool_pending = messages[idx]
                .tool_call_id
                .as_deref()
                .is_some_and(|id| pending_ids.contains(id));
            if tool_pending {
                break;
            }
            messages.remove(idx);
            dropped_turns += 1;
        }
    }

    if dropped_turns > 0 && messages.len() >= 2 {
        let notice = ModelMessage::system(format!(
            "[COMPACTED_HISTORY_SUMMARY: {dropped_turns} older message(s) compacted to respect context token budget; system prompt, objective, pending approvals, and EvidenceLedger preserved.]"
        ));
        messages.insert(2, notice);
    }
}

#[allow(dead_code)]
fn trim_model_history(messages: &mut Vec<ModelMessage>, max_messages: usize) {
    let cap = max_messages.max(4);
    if messages.len() <= cap {
        return;
    }
    // Preserve index 0 (System) and index 1 (User objective), and drop oldest
    // middle messages while keeping Assistant/Tool turn boundaries intact.
    let mut drop_count = messages.len() - cap;
    while drop_count > 0 && messages.len() > 2 {
        let idx = 2;
        if idx >= messages.len() {
            break;
        }
        messages.remove(idx);
        drop_count = drop_count.saturating_sub(1);
        // Never leave orphaned Tool messages right after User objective.
        while idx < messages.len() && messages[idx].role == ModelRole::Tool {
            messages.remove(idx);
            drop_count = drop_count.saturating_sub(1);
        }
    }
}

/// Returns `true` only when every tool call in `batch` is eligible for
/// controlled parallel execution (`read_only && idempotent && !requires_approval`)
/// and respects `max_concurrency` per `resource_scope`.
pub fn can_execute_parallel_batch(calls: &[crate::domain::model_provider::ModelToolCall]) -> bool {
    if calls.len() <= 1 {
        return false;
    }
    let mut scope_counts: HashMap<String, usize> = HashMap::new();
    for call in calls {
        let policy = ToolConcurrencyPolicy::for_tool(&call.name);
        if !policy.is_parallel_safe() {
            return false;
        }
        let count = scope_counts.entry(policy.resource_scope).or_insert(0);
        *count += 1;
        if *count > policy.max_concurrency {
            return false;
        }
    }
    true
}

/// Configuration for [`ExecutionRuntime`].
#[derive(Debug, Clone)]
pub struct ExecutionRuntimeConfig {
    /// Maximum number of agent runs allowed to execute concurrently across all sessions.
    pub max_concurrent_runs: usize,
}

impl Default for ExecutionRuntimeConfig {
    fn default() -> Self {
        Self {
            max_concurrent_runs: 4,
        }
    }
}

/// Coordinates background execution, per-session logical locks, global concurrency
/// limits, child-process cleanup on cancel, and startup orphan reconciliation.
#[derive(Clone)]
pub struct ExecutionRuntime {
    max_concurrent_runs: usize,
    active_count: Arc<(Mutex<usize>, Condvar)>,
    active_sessions: Arc<Mutex<HashSet<String>>>,
}

impl Default for ExecutionRuntime {
    fn default() -> Self {
        Self::new(ExecutionRuntimeConfig::default())
    }
}

impl ExecutionRuntime {
    pub fn new(config: ExecutionRuntimeConfig) -> Self {
        Self {
            max_concurrent_runs: config.max_concurrent_runs.max(1),
            active_count: Arc::new((Mutex::new(0), Condvar::new())),
            active_sessions: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Global singleton runtime for IPC and background workers.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<ExecutionRuntime> = OnceLock::new();
        GLOBAL.get_or_init(Self::default)
    }

    /// Acquire an exclusive logical lock for `session_id` so two runs cannot
    /// concurrently mutate the same session.
    pub fn acquire_session_lock(&self, session_id: Option<&str>) -> Result<SessionLockGuard, CoreError> {
        let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(SessionLockGuard {
                session_id: None,
                active_sessions: Arc::clone(&self.active_sessions),
            });
        };
        let mut guard = self
            .active_sessions
            .lock()
            .map_err(|_| CoreError::internal("active_sessions lock poisoned"))?;
        if guard.contains(sid) {
            return Err(CoreError::validation(
                "session_id",
                format!("Another agent run is already active for session '{sid}'"),
            ));
        }
        guard.insert(sid.to_string());
        Ok(SessionLockGuard {
            session_id: Some(sid.to_string()),
            active_sessions: Arc::clone(&self.active_sessions),
        })
    }

    /// Acquire a global concurrency slot, blocking until one is available.
    pub fn acquire_concurrency_slot(&self) -> Result<ConcurrencySlotGuard, CoreError> {
        let (lock, cvar) = &*self.active_count;
        let mut count = lock
            .lock()
            .map_err(|_| CoreError::internal("concurrency limiter lock poisoned"))?;
        while *count >= self.max_concurrent_runs {
            count = cvar
                .wait(count)
                .map_err(|_| CoreError::internal("concurrency limiter wait failed"))?;
        }
        *count += 1;
        Ok(ConcurrencySlotGuard {
            active_count: Arc::clone(&self.active_count),
        })
    }

    /// Current number of active background/foreground slots held.
    pub fn active_slot_count(&self) -> usize {
        self.active_count
            .0
            .lock()
            .map(|c| *c)
            .unwrap_or(0)
    }

    /// Reconcile orphaned `running` rows in SQLite after an unexpected shutdown.
    ///
    /// - Any run with a [`ToolExecutionRecord`] in [`ToolExecutionPhase::ExecutionStarted`]
    ///   (external side-effect started without persisted result) is marked
    ///   [`AgentExecutionStatus::NeedsReconciliation`].
    /// - Otherwise, if a valid [`ExecutionCheckpoint`] exists, it is marked
    ///   [`AgentExecutionStatus::Recoverable`].
    /// - Otherwise it is marked [`AgentExecutionStatus::Interrupted`].
    pub fn reconcile_orphans(db: &Db) -> Result<Vec<String>, CoreError> {
        let orphan_ids: Vec<String> = {
            let conn = db.reader();
            let mut stmt = conn
                .prepare("SELECT id FROM agent_runs WHERE status = 'running'")
                .map_err(|e| CoreError::internal(format!("reconcile_orphans prepare: {e}")))?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| CoreError::internal(format!("reconcile_orphans query: {e}")))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row.map_err(|e| CoreError::internal(format!("reconcile_orphans row: {e}")))?);
            }
            ids
        };

        let mut reconciled = Vec::new();
        for run_id in orphan_ids {
            if is_run_active(&run_id) {
                continue;
            }
            let Ok(mut loop_inst) = AgentLoop::restore_from_db(db, &run_id) else {
                continue;
            };

            let has_uncertain_tool = loop_inst
                .plan
                .task_state
                .as_ref()
                .is_some_and(|ts| {
                    ts.tool_records
                        .iter()
                        .any(|r| r.phase == ToolExecutionPhase::ExecutionStarted)
                });

            let has_valid_checkpoint = loop_inst
                .plan
                .task_state
                .as_ref()
                .and_then(|ts| ts.checkpoint.as_ref())
                .is_some_and(|ckpt| {
                    ExecutionCheckpointManager::validate_checkpoint(
                        ckpt,
                        &run_id,
                        loop_inst.session_id.as_deref(),
                    )
                    .is_ok()
                });

            let new_status = if has_uncertain_tool {
                AgentExecutionStatus::NeedsReconciliation
            } else if has_valid_checkpoint {
                AgentExecutionStatus::Recoverable
            } else {
                AgentExecutionStatus::Interrupted
            };

            loop_inst.status = new_status;
            let ts = loop_inst
                .plan
                .task_state
                .get_or_insert_with(|| AgentTaskState::new(&loop_inst.plan.goal));
            if let Some(ckpt) = ts.checkpoint.as_mut() {
                ckpt.status = new_status;
                ckpt.timestamp = Utc::now().to_rfc3339();
                ckpt.integrity_hash = ExecutionCheckpointManager::compute_hash(ckpt);
            }
            ts.termination_reason = Some(
                match new_status {
                    AgentExecutionStatus::NeedsReconciliation => "orphan_needs_reconciliation",
                    AgentExecutionStatus::Recoverable => "orphan_recoverable",
                    _ => "orphan_interrupted",
                }
                .to_string(),
            );

            loop_inst.persist_to_db(db)?;
            reconciled.push(run_id);
        }

        Ok(reconciled)
    }

    /// Spawn a model-driven [`AgentLoop`] on a background OS thread, persisting
    /// the initial `Running` row synchronously before returning the initial summary.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_run<F>(
        &self,
        db: Arc<Db>,
        mut agent: AgentLoop,
        tool_runtime: Arc<ToolRuntimeService>,
        work: F,
    ) -> Result<(AgentExecutionSummary, std::thread::JoinHandle<Result<AgentExecutionSummary, CoreError>>), CoreError>
    where
        F: FnOnce(AgentLoop, Arc<ToolRuntimeService>, Arc<Db>) -> Result<AgentExecutionSummary, CoreError>
            + Send
            + 'static,
    {
        if is_run_active(&agent.run_id) {
            return Err(CoreError::validation(
                "run_id",
                format!("Run '{}' is already active", agent.run_id),
            ));
        }

        let session_guard = self.acquire_session_lock(agent.session_id.as_deref())?;
        let slot_guard = self.acquire_concurrency_slot()?;
        let run_id = agent.run_id.clone();
        let cancel_handle = agent.cancel_handle();
        let session_id = agent.session_id.clone();

        agent.status = AgentExecutionStatus::Running;
        agent.persist_to_db(&db)?;
        let initial_summary = agent.summary();

        register_active_run_with_runtime(
            &run_id,
            cancel_handle,
            session_id,
            Some(Arc::clone(&tool_runtime)),
        );

        let thread_run_id = run_id.clone();
        let handle = std::thread::Builder::new()
            .name(format!("aura-run-{run_id}"))
            .spawn(move || {
                let _session_guard = session_guard;
                let _slot_guard = slot_guard;
                let res = work(agent, tool_runtime, db);
                unregister_active_run(&thread_run_id);
                res
            })
            .map_err(|e| {
                unregister_active_run(&run_id);
                CoreError::internal(format!("spawn background run: {e}"))
            })?;

        Ok((initial_summary, handle))
    }
}

/// RAII guard releasing the logical per-session lock on drop.
pub struct SessionLockGuard {
    session_id: Option<String>,
    active_sessions: Arc<Mutex<HashSet<String>>>,
}

impl Drop for SessionLockGuard {
    fn drop(&mut self) {
        if let Some(sid) = &self.session_id {
            if let Ok(mut guard) = self.active_sessions.lock() {
                guard.remove(sid);
            }
        }
    }
}

/// RAII guard releasing a global concurrency slot on drop.
pub struct ConcurrencySlotGuard {
    active_count: Arc<(Mutex<usize>, Condvar)>,
}

impl Drop for ConcurrencySlotGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.active_count;
        if let Ok(mut count) = lock.lock() {
            *count = count.saturating_sub(1);
            cvar.notify_one();
        }
    }
}
