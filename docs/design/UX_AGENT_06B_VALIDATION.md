# UX-AGENT-06B — Auditoria Final de Integração, Regressão e Fechamento

**Data:** 2026-12-15  
**Escopo:** Fechamento ponta a ponta de Providers, SecretStore, Reasoning Effort (`Frontend -> IPC -> agents_run_with_model -> AgentLoop -> ModelRequest -> MiniMaxModelProvider`), regressão completa e build Nix.

---

## 1. Auditoria e Correções de Integração

### 1.1 Reasoning Effort Ponta a Ponta
- **`crates/auradesk-core/src/domain/ai.rs`:** `ReasoningEffort::from_str` passou a aceitar `"xhigh" | "extra_high" => Self::XHigh`.
- **`crates/auradesk-core/src/domain/agent_runtime.rs`:** adicionado `reasoning_effort: Option<ReasoningEffort>` em `AgentLoopConfig`.
- **`crates/auradesk-core/src/application/agent_runtime.rs`:** `ModelRequest` agora recebe `self.config.reasoning_effort` (antes fixo em `None`).
- **`crates/auradesk/src/ipc/agents.rs`:** `agents_run_with_model` resolve `reasoning_effort` (parâmetro explícito ou fallback `SettingsKey::AiReasoningEffort`) e passa no `AgentLoopConfig`.
- **`apps/web/src/lib/ipc.ts` + `AuraChatPanel.tsx`:** removida a duplicação em `localStorage`; usa `settingsApi.get("ai.reasoning_effort")` / `settingsApi.set("ai.reasoning_effort", ...)` como fonte única de verdade e envia `reasoningEffort` somente quando `supportsReasoningEffort(effectiveProvider, effectiveModel)` é verdadeiro.

### 1.2 Providers & SecretStore em `agents_run_with_model`
- **`crates/auradesk/src/ipc/agents.rs`:** passou a consultar `ProviderRegistry::resolve_candidates` + `SecretStore` para o provider ativo (`preferred_provider_id: registry.active_provider_id()`), aplicando `base_url`, `model` e `secret` antes do fallback legado `ai.minimax.api_key`.
- Segredos nunca retornam ao frontend, nunca são gravados em `localStorage` e nunca aparecem em logs.

---

## 2. Testes Executados & Resultados Reais

| Verificação | Comando | Resultado Real |
|---|---|---|
| **TypeScript + Lint + Frontend (`vitest`) + Vite Build** | `pnpm --filter @auradesk/web exec tsc --noEmit && pnpm --filter @auradesk/web run lint && pnpm --filter @auradesk/web test && pnpm --filter @auradesk/web build` | **Aprovado** (`62` arquivos, `385` testes aprovados; `ProvidersSection.test.tsx` `1/1`, `AuraModelSelector.test.tsx` `5/5`; `vite build` `2.80s`) |
| **Rust `cargo check --workspace`** | `nix develop path:/tmp/auradesk-ux04-src -c cargo check --workspace` | **Aprovado** (`0` erros) |
| **Rust `auradesk-core --lib`** | `cargo test --package auradesk-core --lib` | **31 passed, 0 failed** |
| **Rust `auradesk --lib ai::tests`** | `cargo test --package auradesk --lib ai::tests` | **7 passed, 0 failed** |
| **Rust `reasoning_effort_integration`** | `cargo test --package auradesk --test reasoning_effort_integration` | **1 passed, 0 failed** (prova `AgentLoop -> ModelRequest -> MiniMaxModelProvider` com `"reasoning_effort": "xhigh"` em `MiniMax-M3.1` e omissão em `MiniMax-M2.5`) |
| **Rust `nexora_operational_integration` & `nexora_session_authorization`** | `cargo test --package auradesk --test nexora_operational_integration --test nexora_session_authorization` | **4 + 4 passed, 0 failed** |
| **Rebuild local Nix + Inicialização Tauri isolada** | `nix build path:/tmp/auradesk-ux04-src#auradesk -o /tmp/auradesk-ux06b-result` | **Aprovado** (`exit 0`, `2m55s`) + inicialização limpa em `/tmp/auradesk-ux06b-xdg` |

---

## 3. Itens Não Testados / Limitações Honestas

- **QA interativo completo no Tauri desktop com chave real de API externa (NOT TESTED):** o fluxo interativo na janela nativa GTK (cadastrar provider real na UI + salvar credencial no `SecretStore` do keyring + reiniciar o processo Tauri + clicar em `Testar` conexão real + executar conversa real contra endpoint externo pago) exige interação humana na janela nativa e credencial real de API externa.

---

## 4. Estado Final do Git

- Nenhum `git commit`, `git push`, `deploy` ou migration executados nesta missão.
