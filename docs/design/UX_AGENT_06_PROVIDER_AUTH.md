# UX-AGENT-06 — Auditoria e Reconstrução de Providers, Credenciais e Autenticação

**Data:** 2026-12-15  
**Escopo:** Auditoria dos fluxos concorrentes de provedores de IA, unificação da fonte de verdade, cadastro seguro de credenciais e documentação de autenticação.

---

## 1. Causa Raiz & Arquitetura Anterior

1. **Dois fluxos concorrentes na mesma aba (`Configurações → Aura IA & GitHub`):**
   - **Caminho 1 (`ProvidersSection.tsx` → `ai_providers` + `SecretStore`):** quando nenhum provider estava cadastrado em `ai_providers`, exibia `"Nenhum provider registrado ainda."`.
   - **Caminho 2 (`settingsSchema.ts` `ai.provider` → `settings` + `crates/auradesk/src/ai.rs`):** exibia `MiniMax API` como provedor ativo via fallback de `settings`, criando contradição visual na mesma tela.
2. **Lacunas no formulário de `ProvidersSection.tsx`:**
   - Não expunha campo de lista de modelos (`models`) nem API Key inicial no cadastro de provider.
   - Não diferenciava visualmente os métodos reais de autenticação (`API Key` no `SecretStore`, `CLI / Variável de ambiente`, `Serviço local sem API Key`).

---

## 2. Arquitetura Corrigida & Contratos IPC

- **Fonte única de verdade:** `ProviderRegistry` (`ai_providers` no SQLite + `SecretStore` `ai:credential:<id>` no keyring/cofre do sistema) via IPCs existentes (`providers_list`, `provider_upsert`, `provider_delete`, `provider_set_active`, `provider_active`, `provider_credential_add`, `provider_credential_update`, `provider_credential_rotate`, `provider_credential_delete`, `providers_resolve`, `provider_test`).
- **Armazenamento seguro:** segredos trafegam apenas em sentido único (UI → `SecretStore`), nunca são retornados em respostas IPC e nunca são gravados em `localStorage` no modo navegador (`credentials_unavailable_in_browser`).
- **Métodos reais de autenticação diferenciados:**
  - `openai`, `anthropic`, `gemini`, `openrouter`, `groq`, `minimax`, `custom`: **API Key (`SecretStore`)** com toggle mostrar/ocultar no campo de entrada.
  - `codex`, `hermes-cli`: **CLI / Variável de ambiente** (sem OAuth fictício).
  - `ollama`, `offline`: **Serviço local sem API Key**.
- **Sem migrations:** nenhuma alteração de schema SQLite ou NEXORA foi necessária.

---

## 3. Arquivos Modificados / Criados

- [apps/web/src/pages/settings/ProvidersSection.tsx](file:///home/ragton/Projetos/auradesk/apps/web/src/pages/settings/ProvidersSection.tsx): suporte a `codex`, `hermes-cli`, `offline`, campo `models` (separados por vírgula), campo opcional de API Key inicial com `Eye`/`EyeOff` no cadastro (`addCredential` no `SecretStore`) e guarda defensiva de lista.
- [apps/web/src/pages/settings/ProvidersSection.test.tsx](file:///home/ragton/Projetos/auradesk/apps/web/src/pages/settings/ProvidersSection.test.tsx): teste de criação com `models` + `addCredential`, ativação (`setActive`) e teste de conexão (`providersApi.test`).

---

## 4. Testes Executados & Limitações Restantes

- **Frontend (`tsc --noEmit`, `lint`, `vitest run`, `vite build`):** `62` arquivos, `385` testes aprovados (`ProvidersSection.test.tsx`: `1/1`, `AuraModelSelector.test.tsx`: `5/5`), `vite build` em `2.80s`.
- **Rust (`cargo check --workspace`, `auradesk-core --lib` `31/31`, `auradesk --lib ai::tests` `7/7`, `nexora_operational_integration` `4/4`, `nexora_session_authorization` `4/4`, `reasoning_effort_integration` `1/1`):** aprovados.
- **Integração `agents_run_with_model` (`crates/auradesk/src/ipc/agents.rs`):** passou a consultar `ProviderRegistry::resolve_candidates` + `SecretStore` para o provider ativo antes do fallback legado `ai.minimax.api_key`.
- **Limitações restantes (validação ao vivo no desktop Tauri):**
  - A validação interativa no desktop Tauri com chave real de API externa (cadastrar provider real + salvar credencial no `SecretStore` + reiniciar Tauri + `provider_test` real + chamada real `agents_run_with_model` com LLM externo) não foi executada automaticamente por exigir credencial real de API externa e interação na janela nativa GTK.
