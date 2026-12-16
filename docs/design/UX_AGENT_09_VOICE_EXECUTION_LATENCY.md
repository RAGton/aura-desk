# UX-AGENT-09 — Restauração da Voz da Aura (TTS), Estados de Execução e Redução de Latência

**Data:** 2026-12-16  
**Escopo:** Diagnóstico e correção dos três problemas observados em uso real sem alterar arquitetura do Agent Engine, NEXORA, Mapa Galáctico ou `flake.nix`.

---

## 1. Diagnóstico e causas-raiz

### 1.1 Voz da Aura (TTS)
- **Sintoma:** no app Tauri/WebKitGTK, respostas não eram reproduzidas ou falhavam ao tentar parar e reproduzir novamente (Replay), sem erro claro.
- **Verificação do serviço Kokoro (`127.0.0.1:8925`):** `/health` retornou `HTTP 200` (`{"status":"healthy"}`) e `POST /v1/audio/speech` (`response_format: "pcm"`, `stream: true`) retornou `HTTP 200`, `content-type: audio/pcm`, `86.222` bytes de PCM 16-bit 24kHz. Portanto, o problema estava no pipeline de reprodução do frontend:
  1. **Ausência de `AbortController` em `AuraSpeechQueue` / `synthesizeAuraPcm`:** ao clicar em **Parar** ou **Replay** durante síntese em voo, o stream HTTP antigo continuava aberto até terminar.
  2. **Corrida entre `stop()` + `reset()` + `push()` em `AuraSpeechQueue`:** `drain()` retornava a `drainPromise` anterior se ainda estivesse encerrando, descartando silenciosamente a nova fala de replay.
  3. **`AudioContext` suspenso em WebKitGTK:** `handleSpeakMessage` não chamava `voicePlayerRef.current?.resume()` sincronamente dentro do gesto do usuário antes do `stop()`/`reset()`, e `AuraAudioPlayer` não reportava erro quando o `AudioContext` permanecia bloqueado por política de autoplay ou indisponível.
  4. **Troca de sessão / fallback sem feedback:** trocar de sessão não interrompia a fala em curso, e `speakAuraUtterance` falhava silenciosamente quando não havia vozes `SpeechSynthesis` no WebKitGTK.

### 1.2 Estado `Agent execution finished (awaiting_approval)`
- **Causa-raiz:** `apps/web/src/features/aura-chat/sessionExecution.ts:61` (`extractAgentSummaryReply`) possuía o fallback:
  `return summary.status ? \`Agent execution finished (${summary.status}).\` : "";`
  Quando `AgentLoop` pausava em `AwaitingApproval` (ou retornava `summary` sem `finalResult` textual), `AuraChatPanel.tsx` injetava essa string técnica interna como uma mensagem normal do assistente, sem exibir os botões de aprovação/rejeição. Além disso:
  - O system prompt enviado por `AgentLoop::run_with_model_inner` não explicitava `[TOOL_POLICY]` para responder cumprimentos/conversas simples sem invocar ferramentas.
  - `AgentRunService::approve_step` não tratava `PendingToolApproval` armazenadas em `task_state.pending_approvals` para runs do loop com modelo.
  - `AgentExecutionSummary` não expunha `pending_approvals` diretamente para o frontend renderizar o card acionável.

### 1.3 Latência
- **Causas identificadas:**
  1. `ModelProvider::generate` no caminho ADR-0017 é síncrono/bloqueante (ausência de streaming ponta a ponta — dependência documentada para ADR futura, não improvisada aqui).
  2. `AgentLoop::run_with_model_inner` executava `mem_port.recall` síncrono no início de todo turno, inclusive em cumprimentos triviais (`"oi"`, `"olá"`, `"ok"`, `"bom dia"`, `< 8` chars sem termos técnicos).
  3. `AuraChatPanel.tsx` executava `await loadData()` de forma bloqueante após receber a resposta do agente, atrasando a liberação do estado de UI.
  4. Faltava instrumentação estruturada por etapa (`context_build_time_ms`, `memory_retrieval_time_ms`, `provider_resolve_time_ms`, `provider_latency_ms`, `tool_execution_time_ms`, `persistence_time_ms`, `time_to_first_token_ms`, `time_to_first_response_ms`, `total_execution_time_ms`).

---

## 2. Arquivos modificados e correções aplicadas

### Frontend
- `apps/web/src/features/aura-chat/auraVoiceService.ts`: suporte a `signal?: AbortSignal` em `AuraSynthesisOptions` e `fetch`.
- `apps/web/src/features/aura-chat/auraSpeechQueue.ts`: `AbortController` + `generation` para cancelar streams em voo, drenagem automática no `finally` após `reset()`+`push()`, e repasse de erros de `AuraAudioPlayer`.
- `apps/web/src/features/aura-chat/auraAudioPlayer.ts`: `setOnError`, `resume(): Promise<boolean>`, e erro diagnóstico quando `AudioContext` falha ou permanece suspenso.
- `apps/web/src/features/aura-chat/sessionExecution.ts`: remoção da string `"Agent execution finished (awaiting_approval)."`, adição de `extractPendingApproval` e tratamento limpo de `cancelled`.
- `apps/web/src/features/aura-chat/AuraChatPanel.tsx`: `resume()` síncrono no gesto do usuário, parada ao trocar de sessão, feedback explícito se voz indisponível, card acionável de **Aprovar / Rejeitar** (`data-testid="aura-pending-approval-card"`), log sanitizado `[AuraLatency]` e `void loadData()` não-bloqueante.
- `apps/web/src/lib/auraTypes.ts`: tipos `AgentExecutionMetrics` e `PendingToolApprovalSummary` em `AgentExecutionSummary`.

### Backend Rust
- `crates/auradesk-core/src/domain/agent_runtime.rs`: `AgentExecutionMetrics` e campos aditivos `pending_approvals` + `metrics` em `AgentExecutionSummary`.
- `crates/auradesk-core/src/application/agent_runtime.rs`: `[TOOL_POLICY]` no prompt de sistema inicial, `should_skip_memory_recall` para cumprimentos triviais, medição por etapa em `run_with_model_inner` e suporte a `PendingToolApproval` em `AgentRunService::approve_step`.
- `crates/auradesk/src/ipc/agents.rs`: medição de `provider_resolve_time_ms`, persistência do chat e log estruturado numérico em `crate::logging::log_info` (sem prompts ou credenciais).

---

## 3. Métricas observadas (antes × depois)

- **Antes:** zero telemetria estruturada por etapa; todo cumprimento trivial disparava `mem_port.recall` síncrono antes do modelo; frontend aguardava `await loadData()` (13 chamadas IPC em paralelo) antes de finalizar o fluxo visual de envio.
- **Depois (validado em `ux_agent_09_execution_latency`):**
  - Cumprimento simples (`"oi"`): `memory_retrieval_time_ms == 0` (`recall_calls == 0`), `time_to_first_token_ms: None` (caminho não-streaming documentado), e `summary.metrics` completo com todos os tempos em `ms`.
  - Pós-resposta no frontend: mensagem aparece imediatamente e `loadData()` roda em background (`void loadData()`).
- **Dependência estrutural remanescente para latência percebida:** reduzir `time_to_first_token` em respostas longas depende de implementar streaming incremental em `ModelProvider` / `AgentLoop` em uma ADR dedicada.

---

## 4. Testes executados

| Suite / Comando | Resultado |
|---|---|
| `cargo check --workspace` | **Passou** (`0` erros, `0` warnings) |
| `auradesk-core`: `agent_policy_enforcement` (6), `agent_runtime` (10), `tool_runtime_p0` (11) | **27/27 passaram** |
| `auradesk`: `ux_agent_09_execution_latency` (2), `canonical_provider_config` (3), `multi_provider_runtime` (4), `provider_probe` (3) | **12/12 passaram** (após ajuste de `.env` para gate `High` e `ux_agent_09` + `canonical_provider_config` em execuções próprias) |
| `pnpm --filter @auradesk/web typecheck` | **Passou** (`tsc --noEmit`) |
| `pnpm --filter @auradesk/web test` | Confirmado na execução completa final (incluindo `auraSpeechQueue.test.ts`, `auraAudioPlayer.test.ts` e `sessionExecution.test.tsx`) |
| `pnpm --filter @auradesk/web build` | **Passou** (`vite build`) |
| `curl -X POST http://127.0.0.1:8925/v1/audio/speech` | **HTTP 200**, `audio/pcm`, `86.222` bytes gerados |

---

## 5. Itens `NOT TESTED` e limitações

- **NOT TESTED (QA auditivo nativo no desktop Tauri/NixOS):** reprodução audível humana pelos alto-falantes dentro do binário Tauri empacotado via Nix não foi executada nesta sessão automatizada de terminal; requer validação manual pelo usuário no desktop NixOS após rebuild.
- **NOT TESTED (APIs externas reais):** chamadas ao vivo contra OpenAI, OpenRouter e MiniMax em produção.
- **Limitação arquitetural conhecida:** ausência de streaming por token em `ModelProvider::generate` mantém `time_to_first_token_ms: None` no runtime atual (requer ADR própria).
