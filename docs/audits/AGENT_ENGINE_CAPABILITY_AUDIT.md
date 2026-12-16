# MISSÃO AE-00 — AUDITORIA PROFUNDA DO AGENT ENGINE (AURADESK / AURA)

**Data:** 2026-12-16  
**Repositório:** `/home/ragton/Projetos/auradesk`  
**Escopo:** Diagnóstico funcional, arquitetural e comparativo do agente Aura. Nenhuma alteração de código, configuração, banco ou dependência foi realizada.

---

## 1. VERIFICAÇÃO INICIAL DO GIT E ESTADO DO WORKSPACE

- **Branch:** `main` (atualizado com `origin/main`)
- **HEAD:** `cf2a656` (`fix(agent,voice): restore Aura TTS playback, fix awaiting_approval, and add latency metrics`)
- **Últimos 5 commits:**
  - `cf2a656` — `fix(agent,voice): restore Aura TTS playback, fix awaiting_approval, and add latency metrics`
  - `0302440` — `feat(providers): canonicalize provider configuration`
  - `728ae07` — `docs(audit): add architecture and pre-ADR-0019 audits`
  - `d2c09b1` — `refactor(settings): remove duplicate legacy AI provider form`
  - `1da2242` — `feat(providers): implement multi-provider runtime and discovery`
- **Arquivos modificados (não staged):**
  - `apps/web/src/components/KanbanBoard.tsx`
  - `apps/web/src/components/TaskCard.tsx`
  - `apps/web/src/features/aura-chat/AuraChatPanel.tsx`
  - `apps/web/src/features/aura-chat/AuraMarkdownView.tsx`
  - `apps/web/src/features/aura-chat/sessionExecution.test.tsx`
  - `apps/web/src/pages/KanbanPage.tsx`
  - `crates/auradesk-core/src/application/agent_runtime.rs`
  - `crates/auradesk-core/src/application/tool_runtime.rs`
  - `crates/auradesk/src/ipc/agents.rs`
- **Arquivos não rastreados:**
  - `apps/web/src/features/aura-chat/components/`
  - `crates/auradesk/tests/ux_agent_10_native_tools_progress.rs`
  - `docs/design/UX_AGENT_10_NATIVE_TOOLS_SESSION_LIFECYCLE_PROGRESS.md`
  - `docs/design/UX_AGENT_11_AURA_CONVERSATIONAL_EXPERIENCE.md`
- **Estado de frentes locais:**
  - **UX-AGENT-10:** Em progresso no working tree (`ux_agent_10_native_tools_progress.rs`, `agent_runtime.rs`, `tool_runtime.rs`, `ipc/agents.rs`).
  - **Kanban:** Alterações locais em `KanbanBoard.tsx`, `TaskCard.tsx`, `KanbanPage.tsx`.
  - **UX-AGENT-11A / 11A.1:** Documento de design presente (`UX_AGENT_11_AURA_CONVERSATIONAL_EXPERIENCE.md`) e componentes em `aura-chat/components/`, `AuraChatPanel.tsx`, `AuraMarkdownView.tsx`, `sessionExecution.test.tsx`.

---

## 2. ARQUITETURA REAL MAPEADA

### Módulos reais encontrados
- **Frontend Orchestration:** `apps/web/src/features/aura-chat/AuraChatPanel.tsx`, `apps/web/src/features/aura-chat/sessionExecution.ts`, `apps/web/src/lib/ipc.ts`
- **IPC (Tauri Commands):** `crates/auradesk/src/ipc/agents.rs` (`agents_run_with_model`, `agents_run_cancel`, `agents_step_approve`, `agents_events_list`), `crates/auradesk/src/ipc/aura.rs` (`agents_run_execute`, `agents_run_resume`, endpoints `hindsight_*`)
- **Agent Engine / Loop:** `crates/auradesk-core/src/application/agent_runtime.rs` (`AgentLoop`, `AgentRunService`, `RegistryToolExecutor`) e `crates/auradesk-core/src/domain/agent_runtime.rs` (`AgentLoopConfig`, `AgentTaskState`, `AgentExecutionSummary`, `CancellationHandle`)
- **Context Engine:** `crates/auradesk-core/src/application/context_engine.rs` (`ContextEngineService`)
- **Tool Registry & Capabilities:** `crates/auradesk-core/src/application/capability_registry.rs` (`CapabilityRegistryService`) e `crates/auradesk-core/src/capabilities.rs`
- **Tool Runtime:** `crates/auradesk-core/src/application/tool_runtime.rs` (`ToolRuntimeService`, submódulos `filesystem`, `terminal`, `git`, `verification`)
- **MCP:** `crates/auradesk-mcp/src/server.rs` (servidor MCP *inbound* para clientes externos consumirem ferramentas do AuraDesk; **não** há cliente MCP *outbound* conectado ao `AgentLoop`)
- **Provider Runtime & Discovery:** `crates/auradesk-core/src/infrastructure/provider_runtime.rs` (`ProviderRuntimeResolver`, `OpenAiModelProvider`, `OpenRouterModelProvider`, `OllamaModelProvider`, `CustomOpenAiModelProvider`), `crates/auradesk-core/src/infrastructure/minimax_provider.rs` (`MiniMaxModelProvider`), `crates/auradesk/src/provider_probe.rs`
- **Session & Chat Persistence:** `crates/auradesk-core/src/application/chat.rs` (`ChatService`), SQLite (`Db`)
- **NEXORA Integration:** `crates/auradesk/src/nexora/adapter.rs` (`NexoraMemoryAdapter`), `crates/auradesk-core/src/infrastructure/nexora_outbox.rs`

### Diagrama da arquitetura real

```mermaid
flowchart TD
    UI["AuraChatPanel.tsx + sessionExecution.ts"] -->|"invoke('agents_run_with_model')"| IPC["ipc/agents.rs: agents_run_with_model"]
    IPC -->|"BankAuthorizer::scope_for_session"| Auth["BankAccessScope (SQLite)"]
    IPC -->|"ProviderRuntimeResolver::resolve"| Prov["ModelProvider (MiniMax / OpenAI / OpenRouter / Ollama / Custom)"]
    IPC -->|"CapabilityRegistryService::load_unified"| Reg["CapabilityRegistry"]
    IPC -->|"AgentLoop::run_with_model_context"| Loop["AgentLoop (agent_runtime.rs)"]
    Loop -->|"build_context_with_memory + recall"| Ctx["ContextEngineService + NexoraMemoryAdapter"]
    Loop -->|"provider.generate(&ModelRequest)"| Prov
    Loop -->|"tool_runtime.execute"| ToolRT["ToolRuntimeService (P0 + capabilities.rs)"]
    Loop -->|"app_handle.emit('auradesk://agent-progress')"| UI
    IPC -->|"ChatService::append (apenas no fim)"| DB["SQLite (chat_messages, agent_runs)"]
```

---

## 3. CICLO REAL DE EXECUÇÃO

1. **Frontend (`AuraChatPanel.tsx` / `sessionExecution.ts`):** Sessões vinculadas (`project` ou `bot`) e prompts gerais sem atalho legado chamam `agents_run_with_model` via `wrapInvoke` (`ipc.ts`). A chamada é **síncrona/bloqueante** do ponto de vista da resposta final (não há streaming de tokens). Eventos de progresso chegam via `auradesk://agent-progress`.
2. **IPC (`crates/auradesk/src/ipc/agents.rs:114`):** `agents_run_with_model` roda dentro de `tauri::async_runtime::spawn_blocking`. Valida `session_id` via `build_agent_memory_scope`, resolve o provider via `ProviderRuntimeResolver::resolve`, lê `SettingsService` (`temperature`, `max_tokens`, `reasoning_effort`, `thinking`), carrega `CapabilityRegistryService::load_unified(&db)`, cria `NexoraMemoryAdapter` e `AgentLoop`, e chama `agent.run_with_model_context(...)`.
3. **OBSERVE (`agent_runtime.rs:1138-1209`):** Se `task_state.messages` estiver vazio, injeta `system_prompt` + `[TOOL_POLICY]`, chama `ContextEngineService::build_context_with_memory` e `mem_port.recall` (se `!should_skip_memory_recall(&goal)`), montando a mensagem `USER_MESSAGE`.
4. **Loop (`agent_runtime.rs:1275-1556`):** `while task_state.iteration < self.config.max_iterations` (default `10`). Verifica `cancellation.is_cancelled()` e `total_deadline` (default `120_000 ms`). Faz `trim_model_history` (default `40` mensagens).
5. **PLAN (`agent_runtime.rs:1302-1355`):** Chama `provider.generate(&request)` com `tools` filtrados (`c.id.starts_with("p0:") || find_capability(&c.name).is_some()`).
6. **VERIFY / Conclusão (`agent_runtime.rs:1357-1396`):** Se `response.tool_calls.is_empty()`, considera concluído se `response.content` for não vazio (`completed_direct_response` ou `completed_with_evidence`).
7. **ACT (`agent_runtime.rs:1400-1545`):** Executa cada `tool_call` **sequencialmente** via `tool_runtime.execute(...)`. Verifica `max_tool_calls` (default `20`), deduplicação por `fingerprint` (`tool_name:sha256(args)`), e `no_progress_count` (default `2` repetições).
8. **Approval Gate (`agent_runtime.rs:1499-1534`):** Se `ToolRuntimeService` retornar `ERR_APPROVAL_REQUIRED`, grava `PendingToolApproval`, muda status para `AwaitingApproval`, persiste no SQLite e **retorna `Ok(self.summary())`**.
9. **REPLAN & Persistência (`agent_runtime.rs:1548-1555` e `ipc/agents.rs:241-263`):** Ao fim de cada iteração com ferramentas, persiste `task_state` no SQLite. Ao retornar ao IPC, `ChatService::append` grava as mensagens `user` e `assistant`.

### Respostas objetivas às 16 perguntas
1. **Loop real ou chamada única?** Loop real (`while task_state.iteration < max_iterations`).
2. **Continua após ferramenta?** Sim, retorna ao `provider.generate` com o resultado da ferramenta no histórico.
3. **Resultado da ferramenta retorna ao modelo?** Sim, via `ModelMessage::tool_result` em `record_tool_outcome`.
4. **Quantas iterações permitidas?** Default `10` (`AgentLoopConfig::default().max_iterations`).
5. **Limite de tempo?** Sim: `total_deadline_ms` default `120_000 ms` (2 min) e `timeout_per_step_ms` default `30_000 ms`.
6. **Limite de ferramentas?** Sim: `max_tool_calls` default `20`.
7. **Limite de tokens?** Parcial: `max_tokens` é opcional (`SettingsKey::AiMaxTokens`) e repassado ao provider; não há orçamento de tokens no `trim_model_history` (apenas contagem de mensagens: `40`).
8. **Execução em sequência?** Sim, `for call in &response.tool_calls`.
9. **Execução em paralelo?** Não. Todas as tool calls de uma resposta são executadas sequencialmente.
10. **Como interrompe?** `agents_run_cancel` chama `cancel_active_run(run_id)` (seta `AtomicBool` em `CancellationHandle`) e atualiza o SQLite.
11. **Como recupera falha?** Erros de ferramenta são devolvidos ao modelo como JSON para ele tentar outra abordagem. Erros de `provider.generate` encerram o run imediatamente como `Failed` (sem retry no `AgentLoop`).
12. **Como verifica término?** Apenas checando `response.tool_calls.is_empty()` e `response.content` não vazio. Não há verificação semântica de critérios de conclusão.
13. **Diferencia resposta textual de tarefa concluída?** Não. Qualquer resposta textual sem tool calls encerra o loop como `Completed`.
14. **Como persiste estado durante execução?** `persist_optional(db)` ao pausar para aprovação, ao concluir/falhar, e ao final de cada iteração (`Replan`).
15. **O que acontece quando aprovação fica pendente?** **Quebra de contrato:** `agents_step_approve` (`agent_runtime.rs:2023-2050`) marca o `PendingToolApproval` como aprovado e persiste, mas **não retoma** `run_with_model_context`. E `agents_run_resume` (`ipc/aura.rs:981`) chama `loop_inst.run(&mut executor)` (legado sem modelo), não `run_with_model_context`.
16. **O que acontece se o app fechar durante execução?** A thread `spawn_blocking` morre; o registro no SQLite fica preso em `Running` (ou no último checkpoint de iteração) sem mecanismo de recuperação automática no startup.

---

## 4. AUDITORIA DE RACIOCÍNIO E PLANEJAMENTO

| Capacidade | Classificação | Evidência |
|---|---|---|
| Interpretação de objetivos | **IMPLEMENTADA PARCIALMENTE** | O `goal` vai direto no `ModelMessage::user`; depende 100% do LLM. |
| Decomposição de tarefas | **NÃO IMPLEMENTADA** | `ExecutionPlan` em `agents_run_with_model` tem `steps` vazio (`ExecutionPlan::new(..., &goal)`). |
| Planejamento em etapas | **IMPLEMENTADA, MAS NÃO CONECTADA** | `ExecutionPlan` com `steps` existe para o fluxo legado `AgentLoop::run`, não para `run_with_model_context`. |
| Dependências entre etapas | **IMPLEMENTADA, MAS NÃO CONECTADA** | Existe no `ExecutionPlan` legado (`depends_on`), não usado pelo loop com modelo. |
| Critérios de conclusão | **NÃO IMPLEMENTADA** | Loop termina quando `tool_calls.is_empty()` e `content` não é vazio. |
| Seleção de estratégias | **NÃO IMPLEMENTADA** | Não há roteamento de estratégia nem fallback entre abordagens. |
| Replanejamento | **IMPLEMENTADA PARCIALMENTE** | O estágio `AgentCycleStage::Replan` apenas faz checkpoint do `task_state` e volta ao LLM. |
| Reflexão sobre resultados | **IMPLEMENTADA PARCIALMENTE** | `observations`, `verifications` e `actions` são gravados no `EvidenceLedger`, mas não há etapa explícita de reflexão. |
| Verificação de pré-condições | **IMPLEMENTADA PARCIALMENTE** | Apenas autorização de política/risco no `ToolRuntimeService::authorize`. |
| Verificação pós-execução | **NÃO IMPLEMENTADA** | Não há validador pós-execução antes de aceitar `Completed`. |

---

## 5. AUDITORIA DE FERRAMENTAS

### Inventário
1. **Ferramentas P0 de Coding (`tool_runtime.rs:549-567`):**
   - Leitura/Descoberta: `read_file`, `list_files`, `search_text`, `find_files`, `git_status`, `git_diff`, `git_log`, `process_status`
   - Escrita/Edição: `write_file`, `edit_file`, `apply_patch`
   - Execução/Verificação: `run_command`, `process_terminate`, `run_tests`, `run_checks`, `inspect_result`
2. **Capabilities Nativas (`crates/auradesk-core/src/capabilities.rs`):**
   - Despachadas via `dispatch_capability(db_ref, cap.name, args)` (tarefas, lembretes, pomodoros, projetos, etc.).
3. **Ferramentas Desconectadas do `AgentLoop`:**
   - **MCP Plugins (`register_mcp_plugins`):** Filtrados fora em `agent_runtime.rs:1263-1265` (`c.id.starts_with("p0:") || find_capability(&c.name).is_some()`) e sem executor outbound em `ToolRuntimeService::execute`.
   - **Skills (`register_skills`) e Memory Tools (`register_memory_tools`):** Mesma exclusão no filtro de `tools`.

### Respostas às 12 perguntas
1. **Modelo recebe ferramentas disponíveis?** Sim, para P0 e `capabilities.rs`. Não para MCP/Skills.
2. **Schemas compatíveis com providers?** Sim (`ModelToolSpec` -> JSON Schema).
3. **Normalização de tool calls?** Sim, `ModelToolCall { id, name, arguments }`.
4. **Tool calls inválidas tratadas?** Sim, `ToolRuntimeService` retorna `ERR_NOT_FOUND` ou erro de validação ao modelo.
5. **Resultados devolvidos ao modelo?** Sim, via `ModelMessage::tool_result`.
6. **Encadeamento de ferramentas?** Sim, via múltiplas iterações do loop.
7. **Deduplicação?** Sim, `seen_tool_calls` com `sha256(args)`.
8. **Proteção contra loops?** Sim, `no_progress_count >= max_no_progress_repeats` (default `2`).
9. **Timeouts?** Sim, `timeout_per_step_ms` (30s) e `total_deadline_ms` (120s).
10. **Cancelamento real?** Sim, `CancellationHandle` verificado antes do `PLAN` e antes de cada `ACT`.
11. **Ferramentas indisponíveis?** Filtradas antes de enviar ao modelo; se chamadas mesmo assim, retornam `ERR_NOT_FOUND`.
12. **MCP e nativas compartilham contrato?** **Não.** `auradesk-mcp` é apenas servidor inbound; `AgentLoop` não consome servidores MCP externos.

---

## 6. AUDITORIA MULTI-PROVIDER

- **Providers implementados:** `MiniMaxModelProvider` (`minimax_provider.rs`), `OpenAiModelProvider`, `OpenRouterModelProvider`, `OllamaModelProvider`, `CustomOpenAiModelProvider` (`provider_runtime.rs`).
- **Contrato funcional:** Todos implementam `ModelProvider::generate(&self, request: &ModelRequest) -> Result<ModelResponse, ProviderError>`.
- **Tool calls:** Suportados e normalizados em `ModelResponse.tool_calls`.
- **ReasoningEffort / Thinking:** Repassados em `ModelRequest`; `reasoning_content` preservado separadamente de `content` (`agent_runtime.rs:1351-1355`).
- **Streaming:** **Ausente** no `AgentLoop` e nos adapters de `provider_runtime.rs` (`"stream": false` explícito em `provider_runtime.rs:325`). Streaming existe apenas no fluxo legado `hermes_chat_send` (`crates/auradesk/src/ai.rs`).
- **Fallback silencioso:** `ProviderRuntimeResolver::resolve` retorna erro explícito se o provider/modelo da sessão falhar; respeita a seleção da sessão.

---

## 7. AUDITORIA DE CONTEXTO E MEMÓRIA

- **Contexto operacional AuraDesk:** `ChatService` (SQLite `chat_messages`, `chat_sessions`), `AgentRunService` (`agent_runs`, `agent_events`), `ContextEngineService`.
- **Memória cognitiva NEXORA:** `NexoraMemoryAdapter` (`crates/auradesk/src/nexora/adapter.rs`) + `nexora_outbox.rs` (outbox assíncrono). Isolamento de bank garantido por `BankAuthorizer::scope_for_session` (`ipc/agents.rs:108`).
- **`local_memories`:** Testes (`nexora_operational_integration.rs`, `nexora_outbox.rs`, `secret_scanner_and_memory_port.rs`) comprovam que `AgentLoop + ContextEngine + NexoraMemoryAdapter` **não escrevem** em `local_memories`. O uso restante em `crates/auradesk-core/src/application/memories.rs` e `crates/auradesk/src/hindsight.rs` é legado/fallback de leitura.
- **Comportamento offline:** Seguro; `NexoraMemoryAdapter` usa outbox para retenção e falha graciosamente no `recall` sem derrubar o `AgentLoop`.
- **Limitação:** `ContextEngineService::build_context_with_memory` e `mem_port.recall` só rodam no início do run (`if task_state.messages.is_empty()`), nunca durante iterações intermediárias.

---

## 8. AUDITORIA DE SESSÕES E EXECUÇÕES LONGAS

- **Consegue executar tarefa longa sem chat aberto?** **Não.** `agents_run_with_model` roda em `spawn_blocking` vinculado à chamada IPC do `AuraChatPanel.tsx`.
- **Consegue recuperar estado após interrupção/reinício?** **Não.** O estado é persistido no SQLite, mas não há worker de background nem reconciliação de runs `Running` órfãos no startup.
- **Consegue retomar de aprovação pendente?** **Não no fluxo com modelo** (bug em `approve_step` + `agents_run_resume` legado).
- **Distingue execução interrompida de concluída?** Sim, via `AgentExecutionStatus` (`Completed`, `Cancelled`, `Failed`, `AwaitingApproval`, `Running`), exceto em crash abrupto do app onde fica `Running`.

---

## 9. AUDITORIA DE SEGURANÇA E AUTONOMIA

- **Permitido automaticamente:** Ferramentas de leitura (`read_file`, `list_files`, `search_text`, `find_files`, `git_status`, `git_diff`, `git_log`, `process_status`) e capabilities seguras.
- **Exige aprovação:** Ferramentas de mutação/execução (`write_file`, `edit_file`, `apply_patch`, `run_command`, etc.) conforme `ToolRuntimeService::authorize` e `require_approval_for_mutations: true`.
- **Proibido:** Ações negadas pelo Policy Engine (`ERR_POLICY_DENIED`), acesso cross-bank (bloqueado por `BankAuthorizer`), e segredos em logs (redação testada em `backup_secret_redaction.rs` e `secret_scanner_and_memory_port.rs`).
- **Lacuna:** `total_deadline_ms` (120s) e `max_iterations` (10) protegem contra loops infinitos, mas não há sandbox de OS (container/seccomp) para `run_command`.

---

## 10. TESTES DE CAPACIDADE (CENÁRIOS A–H)

| Cenário | Cobertura Existente | Resultado Comprovado | Lacuna |
|---|---|---|---|
| **A — Conversa simples** | `agent_orchestrator_p3.rs`, `AuraSessionIntegration.test.tsx` | Responde sem ferramentas (`completed_direct_response`). | Sem streaming de tokens. |
| **B — Uma ferramenta** | `tool_runtime_p0.rs`, `agent_orchestrator_p3.rs` | Seleciona, executa e retorna resultado ao modelo. | N/A |
| **C — Ferramentas encadeadas** | `agent_orchestrator_p3.rs` | Loop encadeia múltiplas iterações. | Execução paralela ausente. |
| **D — Falha de ferramenta** | `agent_orchestrator_p3.rs` | Erro retorna ao modelo; `no_progress` barra loops. | Erro de provider não tem retry. |
| **E — Aprovação** | `agent_runtime.rs` (legado) | Pausa em `AwaitingApproval` funciona. | **Retomada no fluxo com modelo quebrada.** |
| **F — Tarefa complexa** | Nenhuma | Não há planner persistente nem verificação pós-execução. | Exige novo teste após implementar Planner. |
| **G — Cancelamento** | `ipcBrowserAura.memory.test.ts` | `CancellationHandle` cancela loop e tool runtime. | Precisa teste E2E com processo longo real. |
| **H — Memória NEXORA** | `nexora_operational_integration.rs`, `nexora_live_readonly.rs` | Recall e retenção via outbox sem `local_memories`. | Recall ocorre apenas no turno 0. |

---

## 11. COMPARAÇÃO FUNCIONAL: AURA vs HERMES vs ANTIGRAVITY

| Capacidade | Aura Atual | Hermes | Antigravity | Lacuna Principal |
|---|---|---|---|---|
| **Agent Loop** | Loop síncrono até 10 iterações | Loop contínuo com streaming | Loop assíncrono multi-turno | Streaming e retomada |
| **Planejamento** | Inexistente no fluxo com modelo | Planejamento em etapas | Plano estruturado + steps | Planner persistente |
| **Uso de ferramentas** | P0 + capabilities nativas | Ferramentas + plugins | Ferramentas + MCP + subagentes | Cliente MCP outbound |
| **Encadeamento** | Sequencial | Sequencial + paralelo | Paralelo + pipelines | Execução paralela |
| **Recuperação de falhas** | Devolve erro da ferramenta ao LLM | Retry + fallback | Retry + replanejamento | Retry de provider |
| **Memória** | NEXORA (recall no turno 0) | Memória de sessão/usuário | Contexto + memória + skills | Recall dinâmico |
| **Tarefas longas** | Presa à chamada IPC (120s) | Background / daemon | Background tasks + wakeup | Worker assíncrono |
| **Verificação** | Checa apenas `content` não vazio | Validação de saída | Verificação explícita + testes | Verification Engine |
| **Aprovações** | Pausa funciona; retomada quebrada | Aprovação interativa | Aprovação granular | Resume do loop com modelo |
| **Observabilidade** | Eventos `agent-progress` + métricas | Logs + status | Steps + focus + artifacts | Tracing estruturado |

---

## 12. DIAGNÓSTICO FINAL

### A. Estado atual
Aura consegue executar conversas simples, invocar ferramentas P0 de coding e capabilities nativas em loop multi-iteração com isolamento de memória NEXORA por sessão/projeto/bot, cancelamento cooperativo e métricas de latência.

### B. Capacidades parciais
- Raciocínio/Planejamento (depende apenas do prompt do LLM).
- Recuperação de falhas (trata erro de ferramenta, mas não erro de provider).
- Memória NEXORA (consulta apenas no turno 0).

### C. Capacidades desconectadas
- `ExecutionPlan` com `steps` e `depends_on` (só usado no fluxo legado `AgentLoop::run`).
- `register_mcp_plugins`, `register_skills` e `register_memory_tools` no `CapabilityRegistry` (filtrados fora em `run_with_model_inner`).

### D. Capacidades ausentes
- Streaming de respostas no `AgentLoop` e `ProviderRuntime`.
- Execução paralela de ferramentas independentes.
- Cliente MCP outbound.
- Execução em background desacoplada da janela/IPC.
- Verification Engine pós-execução.

### E. Bugs e quebras de contrato
1. **Retomada de aprovação quebrada (`agent_runtime.rs:2023-2050` + `ipc/aura.rs:981`):** `approve_step` aprova e persiste o `PendingToolApproval` de runs com modelo, mas não retoma `run_with_model_context`; `agents_run_resume` chama o fluxo legado `loop_inst.run`.

### F. Gargalos arquiteturais
- Execução acoplada a `spawn_blocking` dentro de uma única chamada IPC (`agents_run_with_model`).
- `max_history_messages` baseado em contagem fixa (40) em vez de orçamento de tokens.

### G. Matriz de Maturidade (0–5)
- **Agent Loop:** 3 (funcional em cenários limitados, sem streaming/resume)
- **Planejamento:** 1 (protótipo legado desconectado do loop com modelo)
- **Tool Runtime:** 3 (P0 sólido, mas sem paralelismo e sem MCP outbound)
- **Multi-Provider:** 4 (5 providers unificados, sem streaming)
- **Contexto & Memória (NEXORA):** 4 (isolamento e outbox sólidos, recall apenas no turno 0)
- **Sessões & Execuções Longas:** 2 (persiste estado, mas não retoma após aprovação ou restart)
- **Segurança & Autonomia:** 3 (policy engine e redação bons; sem sandbox de OS)
- **Observabilidade:** 3 (eventos e métricas de latência implementados)

### H. Top 10 Problemas Prioritários
1. **[P0] Retomada de aprovação quebrada no fluxo com modelo** (`agent_runtime.rs:2023`, `ipc/aura.rs:981`).
2. **[P0] Execução acoplada à chamada IPC síncrona** (`ipc/agents.rs:114`) — impede tarefas longas e streaming.
3. **[P1] Ausência de streaming no `AgentLoop` e `ProviderRuntime`** (`provider_runtime.rs:325`).
4. **[P1] MCP plugins e Skills desconectados do `AgentLoop`** (`agent_runtime.rs:1263`).
5. **[P1] Ausência de Planner persistente no fluxo com modelo** (`agent_runtime.rs:206`).
6. **[P1] Sem retry/backoff para erros transientes de `ModelProvider`** (`agent_runtime.rs:1331`).
7. **[P2] Execução estritamente sequencial de `tool_calls`** (`agent_runtime.rs:1400`).
8. **[P2] Recall do NEXORA apenas no turno 0** (`agent_runtime.rs:1138`).
9. **[P2] Sem reconciliação de runs `Running` órfãos no startup**.
10. **[P3] `trim_model_history` por contagem de mensagens em vez de tokens** (`agent_runtime.rs:1299`).

### I. Arquitetura-Alvo (Proposta)
- **Execution State Machine + Background Worker:** Desacoplar `agents_run_with_model` em `start_run` (retorna `run_id` imediato) + worker assíncrono + eventos via `auradesk://agent-progress`.
- **Model Resume:** `approve_step` / `agents_run_resume` restaurando `AgentLoop` e chamando `run_with_model_context`.
- **Planner + Verification Engine:** Etapas persistentes em `AgentTaskState` com critérios de conclusão explícitos.
- **Tool Runtime Unificado:** Suporte a execução paralela de ferramentas read-only e cliente MCP outbound.
- **Provider Streaming:** `generate_stream` no `ModelProvider`.

### J. Roadmap de Evolução (Fases)
1. **Fase 1 (P0 — Correção de Contratos):** Corrigir retomada de aprovação no fluxo com modelo (`approve_step` / `agents_run_resume`) + testes de integração.
2. **Fase 2 (P0/P1 — Execução Assíncrona & Streaming):** Desacoplar `AgentLoop` da chamada IPC bloqueante e adicionar streaming no `ProviderRuntime`.
3. **Fase 3 (P1 — Conectar MCP, Skills & Retry):** Ligar MCP outbound e retry de provider com backoff.
4. **Fase 4 (P1/P2 — Planner & Verification Engine):** Planejamento persistente, execução paralela de tools read-only e verificação pós-execução.
5. **Fase 5 (P2/P3 — Memória Dinâmica & Token Budget):** Recall dinâmico do NEXORA e `trim_model_history` por tokens.
