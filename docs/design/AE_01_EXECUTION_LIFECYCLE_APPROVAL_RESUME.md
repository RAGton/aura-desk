# AE-01 — Execution Lifecycle & Approval Resume

**Status:** Implementado e validado com testes automatizados (`MockModelProvider`)  
**Data:** 2026-12-16  
**Referências:** `DEC-01`, `DEC-09`, `DEC-10`, `AGENT_ENGINE_ROADMAP.md`, `AGENT_ENGINE_TARGET_ARCHITECTURE.md`.

---

## 1. Problema Original
Em execuções baseadas em modelo (`agents_run_with_model`), quando uma ferramenta exigia aprovação (`ERR_APPROVAL_REQUIRED`), o `AgentLoop` pausava em `AwaitingApproval` e persistia o `PendingToolApproval`, mas `AgentRunService::approve_step` apenas marcava `approved = true` no SQLite e retornava sem retomar `run_with_model_context`. Além disso, `agents_run_resume` chamava o fluxo legado `AgentLoop::run` sem `ModelProvider`.

## 2. Arquitetura Implementada
- **`ExecutionCheckpointManager`** (`crates/auradesk-core/src/application/agent_runtime.rs`):
  - Cria snapshots versionados (`CHECKPOINT_VERSION = 1`) em `ExecutionCheckpoint` (`crates/auradesk-core/src/domain/agent_runtime.rs`) com `integrity_hash` (SHA-256), `run_id`, `session_id`, `bank_scope`, `status`, `iteration`, `provider_kind`, `model_id`, `system_prompt` e `timestamp`.
  - **Zero segredos:** Credenciais continuam resolvidas em runtime via `SecretStore` + `ProviderRuntimeResolver`.
  - Valida versão, identidade (`run_id`, `session_id`) e `integrity_hash` antes da restauração.
- **Idempotência e Reconciliação (`ToolExecutionRecord` / `ToolExecutionPhase`):**
  - Rastreia transições por `tool_call_id` e `args_hash`: `ApprovalRequested` -> `ApprovalGranted` -> `ExecutionStarted` -> `ExecutionCompleted` -> `ExecutionResultPersisted` (ou `Rejected` / `NeedsReconciliation`).
  - Operações já em `ExecutionResultPersisted` não são reexecutadas na retomada.
  - Operações em `ExecutionStarted` sem resultado persistido marcam `AgentExecutionStatus::NeedsReconciliation` sem repetição automática.
- **Retomada no Fluxo com Modelo:**
  - `AgentRunService::approve_step_and_resume_with_model` valida o checkpoint, registra aprovação ou rejeição (`APPROVAL_REJECTED` devolvido ao modelo) e retoma `AgentLoop::run_with_model_context`.
  - `agents_step_approve` (`crates/auradesk/src/ipc/agents.rs`) detecta runs baseados em modelo (`is_model_pending`), resolve o `ModelProvider` via `ProviderRuntimeResolver` e chama `approve_step_and_resume_with_model`.

## 3. Testes Executados (AE-01B)
- `crates/auradesk-core/tests/ae_01_approval_resume.rs` (**6/6 PASS**):
  - `checkpoint_validation_rejects_tampered_hash_version_and_identity` — PASS
  - `model_run_pauses_on_approval_persists_checkpoint_and_resumes_to_completion` — PASS (valida descarte de memória, restauração via SQLite, execução única, preservação do histórico e `Completed`)
  - `model_run_rejection_informs_model_without_executing_tool` — PASS
  - `uncertain_execution_started_without_result_marks_needs_reconciliation` — PASS (corrigido: `approve_step_and_resume_with_model` não sobrescreve mais `ExecutionStarted` com `ApprovalGranted`)
  - `tampered_arguments_after_approval_request_are_rejected_without_execution` — PASS
  - `duplicate_approval_on_completed_run_is_rejected` — PASS
- `crates/auradesk-core/tests/agent_orchestrator_p3.rs` — **10/10 PASS**
- `crates/auradesk-core/tests/tool_runtime_p0.rs` — **11/11 PASS**
- `direnv exec . cargo check --workspace` — **PASS**

### Causa Raiz da Falha Corrigida na AE-01B
`approve_step_and_resume_with_model` sobrescrevia incondicionalmente `ToolExecutionPhase::ExecutionStarted` para `ApprovalGranted` antes de entrar em `run_with_model_inner`, fazendo o loop reexecutar a ferramenta e falhar por falta de resposta mockada (`Failed`) em vez de detectar `ExecutionStarted` e retornar `NeedsReconciliation`. A guarda `already_started_or_beyond` corrigiu a transição.

## 4. Limitações e Pendências para AE-02
- `agents_step_approve` ainda executa a retomada dentro de `spawn_blocking` da chamada IPC (o desacoplamento para worker assíncrono em background pertence à **AE-02**).
- Reconciliação automática de runs `Running` órfãos no startup pertence à **AE-02**.
