# Consolidação e Auditoria do Working Tree Pré-ADR-0019 — AuraDesk

**Data:** 2026-12-15  
**Escopo:** Inventário técnico completo do working tree local de `/home/ragton/Projetos/auradesk` antes da organização de commits e início da ADR-0019.  
**Restrição aplicada:** Nenhum `git commit`, `git push`, `git reset`, `git checkout`, `git clean` ou edição de código foi executado.

---

## 1. Estado Git inicial

- **Branch atual:** `main` (`main...origin/main`)
- **HEAD atual:** `2aac694` (`docs(design): add UX-AGENT-05, UX-AGENT-06, and UX-AGENT-06B validation reports`)
- **Divergência com `origin/main`:** `0` commits à frente, `0` commits atrás (`git rev-list --left-right --count origin/main...HEAD` → `0	0`)
- **Área de stage (`git diff --cached --stat`):** vazia (0 arquivos staged)
- **Resumo do working tree (`git diff --stat` + não rastreados):**
  - **16 arquivos modificados** (`+674` inserções, `-226` remoções)
  - **11 arquivos não rastreados** (antes da criação deste relatório; **12** contando este documento)
  - **0 arquivos removidos**, **0 arquivos renomeados**

---

## 2. Inventário completo de arquivos

| Arquivo | Status Git | Resumo da alteração real |
|---|---|---|
| `crates/auradesk-core/src/infrastructure/provider_runtime.rs` | `??` (novo) | `ProviderRuntimeResolver`, `ProviderHttpTransport` e 5 adaptadores (`MiniMax`, `OpenAI`, `OpenRouter`, `Ollama`, `Custom`) |
| `crates/auradesk-core/src/infrastructure/model_discovery.rs` | `??` (novo) | `discover_provider_models`, `DiscoveredModel` (tri-state), `CapabilitiesSource`, `CapabilitiesConfidence`, `ProviderHttpGetTransport` |
| `crates/auradesk-core/src/infrastructure/mod.rs` | `M` (`+2`) | Exporta `pub mod model_discovery;` e `pub mod provider_runtime;` |
| `crates/auradesk/src/ai.rs` | `M` (`+100`) | Implementa `ReqwestProviderTransport` com `ProviderHttpTransport` e `ProviderHttpGetTransport` |
| `crates/auradesk/src/ipc/agents.rs` | `M` (`+16/-43` aprox., `59` linhas diff) | `agents_run_with_model` passa a resolver o provider via `ProviderRuntimeResolver::resolve` em vez de instanciar `MiniMaxModelProvider` direto |
| `crates/auradesk/src/ipc/providers.rs` | `M` (`+110` total diff) | Atualiza `provider_test` para usar `probe_provider` + credencial prioritária e adiciona `provider_list_models` |
| `crates/auradesk/src/provider_probe.rs` | `M` (`238` linhas diff) | Refatora `probe` em torno de `probe_provider` reutilizando `build_provider_adapter` e sanitização `[REDACTED]` |
| `crates/auradesk/src/runtime.rs` | `M` (`+1`) | Registra `crate::ipc::providers::provider_list_models` no `invoke_handler` Tauri |
| `crates/auradesk/tests/multi_provider_runtime.rs` | `??` (novo) | 4 testes com `TcpListener` local validando os 5 adaptadores, headers, reasoning e ausência de fallback silencioso |
| `crates/auradesk/tests/model_discovery.rs` | `??` (novo) | 2 testes com `TcpListener` local validando discovery e erros HTTP 401/403/429/JSON inválido |
| `crates/auradesk/tests/provider_probe.rs` | `??` (novo) | 3 testes com `TcpListener` local validando os 5 protocolos, HTTP 401/429/503, `[REDACTED]`, URL inválida e falta de modelo/credencial |
| `apps/web/src/pages/settings/settingsSchema.ts` | `M` (`-98/+...`) | Remove definições de `group: "ai"` (`ai.provider`, `ai.model`, `ai.base_url`, `ai.api_key`, etc.) e ajusta seção `ai` para `groups: ["github"]` |
| `apps/web/src/pages/SettingsPage.test.tsx` | `M` (`3` linhas diff) | Atualiza expectativas de Settings após remoção do formulário legado |
| `apps/web/src/pages/SettingsPage.settingsWork.test.tsx` | `M` (`7` linhas diff) | Atualiza expectativas de Settings após remoção do formulário legado |
| `apps/web/src/lib/auraTypes.ts` | `M` (`+32`) | Adiciona tipos `CapabilitiesSource`, `CapabilitiesConfidence`, `DiscoveredModel`, `ModelDiscoveryResult` |
| `apps/web/src/lib/ipc.ts` | `M` (`+4`) | Expõe `providersApi.listModels` chamando `provider_list_models` |
| `apps/web/src/lib/ipcBrowserAura.ts` | `M` (`+29`) | Adiciona fallback browser para `provider_list_models` |
| `apps/web/src/pages/settings/ProvidersSection.tsx` | `M` (`+135`) | Botão *Atualizar modelos*, exibição de modelos descobertos, data e erros de discovery |
| `apps/web/src/pages/settings/ProvidersSection.test.tsx` | `M` (`+29`) | Testes para descoberta e atualização de modelos |
| `apps/web/src/features/aura-chat/AuraModelSelector.tsx` | `M` (`+13`) | Ajustes no seletor de modelos/capacidades exibidas no chat |
| `apps/web/src/features/aura-chat/AuraModelSelector.test.tsx` | `M` (`+40`) | Testes do `AuraModelSelector` |
| `docs/architecture/ADR-0017-MULTI-PROVIDER-RUNTIME.md` | `??` (novo) | Documento arquitetural da ADR-0017 |
| `docs/architecture/ADR-0018-MODEL-DISCOVERY-CAPABILITIES.md` | `??` (novo) | Documento arquitetural da ADR-0018 |
| `docs/design/UX_AGENT_07_MULTI_PROVIDER_VALIDATION.md` | `??` (novo) | Relatório de validação da ADR-0017 |
| `docs/design/UX_AGENT_08B_PROVIDER_PROBE_FIX.md` | `??` (novo) | Relatório da correção do `provider_probe` |
| `docs/design/assets/ux-agent-08/ux08-settings-ai-1366x768.png` | `??` (novo) | Evidência visual da UX-AGENT-08 |
| `docs/audits/AUDITORIA_GERAL_AURADESK_NEXORA.md` | `??` (novo) | Relatório da Auditoria Geral de Arquitetura e Qualidade |
| `docs/audits/CONSOLIDACAO_WORKING_TREE_PRE_ADR_0019.md` | `??` (novo) | Este relatório de consolidação do working tree |

---

## 3. Classificação por entrega

### A. ADR-0017 — Multi-Provider Runtime (exclusivos)
- `crates/auradesk-core/src/infrastructure/provider_runtime.rs` — núcleo da ADR-0017.
- `crates/auradesk/src/ipc/agents.rs` — integra `agents_run_with_model` ao `ProviderRuntimeResolver`.
- `crates/auradesk/tests/multi_provider_runtime.rs` — suíte HTTP local da ADR-0017.
- `docs/architecture/ADR-0017-MULTI-PROVIDER-RUNTIME.md` — ADR oficial.
- `docs/design/UX_AGENT_07_MULTI_PROVIDER_VALIDATION.md` — relatório de validação da entrega.

### B. UX-AGENT-08 — Remoção do formulário duplicado de providers (exclusivos)
- `apps/web/src/pages/settings/settingsSchema.ts` — remove o grupo duplicado `ai` da UI de Settings.
- `apps/web/src/pages/SettingsPage.test.tsx` — atualização de teste correspondente.
- `apps/web/src/pages/SettingsPage.settingsWork.test.tsx` — atualização de teste correspondente.
- `docs/design/assets/ux-agent-08/ux08-settings-ai-1366x768.png` — screenshot de evidência.

### C. ADR-0018 — Model Discovery & Capabilities (exclusivos)
- `crates/auradesk-core/src/infrastructure/model_discovery.rs` — parser e catálogo tipado de descoberta.
- `crates/auradesk/src/runtime.rs` — registra o comando Tauri `provider_list_models`.
- `crates/auradesk/tests/model_discovery.rs` — suíte HTTP local da ADR-0018.
- `apps/web/src/lib/auraTypes.ts` — DTOs TypeScript de discovery.
- `apps/web/src/lib/ipc.ts` — wrapper IPC `providersApi.listModels`.
- `apps/web/src/lib/ipcBrowserAura.ts` — fallback browser para `provider_list_models`.
- `apps/web/src/pages/settings/ProvidersSection.tsx` e `ProvidersSection.test.tsx` — UI e testes de descoberta de modelos.
- `apps/web/src/features/aura-chat/AuraModelSelector.tsx` e `AuraModelSelector.test.tsx` — seletor de modelos no chat.
- `docs/architecture/ADR-0018-MODEL-DISCOVERY-CAPABILITIES.md` — ADR oficial.

### D. Auditoria Geral AuraDesk/NEXORA (exclusivos)
- `docs/audits/AUDITORIA_GERAL_AURADESK_NEXORA.md` — auditoria técnica global.
- `docs/audits/CONSOLIDACAO_WORKING_TREE_PRE_ADR_0019.md` — este relatório de consolidação.

### E. UX-AGENT-08B — Provider Probe (exclusivos)
- `crates/auradesk/src/provider_probe.rs` — refatoração de `probe` / `probe_provider` sobre `build_provider_adapter`.
- `crates/auradesk/tests/provider_probe.rs` — suíte `TcpListener` para os 5 provedores, erros HTTP e redação.
- `docs/design/UX_AGENT_08B_PROVIDER_PROBE_FIX.md` — documentação da correção.

### F. Alterações compartilhadas entre entregas (3 arquivos)
1. `crates/auradesk-core/src/infrastructure/mod.rs`:
   - Linha `+pub mod model_discovery;` (ADR-0018)
   - Linha `+pub mod provider_runtime;` (ADR-0017)
2. `crates/auradesk/src/ai.rs`:
   - `struct ReqwestProviderTransport;` + `impl ProviderHttpTransport for ReqwestProviderTransport` (ADR-0017)
   - `impl ProviderHttpGetTransport for ReqwestProviderTransport` (ADR-0018)
3. `crates/auradesk/src/ipc/providers.rs`:
   - Alteração em `provider_test` chamando `probe_provider` e resolvendo credencial habilitada (UX-AGENT-08B)
   - Novo comando `provider_list_models` (ADR-0018)

### G. Alterações não identificadas
- **Nenhuma.** Todas as 27 alterações mapeadas correspondem diretamente às 5 entregas listadas.

---

## 4. Dependências entre entregas

1. **ADR-0018 → ADR-0017:** dependência direta de compilação. `model_discovery.rs` importa `provider_runtime::HttpRequestHeader`, e `ai.rs` implementa `ProviderHttpGetTransport` sobre `ReqwestProviderTransport` introduzido na ADR-0017.
2. **UX-AGENT-08B → ADR-0017:** dependência direta de compilação. `provider_probe.rs` utiliza `provider_runtime::{build_provider_adapter, ProviderHttpTransport}` e `ai::ReqwestProviderTransport`.
3. **UX-AGENT-08 → Independente das entregas Rust:** apenas remove o formulário duplicado em `settingsSchema.ts` e atualiza testes de `SettingsPage`.
4. **Auditoria Geral → Somente documentação:** não depende de código para compilar, mas referencia todas as entregas acima.
5. **Coerência código × documentação e compatibilidade:**
   - A documentação da Auditoria Geral já registra com transparência que `ADR-0018` ainda não persiste metadados de capacidade em SQLite e que chaves `settings.ai.*` ainda têm consumidores legados (`ai_provider_status`, `AuraChatPanel.tsx`), tratados na futura ADR-0019.
   - Nenhuma migração SQLite foi alterada, nenhuma credencial no `SecretStore` foi removida e `provider_probe::probe` manteve assinatura compatível.

---

## 5. Alterações desconhecidas ou suspeitas

- **Nenhuma alteração suspeita, segredo, token, artefato temporário ou modificação no `flake.nix` foi encontrada.**

---

## 6. Testes executados e resultados (verificados nesta rodada)

| Verificação | Comando executado | Resultado |
|---|---|---|
| Rust workspace check | `nix develop path:/tmp/auradesk-ux04-src -c cargo check --workspace` | **Passou** (`0` erros) |
| Testes `auradesk` (ADR-0017, ADR-0018, UX-AGENT-08B) | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk --test multi_provider_runtime --test model_discovery --test provider_probe` | **9/9 passaram** (`multi_provider_runtime`: 4/4; `model_discovery`: 2/2; `provider_probe`: 3/3) |
| Typecheck frontend | `pnpm --filter @auradesk/web typecheck` | **Passou** (`tsc --noEmit`) |
| Testes frontend afetados | `pnpm --filter @auradesk/web test -- src/pages/SettingsPage.test.tsx src/pages/SettingsPage.settingsWork.test.tsx src/pages/settings/ProvidersSection.test.tsx src/features/aura-chat/AuraModelSelector.test.tsx` | **4/4 arquivos, 20/20 testes passaram** *(warning esperado do jsdom para `HTMLCanvasElement.getContext` no `AuraPyramidStation.tsx`)* |

---

## 7. Testes não executados

- Chamadas reais contra APIs externas (**OpenAI**, **OpenRouter**, **MiniMax**) e daemon real do **Ollama**.
- Suíte ao vivo do **NEXORA** (`nexora_live_project_isolation` e `nexora_live_readonly`, dependentes de `127.0.0.1:8919`).
- Reconstrução do pacote **Nix** e QA interativo nativo no aplicativo **Tauri/WebKitGTK** no NixOS.

---

## 8. Plano sugerido de commits

Como os arquivos `mod.rs`, `ai.rs` e `ipc/providers.rs` são compartilhados entre entregas, existem duas estratégias válidas:

### Estratégia recomendada (5 commits granulares por responsabilidade, usando `git add -p` nos 3 arquivos compartilhados)

| Ordem | Mensagem sugerida | Objetivo | Arquivos incluídos | Dependências | Risco ao separar |
|---:|---|---|---|---|---|
| **1** | `feat(runtime): implement ADR-0017 multi-provider runtime and adapters` | Introduzir `ProviderRuntimeResolver`, 5 adaptadores e `ReqwestProviderTransport` em `agents_run_with_model` | `provider_runtime.rs`, `ipc/agents.rs`, `tests/multi_provider_runtime.rs`, `ADR-0017-*.md`, `UX_AGENT_07_*.md` + **hunks ADR-0017** de `infrastructure/mod.rs` (`pub mod provider_runtime;`) e `ai.rs` (`ReqwestProviderTransport` + `impl ProviderHttpTransport`) | Base (nenhuma) | Baixo se validado com `cargo check` após o `add -p`, garantindo que `model_discovery` ainda não seja referenciado em `mod.rs`/`ai.rs` |
| **2** | `fix(providers): reuse ADR-0017 adapters and SecretStore in provider_probe` | Corrigir `provider_probe` e `provider_test` para usar protocolos reais da ADR-0017 | `provider_probe.rs`, `tests/provider_probe.rs`, `UX_AGENT_08B_*.md` + **hunk `provider_test`** de `ipc/providers.rs` | Depende do **Commit 1** | Baixo se `provider_list_models` ficar para o Commit 3 |
| **3** | `feat(providers): implement ADR-0018 model discovery and capabilities catalog` | Introduzir `provider_list_models`, `DiscoveredModel` e UI de atualização de modelos | `model_discovery.rs`, `runtime.rs`, `tests/model_discovery.rs`, `auraTypes.ts`, `ipc.ts`, `ipcBrowserAura.ts`, `ProvidersSection.*`, `AuraModelSelector.*`, `ADR-0018-*.md` + **hunks ADR-0018** de `mod.rs`, `ai.rs` e `ipc/providers.rs` | Depende do **Commit 1** | Nulo após Commits 1 e 2 |
| **4** | `refactor(settings): remove duplicate legacy AI provider form (UX-AGENT-08)` | Remover seção duplicada `group: "ai"` em Settings | `settingsSchema.ts`, `SettingsPage.test.tsx`, `SettingsPage.settingsWork.test.tsx`, `docs/design/assets/ux-agent-08/*` | Independente | Nulo |
| **5** | `docs(audit): add pre-ADR-0019 architecture audit and working tree consolidation` | Registrar auditoria global e plano de consolidação | `docs/audits/AUDITORIA_GERAL_AURADESK_NEXORA.md`, `docs/audits/CONSOLIDACAO_WORKING_TREE_PRE_ADR_0019.md` | Independente | Nulo |

> **Alternativa pragmática (zero risco de erro em hunk staging):** unir os Commits **1 + 3** (ou **1 + 2 + 3**) em um único commit `feat(providers): ...` caso prefira evitar `git add -p` nos 3 arquivos compartilhados, mantendo os Commits **4** (UX-AGENT-08) e **5** (Auditoria) separados.

---

## 9. Veredito

**PRONTO PARA CONSOLIDAÇÃO**

O working tree está limpo de alterações desconhecidas ou artefatos indevidos, possui divergência zero com `origin/main`, e todos os testes diretamente ligados às 5 entregas (`cargo check --workspace`, `multi_provider_runtime`, `model_discovery`, `provider_probe`, `tsc --noEmit` e 4 suítes Vitest) passaram nesta rodada. A consolidação em commits organizados pode ser autorizada imediatamente antes de iniciar a **ADR-0019**.
