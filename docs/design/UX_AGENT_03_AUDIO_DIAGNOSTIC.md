# UX-AGENT-03 — Diagnóstico Técnico de Áudio (Podman TTS/STT + Web vs. Tauri)

**Data:** 2026-12-15  
**Escopo:** Investigação completa dos containers Podman (`auradesk-voice` e `auradesk-stt`), validação real de TTS e STT, comparação Navegador vs. Tauri (WebKitGTK/GStreamer/NixOS) e estado honesto de validação.

---

## 1. Diagnóstico dos Containers Podman (TTS e STT)

### 1.1 `podman ps -a` e limitação de namespace no sandbox
Ao executar `podman ps -a` no shell isolado do agente, o CLI do Podman falha ao tentar ingressar no user namespace ativo:

```text
Error: fatal error, invalid internal status, unable to create a new pause process:
open /run/user/1000/containers/overlay-containers/211cea5d53d4173b2bafb38b0ad3759b643930a7453c6c2a8ba22566aaefa45a/userdata/conmon.pid: no such file or directory.
```

Sem reiniciar nem recriar containers (preservando dados e volumes), inspecionamos diretamente os processos em execução, metadados OCI em `~/.local/share/containers/storage/overlay-containers/containers.json` e logs do `journalctl --user`:

| Container | ID | Porta Host → Container | Processo observado | Status |
|---|---|---|---|---|
| `auradesk-voice` (Kokoro TTS) | `292941b5cf17` | `127.0.0.1:8925 → 8880` (`pasta` PID `2719`) | `conmon` PID `2722` (`uvicorn api.src.main:app --port 8880`) | **Ativo** |
| `auradesk-stt` (Whisper STT) | `211cea5d53d4` | `127.0.0.1:9000 → 8000` (`pasta` PID `2804`) | `conmon` PID `2809` (`faster_whisper_server.main:create_app`) | **Ativo** |

### 1.2 Health Checks e Logs (`journalctl --user`)
- **`GET http://127.0.0.1:8925/health`** → `{"status":"healthy"}` (`200 OK`)
- **`GET http://127.0.0.1:9000/health`** → `OK` (`200 OK`)
- **`OPTIONS` CORS preflight (`Origin: http://tauri.localhost`)**:
  - `127.0.0.1:8925/v1/audio/speech` → `HTTP/1.1 200 OK`, `access-control-allow-origin: *`
  - `127.0.0.1:9000/v1/audio/transcriptions` → `HTTP/1.1 200 OK`, `access-control-allow-origin: http://tauri.localhost`
- **Logs observados (`journalctl --user CONTAINER_NAME=auradesk-voice` e `auradesk-stt`):**
  - `auradesk-voice[2722]`: health probes regulares `GET /health` `200 OK` e listagem de vozes `/app/api/src/voices/v1_0` (`GET /v1/audio/voices` `200 OK`), sem erros ou reinícios.
  - `auradesk-stt[2809]`: health probes `GET /health` `200 OK` e `faster_whisper_server.model_manager:unload:Model Systran/faster-whisper-small unloaded`, sem erros de runtime.

---

## 2. Teste Real de TTS e Validação do Arquivo de Áudio

Requisição executada diretamente contra o Kokoro TTS (`POST http://127.0.0.1:8925/v1/audio/speech`) com `model: "kokoro"`, `voice: "pf_dora"`, `response_format: "wav"` e texto `"Olá, eu sou a Aura, teste de áudio funcionando."`:

- **Status HTTP:** `HTTP/1.1 200 OK`
- **Headers:** `content-type: audio/wav`, `content-disposition: attachment; filename=speech.wav`
- **Validação binária real do arquivo WAV salvo temporariamente:**
  - Tamanho: **`132.836` bytes**
  - Header RIFF/WAVE: **`RIFF` / `WAVE`** válido
  - Canais: **`1` (mono)**
  - Sample rate: **`24.000 Hz`**
  - Profundidade: **`16-bit` PCM linear**
  - Duração calculada: **`2,77 segundos`**
- **Teste `pcm` bruto (`response_format: "pcm"`):** `HTTP 200 OK`, `content-type: audio/pcm`, `132.752` bytes (decodificável por `decodePcm16ToFloat32`).

**Conclusão TTS:** Os containers TTS e STT estão íntegros e respondem com áudio válido. O silêncio no Tauri **não** vem de falha no container Kokoro.

---

## 3. Teste Real de STT (Transcrição do Áudio Gerado)

O arquivo WAV válido gerado pelo Kokoro (`2,77s`, `24 kHz`) foi enviado para `POST http://127.0.0.1:9000/v1/audio/transcriptions` (`model=deepdml/faster-whisper-large-v3-turbo-ct2`, `language=pt`):

- **Status HTTP:** `200`
- **Resposta JSON:** `{"text":"Olá, eu sou a Aura, teste de áudio funcionando."}`
- **Latência medida:** `20.901 ms` (execução em CPU) / `40.476 ms` em carga fria inicial.

**Conclusão STT:** O serviço Whisper local transcreve PT-BR com precisão sobre o áudio real.

---

## 4. Comparação Navegador vs. Tauri e Causas Raiz do Silêncio no Desktop

| Camada | Navegador (`http://localhost:5173`) | Aplicativo Tauri (`/run/current-system/sw/bin/auradesk`) | Causa Raiz / Correção |
|---|---|---|---|
| **Rede / CORS / CSP** | Proxy `/__voice` → `127.0.0.1:8925` | `http://127.0.0.1:8925` direto (`csp` e CORS liberados para `http://tauri.localhost`) | Não é bloqueio de CORS |
| **Gate no Frontend (`AuraChatPanel.tsx`)** | Chamava `speakReply()` normalmente | Anteriormente `!isTauriRuntime()` bloqueava `speakReply()` em `agents_run_with_model` | **Corrigido** na UX-AGENT-02 |
| **Fila & `AudioContext` (`auraSpeechQueue.ts`, `auraAudioPlayer.ts`)** | `resume()` após gesto do usuário | `AuraSpeechQueue` ficava travado em `stopped: true` e `speaking` após parar; `AudioContext` podia iniciar `suspended` | **Corrigido** (`reset()`, `setOnIdle`, `await player.resume()`, `AnalyserNode` em `auraAudioPlayer.ts`) |
| **Backend WebKitGTK / GStreamer no NixOS (`flake.nix`)** | Usa stack de áudio do Chromium/Firefox do sistema | `strings /run/current-system/sw/bin/auradesk` comprovou que o wrapper instalado só injeta `tauri-asset-gst-plugin` em `GST_PLUGIN_SYSTEM_PATH_1_0` — **sem** `gst-plugins-base`, `gst-plugins-good`, `gst-plugins-bad` e `pipewire` | **Causa raiz primária no NixOS.** `flake.nix` já foi corrigido (`buildInputs`, `makeWrapperArgs`, `devShells.default`), mas exige **rebuild Nix** do pacote instalado |
| **Sessão Wayland local** | — | `./target/debug/auradesk` sem `GDK_BACKEND=x11` falha com `Gdk-Message: Error 71` | Usar `GDK_BACKEND=x11` ao testar binário debug no Wayland |

Dispositivos de saída ativos detectados no host (`wpctl status`):
- Sink padrão (`*`): `78. Echo Show 5 (3rd generation)-053 [vol: 0.90]`
- Sink secundário: `64. AD107 High Definition Audio Controller Estéreo digital (HDMI) [LG ULTRAWIDE]`

---

## 5. Status Honesto de Validação

- **Container TTS (`auradesk-voice`):** **APROVADO** (WAV válido 24 kHz 16-bit mono 2,77s).
- **Container STT (`auradesk-stt`):** **APROVADO** (transcrição exata em PT-BR).
- **Web Audio API no Navegador (playback, parar, reproduzir de novo, troca de sessão e amplitude `AnalyserNode`):** **APROVADO** (validado em testes unitários e no navegador integrado).
- **Saída audível em alto-falante no binário Tauri nativo (`/run/current-system/sw/bin/auradesk`):** **PENDENTE** — o binário instalado em `/nix/store/9zcrdlkzgb12p7zj0809zm98qn64f86c-auradesk-0.2.4` ainda é anterior à correção do `flake.nix` (não contém `gst-plugins-base/good/bad` nem `pipewire` no `GST_PLUGIN_SYSTEM_PATH_1_0`). Após reconstruir o pacote Nix (`nix build` / rebuild do sistema), validar no desktop enviando uma mensagem na Aura e confirmando áudio audível pelo dispositivo de saída padrão.

---

## 6. Atualização UX-AGENT-04 — Rebuild Local Nix e Validação GStreamer / PipeWire

- **Rebuild local sem alterar configuração global do sistema:**
  `nix build path:/tmp/auradesk-ux04-src#auradesk -o /tmp/auradesk-ux04-result` concluído com `exit 0` (`2m52s`).
- **Inspeção do wrapper reconstruído (`/tmp/auradesk-ux04-result/bin/auradesk`):**
  `strings /tmp/auradesk-ux04-result/bin/auradesk` confirmou `GST_PLUGIN_SYSTEM_PATH_1_0` contendo:
  - `tauri-asset-gst-plugin-0.0.1`
  - `gstreamer-1.28.7`
  - `gst-plugins-base-1.28.7`
  - `gst-plugins-good-1.28.7`
  - `gst-plugins-bad-1.28.7`
  - `pipewire-1.6.9`
- **Plugins validados com `gst-inspect-1.0` usando o `GST_PLUGIN_SYSTEM_PATH_1_0` exato do wrapper:**
  `pipewiresink`, `autoaudiosink`, `pulsesink`, `wavparse`, `audioconvert`, `audioresample`, `volume` e `appsrc` (`OK` em todos).
- **Reprodução real de áudio Kokoro TTS via PipeWire:**
  WAV gerado ao vivo (`POST http://127.0.0.1:8925/v1/audio/speech` → `/tmp/ux04-kokoro-test.wav`, `169K`) reproduzido com `gst-launch-1.0 filesrc location=/tmp/ux04-kokoro-test.wav ! wavparse ! audioconvert ! audioresample ! autoaudiosink` usando o `GST_PLUGIN_SYSTEM_PATH_1_0` do wrapper: `New clock: GstPulseSinkClock`, `0:00:03.5 / 0:00:03.5`, `Execution ended after 0:00:03.720888434`.
- **Execução do binário Tauri reconstruído (XDG isolado em `/tmp/auradesk-ux04-xdg`):**
  `XDG_DATA_HOME=/tmp/auradesk-ux04-xdg/data XDG_CONFIG_HOME=/tmp/auradesk-ux04-xdg/config GDK_BACKEND=x11 GST_DEBUG=2 /tmp/auradesk-ux04-result/bin/auradesk` permaneceu ativo (`PID 128234 .auradesk-wrapp S`), inicializou `routines: hindsight daily maintenance ok=true banks=12 date=2026-12-15` e não apresentou erros de plugins GStreamer ausentes.
- **Limitação honesta:** interação manual por clique/áudio dentro da janela nativa GTK/Tauri (Ouvir, Parar, Replay, troca de conversa) permanece dependente de validação interativa do usuário no desktop com `/tmp/auradesk-ux04-result/bin/auradesk`.
