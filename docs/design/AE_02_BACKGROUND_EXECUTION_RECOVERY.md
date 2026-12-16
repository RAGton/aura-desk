# AE-02 — Background Execution & Recovery

**Status:** Implementado e validado (`cargo check --workspace`, `ae_02_background_recovery` 3/3 PASS)  
**Data:** 2026-12-16  
**Decisões:** `DEC-02`, `DEC-10`.

## Entregas
- `AgentExecutionStatus::{Interrupted, Recoverable}` em `crates/auradesk-core/src/domain/agent_runtime.rs` (mapeados para `"paused"` no SQLite `agent_runs.status` mantendo estado exato no `plan_json`/`ExecutionCheckpoint`).
- `ExecutionRuntime` (`ExecutionRuntimeConfig { max_concurrent_runs: 4 }`, `acquire_session_lock`, `acquire_concurrency_slot`, `reconcile_orphans`, `spawn_run`) e `register_active_run_with_runtime` em `crates/auradesk-core/src/application/agent_runtime.rs`.
- `ProcessManager::terminate_all` (`terminal.rs`) e `ToolRuntimeService::terminate_all_processes` (`tool_runtime.rs`) integrados ao `cancel_active_run` para evitar processos filhos órfãos.
- Startup reconciliation em `crates/auradesk/src/runtime.rs` (`ExecutionRuntime::reconcile_orphans(&db)`).
- Novos comandos IPC `agents_run_start_background` e `agents_run_get` em `crates/auradesk/src/ipc/agents.rs` (preservando `agents_run_with_model` e `agents_step_approve`).
- Testes em `crates/auradesk-core/tests/ae_02_background_recovery.rs` (3/3 PASS).
