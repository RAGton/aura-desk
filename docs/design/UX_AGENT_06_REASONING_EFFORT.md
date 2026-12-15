# UX-AGENT-06 (Extensão) — Agent Reasoning Effort

**Data:** 2026-12-15  
**Escopo:** Controle de esforço de raciocínio (`low`, `medium`, `high`, `extra_high`) no seletor do chat, persistência e integração com `ModelRequest` / `agents_run_with_model` / `ai.rs`.

---

## 1. Arquitetura & Compatibilidade por Provider/Modelo

- **Tipo no Core (`crates/auradesk-core/src/domain/model_provider.rs`):** `ReasoningEffort` (`Low`, `Medium`, `High`, `XHigh`) e `ModelRequest.reasoning_effort: Option<ReasoningEffort>`.
- **IPC (`crates/auradesk/src/ipc/agents.rs` + `apps/web/src/lib/auraTypes.ts`):** `agents_run_with_model` aceita `reasoning_effort: Option<String>` (`low`, `medium`, `high`, `extra_high`/`xhigh`), preservando compatibilidade com chamadas anteriores.
- **Compatibilidade real nos adaptadores (`crates/auradesk/src/ai.rs` + `supportsReasoningEffort`):**
  - **Compatíveis:** MiniMax (`MiniMax-M3.1`, `MiniMax-M3.1-Flash` via `reasoning_effort` + `thinking: { type: "adaptive" }`), OpenAI / OpenRouter / Codex em modelos de raciocínio (`o1`, `o3`, `o4`, `gpt-5`, `deepseek-r1`).
  - **Sem controle de esforço:** `ollama` local (modelos padrão como `qwen3:8b` sem parâmetro dedicado no adaptador), `offline` e modelos chat não-reasoning — o seletor exibe `"Não suportado"` e não envia campos desconhecidos.

---

## 2. Interface & Persistência (Fonte Única de Verdade)

- **UI ([AuraModelSelector.tsx](file:///home/ragton/Projetos/auradesk/apps/web/src/features/aura-chat/AuraModelSelector.tsx)):** seletor `Low` / `Medium` / `High` / `Extra High` integrado ao popover do seletor de modelo (sem sobrecarregar o cabeçalho do chat).
- **Persistência ([AuraChatPanel.tsx](file:///home/ragton/Projetos/auradesk/apps/web/src/features/aura-chat/AuraChatPanel.tsx)):** removida a duplicação em `localStorage`; usa exclusivamente `settingsApi.get("ai.reasoning_effort")` / `settingsApi.set("ai.reasoning_effort", level === "extra_high" ? "xhigh" : level)`.
- **Caminho ponta a ponta (`UX-AGENT-06B`):**
  `AuraModelSelector` → `AuraChatPanel` (`supportsReasoningEffort`) → `ipc.ts` (`agentsApi.runWithModel`) → `agents_run_with_model` (`crates/auradesk/src/ipc/agents.rs`) → `AgentLoopConfig.reasoning_effort` → `AgentLoop` (`ModelRequest.reasoning_effort`) → `MiniMaxModelProvider` (`body["reasoning_effort"]` para `MiniMax-M3.1`; omitido em modelos sem suporte).

---

## 3. Testes Executados

- `AuraModelSelector.test.tsx`: `5/5` testes aprovados (incluindo `settingsApi.set("ai.reasoning_effort", "xhigh")` + envio `reasoningEffort: "extra_high"` em `MiniMax-M3.1` e omissão para `ollama/qwen3:8b`).
- `reasoning_effort_integration.rs`: `1/1` aprovado (prova `AgentLoop -> ModelRequest -> MiniMaxModelProvider` enviando `"reasoning_effort": "xhigh"` para `MiniMax-M3.1` e omitindo em `MiniMax-M2.5`).
- `cargo test --package auradesk --lib ai::tests`: `7/7` aprovados.
