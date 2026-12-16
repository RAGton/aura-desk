//! Agent Runtime application orchestrator, execution loop and persistence (Issue #22).
//!
//! Independent of Tauri and UI frameworks: runs headless across desktop shell,
//! background automations, CLI, and MCP server.

#![allow(missing_docs)]

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use rusqlite::params;
use serde_json::{json, Value};

use sha2::{Digest, Sha256};

use crate::application::agents::AgentPlanStep;
use crate::application::capability_registry::{
    CapabilityRegistry, CapabilityRegistryService, ToolPolicyService,
};
use crate::application::context_engine::ContextEngineService;
use crate::application::memories::LocalMemoryService;
use crate::application::settings::SettingsService;
use crate::application::tool_runtime::ToolRuntimeService;
use crate::capabilities::{dispatch_capability, find_capability};
use crate::domain::agent_runtime::{
    AgentCycleStage, AgentEventRecord, AgentEventType, AgentExecutionEvent, AgentExecutionMetrics,
    AgentExecutionStatus, AgentExecutionSummary, AgentLoopConfig, AgentTaskState,
    CancellationHandle, EvidenceEntry, ExecutionPlan, PendingToolApproval, PlanStep,
    PlanStepStatus,
};
use crate::domain::capability_registry::{CapabilityStatus, ToolExecutionDecision};
use crate::domain::memory_port::{MemoryPort, MemoryQuery};
use crate::domain::model_provider::{
    ModelMessage, ModelProvider, ModelRequest, ModelRole, ModelToolSpec,
};
use crate::domain::settings_key::SettingsKey;
use crate::domain::tool_runtime::{
    ToolExecutionContext, ToolInput, ToolResult, ERR_APPROVAL_REQUIRED,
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

/// Runs that are currently executing, so a run blocked in another thread can
/// still be cancelled from the UI.
static ACTIVE_RUNS: OnceLock<Mutex<HashMap<String, CancellationHandle>>> = OnceLock::new();

fn active_runs() -> &'static Mutex<HashMap<String, CancellationHandle>> {
    ACTIVE_RUNS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Register a running agent loop so it can be cancelled from another thread.
pub fn register_active_run(run_id: &str, handle: CancellationHandle) {
    if let Ok(mut runs) = active_runs().lock() {
        runs.insert(run_id.to_string(), handle);
    }
}

/// Forget a finished agent run.
pub fn unregister_active_run(run_id: &str) {
    if let Ok(mut runs) = active_runs().lock() {
        runs.remove(run_id);
    }
}

/// Signal cancellation to a run that is currently executing.
/// Returns whether a running loop was found for that id.
pub fn cancel_active_run(run_id: &str) -> bool {
    if let Ok(runs) = active_runs().lock() {
        if let Some(handle) = runs.get(run_id) {
            handle.cancel();
            return true;
        }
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
        }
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
                "{system_prompt}\n\n[TOOL_POLICY] Only invoke workspace tools when the user explicitly requests file inspection, code edits, or terminal commands. Answer simple greetings and conversational messages directly without calling tools."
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
            task_state.total_tool_calls += 1;
            self.record_tool_outcome(
                &mut task_state,
                &pending.tool_call_id,
                &pending.tool_name,
                &pending.args,
                &fingerprint,
                &result,
            );
        }
        task_state.pending_approvals = remaining_pending;

        // Collect available P0 tool schemas from the unified CapabilityRegistry.
        let tools: Vec<ModelToolSpec> = registry
            .list_all()
            .into_iter()
            .filter(|c| c.status == CapabilityStatus::Available && c.id.starts_with("p0:"))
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

            // Trim conversation history while preserving system prompt, objective, and intact turns.
            trim_model_history(&mut task_state.messages, self.config.max_history_messages);

            // PLAN: invoke ModelProvider with current state + available tools.
            task_state.stage = AgentCycleStage::Plan;
            task_state.iteration += 1;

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
            let response = match provider.generate(&request) {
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

                self.events.push(AgentExecutionEvent::new(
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
                            args_hash,
                            risk: result.metadata.risk,
                            reason: err.message.clone(),
                            approved: false,
                        });
                        task_state.stage = AgentCycleStage::Blocked;
                        task_state.termination_reason = Some("awaiting_approval".to_string());
                        self.status = AgentExecutionStatus::AwaitingApproval;
                        self.events.push(AgentExecutionEvent::new(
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
        task_state.messages.push(ModelMessage::tool_result(
            tool_call_id,
            tool_name,
            serialized_result,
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

        let status = match status_raw.as_str() {
            "planned" => AgentExecutionStatus::Planned,
            "running" => AgentExecutionStatus::Running,
            "paused" | "blocked" => AgentExecutionStatus::Paused,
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
