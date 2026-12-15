# UX-AGENT-04 — Relatório Final de Fechamento Técnico e Validação Real

**Data:** 2026-12-15  
**Escopo:** Fechamento técnico das pendências da UX-AGENT-03 (Tauri + áudio GStreamer/PipeWire via rebuild local Nix, contexto compartilhado e isolamento entre projetos contra NEXORA ao vivo, verificação do seletor de modelo, regressão completa e QA visual).

---

## 1. Comandos Executados & Resultados Reais

| Frente | Comando | Resultado Real |
|---|---|---|
| **Stage de código limpo** | `rsync -a --exclude='.git' --exclude='target' --exclude='node_modules' ... /home/ragton/Projetos/auradesk/ /tmp/auradesk-ux04-src/` | `exit 0` |
| **Rebuild local Nix** | `nix build path:/tmp/auradesk-ux04-src#auradesk -o /tmp/auradesk-ux04-result` | `exit 0` (`2m52s`), sem alterar configuração global do sistema |
| **Inspeção do wrapper** | `strings /tmp/auradesk-ux04-result/bin/auradesk \| grep -E "GST_PLUGIN_SYSTEM_PATH_1_0\|..."` | `GST_PLUGIN_SYSTEM_PATH_1_0` inclui `tauri-asset-gst-plugin-0.0.1`, `gstreamer-1.28.7`, `gst-plugins-base-1.28.7`, `gst-plugins-good-1.28.7`, `gst-plugins-bad-1.28.7` e `pipewire-1.6.9` |
| **Plugins GStreamer** | `gst-inspect-1.0` com `GST_PLUGIN_SYSTEM_PATH_1_0` do wrapper | `OK` para `pipewiresink`, `autoaudiosink`, `pulsesink`, `wavparse`, `audioconvert`, `audioresample`, `volume`, `appsrc` |
| **Áudio Kokoro → PipeWire** | `curl -X POST http://127.0.0.1:8925/v1/audio/speech ... -o /tmp/ux04-kokoro-test.wav && gst-launch-1.0 filesrc location=/tmp/ux04-kokoro-test.wav ! wavparse ! audioconvert ! audioresample ! autoaudiosink` | `exit 0`, `New clock: GstPulseSinkClock`, `0:00:03.5 / 0:00:03.5`, `Execution ended after 0:00:03.720888434` |
| **Execução Tauri isolada** | `XDG_DATA_HOME=/tmp/auradesk-ux04-xdg/data XDG_CONFIG_HOME=/tmp/auradesk-ux04-xdg/config GDK_BACKEND=x11 GST_DEBUG=2 /tmp/auradesk-ux04-result/bin/auradesk` | Processo ativo (`PID 128234 .auradesk-wrapp S`), `routines: hindsight daily maintenance ok=true banks=12 date=2026-12-15`, zero erros GStreamer |
| **NEXORA live read-only** | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk --test nexora_live_readonly -- --ignored --nocapture` | **2 passed, 0 failed** (`4.69s`) |
| **NEXORA live projeto & isolamento** | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk --test nexora_live_project_isolation -- --ignored --nocapture` | **1 passed, 0 failed** (`5.18s`) |
| **Rust Core + NEXORA suites** | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk-core --test chat_session_bindings --test context_memory_p4 --test nexora_outbox --test secret_scanner_and_memory_port` + `cargo test --package auradesk --test nexora_session_authorization --test nexora_operational_integration --test nexora_adapter_and_outbox --test nexora_client` | **46 passed, 0 failed** (8 suítes: `4+1+9+8+7+9+4+4`) |
| **Frontend TypeScript + Lint + Testes + Build** | `pnpm --filter @auradesk/web exec tsc --noEmit && pnpm --filter @auradesk/web run lint && pnpm --filter @auradesk/web test && pnpm --filter @auradesk/web build` | **61 arquivos, 382 testes aprovados**, `tsc` e `lint` `0` erros, `vite build` `2.13s` |
| **Hindsight-auradesk pytest** | `cd /home/ragton/Projetos/hindsight-auradesk/hindsight-api-slim && uv run --no-sync pytest tests/test_aura_*.py -q` | **76 passed, 32 errors** (os 32 erros são timeout de setup do fixture `pg0` por porta `5432` já ocupada pelo daemon `hindsight-api` ativo) |
| **QA Visual `1366×768`** | Navegador integrado em `http://127.0.0.1:5173/` | **Aprovado** (`BROWSER_HOST_FACTS`: `visited_origins: http://127.0.0.1:5173`, zero `ConsoleErrors`, `chatHeaderOverlaps: []`) |
| **QA Visual `1920×1080`** | Navegador integrado em `http://127.0.0.1:5173/` | **Bloqueado** (`WINDOW_CLOSED_OR_RELOADED` ao redimensionar) |

---

## 2. Evidências de Reprodução Tauri & Limitação Honesta

- O pacote Nix reconstruído (`/tmp/auradesk-ux04-result/bin/auradesk`) corrigiu a ausência de plugins GStreamer/PipeWire que existia no binário instalado anteriormente.
- A pilha exata do wrapper (`GST_PLUGIN_SYSTEM_PATH_1_0`) decodificou e roteou áudio WAV real do Kokoro TTS (`127.0.0.1:8925`) até o sink PipeWire (`GstPulseSinkClock`) sem erros.
- O binário Tauri reconstruído inicializou limpo em `XDG_DATA_HOME=/tmp/auradesk-ux04-xdg/data` sem tocar o SQLite de produção.
- **Item pendente de interação humana:** confirmação auditiva interativa clicando em **Ouvir / Parar / Replay / Troca de conversa** dentro da janela nativa GTK/Tauri (`/tmp/auradesk-ux04-result/bin/auradesk`) nos alto-falantes do host.

---

## 3. Evidências de Contexto Compartilhado e Isolamento entre Projetos (`nexora_live_project_isolation`)

- Executado contra `http://127.0.0.1:8919` com `Db::open_in_memory()`, sem acesso direto ao PostgreSQL e sem alterar `aura-main`.
- **Bancos de teste identificáveis criados via `PUT /v1/default/banks/{bank_id}`:**
  - Projeto X (`UX04-TEST-PROJ-X`): `project:9322c928-8680-4d1e-b7b1-c4c6ebdd413b`
  - Projeto Y (`UX04-TEST-PROJ-Y`): `project:e0bfb629-db7f-4b4d-a88b-719746a552f2`
- **Resultados comprovados:**
  1. **Chat A (Projeto X)** reteve `"UX04-SENTINEL-HELIOS-7443: No Projeto X, o servico Helios opera no protocolo Quasar-7 na porta 7443."` (`operation_id=8b1e48bb-7e15-48f1-8a4a-2bbfdeb41d11`, `OutboxState::Completed`).
  2. **Chat B (Projeto X, histórico vazio)** recuperou `"No Projeto X, o serviço Helios opera no protocolo Quasar-7 na porta 7443."` do bank `project:9322c928-8680-4d1e-b7b1-c4c6ebdd413b` e recebeu `[HISTORICAL_MEMORY` no `AgentLoop`.
  3. **Chat C (Projeto Y)** não recuperou o fato em `bank_y` e teve leitura cruzada em `bank_x` bloqueada por `BankAuthorizer` (`CoreError::Validation`).
  4. **Global ↔ Projeto:** sessão global foi bloqueada de acessar `bank_x`, e sessão de projeto (`allow_global_read=false`) foi bloqueada de acessar `aura-main`.
- **Autorização de limpeza:** os dois bancos de teste identificáveis permanecem no NEXORA aguardando autorização explícita para remoção segura via `DELETE /v1/default/banks/{bank_id}`.

---

## 4. Seletor de Modelo no Chat

- **Status:** já implementado em `apps/web/src/features/aura-chat/AuraModelSelector.tsx` e integrado no cabeçalho de `AuraChatPanel.tsx` ao lado do botão de voz (`Volume2`).
- **Fonte única de verdade:** `providersApi.list()`, `sessionsApi.update`, `providersApi.setActive`, `settingsApi.set("ai.provider" / "ai.model")` e passagem condicional de `model` para `agentsApi.runWithModel`.
- **Validado:** `AuraModelSelector.test.tsx` (`3/3`) e posicionamento sem sobreposição em `1366×768` (`chatHeaderOverlaps: []`).

---

## 5. Estado Final do Git & Itens Não Testados

- **Commits / Push / Migrations:** nenhum commit realizado, nenhum push realizado, nenhuma migration executada.
- **Itens não testados / limitações:**
  - Interação manual por clique/áudio dentro da janela nativa GTK/Tauri (`/tmp/auradesk-ux04-result/bin/auradesk`).
  - Re-verificação visual em `1920×1080` na UX-AGENT-04 (bloqueada por `WINDOW_CLOSED_OR_RELOADED` do host do navegador).
  - 32 testes de persistência em `hindsight-auradesk` que dependem de instância `pg0` isolada na porta `5432` (ocupada pelo daemon ativo).
