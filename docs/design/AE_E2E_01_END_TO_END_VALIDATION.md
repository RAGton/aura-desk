# AE-E2E-01 — End-to-End Integration, Runtime Validation & Refinement

**Status:** Executado e validado (`ae_e2e_01_full_pipeline` 5/5 PASS, `ae_01`..`ae_09` + regressões 51/51 PASS, Frontend Vitest + `tsc` + `vite build` PASS)  
**Data:** 2026-12-16  
**Escopo:** Auditoria de integração real ponta a ponta, correções de integração encontradas e suíte E2E sobre servidor HTTP local (`TcpListener`) + `ReqwestProviderTransport`.

---

## 1. Fluxo E2E Validado

```mermaid
flowchart LR
    UI["AuraChatPanel (startBackgroundRun + agent-stream/progress)"] --> IPC["Tauri IPC (agents_run_start_background / getRun / step_approve)"]
    IPC --> RT["ExecutionRuntime (Lock sessão + Limite global + Reconcile)"]
    RT --> Loop["AgentLoop Único (Observe -> Reason -> Act -> Verify)"]
    Loop --> Prov["OpenAiModelProvider + ReqwestProviderTransport (SSE + Cancel)"]
    Loop --> Plan["Planner + VerificationEngine"]
    Loop --> Ctx["compact_model_history_with_budget + MemoryPort"]
    Loop --> Tool["ToolRuntimeService + ToolProfile + Truncator + Permission Manager"]
    Tool --> Sub["MCP stdio / DesktopRuntime / LinuxSandboxBackend"]
```

## 2. Gaps Encontrados e Correções Realizadas na AE-E2E-01
1. **`AuraChatPanel.tsx` desconectado de `agents_run_start_background` / `auradesk://agent-stream`:**
   - Adicionados `startBackgroundRun` e `getRun` em `apps/web/src/lib/ipc.ts` e `apps/web/src/lib/ipcBrowserAura.ts`.
   - Conectado `AuraChatPanel.tsx` ao listener `auradesk://agent-stream` (deltas incrementais deduplicados por `assistant-${runId}`) e ao fluxo `startBackgroundRun` + `getRun` no runtime Tauri, preservando compatibilidade com `runWithModel` em testes browser/jsdom.
2. **Cancelamento HTTP SSE em EOF (`stream_openai_chat_sse`):**
   - Detectado no `E2E-04` que quando o servidor encerrava o socket logo após `cancel_active_run`, `stream_openai_chat_sse` retornava `Ok` em vez de `ModelErrorKind::Cancelled`. Corrigido com verificação explícita de `cancellation.is_cancelled()` antes de finalizar o stream.
3. **Retomada após aprovação (`agents_step_approve`) sem sinks de stream/progress:**
   - Adicionado `AgentRunService::approve_step_and_resume_with_model_and_sinks` (`agent_runtime.rs`) e conectado em `crates/auradesk/src/ipc/agents.rs`.
4. **`Planner` e `VerificationEngine` desconectados do `AgentLoop`:**
   - Conectados `Planner::validate_dag` e `VerificationEngine::verify` dentro de `AgentLoop::run_with_model_inner` quando `self.plan.steps` não está vazio.

## 3. Resultados Reais Executados
- `crates/auradesk/tests/ae_e2e_01_full_pipeline.rs`: **5/5 PASS** (`e2e_01_background_http_sse_streaming_and_persistence`, `e2e_02_tool_execution_with_profile_visibility_and_backend_auth`, `e2e_03_hitl_approval_and_rejection_over_http_provider`, `e2e_04_and_05_background_cancellation_and_startup_recovery`, `e2e_advanced_planner_verification_connected_to_agent_loop_and_subsystems`).
- `crates/auradesk-core` (`ae_01`..`ae_09` + `agent_orchestrator_p3` + `tool_runtime_p0`): **51/51 PASS**.
- `apps/web` (`tsc --noEmit`, `vitest run` incluindo teste Tauri background em `sessionExecution.test.tsx`, `vite build`): **PASS**.
- **NOT TESTED nesta sessão:** janela gráfica Tauri/WebKitGTK live, `nix build`, APIs externas reais de LLM e serviço NEXORA live.
