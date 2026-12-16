# ADR-0019B — Auditoria de Integridade Pós-Implementação

**Data:** 2026-12-15  
**Escopo:** Auditoria crítica da implementação da ADR-0019 (`Canonical Provider Configuration`) antes da aprovação definitiva, com correções localizadas exclusivamente para defeitos comprovados.

---

## 1. Análise por frente auditada (com evidências)

### 1.1 Migrador (`crates/auradesk-core/src/application/provider_migration.rs`)
- **`providers_already_registered`:** interrompe toda a migração logo nas linhas `38-48` (`if !existing.is_empty()`) e **não** avalia configurações individuais em paralelo.
- **Provider existente diferente da configuração legada:** como a guarda é global quando `ai_providers` já possui ao menos 1 registro, uma instalação que já cadastrou um provider (ex.: `ollama`) mantém seu cadastro, seu `active_provider_id` e **preserva** as chaves legadas (`ai.api_key`, etc.) intactas, sem sobrescrita nem perda silenciosa (validado pelo novo teste `skips_without_overwriting_when_existing_provider_differs_from_legacy_target`).
- **Preservação da seleção do provider:** quando `ai_providers` está vazio, o migrador cria o provider e chama `registry.set_active_provider(Some(&provider.id))` (linhas `166`/`181`), gravando `ai.active_provider_id`.
- **Credenciais existentes e tratamento de `ai.api_key` / `ai.minimax.api_key`:** `ai.api_key` (SQLite) é gravada no `SecretStore` via `add_credential`, verificada por leitura (`secret_store.get_secret`) e só então limpa para `""` no SQLite (linhas `171-177`). `ai.minimax.api_key` é migrada quando aplicável e **preservada** no `SecretStore` por compatibilidade retroativa.
- **Retomada após interrupção:** se falhar na gravação/verificação do `SecretStore` ou em `set_active_provider`, o provider criado é removido e `ai.api_key` permanece no SQLite, permitindo retomada limpa na inicialização seguinte (validado por `recovers_and_completes_cleanly_after_prior_secret_store_failure`).

### 1.2 Atomicidade e recuperação
- **Achado e correção aplicada (`provider_migration.rs:158-169`):** embora `registry.delete_provider(&provider.id)` já remova credenciais listadas no SQLite, adicionou-se limpeza explícita `let _ = secret_store.delete_secret(&format!("ai:credential:{}", cred.id));` nos caminhos de erro após `add_credential` (falha de verificação ou falha em `set_active_provider`), garantindo ausência de segredo órfão no `SecretStore` independentemente de rollback SQLite.

### 1.3 Cobertura do Agent Engine
Todos os pontos de construção de `AgentLoopConfig` e `ModelRequest` no workspace foram inspecionados:
- `crates/auradesk/src/ipc/agents.rs` (`agents_run_with_model`, linhas `153-216`): usa `ContextEngineService::resolve_system_prompt()` (lê `AiSystemPrompt` + `AppLocale`) e carrega `AiTemperature`, `AiMaxTokens`, `AiReasoningEffort` e `AiThinking` para `AgentLoopConfig`.
- `crates/auradesk-core/src/application/agent_runtime.rs` (`run_with_model_inner`, linha `1259`): propaga todos os campos de `AgentLoopConfig` para `ModelRequest`.
- `crates/auradesk/src/provider_probe.rs` (linha `65`): constrói `ModelRequest` mínimo (`max_tokens: Some(16)`) via `build_provider_adapter` (ADR-0017).
- `crates/auradesk/src/ai.rs` (`hermes_chat_send` legado): usa `resolve_provider` apenas no caminho legado explícito, não compartilhado com `agents_run_with_model`.
- `crates/auradesk/src/memory.rs:2497`: uso restrito a `#[cfg(test)]`.
- **Ressalva P2 registrada:** `AgentLoop::restore_from_db` persiste `ExecutionPlan` (`plan_json`) e `AgentTaskState`, mas não serializa `AgentLoopConfig` em coluna dedicada de `agent_runs`; uma retomada futura de run em andamento usaria `AgentLoopConfig::default()` se não receber a configuração novamente.

### 1.4 Consistência Frontend / Backend
- **`AuraChatPanel.tsx`:** não grava mais `ai.provider` / `ai.model` em `settingsApi.set`; atualiza sessão + `providersApi.setActive` e dispara `auradesk:provider-changed`.
- **`AppShell.tsx`:** escuta `auradesk:provider-changed` para atualizar `aiProviderLabel` via `aiApi.providerStatus()`.
- **`ipc.ts` (`ai_provider_status` browser):** lê `db.aiProviders` + `ai.active_provider_id` antes de recorrer a `settings.ai.*`.
- **Defeitos encontrados e corrigidos nesta auditoria:**
  1. **`ipcBrowserAura.ts` (`defaultChatSession`, linhas `349-375`):** ainda inicializava `provider` e `model` da sessão default a partir de `settings["ai.provider"]` / `settings["ai.model"]`, ignorando `db.aiProviders`. **Corrigido** com `resolveCanonicalDefaultProviderAndModel(db)`.
  2. **`ProvidersSection.tsx`:** `toggleProvider`, `setDefaultModelForProvider`, `removeProvider`, `addCredential`, `updateCredential` e `removeCredential` não disparavam `auradesk:provider-changed`, podendo deixar o `AppShell` desatualizado até a troca de aba. **Corrigido** centralizando `notifyProviderChanged()`.

### 1.5 Contratos de parâmetros por adaptador (`provider_runtime.rs` e `minimax_provider.rs`)
- **MiniMax (`minimax_provider.rs:95-134`):** `M3`/`M3.1` omite `temperature`, usa `max_completion_tokens`, envia `reasoning_effort` em `M3.1` e normaliza `ThinkingMode::Disabled -> ThinkingMode::Adaptive` (evitando HTTP 400 conhecido da API MiniMax). Validado por teste `minimax_m31_respects_temperature_omission_and_thinking_normalization`.
- **OpenAI (`provider_runtime.rs:155-182`):** `/responses` usa `max_output_tokens`; `/chat/completions` para `o1`/`o3`/`o4`/`gpt-5` omite `temperature`, usa `max_completion_tokens` e `reasoning_effort` clamped até `high`.
- **OpenRouter (`provider_runtime.rs:249-263`):** envia `temperature`, `max_tokens` e `reasoning.effort` para modelos de raciocínio reconhecidos.
- **Ollama (`provider_runtime.rs:322-342`):** envia `stream: false`, `options.num_predict`, `options.temperature` e omite `reasoning_effort`/`thinking`.
- **Custom OpenAI-compatible (`provider_runtime.rs:379-384`):** envia `temperature` e `max_tokens` padrão.
- **Ressalva P2 registrada (fora do escopo da ADR-0019):** o catálogo de capacidades da ADR-0018 ainda não persiste em SQLite; portanto, a verificação de suporte a `reasoning`/`tools` nos adaptadores continua usando as regras da ADR-0017 até o fechamento futuro dessa persistência.

---

## 2. Achados classificados por severidade

| ID | Sev | Descrição | Evidência | Status |
|---|---|---|---|---|
| **019B-01** | **P1** | `defaultChatSession` no fallback browser (`ipcBrowserAura.ts`) lia `settings["ai.provider"]`/`"ai.model"` ignorando `db.aiProviders` | `apps/web/src/lib/ipcBrowserAura.ts:349-352` | **Corrigido** |
| **019B-02** | **P1** | Mutações em `ProvidersSection.tsx` (remover, alternar, modelo padrão, credenciais) não emitiam `auradesk:provider-changed` | `apps/web/src/pages/settings/ProvidersSection.tsx:175-338` | **Corrigido** |
| **019B-03** | **P2** | Rollback de `provider_migration.rs` dependia apenas de `delete_provider` para limpar o `SecretStore` | `crates/auradesk-core/src/application/provider_migration.rs:158-169` | **Corrigido** |
| **019B-04** | **P2** | `AgentLoop::restore_from_db` não persiste `AgentLoopConfig` (`temperature`/`thinking`/`max_tokens`) | `crates/auradesk-core/src/application/agent_runtime.rs` | **Documentado** (fora do escopo ADR-0019) |
| **019B-05** | **P2** | Adaptadores ADR-0017 ainda não consultam catálogo persistido da ADR-0018 (não implementado ainda) | `crates/auradesk-core/src/infrastructure/provider_runtime.rs` | **Documentado** (pendência conhecida da ADR-0018) |

---

## 3. Testes adicionados e executados

### Testes adicionados nesta auditoria
- `crates/auradesk-core/tests/provider_migration.rs`: `skips_without_overwriting_when_existing_provider_differs_from_legacy_target` e `recovers_and_completes_cleanly_after_prior_secret_store_failure` (total: 6 testes).
- `crates/auradesk/tests/canonical_provider_config.rs`: `minimax_m31_respects_temperature_omission_and_thinking_normalization` (total: 3 testes).
- `apps/web/src/features/aura-chat/canonicalProviderConfig.test.tsx`: teste de inicialização da sessão browser default a partir de `db.aiProviders` (total: 3 testes).

### Resultados após todas as correções
- **Rust (`cargo check --workspace`):** passou (`0` erros, `0` warnings).
- **Rust unit/migração/registry (`auradesk-core`):**
  - `provider_migration`: **6/6 passaram**
  - `provider_registry`: **6/6 passaram**
  - `provider_scenarios`: **8/8 passaram**
- **Rust integração HTTP local (`auradesk` com `TcpListener`):**
  - `canonical_provider_config`: **3/3 passaram**
  - `multi_provider_runtime`: **4/4 passaram**
  - `model_discovery`: **2/2 passaram**
  - `provider_probe`: **3/3 passaram**
  - `reasoning_effort_integration`: **1/1 passou**
- **Frontend (`@auradesk/web`):**
  - `pnpm --filter @auradesk/web typecheck`: **passou** (`tsc --noEmit`).
  - `pnpm --filter @auradesk/web test -- src/features/aura-chat/canonicalProviderConfig.test.tsx src/features/aura-chat/AuraModelSelector.test.tsx src/pages/settings/ProvidersSection.test.tsx`: **3/3 arquivos, 10/10 testes passaram**.
  - `pnpm --filter @auradesk/web build`: **passou** (`vite build`).

### Não executados (`NOT TESTED`)
- Chamadas ao vivo contra APIs externas (**OpenAI**, **OpenRouter**, **MiniMax**).
- Execução real contra daemon **Ollama**.
- Reconstrução `nix build` e QA nativo na janela Tauri/WebKitGTK.

---

## 4. Veredito

**APROVADO COM RESSALVAS**

Os defeitos de integridade encontrados na migração, no fallback browser e na sincronização de eventos do `ProvidersSection` foram corrigidos e validados com testes reais. As duas ressalvas remanescentes (`019B-04` e `019B-05`) pertencem a ciclos próprios (retomada de `AgentLoopConfig` e persistência do catálogo ADR-0018) e não comprometem a aprovação da **ADR-0019**.
