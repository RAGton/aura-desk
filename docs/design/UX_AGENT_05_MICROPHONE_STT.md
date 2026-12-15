# UX-AGENT-05 — Diagnóstico e Correção de Captura de Microfone + STT no Tauri/NixOS

**Data:** 2026-12-15  
**Escopo:** Correção da captura de microfone (`getUserMedia` / WebKitGTK) no aplicativo Tauri no NixOS e tratamento específico de erros no frontend.

---

## 1. Causa Raiz Comprovada

1. **WebKitGTK negava `getUserMedia` por padrão no Linux (`crates/auradesk/src/runtime.rs`):**
   - O aplicativo Tauri não registrava handler para o sinal `permission-request` do `webkit2gtk::WebView` nem habilitava explicitamente `enable-media-stream` / `enable-webaudio` em `WebKitSettings`.
   - Ao clicar em **Transcrever Áudio**, `navigator.mediaDevices.getUserMedia({ audio: true })` disparava `UserMediaPermissionRequest` no WebKitGTK, que sem handler `request.allow()` era negado com `NotAllowedError`.
2. **Erro genérico no frontend (`apps/web/src/features/aura-chat/AuraChatPanel.tsx`):**
   - O `catch` de `startWavCapture` ignorava o erro real e exibia sempre `"Não foi possível capturar o áudio."` (`hermes.voice.failed`), mascarando `NotAllowedError`, `NotFoundError`, `NotReadableError` e `OverconstrainedError`.

---

## 2. Ambiente Linux & Dependências

- **Microfone real detectado (`wpctl status`):** `62. JBL Quantum Stream Talk Mono [vol: 1.00]` ativo (`*`), `Audio/Source`.
- **Plugins GStreamer de captura:** `pipewiresrc`, `pulsesrc` e `autoaudiosrc` validados via `gst-inspect-1.0` com o `GST_PLUGIN_SYSTEM_PATH_1_0` do wrapper Nix.
- **Serviço STT (`127.0.0.1:9000`):** `GET /health` → `OK`.

---

## 3. Arquivos Modificados

- [crates/auradesk/Cargo.toml](file:///home/ragton/Projetos/auradesk/crates/auradesk/Cargo.toml): adicionada dependência Linux `webkit2gtk = "2.0"` (já presente no `Cargo.lock`).
- [crates/auradesk/src/runtime.rs](file:///home/ragton/Projetos/auradesk/crates/auradesk/src/runtime.rs): em `setup`, habilitados `set_enable_media_stream(true)` e `set_enable_webaudio(true)` e conectado `wv.connect_permission_request` para conceder `UserMediaPermissionRequest` com log diagnóstico.
- [flake.nix](file:///home/ragton/Projetos/auradesk/flake.nix): atualizado `cargoHash` para `sha256-8RuExL+WUK+283HTriTl/R6Se+Pa3QD8RO/rr2qlalA=`.
- [apps/web/src/features/aura-chat/AuraChatPanel.tsx](file:///home/ragton/Projetos/auradesk/apps/web/src/features/aura-chat/AuraChatPanel.tsx): guarda contra captura simultânea (`if (recordingRef.current) return true;`), logs `[AuraAudio]` sem conteúdo sensível e mapeamento específico de `NotAllowedError`, `NotFoundError`, `NotReadableError`/`TrackStartError`/`AbortError` e `OverconstrainedError`.
- [apps/web/locales/pt-BR.json](file:///home/ragton/Projetos/auradesk/apps/web/locales/pt-BR.json) e [apps/web/locales/en.json](file:///home/ragton/Projetos/auradesk/apps/web/locales/en.json): chaves específicas `hermes.voice.permissionDenied`, `notFound`, `busyOrUnavailable`, `overconstrained`, `sttSendFailed`, `sttFailed`.
- [apps/web/src/features/aura-chat/AuraChatPanel.test.tsx](file:///home/ragton/Projetos/auradesk/apps/web/src/features/aura-chat/AuraChatPanel.test.tsx): alinhada asserção para `hermes.voice.unsupported`.

---

## 4. Testes Executados & Limitações Restantes

- `nix develop ... -c cargo check --package auradesk`: **aprovado** (`4.21s`).
- `nix build path:/tmp/auradesk-ux04-src#auradesk -o /tmp/auradesk-ux05-result`: **aprovado** (`exit 0`, `2m55s`).
- Execução isolada de `/tmp/auradesk-ux05-result/bin/auradesk` (`XDG_DATA_HOME=/tmp/auradesk-ux05-xdg/data`): processo ativo (`PID 554685 .auradesk-wrapp S`), inicialização limpa.
- `tsc --noEmit`, `lint`, `vitest run` (`61` arquivos, `382` testes) e `vite build` (`2.64s`): **aprovados**.
- **Limitação restante (teste interativo no desktop):** a gravação real de 5 segundos com fala humana no microfone `JBL Quantum Stream Talk` clicando em **Transcrever Áudio** na janela nativa `/tmp/auradesk-ux05-result/bin/auradesk` e conferência no composer exige interação humana direta no desktop.
