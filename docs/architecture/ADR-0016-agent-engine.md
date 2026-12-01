# ADR-0016: Agent Engine — AuraDesk's own agent execution runtime

**Status:** Proposed
**Date:** 2026-11-29
**Relates to:** ADR-0002 (core is framework-agnostic), ADR-0011 (propose/approve),
ADR-0014 (phase 1 stabilization), ADR-0013 (issues → kanban)
**Implements:** GitHub issues #22 (agent runtime), #24 (memory interface),
#25 (unified capability registry), #26 (context engine)
**Supersedes:** nothing. **Amended by:** nothing yet.

> **Provenance note.** This ADR did not exist in the repository history when the
> resumption pass started (2026-11-29): `docs/architecture/` contained only
> `README.md` and `ADR-0014`, and `ADR-0015` has never been committed either.
> This document was therefore **written from the approved backlog** (#22, #24,
> #25, #26) and from the code that is actually on disk, not from a prior draft.
> Every decision below is tagged:
>
> - **[A]** — already approved by the linked issue; implemented in the code.
> - **[N]** — new decision proposed by this ADR; **not yet approved**.
> - **[G]** — known gap; the code does not do this yet.

---

## Context

AuraDesk is a personal command center with a chat panel. Until now the chat
panel delegates *the whole agent* to an external CLI: the prompt goes out, the
text comes back as a stream, and the panel renders it. The plan, the steps, the
tools that were called and the state of the execution live inside the external
process. AuraDesk has no first-party representation of any of them.

Issue #22 asks for the opposite: a runtime of AuraDesk's own, in Rust, that
holds the plan as data, executes tools under policy, and can be stopped,
resumed and audited. The issue is explicit that the reference implementation
(`hermes-agent`) is a *reference*, not a dependency, and that the runtime must
not import Tauri or React so the same runtime can serve the desktop app, the
MCP server, automations and tests.

### What the code actually contains today (measured 2026-11-29)

The engine is **not** a greenfield project: the foundation of #22 was merged in
commit `8a71bc8` and the interrupted session left a large uncommitted delta on
top of it. The measured state is:

| Area | Where it lives | State |
|---|---|---|
| Plan as data (DAG) | `crates/auradesk-core/src/domain/agent_runtime.rs` — `ExecutionPlan`, `PlanStep`, `PlanStepStatus` | present |
| Loop state machine | `crates/auradesk-core/src/application/agent_runtime.rs` — `AgentLoop` | present |
| Tool executor contract | same file — `trait AgentToolExecutor`, `RegistryToolExecutor`, `MockToolExecutor` | present |
| Per-tool deadline | same file — `execute_with_deadline`, worker thread, `STEP_TIMEOUT_PREFIX` | present |
| Cancellation | same file — `CancellationHandle` + process-global `ACTIVE_RUNS` registry | present |
| Approval gate | same file — `preflight` → `ToolExecutionDecision`, per-step `policy_approved` | present |
| Structured events | `domain/agent_runtime.rs` — `AgentEventType`; table `agent_events` (`V017`) | present |
| Run persistence | table `agent_runs` (`V013`); `AgentLoop::restore_from_db` | present |
| Capability registry | `crates/auradesk-core/src/application/capability_registry.rs` | present |
| Context engine | `crates/auradesk-core/src/application/context_engine.rs` — 7 layers, budget, compression | present |
| Orchestrator + planner | `crates/auradesk-core/src/application/agents.rs` — `AgentOrchestratorService::plan_goal` | present, **rule-based** |
| Unified memory layer | `crates/auradesk/src/memory.rs` — `trait MemorySource`, Hindsight + LightRAG + local | present, **above core** |
| Tauri surface | `crates/auradesk/src/ipc/aura.rs` (`agents_plan_preview`, `agents_run_execute`, `agents_run_resume`), `ipc/agents.rs` (cancel, approve, events) | present |

What does **not** exist yet: a model-provider contract, an LLM-driven planner,
tool-calling against a model, a memory port inside `auradesk-core`, and the
`paused`/`cancelled` run states in the database schema.

---

## Decision

### 1. Boundary of the Agent Engine

The Agent Engine is the part of AuraDesk that *decides and executes*: it turns
a goal into a plan, executes that plan through registered tools under policy,
and records everything it does. It is not the chat panel, and it is not the
memory infrastructure.

**[A]** The Engine lives in `auradesk-core` (domain + application) and never
imports Tauri or React. `crates/auradesk` (Tauri) and `crates/auradesk-mcp`
(stdio JSON-RPC) are *hosts* that drive it; they may not contain engine logic.

**[A]** A tool never mutates state tables directly. Mutating tools go through
the proposal/approval flow of ADR-0011, and the Engine honors that gate
instead of bypassing it.

### 2. Component map

The conceptual names used by the project map onto concrete modules. Where a
name has no home yet, that is the gap.

| Concept | Concrete home | Notes |
|---|---|---|
| Agent Runtime | `core/domain/agent_runtime.rs` + `core/application/agent_runtime.rs` | `ExecutionPlan`, `AgentLoop`, events |
| Agent Orchestrator | `core/application/agents.rs` — `AgentOrchestratorService` | run/skill/bot/plugin orchestration |
| Execution Context | `core/application/context_engine.rs` | 7-layer assembly, token budget, compression |
| Task Planner | `core/application/agents.rs::plan_goal` (rules) | **[N]** a model-driven planner is added next to it, not inside it |
| Tool Registry | `core/application/capability_registry.rs` | selection by intent, metadata, permissions |
| Tool Executor | `core/application/agent_runtime.rs::AgentToolExecutor` | the *only* door to a tool |
| Model Provider | — | **[N]** `core/domain/model_provider.rs` (proposed, §6) |
| Context Manager | `core/application/context_engine.rs` | exists |
| Memory Adapter | `auradesk/src/memory.rs` (unified layer) | **[G]** sits above `core`; needs a port (§9) |
| Execution State | `agent_runs` + `agent_events` | **[G]** `paused`/`cancelled` missing from schema (§10) |
| Event System | `core/domain/agent_runtime.rs::AgentEventType` | persisted in `agent_events` |
| Observability | events + `ToolUsageMetrics` | **[G]** no per-run metrics/timing summary (§13) |

**[N]** No new abstraction is introduced for a concept that already has a
working home. The table above exists to make the boundary explicit, not to
license a `Manager` class per noun.

### 3. Execution lifecycle

A run moves through the states below. `AgentExecutionStatus` is the in-memory
enum; `agent_runs.status` is its persisted projection.

```mermaid
stateDiagram-v2
    [*] --> Planned: plan_goal()
    Planned --> AwaitingApproval: first gated step
    AwaitingApproval --> Running: approve_step()
    AwaitingApproval --> Failed: reject step
    Planned --> Running: run()
    Running --> Running: next runnable step
    Running --> Paused: pause()
    Paused --> Running: resume()
    Running --> Completed: all steps terminal & successful
    Running --> Failed: step failed / dependency deadlock
    Running --> Cancelled: cancel()
    Completed --> [*]
    Failed --> [*]
    Cancelled --> [*]
```

Rules:

- **[A]** A run executes one *iteration* at a time. Each iteration selects the
  steps whose dependencies are all `Completed` (`ExecutionPlan::find_runnable_steps`)
  and executes them in `order` sequence.
- **[A]** A plan whose steps are all non-terminal and none runnable is a
  **dependency deadlock**: the run fails with reason
  `dependency_deadlock_unreachable_prerequisites` rather than spinning.
- **[A]** `AgentLoopConfig::max_iterations` (default 10) bounds the loop.
- **[G]** `Paused` is currently mapped to the persisted value `blocked`
  (`restore_from_db`), and `Cancelled` cannot be written at all, because the
  `CHECK` constraint on `agent_runs.status` allows only
  `planned, awaiting_approval, running, completed, blocked, failed`. A
  migration (proposed `V018`) must widen it — **not applied in this pass**.

### 4. The plan is data, never prose

**[A]** A plan is a serializable `ExecutionPlan`: an ordered set of `PlanStep`
with `tool_name`, `tool_args`, `dependencies`, `requires_approval`,
`policy_approved`, status, output and error. It is persisted as JSON in
`agent_runs.plan_json` and is restorable without the original process.

**[A]** The plan must not be simulated by a textual answer. A conversational
model may *propose* a plan, but the plan that executes is the structure.

**[G]** Two plan types coexist today: `PlanStep` (domain, executable) and
`AgentPlanStep` (application, produced by `plan_goal` and stored in
`plan_json`). `restore_from_db` converts the legacy shape into the domain
shape, so a plan written by the orchestrator is a *linear* chain reconstructed
from a flat list. This conversion is the reason the persisted plan and the
executed plan are not the same object; it is tracked as gap G-3.

### 5. Tools

**[A]** Tools enter the Engine only through the unified `CapabilityRegistry`.
The Engine does not know about MCP, plugins, skills or native functions; it
knows `tool_name` + JSON arguments.

**[A]** `RegistryToolExecutor` is the production implementation of
`AgentToolExecutor`. It maps a tool name to a native capability
(`map_tool_to_native_capability`) and dispatches it.

**[A]** Every tool call is preceded by `preflight`, which returns a
`ToolExecutionDecision` (`Allow` / `RequireApproval` / `Deny`). A denied tool
is never dispatched.

**[A]** Each tool has its own deadline (`timeout_per_step_ms`, default 30 s).
The deadline-aware path runs the call on a worker thread and abandons it when
the deadline expires, so a hung tool cannot hang the run. The abandoned
worker is intentionally detached.

**[A]** A failing tool does not abort the turn: the error is recorded on the
step and the loop decides (retry, or fail the step).

**[A]** Approval is **per step**. `approve_step(run_id, step_id, approve)`
decides exactly one gated step; a bulk approval cannot unlock a different
step, and a rejection marks the run failed. `policy_approved` marks the
specific step that a human cleared.

**[G]** The Engine has no tool-calling protocol with a language model. The
loop executes a *pre-computed* plan; nothing lets a model decide at runtime
that it needs another tool. This is the single largest functional gap between
the current code and the loop described in #22.

### 6. Model provider interface **[N]**

The Engine must be able to reason, not only to execute. To keep `auradesk-core`
free of HTTP and provider SDKs, the model is reached through a contract owned
by core and implemented outside it.

```rust
// crates/auradesk-core/src/domain/model_provider.rs  (proposed)
pub trait ModelProvider: Send + Sync {
    /// A non-streaming completion, used by the planner and the evaluator.
    fn complete(&self, request: &ModelRequest) -> Result<ModelResponse, CoreError>;

    /// A streaming completion, used by the chat surface.
    fn stream(&self, request: &ModelRequest) -> Result<ModelStream, CoreError>;
}

pub struct ModelRequest {
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,     // only the *selected* tools, never the whole catalog
    pub max_output_tokens: usize,
}

pub struct ModelResponse {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,   // the provider's requested calls
    pub usage: Option<TokenUsage>,
}
```

Rules attached to this contract:

- **[N]** The provider receives only the tools chosen by the registry
  selection layer (#25). The full catalog is never sent.
- **[N]** The Engine consumes `tool_calls` and turns them into steps; it does
  not re-implement a provider's function-calling schema.
- **[N]** `auradesk-core` gains **no** HTTP dependency. The provider is
  implemented in `crates/auradesk` (which already depends on `reqwest`), and
  the Engine receives it by trait object.
- **[N]** Provider selection and credentials stay in settings
  (`hindsight`-style provider keys already exist for chat); the Engine never
  reads an API key.

### 7. Planning

Two planners, one interface.

```rust
// crates/auradesk-core/src/domain/planner.rs  (proposed)
pub trait Planner: Send + Sync {
    fn plan(&self, request: &PlanRequest) -> Result<ExecutionPlan, CoreError>;
}
```

- **[A]** `RulePlanner` (today's `plan_goal`) is deterministic: it matches the
  goal text against intents and emits a fixed opening sequence
  (recall memories → assemble context) plus intent-specific steps (knowledge
  query, browser, window focus, shell). It needs no model and is fully
  reproducible — this is what makes the current tests deterministic.
- **[N]** `ModelPlanner` asks a `ModelProvider` for a plan and **parses it
  into `ExecutionPlan`**. The model's answer is never trusted as text: the
  parser validates step ids, dependencies, tool names and the tool schema, and
  rejects the plan if it references an unknown tool or a tool outside the
  selected set.
- **[N]** The plan produced by the model is a *proposal*: it is validated,
  stored, and — like any mutating step — passes the approval gate before it
  executes.
- **[N]** The planner output is recorded as a `plan_created` event with the
  planner id and the raw proposal, so a plan can be explained after the fact.

### 8. Context management

**[A]** The context of a turn is assembled by `ContextEngineService` over seven
layers — system, user, session, recent, retrieved, working, tool — with a
token budget per session and compression of older turns into a persistent
semantic summary.

**[N]** The Engine reads context through this service; it does not build
prompts itself. **[G]** The Engine does not consume it *yet*: the loop today
executes a fixed plan and never assembles a `ContextPackage`.

**[N]** The Engine consumes a `ContextPackage` (already produced by the
service) and hands it to the `ModelProvider` as `ModelRequest.system` +
messages. The Engine never re-implements budgeting or compression.

### 9. Memory integration (Hindsight stays independent)

The mission requirement is that Hindsight remains *independent infrastructure*
and that the Engine consumes memory through well-defined internal contracts.
Today the unified memory layer (`auradesk/src/memory.rs`) is correct in shape
(`trait MemorySource`, normalized hits, de-duplication, offline reporting) but
lives **above** `auradesk-core`, so `auradesk-core` cannot depend on it
without inverting the dependency of ADR-0002.

**[N]** A narrow port is introduced in core:

```rust
// crates/auradesk-core/src/domain/memory_port.rs  (proposed)
pub trait MemoryPort: Send + Sync {
    /// Memories relevant to the current goal/session.
    fn recall(&self, query: &MemoryQuery) -> Result<Vec<MemoryHit>, CoreError>;
    /// Persist a completed experience (what happened, what was learned).
    fn retain(&self, experience: &Experience) -> Result<(), CoreError>;
}
```

- **[N]** `MemoryPort` is implemented in `crates/auradesk` by the existing
  unified memory layer, which already fans out to Hindsight, LightRAG and the
  local SQLite mirror. **No** Hindsight-specific concept crosses into core.
- **[N]** `recall` and `retain` are the only two operations the Engine needs.
  Retrieval, insertion, knowledge update, contextualization and prior
  experience retrieval are all expressed through them — the port is narrow on
  purpose, so Hindsight can evolve behind it (this is the whole point of the
  separate Hindsight workstream).
- **[A]** The separation is mandatory and already stated by #24:
  memory records *what happened / was learned*; a skill records *how to
  perform* a procedure.
- **[N]** The Engine writes experiences at the end of a run: goal, steps
  executed, tools used, outcome, failures — the raw material for the
  post-task learning loop (#24). The learning loop itself is a later stage and
  is **out of scope** for this ADR.

### 10. State, persistence and recovery

**[A]** Two tables carry the Engine's durable state:

- `agent_runs` (`V013`) — the run: goal, plan JSON, status, result summary,
  tool calls, timestamps.
- `agent_events` (`V017`, uncommitted) — the append-only audit trail:
  `run_id`, `session_id`, `agent_role`, `event_type`, `step_id`, `tool_name`,
  `detail_json`, `created_at`, indexed by `(run_id, created_at)`.

**[A]** `AgentLoop::restore_from_db` rebuilds a run (plan, status, tool calls,
events) from SQLite, so a run survives an application restart.

**[G]** The `agent_runs.status` CHECK constraint predates the current state
machine. `paused` and `cancelled` cannot be stored; `restore_from_db` maps
`blocked` and `paused` onto `Paused` and treats any unknown value as
`Failed`. A migration widening the constraint is required (proposed
`V018__agent_run_status.sql`); **no migration was applied in this pass**.

**[N]** Recovery semantics: a run found in `running` at startup is *not*
resumed silently. It is marked as interrupted and offered for explicit
resume, because a process can die between "tool executed" and "event
persisted" and the Engine must not repeat a side-effecting tool without the
user's say-so. This mirrors the human-in-the-loop principle of §5.

### 11. Control: cancellation, pause, resume, approval

**[A]** `CancellationHandle` is an `Arc<AtomicBool>` cloned into the run and
into a process-global `ACTIVE_RUNS` map, so a run blocked on I/O can still be
cancelled from the UI thread (`cancel_active_run`).

**[A]** The loop checks the token before each step and between steps, and
emits a `cancelled` event.

**[N]** The token must be propagated *into* the tool handler, not only checked
around it. A tool that spawns a child process (shell, browser, MCP server)
must receive the handle and terminate its child. `crates/auradesk/src/hermes.rs`
already implements this pattern for the streaming chat process; the Engine
reuses it rather than inventing a second one. **[G]** not yet wired for
registry tools.

**[A]** `pause()` moves a running/planned run to `Paused`; `resume()` moves a
paused/approval-gated run back to `Running` and emits a `resumed` event.

### 12. Error handling

- **[A]** Tool errors are step-local. The step is marked `Failed` with the
  error message; the loop may retry a step up to `max_retries_per_step`
  (default 2) when `auto_retry_errors` is on.
- **[A]** A tool timeout is distinguished from a tool failure by the
  `agent_step_timeout:` prefix.
- **[A]** The mock executor reports `agent_executor_busy` / `agent_executor_poisoned`
  instead of blocking the next step.
- **[N]** The Engine distinguishes three error classes and must not flatten
  them: **recoverable** (retry), **gated** (needs a human), and **fatal**
  (abort the run). Only the first class is retried automatically.

### 13. Observability

**[A]** Every meaningful transition emits a typed `AgentEventType`
(`run_started`, `plan_created`, `step_started`, `tool_invoked`, `tool_result`,
`step_completed`, `step_failed`, `awaiting_approval`, `resumed`, `cancelled`,
`run_completed`, `run_failed`) and is persisted in `agent_events`.

**[A]** The event trail is exposed read-only over IPC (`agents_events_list`)
and read back by `restore_from_db`.

**[G]** Missing: per-run timing and token accounting, and a correlation id
that ties a run to the chat turn that started it. `agent_runs.session_id`
carries the session, but the UI has no run↔turn link.

**[N]** Observability must expose *actions*, never private reasoning: the
Control Center shows which tool ran with which arguments and what it
returned — not the model's internal deliberation (issue #30).

### 14. Security and isolation

- **[A]** Every tool carries a permission and an approval policy in the
  registry; `preflight` enforces it before dispatch.
- **[A]** Mutations never write to state tables directly — they go through the
  proposal/approval flow of ADR-0011.
- **[A]** The registry isolates a broken capability: a failing tool is
  recorded as an error and the loop continues.
- **[G]** There is no process-level sandbox. The runbook's S4 (ephemeral
  Podman sandbox) is unimplemented. Until it exists, shell and browser tools
  must stay in `require_approval` and the Engine must not run them unattended.
- **[N]** The Engine must never carry credentials. The provider holds the API
  key, the registry holds the MCP/plugin configuration; the Engine only ever
  sees tool names and JSON arguments.

### 15. Concurrency, async and streaming

- **[N]** **Concurrency.** One run executes on one thread at a time. The
  Engine does not parallelize independent steps inside a plan in this version;
  the DAG is a *dependency* structure, not a parallel-execution contract.
  Parallel steps would multiply the risk of duplicate side effects and would
  require a per-step idempotency story that does not exist yet. Concurrent
  *runs* are allowed and isolated: each run has its own plan, its own events,
  its own cancellation handle.
- **[N]** **Async.** The Engine is synchronous and blocking by design
  (`auradesk-core` has no async runtime). Hosts run it off the UI thread
  (`tauri::async_runtime::spawn_blocking` in the IPC commands) and the
  deadline-aware executor moves slow work to a worker thread. This matches
  ADR-0006 (in-process scheduler) and keeps the core framework-agnostic.
- **[N]** **Streaming.** Token streaming belongs to the chat surface, not to
  the loop. The Engine streams *events*, not tokens: a host subscribes to the
  event trail to render progress. A model-driven loop (§6) that must stream
  intermediate model output to the UI does so by emitting `tool_invoked` /
  `tool_result` events, not by interleaving raw model tokens into the run
  record.
- **[A]** Persistence is per-step and per-event, so a crash loses at most the
  step in flight — which recovery (§10) treats as a human decision.

### 16. Explicitly out of scope

- Replacing the external chat path; `hermesApi.sendMessage` keeps working.
- The post-task learning loop and skill proposal generation (#24 §"loop de
  aprendizado").
- Parallel step execution and any sandboxing (S4).
- A UI redesign of the Control Center; the IPC surface of the Engine is what
  the UI consumes.

---

## Known gaps (state of the implementation vs. this ADR)

| # | Gap | Where | Severity |
|---|---|---|---|
| G-1 | No `ModelProvider` contract; the Engine cannot call a model | core | high |
| G-2 | No model-driven planner; `plan_goal` is keyword rules | `application/agents.rs` | high |
| G-3 | Two plan types (`PlanStep` vs `AgentPlanStep`); persisted plan ≠ executed plan | core | medium |
| G-4 | `agent_runs.status` cannot store `paused`/`cancelled` | `V013` schema | medium |
| G-5 | Unified memory layer sits above `auradesk-core`; no `MemoryPort` in core | `auradesk/src/memory.rs` | high |
| G-6 | No tool-calling protocol: the model cannot request a tool at runtime | core | high |
| G-7 | Cancellation is not propagated into tool handlers / child processes | core + `hermes.rs` pattern | medium |
| G-8 | No per-run metrics/tokens; no run ↔ chat-turn correlation | core | low |
| G-9 | No MCP exposure of the Engine ("the same runtime serves the MCP server") | `auradesk-mcp` | medium |
| G-10 | Duplicate plan representation leaks into the API (`AgentRunRecord.plan` vs `ExecutionPlan`) | core | low |
| G-11 | The Engine never assembles a `ContextPackage`; context and run are disconnected | core | medium |

---

## Open decisions — approval required

These are the decisions this ADR proposes that are **not** covered by an
approved issue. Each one needs an explicit answer before the corresponding
code is written.

1. **Model-driven planner as the default, or opt-in?**
   Recommended: opt-in per agent/session, with the rule planner as the
   fallback. The rule planner is deterministic and free; a model planner costs
   a round trip and can produce an invalid plan.
2. **Where the `ModelProvider` implementation lives.**
   Recommended: in `crates/auradesk` (already depends on `reqwest`), injected
   into the Engine as a trait object, so `auradesk-core` stays dependency-free.
3. **Memory port in core vs. memory adapter in core.**
   Recommended: port in core (narrow, two methods), adapter outside. A fuller
   `MemorySource` port in core would drag Hindsight/LightRAG concepts into
   core and undo the separation the Hindsight workstream needs.
4. **Where the `MemoryPort` implementation lives.**
   Recommended: reuse the existing unified layer in `crates/auradesk/src/memory.rs`
   rather than writing a second Hindsight client.
5. **Step-level parallelism.**
   Recommended: not in this version (see §15). Revisit once tools expose
   idempotency keys.
6. **Migration for `paused`/`cancelled`.**
   Recommended: a dedicated `V018` widening the CHECK constraint, applied
   separately from the code change and never automatically during a review.

---

## Consequences

**Positive**

- The Engine becomes a first-class product asset: the desktop app, the MCP
  server, automations and tests drive the same runtime, as #22 requires.
- Plans become inspectable data: the Control Center can show *what* the agent
  will do before it does it, and the audit trail survives restarts.
- Hindsight, LightRAG and the local mirror stay swappable behind a narrow
  port; the separate Hindsight workstream is not blocked by, and does not
  block, the Engine.
- No new framework dependency. The Engine is plain Rust over plain SQLite.

**Negative / risks**

- A `ModelProvider` contract plus a planner parser is a real surface area to
  maintain, and providers disagree about tool-call shapes.
- Keeping core free of HTTP means the Engine cannot be exercised end-to-end
  without an injected provider — tests must use a fake provider (the existing
  `MockToolExecutor` pattern extended).
- Two plan representations (§4) must be collapsed before the Engine can be
  considered coherent; leaving both invites divergence.
- Without the status migration (§10), `paused` and `cancelled` remain
  write-only in memory — the UI would show a stale state.

**Follow-up**

- The gap list (G-1..G-11) is the backlog for the next engine iterations,
  ordered by dependency: `ModelProvider` (G-1) → planner parser (G-2, G-6) →
  plan unification (G-3) → `MemoryPort` (G-5) → context consumption (G-11) →
  status migration (G-4) → cancellation propagation (G-7) → MCP exposure
  (G-9) → metrics (G-8).
