# ADR-0019 — Relatório de Implementação: Canonical Provider Configuration

**Data:** 2026-12-15  
**Branch:** `main` (sobre os 3 commits locais `1da2242`, `d2c09b1`, `728ae07`)

---

## 1. Diagnóstico inicial

A auditoria geral pré-ADR-0019 identificou coexistência entre a fonte canônica (`ProviderRegistry` / `ai_providers` + `SecretStore`) e as chaves legadas `settings.ai.*`:
- `ai::provider_status` (`ai_provider_status`), `AppShell` e o fallback browser em `ipc.ts` continuavam lendo `settings.ai.provider`, `ai.model`, `ai.base_url` e `ai.api_key`.
- `AuraChatPanel.tsx` ainda gravava `settingsApi.set("ai.provider", ...)` e `settingsApi.set("ai.model", ...)` ao trocar de modelo.
- `ai.system_prompt`, `ai.temperature`, `ai.max_tokens` e `ai.thinking` estavam órfãs na UI e desconectadas do `AgentLoop` (`agents_run_with_model`).

---

## 2. Decisão arquitetural

Documentada em `docs/architecture/ADR-0019-CANONICAL-PROVIDER-CONFIGURATION.md`:
- **`ProviderRegistry` (`ai_providers` + `ai.active_provider_id`)** é a fonte canônica única de configuração de providers.
- **`SecretStore`** é o único destino de credenciais.
- **`ai_provider_status`** (backend Rust e fallback browser) lê do `ProviderRegistry` como fonte primária e recorre ao legado apenas quando `ProviderRegistry` está vazio.
- **`AgentLoopConfig` / `agents_run_with_model`** consomem explicitamente `ai.system_prompt`, `ai.temperature`, `ai.max_tokens`, `ai.thinking` e `ai.reasoning_effort`, com filtragem por adaptador.

---

## 3. Arquivos modificados e criados

### Backend Rust
- `crates/auradesk-core/src/application/provider_migration.rs` (novo — migrador idempotente)
- `crates/auradesk-core/src/application/mod.rs` (modificado — exporta `provider_migration`)
- `crates/auradesk-core/src/domain/agent_runtime.rs` (modificado — `temperature: Option<f32>` e `thinking: Option<ThinkingMode>` em `AgentLoopConfig`)
- `crates/auradesk-core/src/application/agent_runtime.rs` (modificado — encaminha `temperature` e `thinking` para `ModelRequest`)
- `crates/auradesk/src/runtime.rs` (modificado — executa migração idempotente no startup após `Db::open`)
- `crates/auradesk/src/ipc/agents.rs` (modificado — usa `ContextEngineService::resolve_system_prompt()` e carrega `AiTemperature`, `AiMaxTokens`, `AiThinking` em `AgentLoopConfig`)
- `crates/auradesk/src/ai.rs` (modificado — `provider_status` consulta `ProviderRegistry` primeiro)
- `crates/auradesk-core/tests/provider_migration.rs` (novo — 4 testes de migração e rollback)
- `crates/auradesk/tests/canonical_provider_config.rs` (novo — 2 testes de status canônico e `AgentLoop` com `TcpListener`)

### Frontend
- `apps/web/src/features/aura-chat/AuraChatPanel.tsx` (modificado — remove escrita em `ai.provider`/`ai.model`; emite `auradesk:provider-changed`)
- `apps/web/src/pages/settings/ProvidersSection.tsx` (modificado — emite `auradesk:provider-changed` ao salvar/ativar)
- `apps/web/src/app/layout/AppShell.tsx` (modificado — escuta `auradesk:provider-changed` para atualizar `aiProviderLabel`)
- `apps/web/src/lib/ipc.ts` (modificado — `ai_provider_status` browser lê `db.aiProviders` primeiro)
- `apps/web/src/features/aura-chat/canonicalProviderConfig.test.tsx` (novo — 2 testes de consistência frontend)

### Documentação
- `docs/architecture/ADR-0019-CANONICAL-PROVIDER-CONFIGURATION.md` (novo)
- `docs/design/ADR_0019_IMPLEMENTATION_REPORT.md` (novo — este documento)

---

## 4. Estratégia de migração

`migrate_legacy_provider_settings(db, secret_store)`:
1. Aborta sem alterações se `ProviderRegistry::list()` já contiver qualquer provider cadastrado.
2. Mapeia `ai.provider` (`openai`, `minimax`, `openrouter`, `ollama`, `custom`, etc.) ou infere de `auto` quando há chave/URL legada ou `ai.minimax.api_key`.
3. Cria o provider e, se houver segredo, armazena via `add_credential`, **verifica** a leitura no `SecretStore` e só então ativa o provider e limpa `settings.ai.api_key`.
4. Em falha no `SecretStore`, executa rollback removendo o provider recém-criado e mantém `settings.ai.api_key` intacto.

---

## 5. Configurações preservadas

- `ai.active_provider_id` (fonte canônica do provider ativo no `ProviderRegistry`)
- `ai.reasoning_effort` (controle ativo de esforço de raciocínio)
- `ai.system_prompt`, `ai.temperature`, `ai.max_tokens`, `ai.thinking` (conectadas ao `AgentLoop` via `agents_run_with_model`)
- `ai.minimax.api_key` no `SecretStore` (preservado por compatibilidade retroativa)

---

## 6. Configurações migradas

- `ai.provider` → `ai_providers.kind`
- `ai.base_url` → `ai_providers.base_url`
- `ai.model` → `ai_providers.default_model` + `models`
- `ai.api_key` → `SecretStore` (`ai:credential:{id}`), com limpeza da cópia em texto puro no SQLite somente após verificação

---

## 7. Configurações aposentadas

- Escrita dupla no frontend (`AuraChatPanel.tsx` não grava mais `settings.ai.provider` nem `settings.ai.model`).
- Leitura primária de `settings.ai.*` em `ai_provider_status` (Rust e browser fallback) substituída por `ProviderRegistry`.

*(Nota: o fallback `resolve_provider` em `ai.rs` permanece temporariamente apenas para instalações com `ProviderRegistry` vazio ou modos CLI `hermes_cli`/`codex_cli`, conforme política gradual da ADR-0019.)*

---

## 8. Testes executados

- **Rust workspace check:** `cargo check --workspace` — **passou** (0 erros, 0 warnings).
- **Migração e Registry (`auradesk-core`):** `provider_migration` (**4/4**), `provider_registry` (**6/6**), `provider_scenarios` (**8/8**).
- **Unitários (`auradesk --lib`):** **70/70 passaram**.
- **Integração com `TcpListener` local (`auradesk`):** `canonical_provider_config` (**2/2**), `multi_provider_runtime` (**4/4**), `model_discovery` (**2/2**), `provider_probe` (**3/3**), `reasoning_effort_integration` (**1/1**).
- **Frontend:** `pnpm --filter @auradesk/web typecheck` (`tsc --noEmit`), `pnpm --filter @auradesk/web test` e `pnpm --filter @auradesk/web build` (resultados finais confirmados na saída de execução).

---

## 9. Testes não executados (`NOT TESTED`)

- Chamadas ao vivo contra APIs externas reais (**OpenAI**, **OpenRouter**, **MiniMax**).
- Execução real contra daemon local do **Ollama**.
- Reconstrução de pacote **Nix** (`nix build`) e QA interativo em janela nativa **Tauri/WebKitGTK** no NixOS.
- Suíte ao vivo do **NEXORA** (`nexora_live_*`, serviço `127.0.0.1:8919` fora do escopo desta missão).

---

## 10. Riscos remanescentes

- Instalações exclusivamente CLI (`hermes_cli`/`codex_cli`) continuam usando `resolve_provider` em `ai.rs` até eventual suporte no `ProviderRegistry`.
- `ai.system_prompt`, `ai.temperature`, `ai.max_tokens` e `ai.thinking` ainda não possuem controles dedicados de edição na UI após a remoção do formulário na UX-AGENT-08 (ficam disponíveis via configurações persistidas/API).

---

## 11. Compatibilidade retroativa

Preservada integralmente: bancos existentes sem `ai_providers` são migrados automaticamente no startup sem perda de dados; `ai.minimax.api_key` permanece funcional; backups continuam redigindo `ai.api_key`.

---

## 12. Veredito final

**CONCLUÍDA E APROVADA PARA REVISÃO/COMMIT.** Todos os critérios de conclusão da ADR-0019 foram atendidos no código e comprovados por testes automatizados e servidores HTTP locais.
