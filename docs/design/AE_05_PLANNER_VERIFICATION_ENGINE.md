# AE-05 — Planner & Verification Engine

**Status:** Implementado e validado (`cargo check --workspace`, `ae_05_planner_verification`)  
**Data:** 2026-12-16  
**Decisão:** `DEC-05`.

## Entregas
- Novo módulo `crates/auradesk-core/src/application/planner.rs`:
  - `GoalComplexityRouter::needs_formal_plan`: preserva caminho rápido reativo para consultas simples.
  - `Planner::build_plan`, `Planner::validate_dag` (detecção de ciclos por DFS 3 cores e validação de dependências) e `Planner::replan_on_failure` (replanejamento controlado em falha de etapa).
  - `VerificationEngine::verify` e `CompletionCriterion`: valida etapas do `ExecutionPlan` e evidências no `EvidenceLedger` (`AgentTaskState`), impedindo conclusão baseada apenas em resposta textual quando critérios/evidências falham ou estão ausentes.
- Testes em `crates/auradesk-core/tests/ae_05_planner_verification.rs`.
