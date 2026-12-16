# AE-06 — Dynamic Context Engine & NEXORA

**Status:** Implementado e validado (`cargo check --workspace`, `ae_06_dynamic_context` 2/2 PASS)  
**Data:** 2026-12-16  
**Decisões:** `DEC-06`, `DEC-14`.

## Entregas
- `AgentLoopConfig::context_token_budget` (`domain/agent_runtime.rs`, default `16_000`).
- `compact_model_history_with_budget` (`application/agent_runtime.rs`) reutilizando `context_engine::estimate_tokens`, substituindo o corte fixo em 40 mensagens no `AgentLoop::run_with_model_inner`.
- Preservação garantida de `system_prompt`, objetivo inicial, `PendingToolApproval`, fronteiras `Assistant`/`Tool` e `EvidenceLedger`, com resumo `[COMPACTED_HISTORY_SUMMARY]`.
- Degradação segura quando NEXORA está indisponível e zero gravação permanente em `local_memories` pelo `AgentLoop`.
- Testes em `crates/auradesk-core/tests/ae_06_dynamic_context.rs` (2/2 PASS).
