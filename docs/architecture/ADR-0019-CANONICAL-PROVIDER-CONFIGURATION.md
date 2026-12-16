# ADR-0019: Canonical Provider Configuration

**Status:** Implemented (local working tree, awaiting review/commit)  
**Date:** 2026-12-15  
**Relates to:** ADR-0016 (Agent Engine), ADR-0017 (Multi-Provider Runtime), ADR-0018 (Model Discovery & Capabilities), UX-AGENT-08, AUD-01 / AUD-04  

---

## 1. Problema atual e fontes de verdade existentes

Após a entrega da ADR-0017 (`ProviderRuntimeResolver` + `ai_providers` + `SecretStore`) e da UX-AGENT-08 (remoção do formulário duplicado em `settingsSchema.ts`), o AuraDesk ainda mantinha duas fontes de verdade paralelas:

1. **Fonte canônica (`ai_providers` + `SecretStore` + `ai.active_provider_id`):** usada por `agents_run_with_model`, `ProviderRegistry`, `provider_test` e `provider_list_models`.
2. **Fonte legada (`settings` `ai.provider`, `ai.base_url`, `ai.model`, `ai.api_key` e fallback `ai.minimax.api_key`):** ainda lida por `ai::provider_status` (`ai_provider_status`), `hermes_chat_send`, `AppShell` e `ipc.ts` (fallback browser), e ainda gravada pelo `AuraChatPanel.tsx` ao trocar de modelo no chat.

Além disso, a remoção da UI de configurações `group: "ai"` deixou órfãs as chaves `ai.system_prompt`, `ai.temperature`, `ai.max_tokens` e `ai.thinking`, enquanto `agents_run_with_model` ignorava `ai.system_prompt` e não encaminhava `temperature` nem `thinking` ao `AgentLoopConfig`.

---

## 2. Decisão arquitetural

1. **`ProviderRegistry` (`ai_providers`) é a única fonte canônica** para identidade, tipo, `base_url`, modelos e seleção do provider ativo (`ai.active_provider_id`), respeitando a precedência por sessão definida na ADR-0017 (`session.provider` → `ai.active_provider_id` → menor `priority` habilitado).
2. **`SecretStore` é o único destino de credenciais** (`ai:credential:{credential_id}`). Nenhuma migração grava API keys em SQLite, logs ou relatórios.
3. **`ai_provider_status` (Rust e fallback browser)** passa a consultar `ProviderRegistry` como fonte primária sempre que existir ao menos um provider registrado, recorrendo ao caminho legado (`ai::resolve_provider`) exclusivamente quando `ProviderRegistry` estiver vazio (instalações legadas ou modo CLI/offline).
4. **Eliminação de escritas duplicadas no frontend:** `AuraChatPanel.tsx` deixa de gravar `ai.provider` e `ai.model` em `settings`, atualizando exclusivamente a sessão e o provider ativo no `ProviderRegistry` e emitindo o evento `auradesk:provider-changed` para sincronizar o `AppShell`.

---

## 3. Estratégia de migração idempotente e compatibilidade retroativa

Implementada em `crates/auradesk-core/src/application/provider_migration.rs::migrate_legacy_provider_settings` e executada uma vez na inicialização em `crates/auradesk/src/runtime.rs`:

- **Guarda de não sobrescrita:** se `ProviderRegistry::list()` retornar qualquer provider cadastrado, a migração é ignorada (`skipped_reason: "providers_already_registered"`), garantindo idempotência e proteção de cadastros existentes.
- **Resolução legada:** lê `ai.provider`, `ai.base_url`, `ai.model`, `ai.api_key` e verifica `ai.minimax.api_key` no `SecretStore`. Provedores não-HTTP (`offline`, `hermes_cli`, `codex_cli`) não são migrados para `ai_providers`.
- **Caso especial `ai.api_key`:** o segredo é inserido via `ProviderRegistry::add_credential` e **verificado imediatamente** com `SecretStore::get_secret`. Se a gravação ou verificação falhar, o provider recém-criado é removido (rollback) e `settings.ai.api_key` permanece intacto. Somente após verificação bem-sucedida e ativação do provider, `settings.ai.api_key` é limpo para `""` no SQLite.
- **Caso especial `ai.minimax.api_key`:** é migrado para uma credencial associada ao provider MiniMax quando aplicável, mas **preservado** no `SecretStore` por compatibilidade retroativa enquanto existirem fluxos ou testes legados que dependam dele.

---

## 4. Tratamento das configurações órfãs

| Chave | Destino arquitetural | Como chega ao `ModelRequest` |
|---|---|---|
| `ai.system_prompt` | Preservada e conectada ao `AgentLoop` | `agents_run_with_model` chama `ContextEngineService::resolve_system_prompt()`, que combina `SettingsKey::AiSystemPrompt` + `AppLocale` |
| `ai.temperature` | Preservada e conectada ao `AgentLoopConfig` | Lida em `agents_run_with_model` (`0.0..=2.0`), encaminhada a `ModelRequest.temperature`; omitida por adaptadores incompatíveis (ex.: `o1`/`o3`/`o4`/`gpt-5`) |
| `ai.max_tokens` | Preservada e conectada ao `AgentLoopConfig` | Lida em `agents_run_with_model` (`> 0`), encaminhada a `ModelRequest.max_tokens` (`max_completion_tokens` / `max_output_tokens` / `num_predict` conforme adaptador) |
| `ai.thinking` | Preservada e conectada ao `AgentLoopConfig` | Lida em `agents_run_with_model` (`ThinkingMode`), encaminhada a `ModelRequest.thinking` |
| `ai.reasoning_effort` | Ativa (já integrada) | Preservada em `AuraChatPanel` + `agents_run_with_model` + `AgentLoopConfig.reasoning_effort` |

---

## 5. Consequências e plano de remoção gradual

- **Positivas:** estado único entre Settings, Top Context Bar (`AppShell`), Chat (`AuraChatPanel`) e Agent Engine (`agents_run_with_model`); eliminação de segredo em texto claro `ai.api_key` após migração verificada; fim das escritas duplicadas.
- **Negativas / Trade-offs:** `ai.rs::resolve_provider` permanece temporariamente como fallback para `ProviderRegistry` vazio e modos CLI (`hermes_cli`/`codex_cli`).
- **Remoção gradual futura:** após um ciclo de release em produção com a migração automática ativa e migração dos modos CLI para o `ProviderRegistry`, as chaves `ai.provider`, `ai.base_url`, `ai.model` e `ai.api_key` (mantendo redação em backups históricos) poderão ser descontinuadas do `resolve_provider`.
