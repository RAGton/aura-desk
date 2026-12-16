# UX-AGENT-10 — Ferramentas Nativas, Ciclo de Vida de Sessão e Progresso Real

**Data:** 2026-12-16  
**Escopo:** Correção das três falhas operacionais no Agent Engine e chat: (1) exposição e despacho das 19 ferramentas nativas do AuraDesk no `AgentLoop`, (2) desacoplamento da execução da sessão visual ativa, e (3) eventos reais de progresso em tempo de execução.

---

## 1. Causas-raiz e decisões técnicas

1. **Ferramentas nativas invisíveis e não despachadas:**
   - `AgentLoop::run_with_model_inner` filtrava `CapabilityRegistry` estritamente por `c.id.starts_with("p0:")`, ocultando todas as 19 ferramentas nativas do AuraDesk (`create_task`, `create_reminder`, `list_tasks`, `start_pomodoro`, etc.).
   - `ToolRuntimeService::execute` não possuía fallback para `capabilities::dispatch_capability` após a fase de autorização (`CapabilityStatus::Available`, validação de JSON Schema, `classify_tool_risk`, `ToolPolicyService`, gate de aprovação).
   - **Solução:** expor `p0:` + capacidades nativas (`find_capability(&c.name).is_some()`) quando `CapabilityStatus::Available`, despachar via `dispatch_capability` dentro de `ToolRuntimeService::execute` mantendo todas as proteções intactas, e atualizar `[TOOL_POLICY]` no prompt para agir diretamente com ferramentas e responder com objetividade.

2. **Execução acoplada à sessão visual (`activeSessionId`):**
   - Ao trocar de conversa ou fechar o painel enquanto `agentsApi.runWithModel` estava pendente, a resposta podia ser associada à sessão errada na UI.
   - **Solução:** `sendPrompt` captura `targetSessionId` imutável no envio; ao concluir, só injeta a mensagem no estado local se `activeSessionIdRef.current === targetSessionId`, sempre atualizando o backend/histórico via `void loadData()` sem cancelar execuções em andamento por navegação.

3. **Progresso real em tempo de execução:**
   - Adicionado `AgentLoop::set_event_sink` + `push_event` emitindo eventos reais (`StepStarted`, `ToolInvoked`, `AwaitingApproval`, `RunCompleted`, `RunFailed`, `Cancelled`) sem dados privados ou prompts.
   - `agents_run_with_model` emite `auradesk://agent-progress` via `AppHandle::emit`, e `AuraChatPanel.tsx` exibe o estágio real (`Planejando (iteração N)...`, `Executando: <tool>...`, `Aguardando aprovação...`).

---

## 2. Arquivos modificados e criados

- `crates/auradesk-core/src/application/tool_runtime.rs`: despacho de capacidades nativas em `ToolRuntimeService::execute` após `authorize()`.
- `crates/auradesk-core/src/application/agent_runtime.rs`: exposição de ferramentas nativas + `p0:`, `[TOOL_POLICY]` objetiva, `set_event_sink` / `push_event`.
- `crates/auradesk/src/ipc/agents.rs`: emissão de `auradesk://agent-progress` em `agents_run_with_model`.
- `apps/web/src/features/aura-chat/AuraChatPanel.tsx`: `targetSessionId` imutável, `activeSessionIdRef`, listener `auradesk://agent-progress` e banner `aura-agent-progress`.
- `crates/auradesk/tests/ux_agent_10_native_tools_progress.rs` (novo).
- `apps/web/src/features/aura-chat/sessionExecution.test.tsx` (atualizado).

---

## 3. Testes e resultados

- `cargo check --workspace`: **passou** (`0` erros, `0` warnings).
- `ux_agent_10_native_tools_progress`: **1/1 passou** (exposição de `create_task` + `create_reminder` + `p0:read_file`, persistência real no SQLite, rejeição de ferramenta `Unavailable`, ordem real dos eventos `StepStarted` → `ToolInvoked`).
- `ux_agent_09_execution_latency`: **2/2 passaram**.
- `auradesk-core`: `tool_runtime_p0` (**11/11**), `agent_runtime` (**10/10**), `agent_policy_enforcement` (**6/6**).
- Frontend: `pnpm --filter @auradesk/web typecheck` (**passou**), `pnpm --filter @auradesk/web test` (**64/64 arquivos, 395/395 testes**), `pnpm --filter @auradesk/web build` (**passou**).

---

## 4. Riscos remanescentes e `NOT TESTED`

- **NOT TESTED:** execução interativa ao vivo no binário Tauri/NixOS com provider cloud real (MiniMax/OpenAI) após estas alterações e rebuild Nix.
- Streaming por token continua fora do escopo (requer ADR própria).
