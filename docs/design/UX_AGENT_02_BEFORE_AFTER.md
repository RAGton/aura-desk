# Evidências Antes & Depois — `UX-AGENT-02`

**Data:** 2026-12-15  
**Escopo:** Áudio nativo (Web + Tauri/NixOS), organização da `AuraChatSidebar` e cabeçalho do chat.

---

## 1. Correções Realizadas e Arquivos Modificados

| Arquivo | Correção |
| :--- | :--- |
| `flake.nix` | Adicionados `gstreamer`, `gst-plugins-base`, `gst-plugins-good`, `gst-plugins-bad` e `pipewire` em `buildInputs` e `GST_PLUGIN_SYSTEM_PATH_1_0` (pacote `auradesk` e `devShells.default`) para habilitar `AudioContext` no WebKitGTK no NixOS. |
| `apps/web/src/features/aura-chat/auraAudioPlayer.ts` | Adicionado `setOnIdle`, `getState()`, retomada automática em `play()` quando `ctx.state === "suspended"`, e guarda `typeof ctx.createGain === "function"`. |
| `apps/web/src/features/aura-chat/auraSpeechQueue.ts` | Adicionados `isStopped`, `drainPromise` (garante `flush()` real), `await player.resume()` no início do `drain()`, e `player.setOnIdle` para voltar automaticamente a `"idle"` ao fim da reprodução. |
| `apps/web/src/features/aura-chat/AuraChatPanel.tsx` | Removido `!isTauriRuntime()` que silenciava `agents_run_with_model` no Tauri; `voicePlayerRef.current?.resume()` no gesto de envio; `queue.reset()` automático após `stop()`; `stopSpeechSynthesis()` ao trocar/criar sessão; `handleRenameSession` e `handleArchiveSession`; badge `aura-execution-status-badge` (`"Respondendo..."` / `"Falando..."`) e `aura-session-binding-badge` na faixa dedicada abaixo do header. |
| `apps/web/src/features/aura-chat/AuraChatSidebar.tsx` | Abas `Todos` / `Comum` / `Projetos` / `Agentes`, destaque lateral de sessão ativa, menu de contexto `<Popover>` por sessão com **Renomear** (inline `Enter`/`Escape`) e **Arquivar conversa** (reversível, sem exclusão permanente). |
| `apps/web/locales/pt-BR.json` & `en.json` | Chaves `hermes.sidebar.rename`, `archive`, `renamePlaceholder`, `sessionActions`, `hermes.statusResponding`, `hermes.statusSpeaking`. |
| Testes | `auraAudioPlayer.test.ts`, `auraSpeechQueue.test.ts`, `AuraChatPanel.ux.test.tsx`. |

---

## 2. Evidências de Áudio — Navegador vs. Tauri

### 2.1 Navegador Integrado (`http://localhost:5173/`) — **5/5 Cenários Aprovados**
| Cenário Obrigatório | Resultado | Evidência Observada |
| :--- | :--- | :--- |
| Ouvir resposta | **Aprovado** | `POST /__voice/v1/audio/speech` HTTP `200`, badge `"Falando..."` exibido durante a fala. |
| Retorno automático para `idle` | **Aprovado** | Ao terminar a fala, badge `"Falando..."` e botão `"Parar voz"` desaparecem automaticamente (`idleBadgeCount: 0`). |
| Parar voz + Reproduzir novamente | **Aprovado** | `"Parar voz"` interrompe imediatamente; 2º clique em `"Ouvir em voz alta"` reinicia reprodução com HTTP `200` sem travar mudo. |
| Trocar de sessão durante fala | **Aprovado** | Trocar de sessão na sidebar interrompe imediatamente o áudio da sessão anterior (`afterSwitchStop: false`, `afterSwitchBadgeCount: 0`). |
| Reproduzir respostas consecutivas | **Aprovado** | 2 turnos consecutivos (`"Diga apenas ok."` e `"Conte ate tres."`) sintetizaram e tocaram em sequência sem falha. |

### 2.2 Aplicativo Desktop (Tauri / NixOS) — **Parcial (Diagnóstico e Correção Aplicados; Validação Auditiva Pendente de Rebuild Nix)**
- **Comprovado no binário `./target/debug/auradesk` (banco isolado `/tmp/auradesk-ux-agent-02-test`):**
  - Em Wayland puro, o binário sofre `Gdk-Message: Error 71 (Erro de protocolo) dispatching to Wayland display`.
  - Com `GDK_BACKEND=x11` e plugins GStreamer do Nix em `GST_PLUGIN_SYSTEM_PATH_1_0`, a janela nativa abriu (`1260×993`) e permaneceu estável sem panics (`EXIT=124`).
  - CORS de Kokoro (`http://127.0.0.1:8925`) verificado com `Origin: http://tauri.localhost` → HTTP `200`, `access-control-allow-origin: *`.
- **Não executado / Pendente:** reprodução auditiva real pelos alto-falantes dentro da janela nativa do Tauri após rebuild do pacote Nix (`flake.nix`), pois o subagente `browser` não interage com janelas nativas GTK/XWayland.

---

## 3. Evidências Visuais (Navegador Integrado)

| Evidência | Screenshot |
| :--- | :--- |
| **Header com `Agent: Aura Professora & Lab Coach` sem sobreposição (`1366×768`)** | ![Header 1366x768](assets/ux-agent-02/ux02-header-agent-1366x768.png) |
| **Header em janela estreita (`1024×768`, zero colisão)** | ![Header 1024x768](assets/ux-agent-02/ux02-narrow-1024x768.png) |
| **Sidebar organizada (`Todos / Comum / Projetos / Agentes`, sem mistura)** | ![Sidebar Organizada](assets/ux-agent-02/ux02-sidebar-organized-1366x768.png) |
| **Menu de contexto por conversa (`Renomear` e `Arquivar conversa`, sem exclusão permanente)** | ![Menu de Contexto](assets/ux-agent-02/ux02-sidebar-context-menu-1366x768.png) |

---

## 4. Validação Automatizada (`pnpm typecheck && pnpm test && pnpm build`)
- `pnpm typecheck` (`tsc --noEmit`): **0 erros**.
- `pnpm test` (`vitest run`): **57 arquivos, 370 testes passaram**.
- `pnpm build` (`tsc -b --noEmit && vite build`): **aprovado**.
