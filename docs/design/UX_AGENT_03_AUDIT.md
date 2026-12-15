# MISSÃO UX-AGENT-03 — Auditoria Inicial e Proteção (Fase 0)

**Data:** 2026-12-15  
**Escopo:** Auditoria pré-implementação das quatro frentes da UX-AGENT-03 (Identidade Aura, Pirâmide 3D / Intelligence Core, Diagnóstico de Voz Podman/Tauri e Projetos com Múltiplas Conversas), preservando integralmente o trabalho não commitado de UX-01, UX-02, UX-AGENT-01 e UX-AGENT-02.

---

## 1. Estado do Repositório e Proteção de Alterações

- O working tree contém alterações não commitadas de missões anteriores aprovadas:
  - **UX-01 / UX-02:** `AppShell.tsx`, `SidebarNav.tsx`, `TopContextBar.tsx`, `navigation.ts`, `CommandPalette.tsx`, primitivos UI (`Surface`, `Tabs`, `Drawer`, `Popover`, `ConfirmButton`, `StatTile`), `globals.css`, `tailwind.config.js`, `PluginsSection.tsx`, `ProvidersSection.tsx`.
  - **UX-AGENT-01 / UX-AGENT-02:** `AuraChatPanel.tsx`, `AuraChatSidebar.tsx`, `AuraMonitoringPanel.tsx`, `AuraVoiceSettingsModal.tsx`, `auraAudioPlayer.ts`, `auraSpeechQueue.ts`, `auraChatLayout.ts`, `flake.nix` e documentos em `docs/design/`.
- **Regra aplicada:** Nenhuma alteração preexistente foi descartada; nenhum commit/push foi executado; nenhuma migration ou modificação em NEXORA/PostgreSQL foi feita.

---

## 2. Alinhamento com `NEXORA_BANK_POLICY.md` e Arquitetura de Sessões/Projetos

Inspeção de `docs/architecture/NEXORA_BANK_POLICY.md`, `crates/auradesk/src/ipc/agents.rs` e `apps/web/src/lib/auraTypes.ts`:

1. **Schema já suporta N chats independentes por projeto (`V022__chat_session_bindings.sql`):**
   - `chat_sessions.scope_kind IN ('global', 'project', 'bot')`
   - `chat_sessions.project_id REFERENCES projects(id) ON DELETE SET NULL` (relação **1:N** — não existe restrição `UNIQUE` em `project_id`).
   - `chat_sessions.allow_global_read` controla leitura opcional em `aura-main`.
   - Triggers garantem imutabilidade do vínculo após criação.
2. **Isolamento e Contexto Compartilhado no Backend:**
   - `build_agent_memory_scope` delega para `BankAuthorizer::scope_for_session`, que resolve o bank autorizado `project:<id>` via `NexoraMemoryAdapter` sem acesso direto ao PostgreSQL.
   - Sessões legadas permanecem `scope_kind = 'global'` sem inferência automática de projeto.
   - **Conclusão:** A Fase 4 **não requer** nenhuma migration, alteração de schema SQLite ou quebra de contrato IPC. O gap real está na organização visual da `AuraChatSidebar` (atualmente exibindo listas planas separadas em vez de árvore hierárquica expansível `Projeto → Conversas`).

---

## 3. Auditoria de Identidade ("Hermes" vs. "Aura")

Varredura completa em `apps/web/locales/`, `apps/web/src/` e `crates/`:

### 3.1 Referências visíveis ao usuário que devem virar **Aura**
- `apps/web/locales/pt-BR.json` e `apps/web/locales/en.json`:
  - `dashboard.proposalsTitle`: `"Propostas do Hermes AI"` / `"Hermes AI Proposals"` → `"Propostas da Aura"` / `"Aura Proposals"`
  - `settings.items.aiProvider.hermesCli`: `"Hermes CLI"` → `"Aura CLI"`
  - `hermes.cliOnline`: `"Hermes CLI detectado ({{path}})"` / `"Hermes CLI detected ({{path}})"` → `"Aura CLI detectado ({{path}})"` / `"Aura CLI detected ({{path}})"`
  - `hermes.cliOffline`: `"Hermes CLI offline — analisador local de propostas ativo"` / `"Hermes CLI offline — local proposal parser active"` → `"Aura CLI offline — analisador local de propostas ativo"` / `"Aura CLI offline — local proposal parser active"`
  - `hermes.useCliLabel`: `"Transmitir via Hermes CLI"` / `"Stream via Hermes CLI"` → `"Transmitir via Aura CLI"` / `"Stream via Aura CLI"`

### 3.2 Identificadores preservados (contratos internos ou ferramenta externa de importação)
- **Chaves internas de i18n, IPC e Rust:** `hermes.*`, `nav.hermes`, `hermes_chat_send`, `crates/auradesk/src/hermes.rs`, tipos TS (`HermesChatReply`, `hermesApi`).
- **Importador externo de skills (`skills.subtitle`, `skills.importLocalAction`, `skills.source.hermes_import`):** refere-se à origem externa de importação de pacotes `SKILL.md` (junto ao Antigravity), não ao nome do produto AuraDesk.
- **Alias de busca oculto:** `keywords` em `CommandPalette.tsx` mantido apenas para descoberta por teclado sem exibição na UI.

---

## 4. Auditoria da Pirâmide 3D (`AuraPyramidStation.tsx`)

- **Motor atual:** HTML5 `<canvas>` 2D com projeção 3D/4D customizada (`Vec3`/`Vec4`, `drawPentachoron`, `drawVoiceAuraBloom`, `drawPyramidalVoiceAuraPass`, `drawOrbitRingsPass`, `drawCyberneticBaseDeck`). **Não** utiliza Three.js.
- **Paleta e isolamento:** `GALAXY_LIGHT = false` mantém o universo espacial consistente nos temas Dark e Light.
- **Comportamento de acessibilidade:** `reducedMotionRef` força renderização determinística sem loop `requestAnimationFrame`.
- **Gaps para a Fase 2:**
  1. Os estados `processing`, `toolActive` e `hasError` ainda não possuem assinatura visual dedicada no núcleo 3D (apenas `speaking`, `thinking` e `listening`).
  2. O estado `speaking` usa senoide temporal sintética em vez de amplitude real do áudio reproduzido (`AnalyserNode`).
  3. Modelos/providers ativos no momento não possuem nós orbitais conectados ao núcleo da pirâmide com filamentos luminosos.

---

## 5. Auditoria do Stack de Áudio (Podman TTS/STT + Web vs. Tauri)

- **Containers em execução observados no host:**
  - `auradesk-voice` (`conmon` PID `2722`, `pasta` `127.0.0.1:8925->8880`, `uvicorn api.src.main:app --port 8880` — Kokoro TTS).
  - `auradesk-stt` (`conmon` PID `2809`, `pasta` `127.0.0.1:9000->8000`, `faster_whisper_server`).
  - *Nota de sandbox:* `podman ps`/`inspect`/`logs` retornam `cannot re-exec process to join the existing user namespace` dentro do shell isolado do agente; a validação funcional foi realizada via inspeção de processos e requisições HTTP reais aos endpoints locais.
- **Provas HTTP reais:**
  - Kokoro TTS (`POST http://127.0.0.1:8925/v1/audio/speech`): `200 OK` para `pcm` (`132.752` bytes) e `wav` (`132.830` bytes, `RIFF/WAVE`, mono, `24.000 Hz`, `16-bit`, `2.77s`). Preflight CORS para `http://tauri.localhost` retornou `200 OK` (`access-control-allow-origin: *`).
  - Whisper STT (`POST http://127.0.0.1:9000/v1/audio/transcriptions`): transcreveu o WAV gerado pelo Kokoro como `"Olá, eu sou a Aura, teste de áudio funcionando."` (`200 OK`, `40.476 ms` em carga fria de CPU).
- **Causa raiz principal da ausência de áudio no app Tauri instalado (`/run/current-system/sw/bin/auradesk`):**
  - O wrapper NixOS instalado anteriormente expunha apenas `tauri-asset-gst-plugin` em `GST_PLUGIN_SYSTEM_PATH_1_0` (sem `gst-plugins-base`, `gst-plugins-good`, `gst-plugins-bad` e `pipewire`), impedindo o backend WebKitGTK/GStreamer de reproduzir áudio. O `flake.nix` já foi atualizado na UX-AGENT-02, mas o binário instalado no sistema exige rebuild Nix para refletir a correção.

---

## 6. Riscos e Dependências

1. **Rebuild NixOS para Tauri nativo:** A comprovação auditiva em hardware real dentro do binário Tauri instalado depende de reconstrução do pacote Nix (`flake.nix`) fora do sandbox do agente.
2. **Preservação de `data-testid` na Sidebar:** Testes existentes (`AuraChatPanel.test.tsx`, `AuraChatPanel.ux.test.tsx`, `AuraSessionIntegration.test.tsx`) dependem de `aura-project-item-*`, `aura-new-project-session-*`, `aura-new-bot-session-*` e `aura-sidebar-session-*`. A árvore expansível não deve duplicar `data-testid` no DOM.
3. **Determinismo de `prefers-reduced-motion`:** Toda nova camada da pirâmide 3D deve respeitar `reducedMotionRef` e limpar recursos Web/Canvas no `unmount`.
