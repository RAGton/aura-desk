# UX-AGENT-08B — Consolidação Git e Correção do `provider_probe`

**Data:** 2026-12-15  
**Branch:** `main` (`2aac694`, sincronizado com `origin/main`)

---

## 1. Estado Git consolidado antes da correção

Working tree com deltas não commitados de quatro entregas distintas (nenhum commit/push realizado):

- **ADR-0017 (Multi-Provider Runtime):**
  - `crates/auradesk-core/src/infrastructure/provider_runtime.rs` (novo)
  - `crates/auradesk-core/src/infrastructure/mod.rs` (modificado)
  - `crates/auradesk/src/ai.rs` (modificado — `ReqwestProviderTransport`)
  - `crates/auradesk/src/ipc/agents.rs` (modificado — `ProviderRuntimeResolver::resolve`)
  - `crates/auradesk/tests/multi_provider_runtime.rs` (novo)
  - `docs/architecture/ADR-0017-MULTI-PROVIDER-RUNTIME.md` (novo)
  - `docs/design/UX_AGENT_07_MULTI_PROVIDER_VALIDATION.md` (novo)
- **UX-AGENT-08 (Remoção do formulário duplicado em Settings):**
  - `apps/web/src/pages/settings/settingsSchema.ts` (modificado)
  - `apps/web/src/pages/SettingsPage.test.tsx` (modificado)
  - `apps/web/src/pages/SettingsPage.settingsWork.test.tsx` (modificado)
  - `docs/design/assets/ux-agent-08/` (novo)
- **ADR-0018 (Model Discovery & Capabilities):**
  - `crates/auradesk-core/src/infrastructure/model_discovery.rs` (novo)
  - `crates/auradesk/src/ipc/providers.rs` (modificado — `provider_list_models`)
  - `crates/auradesk/src/runtime.rs` (modificado)
  - `crates/auradesk/tests/model_discovery.rs` (novo)
  - `apps/web/src/lib/auraTypes.ts`, `apps/web/src/lib/ipc.ts`, `apps/web/src/lib/ipcBrowserAura.ts` (modificados)
  - `apps/web/src/pages/settings/ProvidersSection.tsx`, `ProvidersSection.test.tsx` (modificados)
  - `apps/web/src/features/aura-chat/AuraModelSelector.tsx`, `AuraModelSelector.test.tsx` (modificados)
  - `docs/architecture/ADR-0018-MODEL-DISCOVERY-CAPABILITIES.md` (novo)
- **Auditoria Geral:**
  - `docs/audits/AUDITORIA_GERAL_AURADESK_NEXORA.md` (novo)

---

## 2. Problema original e causa raiz

`crates/auradesk/src/provider_probe.rs::probe` mantinha uma implementação isolada que:
- Assumia URL padrão `https://api.openai.com/v1` quando `base_url` era omitido;
- Assumia modelo padrão `gpt-4.1-mini` quando `default_model` era omitido;
- Fixava o endpoint `/chat/completions`;
- Enviava sempre `"max_tokens": 1` no payload JSON;
- Em `ipc/providers.rs::provider_test`, quando `credential_id` era `None` (botão "Testar conexão" do card do provider), enviava `secret = None` mesmo havendo credencial habilitada no `SecretStore`.

Isso fazia o botão **Testar conexão** falhar para provedores como **MiniMax**, **OpenRouter**, **Ollama** (`/api/chat`) e modelos de raciocínio OpenAI (`o1`/`o3`/`o4`/`gpt-5` que rejeitam `max_tokens`).

---

## 3. Solução adotada

1. **Reuso direto da infraestrutura ADR-0017 em `crates/auradesk/src/provider_probe.rs`:**
   - Adicionada `probe_provider(record: &ProviderRecord, secret: Option<String>, transport: Arc<dyn ProviderHttpTransport>) -> ProviderProbeResult`.
   - O modelo é resolvido exclusivamente de `record.default_model` ou do primeiro item de `record.models` (sem fallback para `gpt-4.1-mini`).
   - O adaptador concreto é construído via `auradesk_core::infrastructure::provider_runtime::build_provider_adapter`, herdando URL padrão por provider, headers (`HTTP-Referer`, `X-Title`, `Authorization`), endpoints (`/api/chat`, `/responses`, `/chat/completions`), validação estrita de credencial sem fallback silencioso e regras de payload por modelo (`max_completion_tokens`, `max_output_tokens`, `options.num_predict` com `stream: false`, `max_tokens`).
   - Adicionada sanitização (`sanitize_message`) para mascarar qualquer ocorrência do segredo com `[REDACTED]` e limitar tamanho da mensagem de erro.
   - Mantido o wrapper compatível `probe(kind, base_url, model, secret)` delegando para `probe_provider`.

2. **Resolução consistente de credencial em `crates/auradesk/src/ipc/providers.rs::provider_test`:**
   - Quando `credential_id` é informado, valida existência da credencial no provider e busca o segredo no `SecretStore`.
   - Quando `credential_id` é `None`, resolve a primeira credencial habilitada ordenada por `priority` no `SecretStore` (mesma regra de `provider_list_models` e `ProviderRuntimeResolver`), mantendo `None` para provedores locais sem autenticação.

---

## 4. Arquivos alterados nesta missão

- `crates/auradesk/src/provider_probe.rs` (modificado)
- `crates/auradesk/src/ipc/providers.rs` (modificado)
- `crates/auradesk/tests/provider_probe.rs` (novo — testes com `TcpListener` local)
- `docs/design/UX_AGENT_08B_PROVIDER_PROBE_FIX.md` (novo — este documento)

---

## 5. Testes realizados e resultados

| Verificação | Comando | Resultado |
|---|---|---|
| Workspace Rust check | `nix develop path:/tmp/auradesk-ux04-src -c cargo check --workspace` | **Passou** (0 erros) |
| Testes `provider_probe` (`TcpListener` local) | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk --test provider_probe` | **3/3 passaram** (MiniMax, OpenAI Chat + `o3-mini` + Responses, OpenRouter, Ollama, Custom, HTTP 401/429/503, redação `[REDACTED]`, URL inválida, modelo ausente, credencial ausente) |
| Testes `multi_provider_runtime` + `model_discovery` | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk --test multi_provider_runtime --test model_discovery` | **6/6 passaram** (`multi_provider_runtime` 4/4, `model_discovery` 2/2) |
| Testes `ProviderRegistry` (`auradesk-core`) | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk-core --test provider_registry --test provider_scenarios` | **14/14 passaram** (`provider_registry` 6/6, `provider_scenarios` 8/8) |
| Typecheck frontend | `pnpm --filter @auradesk/web typecheck` | **Passou** (`tsc --noEmit`) |
| Testes `ProvidersSection` | `pnpm --filter @auradesk/web test -- src/pages/settings/ProvidersSection.test.tsx` | **1/1 arquivo passou** |
| Build Vite | `pnpm --filter @auradesk/web build` | **Passou** (`built in 2.21s`) |

---

## 6. Limitações restantes

- Não foram executados testes ao vivo contra APIs comerciais externas (OpenAI, OpenRouter, MiniMax) nem contra daemon real do Ollama nesta missão (cobertura baseada em servidores `TcpListener` locais controlados).
- Não foi realizado teste interativo no app Tauri empacotado via Nix para esta alteração específica.
- As pendências estruturais da **ADR-0019** (migração de `ai_provider_status`, `AppShell`, `AuraChatPanel` e chaves órfãs `ai.system_prompt`/`temperature`/`max_tokens`/`thinking`) permanecem fora do escopo desta missão, conforme restrição.
