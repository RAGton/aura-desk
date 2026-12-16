# ROADMAP ESTRATÉGICO DO AGENT ENGINE — AURADESK (AURA)

- **Status da Revisão:** Implementação AE-01B-FINAL até AE-09 concluída em `auradesk-core` e `auradesk` (ver relatórios `docs/design/AE_01..AE_09_*.md`)
- **Data:** 2026-12-16
- **Escopo da Revisão:** Consolidação do plano de `AE-02`, `AE-03`, `AE-04`, `AE-06`, `AE-07` e `AE-09` incorporando conceitos adaptados do Google Antigravity SDK (`ToolProfile`, Visibilidade vs. Autorização em Runtime, `ToolOutputTruncation`, `RunCommand` em 4 camadas, `SKILL.md`), preservando `AE-01`/`AE-01B` e a independência do NEXORA.
- **Documentos Relacionados:** [ANTIGRAVITY_SDK_ARCHITECTURE_ANALYSIS.md](../audits/ANTIGRAVITY_SDK_ARCHITECTURE_ANALYSIS.md), [AGENT_ENGINE_GAP_ANALYSIS.md](./AGENT_ENGINE_GAP_ANALYSIS.md), [AGENT_ENGINE_TARGET_ARCHITECTURE.md](./AGENT_ENGINE_TARGET_ARCHITECTURE.md), [AGENT_ENGINE_ARCHITECTURAL_DECISIONS.md](./AGENT_ENGINE_ARCHITECTURAL_DECISIONS.md).

---

## 1. VISÃO E PRINCÍPIOS

- **Um único `AgentLoop` central:** Especializações (coding, Linux/NixOS, Proxmox, desktop) são carregadas dinamicamente via `ToolProfile`, `SkillRegistry` e `ContextEngineService`, nunca duplicando o loop.
- **Separação de estado:** AuraDesk (SQLite: `AgentRun`, `ExecutionCheckpoint`, sessões, políticas) vs. NEXORA (memória cognitiva via API HTTP loopback oficial, sem acesso direto ao Postgres e sem escrita permanente em `local_memories`).
- **Segurança no backend Rust:** `ToolProfile` / `CapabilityVisibility` controla apenas exposição ao modelo; `Permission Manager` (`ToolRuntimeService::authorize` + `ToolPolicyService`) decide autorização em runtime.
- **Preservação do Lifecycle `AE-01`/`AE-01B`:** Checkpoints versionados, `args_hash`, `ToolExecutionRecord` e estado `NeedsReconciliation` não podem ser quebrados pelas fases seguintes.

---

## 2. GRAFO E MATRIZ DE DEPENDÊNCIAS ATUALIZADOS

```mermaid
flowchart LR
    AE01["AE-01/01B: Lifecycle & Checkpoint Resume (P0 - Implementado)"] --> AE02["AE-02: Background Runtime & Idempotency (P0 - Planejado)"]
    AE02 --> AE03["AE-03: Streaming & Capabilities (P1 - Planejado)"]
    AE02 --> AE04["AE-04: Tool Profiles, Truncation & MCP (P1 - Planejado)"]
    AE02 --> AE05["AE-05: Planner & VerificationEngine (P1 - Planejado)"]
    AE02 --> AE06["AE-06: Dynamic Context & NEXORA (P2 - Planejado)"]
    AE04 --> AE06
    AE04 --> AE07["AE-07: Skills SKILL.md & Especializações (P2 - Planejado)"]
    AE06 -.->|"Orçamento de contexto e refs lazy"| AE07
    AE04 --> AE08["AE-08: Desktop Runtime (P3 - Planejado)"]
    AE07 --> AE08
    AE03 --> AE09["AE-09: Hardening, Sandbox OS & Production (P3 - Planejado)"]
    AE04 --> AE09
    AE05 --> AE09
    AE06 --> AE09
    AE07 --> AE09
```

**Impactos identificados pela análise `AE-REFERENCE-01`:**
1. **`AE-02` não é bloqueada** por `ToolProfile`, `ToolOutputTruncation`, `SKILL.md` ou `SandboxBackend`, mas precisa expor `ActiveRunRegistry`, cancelamento real propagado ao `ProcessManager` e contrato de `raw_output`/`model_output` compatível com checkpoints.
2. **`AE-03` interage com `AE-04` e `AE-06`**: streaming (`auradesk://agent-stream`) deve persistir apenas a resposta final após `truncation`/budgeting, sem duplicar deltas e respeitando cancelamento HTTP real.
3. **`AE-04` -> `AE-06`**: o contrato `ToolOutputTruncation` (`raw_output`, `model_output`, `truncation_metadata`) nasce na fronteira de execução de ferramentas (`AE-04`) e alimenta o orçamento de tokens por camada do `ContextEngineService` (`AE-06`).
4. **`AE-04` + `AE-06` -> `AE-07`**: `SkillRegistry` consome `ToolProfile` (`AE-04`) e respeita o orçamento/carregamento lazy do `ContextEngineService` (`AE-06`).

---

## 3. FASES DO ROADMAP

### AE-01 / AE-01B — Execution Lifecycle & Approval Resume (P0 | Status: Implementado em código, ver [AE_01_EXECUTION_LIFECYCLE_APPROVAL_RESUME.md](../design/AE_01_EXECUTION_LIFECYCLE_APPROVAL_RESUME.md))
- **Resumo:** `ExecutionCheckpointManager` versionado com SHA-256, `ToolExecutionRecord`/`ToolExecutionPhase`, `NeedsReconciliation` e `approve_step_and_resume_with_model` preservando `run_with_model_context`.
- **Pendência herdada para `AE-02`:** Retomada ainda executa em `spawn_blocking` no IPC e falta reconciliação automática de runs `Running` órfãos no startup.

---

### AE-02 — Background Execution Runtime (P0 | Status: Planejado | Complexidade: Alta)
1. **Objetivo:** Desacoplar execução e retomada do IPC síncrono, gerenciar execuções ativas em background com recuperação no startup, lock por sessão e propagação de cancelamento.
2. **Problemas que resolve:** Bloqueio de chamadas IPC (`agents_run_with_model`, `agents_step_approve`), impossibilidade de trocar de janela/sessão com segurança durante execuções longas e ausência de reconciliação de runs `Running` órfãos após fechamento abrupto.
3. **Pré-requisitos:** `AE-01` e `AE-01B` operacionais (`ExecutionCheckpointManager`, `ToolExecutionRecord`).
4. **Contratos envolvidos:** `AgentRunStatus` (`Running`, `AwaitingApproval`, `Interrupted`, `Recoverable`, `NeedsReconciliation`, `Completed`, `Failed`, `Cancelled`), `ActiveRunRegistry`, `CancellationHandle`, `ToolExecutionRecord`, `auradesk://agent-progress`.
5. **Módulos provavelmente afetados:** `crates/auradesk-core/src/application/agent_runtime.rs`, `crates/auradesk-core/src/domain/agent_runtime.rs`, `crates/auradesk-core/src/infrastructure/tool_runtime/terminal.rs` (`ProcessManager`), `crates/auradesk/src/ipc/agents.rs`, `apps/web/src/features/aura-chat/AuraChatPanel.tsx`.
6. **Decisões arquiteturais necessárias:** `DEC-02` (pool + `Semaphore` configurável + lock lógico por `session_id`), `DEC-10` (política de efeitos externos sem resultado persistido). Impacto de `AE-04`/`AE-09`: cleanup de processos filhos do `ProcessManager` precisa estar vinculado ao `CancellationHandle` e ao shutdown do runtime.
7. **Dependências com outras fases:** Depende de `AE-01`; desbloqueia `AE-03`, `AE-04`, `AE-05` e `AE-06`. Não deve ser bloqueada por `ToolProfile` ou `SKILL.md`.
8. **Riscos de regressão:** Quebra de retomada em `agents_step_approve`, race condition entre duas execuções na mesma sessão, processos órfãos em `ProcessManager` após cancelamento.
9. **Testes unitários:** Transições de estado (`Running` -> `Interrupted`/`Recoverable`/`NeedsReconciliation`), `Semaphore` de concorrência global, lock por `session_id`, idempotência de `ToolExecutionRecord`.
10. **Testes de integração:** Encerramento simulado durante execução + reconciliação no startup; cancelamento durante execução de ferramenta; duas requisições concorrentes na mesma sessão vs. sessões distintas; aprovação retomada em background.
11. **Critérios objetivos de aceite:** `agents_run_with_model` e `agents_step_approve` retornam `run_id`/ack sem bloquear o loop completo no IPC; startup reconcilia runs órfãos sem reexecutar ferramentas não-idempotentes em `ExecutionStarted`; testes de regressão `ae_01_approval_resume` preservados.
12. **Fora de escopo:** Streaming de deltas (`AE-03`), `ToolProfile` (`AE-04`), sandbox de sistema operacional (`AE-09`), `SKILL.md` (`AE-07`).

---

### AE-03 — Provider Streaming & Resilience (P1 | Status: Planejado | Complexidade: Alta)
1. **Objetivo:** Entregar streaming ponta a ponta guiado por capabilities explícitas e persistidas, com cancelamento HTTP real e retry/backoff seguro.
2. **Problemas que resolve:** `provider_runtime.rs` fixado em `"stream": false`, ausência de feedback incremental de texto/reasoning na UI e risco de duplicação ou retry inseguro em providers heterogêneos.
3. **Pré-requisitos:** `AE-02` (execução em background e `CancellationHandle` assíncrono).
4. **Contratos envolvidos:** `auradesk://agent-stream` (deltas por `run_id` e `iteration`), `auradesk://agent-progress` (estado), `ModelCapabilities` (`supports_streaming`, `supports_reasoning`, `supports_tools`, `capabilities_source`, `capabilities_confidence`).
5. **Módulos provavelmente afetados:** `crates/auradesk-core/src/infrastructure/provider_runtime.rs`, `crates/auradesk-core/src/infrastructure/minimax_provider.rs`, `crates/auradesk-core/src/infrastructure/model_discovery.rs`, `crates/auradesk-core/src/application/agent_runtime.rs`, `crates/auradesk/src/ipc/agents.rs`, `apps/web/src/features/aura-chat/AuraChatPanel.tsx`.
6. **Decisões arquiteturais necessárias:** `DEC-03` e `DEC-12` (persistência e consumo de capabilities de ADR-0018). Relação com `AE-04`/`AE-06`: resposta final persistida e `ToolOutputTruncation` não devem duplicar conteúdo já emitido em deltas.
7. **Dependências com outras fases:** Depende de `AE-02`; alimenta `AE-09`.
8. **Riscos de regressão:** Duplicação de mensagens entre deltas e persistência no SQLite; vazamento de segredos em logs de erro HTTP; retry repetindo chamadas não idempotentes.
9. **Testes unitários:** Fallback não-streaming quando `supports_streaming = false` ou baixa confiança; parser de chunks SSE/stream; redação de segredos em erros de transporte.
10. **Testes de integração:** Streaming simulado com `MockModelProvider` verificando ordem por `run_id`/`iteration`, cancelamento HTTP no meio do stream e ausência de duplicação na resposta final persistida.
11. **Critérios objetivos de aceite:** Providers com `supports_streaming` fazem streaming real em `auradesk://agent-stream`; demais usam fallback sem erro; cancelamento interrompe o request HTTP; resposta final persistida uma única vez.
12. **Fora de escopo:** Alteração de `ProviderRuntime` multi-provider fora do contrato de streaming, compactação de contexto (`AE-06`).

---

### AE-04 — Tool Intelligence, Profiles, Truncation & MCP Outbound (P1 | Status: Planejado | Complexidade: Alta)
1. **Objetivo:** Introduzir `ToolProfile` (visibilidade), formalizar separação Visibilidade vs. Autorização em Runtime, implementar `ToolOutputTruncation`, política de concorrência por ferramenta e cliente MCP outbound `stdio`.
2. **Problemas que resolve:** Exposição indiferenciada de schemas ao modelo, ausência de orçamento de tokens na saída de ferramentas, falta de metadados de concorrência para paralelismo seguro e desconexão do `register_mcp_plugins` sem executor outbound.
3. **Pré-requisitos:** `AE-02` (background runtime e cancelamento).
4. **Contratos envolvidos:** `ToolProfile` / `CapabilityProfile` / `ResolvedCapabilities`, `ToolConcurrencyPolicy` (`read_only`, `idempotent`, `resource_scope`, `max_concurrency`, `requires_approval`), `ToolOutputTruncation` (`raw_output`, `model_output`, `truncation_metadata`), `RunCommandConfig` (`enable_daemons`, `timeout_ms`), `McpClient` (`stdio`).
5. **Módulos provavelmente afetados:** `crates/auradesk-core/src/domain/capability_registry.rs`, `crates/auradesk-core/src/application/capability_registry.rs`, `crates/auradesk-core/src/domain/tool_runtime.rs`, `crates/auradesk-core/src/application/tool_runtime.rs`, `crates/auradesk-core/src/infrastructure/tool_runtime/terminal.rs`, novo módulo `mcp_client`, `crates/auradesk-core/src/application/agent_runtime.rs`.
6. **Decisões arquiteturais necessárias:** `DEC-04` (MCP outbound `stdio` com risco inicial `High`), `DEC-11` (política de concorrência por ferramenta), `DEC-13` (Visibilidade vs. Autorização), `DEC-14` (Truncamento de saída).
7. **Dependências com outras fases:** Depende de `AE-02`; fornece contratos de visibilidade e truncamento para `AE-06`, `AE-07`, `AE-08` e `AE-09`.
8. **Riscos de regressão:** `ToolProfile` concedendo permissão por engano; paralelismo causando contenção ou corrupção em arquivos/processos; processos MCP filhos órfãos; truncamento removendo informação crítica sem aviso ao modelo.
9. **Testes unitários:** Composição `ReadOnly`/`Minimal`/`FileTools`/`NonDestructive` e exclusividade `enabled_tools`/`disabled_tools`; `ToolOutputTruncation` por tokens com preservação de prefixo + aviso explícito + redação de segredos; bloqueio de flags perigosas/paths sensíveis em `ToolRuntimeService::authorize`.
10. **Testes de integração:** Execução paralela controlada respeitando `max_concurrency` e `resource_scope`; servidor MCP `stdio` mockado com timeout, cleanup e aprovação HITL via `Permission Manager`; verificação de que ferramenta visível no perfil continua bloqueada/exigindo aprovação na execução.
11. **Critérios objetivos de aceite:** Perfis controlam apenas visibilidade; autorização sempre executa no backend Rust; saídas acima do orçamento geram `model_output` truncado com `truncation_metadata` e aviso ao modelo; cliente MCP `stdio` funcional com lifecycle limpo e mediação HITL.
12. **Fora de escopo:** Sandbox real de kernel/OS (`AE-09`), parser `SKILL.md` (`AE-07`), automação desktop (`AE-08`).

---

### AE-05 — Planner & Verification Engine (P1 | Status: Planejado | Complexidade: Muito Alta)
- *(Mantida conforme revisão `AE-ROADMAP-01`: separação entre `Planner`, `AgentLoop`, `VerificationEngine` e `EvidenceLedger`, preservando caminho rápido para perguntas simples; multi-agent fora de escopo.)*

---

### AE-06 — Dynamic Context & Cognitive Memory (P2 | Status: Planejado | Complexidade: Média-Alta)
1. **Objetivo:** Integrar o `AgentLoop` ao `ContextEngineService` com orçamento de tokens em camadas, compactação segura preservando estado operacional/evidências, consumo de `ToolOutputTruncation` e recall dinâmico do NEXORA.
2. **Problemas que resolve:** `trim_model_history` fixo em 40 mensagens no `AgentLoop`, desconexão entre orçamento de contexto e tamanho das saídas de ferramentas, e recall não seletivo do NEXORA.
3. **Pré-requisitos:** `AE-02` e contrato `ToolOutputTruncation` de `AE-04`.
4. **Contratos envolvidos:** `ContextPackage`, `ActiveContext`, `ToolOutputTruncation` (`AE-04`), `BankAccessScope`, `NexoraMemoryAdapter` + `Outbox`, `ExecutionCheckpoint` (`AE-01`).
5. **Módulos provavelmente afetados:** `crates/auradesk-core/src/application/context_engine.rs`, `crates/auradesk-core/src/application/agent_runtime.rs`, `crates/auradesk-core/src/infrastructure/nexora_outbox.rs`.
6. **Decisões arquiteturais necessárias:** `DEC-06` (token budgeting em camadas), `DEC-14` (política de retenção de `raw_output` vs. `model_output` e evidências).
7. **Dependências com outras fases:** Depende de `AE-02` e `AE-04`; integra-se com `AE-07` e `AE-09`.
8. **Riscos de regressão:** Compactação descartando `system_prompt`, `PendingToolApproval`, `bank_id` ou `EvidenceLedger`; escrita indevida em `local_memories`; vazamento entre banks; estouro de janela em modelos locais.
9. **Testes unitários:** Cálculo de orçamento em camadas (janela validada -> tokenizer quando aplicável -> fallback conservador + margem); compactação preservando invariantes; política de retenção/descarte de `raw_output`.
10. **Testes de integração:** Turnos longos com saídas de ferramentas truncadas e compactação mantendo retomada `AE-01` íntegra; recall dinâmico via HTTP mock do NEXORA respeitando isolamento de `bank_id` e fallback seguro quando NEXORA está indisponível.
11. **Critérios objetivos de aceite:** `AgentLoop` usa `ContextEngineService` em vez de corte fixo em 40 mensagens; zero escrita permanente em `local_memories` pelo Agent Engine; `PendingToolApproval` e `EvidenceLedger` preservados após compactação.
12. **Fora de escopo:** Modificação do serviço NEXORA ou acesso direto ao PostgreSQL, parser de `SKILL.md` (`AE-07`).

---

### AE-07 — Specialization & Skill Architecture (P2 | Status: Planejado | Complexidade: Média)
1. **Objetivo:** Implementar `SkillRegistry` baseado em `SKILL.md` com carregamento lazy, pasta `references/`, resolução acíclica de dependências e ativação dinâmica de `ToolProfile` sobre o mesmo `AgentLoop`.
2. **Problemas que resolve:** `CapabilityRegistry::register_skills` desconectado do `AgentLoop`, impossibilidade de carregar especialidades (Linux/NixOS, Proxmox, coding) sob demanda sem inflar o prompt inicial.
3. **Pré-requisitos:** `AE-04` (`ToolProfile` e `CapabilityVisibility`) e integração de orçamento com `AE-06`.
4. **Contratos envolvidos:** `SkillManifest` (`name`, `description`, `version`, `provenance`, `allowed_tools`, `dependent_tools`, `dependent_skills`), `SkillRegistry`, `ToolProfile` (`AE-04`), `ContextPackage` (`AE-06`).
5. **Módulos provavelmente afetados:** `crates/auradesk-core/src/application/capability_registry.rs`, novo módulo `skill_registry`, `crates/auradesk-core/src/application/context_engine.rs`, `crates/auradesk-core/src/application/agent_runtime.rs`.
6. **Decisões arquiteturais necessárias:** `DEC-07` revisada (`SKILL.md`, `references/`, dependências, ciclos, proveniência e anti-injection).
7. **Dependências com outras fases:** Depende de `AE-04` (base de perfis) e `AE-06` (orçamento de contexto lazy); habilita `AE-08` e alimenta `AE-09`.
8. **Riscos de regressão:** Criação implícita de um segundo loop por Skill; Skill elevando privilégios via `allowed_tools`; ciclos infinitos em `dependent_skills`; prompt injection via skills de `workspace`/`user`.
9. **Testes unitários:** Parser e validador de `SKILL.md`; detecção de ciclos em `dependent_skills`; limites de profundidade/tamanho em `references/`; invalidação de cache por hash/mtime.
10. **Testes de integração:** Ativação sequencial de duas especialidades distintas no mesmo `AgentLoop`; tentativa de Skill solicitar ferramenta restrita sendo barrada pelo `Permission Manager`; carregamento lazy respeitando orçamento do `ContextEngineService`.
11. **Critérios objetivos de aceite:** Um único `AgentLoop` opera múltiplas Skills; `allowed_tools` nunca ignora `ToolPolicyService`; ciclos e referências fora do diretório da Skill são rejeitados; proteção contra prompt injection validada.
12. **Fora de escopo:** Transformar Skills em subagentes independentes, acoplar Skills diretamente ao banco do NEXORA.

---

### AE-08 — Desktop Agent Runtime (P3 | Status: Planejado | Complexidade: Muito Alta)
- *(Mantida conforme revisão `AE-ROADMAP-01`: `xdg-desktop-portal`, `AT-SPI2`, DBus, input controlado e fallback X11 atrás do `Permission Manager`.)*

---

### AE-09 — Reliability, Security & Production Readiness (P3 | Status: Planejado | Complexidade: Alta)
1. **Objetivo:** Consolidar blindagem de produção: abstração de sandbox real de sistema operacional para `run_command`, limites de recursos (CPU/memória/rede), auditoria completa de segredos/logs e testes de abuso/isolamento.
2. **Problemas que resolve:** Ausência de isolamento de kernel/OS para `run_command` (`enable_sandbox` sem backend real), ausência de limites de CPU/memória/rede em processos filhos e necessidade de validação E2E transversal.
3. **Pré-requisitos:** `AE-03`, `AE-04`, `AE-05`, `AE-06`, `AE-07`.
4. **Contratos envolvidos:** `SandboxBackend` (ex.: `Bubblewrap`/`Landlock`/namespaces Linux + detecção de host + política fail-closed), `RunCommandConfig` completo, `AuditLog` redigido.
5. **Módulos provavelmente afetados:** `crates/auradesk-core/src/infrastructure/tool_runtime/terminal.rs`, `crates/auradesk-core/src/application/tool_runtime.rs`, `crates/auradesk-core/src/domain/secret_scanner.rs`, suítes de testes E2E/abuso.
6. **Decisões arquiteturais necessárias:** `DEC-15` (abstração `SandboxBackend`, política fail-closed quando sandbox é exigido e indisponível no host).
7. **Dependências com outras fases:** Consolida `AE-03`, `AE-04`, `AE-05`, `AE-06` e `AE-07`.
8. **Riscos de regressão:** Falsa sensação de isolamento em NixOS/Linux quando binário de sandbox falta no `PATH`; quebra de comandos legítimos por restrição excessiva sem feedback claro ao usuário.
9. **Testes unitários:** Detecção de capacidades do host para `SandboxBackend`; política fail-closed quando `require_sandbox = true` sem suporte; redação de tokens/segredos em logs, erros e eventos.
10. **Testes de integração:** Suíte de abuso (path traversal, symlink escape, leitura de `.env`, flags destrutivas em `run_command`, prompt injection em `SKILL.md` e saídas MCP, crash recovery + concorrência).
11. **Critérios objetivos de aceite:** Sandbox OS real comprovado por teste no ambiente suportado e falha explícita quando ausente; zero vazamento de segredos em logs/checkpoints/eventos; suíte completa (`cargo test` + `pnpm test`) verde.
12. **Fora de escopo:** Novos recursos de produto não relacionados a confiabilidade, segurança e produção.
