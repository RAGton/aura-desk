# Correção NixOS DevShell — Tauri AppIndicator & Black WebView

**Data:** 2026-12-16  
**Arquivo alterado:** [flake.nix](file:///home/ragton/Projetos/auradesk/flake.nix)

## Causas Raiz Confirmadas
1. **AppIndicator (`libappindicator-sys`):** `libayatana-appindicator3.so.1` faltava no `LD_LIBRARY_PATH` em runtime no `devShell`.
2. **Wayland Error 71 / Tela Preta (`WebKitGTK 2.54.1` + NVIDIA RTX 4060 + KDE Wayland):**
   - `WEBKIT_DISABLE_COMPOSITING_MODE=1` impedia o *blit* da superfície renderizada (janela `#040711` totalmente preta).
   - `GDK_BACKEND=x11` (XWayland) + `WEBKIT_DISABLE_DMABUF_RENDERER=1` + compositing habilitado (sem `WEBKIT_DISABLE_COMPOSITING_MODE=1`) renderizou a interface completa na janela Tauri (confirmado visualmente).

## Correção Aplicada em `flake.nix`
- `devRuntimeLibPath` via `pkgs.lib.makeLibraryPath` no `LD_LIBRARY_PATH`.
- Removido `WEBKIT_DISABLE_COMPOSITING_MODE=1`.
- Exportado `GDK_BACKEND="''${GDK_BACKEND:-x11}"` e `WEBKIT_DISABLE_DMABUF_RENDERER=1`.
