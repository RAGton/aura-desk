# Auditoria Técnica — `UX-AGENT-02` (Áudio Nativo Web vs. Tauri, Organização do Chat e Cabeçalho)

**Data:** 2026-12-15  
**Ambiente Web:** `http://localhost:5173/` (Vite dev server — Chrome/WebView integrado)  
**Ambiente Desktop Tauri:** `./target/debug/auradesk` (NixOS Linux, `webkitgtk_4_1`, `PipeWire 1.6.11`, banco isolado `AURADESK_DATA_DIR=/tmp/auradesk-ux-agent-02-test`)

---

## 1. Investigação Profunda de Áudio (Web vs. Tauri)

### Comparativo Técnico dos 10 Pontos Obrigatórios

| # | Aspecto Investigado | Comportamento na Web (Browser) | Comportamento no App Desktop (Tauri) | Diagnóstico |
| :--- | :--- | :--- | :--- | :--- |
| 1 | **Criação e reprodução de `AudioContext`** | `AuraAudioPlayer` cria `AudioContext` padrão e conecta `GainNode -> ctx.destination`. | WebKitGTK delega `AudioContext` ao backend **GStreamer** (`libgstaudio`, `libgstapp`, `autoaudiosink`). | No NixOS, `/run/current-system/sw/bin/auradesk` e `flake.nix` só incluíam `tauri-asset-gst-plugin` em `GST_PLUGIN_SYSTEM_PATH_1_0` (omitindo `gst-plugins-base`, `gst-plugins-good`, `gst-plugins-bad` e `pipewire`). Sem `autoaudiosink`/`pipewiresink`/`pulsesink`, o WebKitGTK fica mudo sem lançar exceção JS. |
| 2 | **Estado `suspended`/`running` do `AudioContext`** | Browser retoma após gesto do usuário. | WebKitGTK suspende `AudioContext` se o primeiro `play()` ocorrer após `await` assíncrono do LLM. | `AuraAudioPlayer.play()` não chamava `ctx.resume()` quando `ctx.state === "suspended"`, e `AuraSpeechQueue.drain()` não aguardava `player.resume()`. |
| 3 | **Autoplay restrictions** | Atendido pelo clique/Enter. | No WebKitGTK, a chamada de `AudioContext.resume()` precisa ocorrer de forma síncrona dentro do gesto do usuário (`sendPrompt` antes do `await`). | Corrigido chamando `voicePlayerRef.current?.resume()` no início de `sendPrompt()`. |
| 4 | **Permissões e políticas de mídia / CSP** | Proxy Vite `/__voice` same-origin. | `tauri.conf.json` permite `connect-src ... http://127.0.0.1:8925 ws://127.0.0.1:8925` e `media-src 'self' data: blob:`. | CSP e permissões do Kokoro (`Access-Control-Allow-Origin: *`) estão corretos. |
| 5 | **CORS e requisições de áudio** | `/__voice/v1/audio/speech` HTTP `200`. | Testado `curl -X OPTIONS -H "Origin: http://tauri.localhost" http://127.0.0.1:8925/v1/audio/speech` → HTTP `200`, `access-control-allow-origin: *`. | **CORS não é a causa.** |
| 6 | **Formato MIME e decodificação** | Kokoro retorna PCM raw signed 16-bit LE mono @ 24 kHz (`decodePcm16ToFloat32`). | Mesmo código JS de decodificação (`DataView` -> `Float32Array` -> `AudioBuffer`). | Decodificação idêntica nos dois ambientes. |
| 7 | **Blob URL e ciclo de vida** | Não usa `Blob URL` para TTS (`AudioBufferSourceNode` direto). | Idem. | Sem bloqueio de Blob URL. |
| 8 | **Fila de reprodução e interrupção** | `AuraSpeechQueue.stop()` setava `this.stopped = true` e `player.stopped = true`. | Idem + bug adicional: `sendPrompt()` tinha `!isTauriRuntime()` bloqueando `speakReply(assistantText)` no branch `agentsApi.runWithModel` (`agents_run_with_model` não emite `auradesk://hermes-stream`!). | **Dupla causa raiz no JS:** (a) `!isTauriRuntime()` silenciava todas as respostas de `agents_run_with_model` no Tauri; (b) após parar voz uma vez, `queue.isStopped` permanecia `true` e calava falas futuras. |
| 9 | **Eventos de conclusão e erro** | `drain()` checava `player.isPlaying` antes do áudio terminar, deixando `state = "speaking"` travado. | Idem. | Corrigido com `player.setOnIdle(...)` disparado no `source.onended` do último buffer e limpeza de `speakingMsgId` no estado `"idle"`. |
| 10 | **Diferença de URL Web vs. Tauri** | Web resolve `resolveVoiceHttpBaseUrl` para `/__voice`. | Tauri resolve para `http://127.0.0.1:8925` (permitido na CSP). | Ambos alcançam o container `auradesk-voice` corretamente. |

### Diagnóstico de Execução do Binário Tauri no Host Atual
- **Sem `GDK_BACKEND=x11` (Wayland direto):** `./target/debug/auradesk` encerrou com `Gdk-Message: Error 71 (Erro de protocolo) dispatching to Wayland display.`
- **Com `GDK_BACKEND=x11`, `WEBKIT_DISABLE_COMPOSITING_MODE=1`, `LD_LIBRARY_PATH` para `libayatana-appindicator` e plugins GStreamer Nix em `GST_PLUGIN_SYSTEM_PATH_1_0`:**
  - `./target/debug/auradesk` (usando banco isolado `AURADESK_DATA_DIR=/tmp/auradesk-ux-agent-02-test`) manteve a janela nativa aberta em `1260×993` sem panics (`EXIT=124` por `timeout 5s`), carregando o runtime desktop normalmente.
  - **Limitação explícita:** não foi possível clicar interativamente dentro da janela nativa GTK/XWayland por automação headless, portanto a saída sonora pelos alto-falantes **dentro do binário Tauri recompilado pelo Nix (`flake.nix`)** depende de validação auditiva final do usuário após rebuild do pacote Nix.

---

## 2. Diagnóstico de Organização do Chat (`AuraChatSidebar`) e Cabeçalho

1. **Cabeçalho com vínculo longo (`media_1797337470401_8ec4f57c.png`):**
   - `Agent: Aura Professora & Lab Coach` dentro da mesma linha flex dos botões `+`, layout, voz e limpar colidia diretamente sobre eles.
2. **Organização da `AuraChatSidebar`:**
   - Precisava de ações seguras por conversa (**Renomear** inline e **Arquivar conversa** reversível, sem exclusão permanente), indicador claro de sessão ativa (`border-l-2 border-sky-400`), separação explícita entre **Todos**, **Comum**, **Projetos** e **Agentes**, e preservação rigorosa dos contratos de sessão (não misturar sessões comuns com projetos/agentes).
3. **Indicador de execução no painel:**
   - Ausência de badge claro na faixa de contexto indicando `"Respondendo..."` / `"Falando..."`.
