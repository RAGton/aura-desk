# AE-08 — Desktop Agent Runtime

**Status:** Implementado e validado (`cargo check --workspace`, `ae_08_desktop_runtime` 2/2 PASS)  
**Data:** 2026-12-16  
**Decisão:** `DEC-08`.

## Entregas
- Novo módulo `crates/auradesk-core/src/infrastructure/desktop_runtime.rs`:
  - `DesktopActionKind` (`ObserveScreen`, `FocusWindow`, `InputClick`, `InputType`, `LaunchApp`) com classificação explícita de `ToolRisk`.
  - `LinuxDesktopBackend` com detecção honesta de `XDG_SESSION_TYPE` (`wayland`/`x11`/`headless`), portal/AT-SPI2 e fallback X11.
  - `DesktopRuntimeService::execute_authorized` acoplado ao `resolve_effective_decision` (`Permission Manager`) e `CancellationHandle`, garantindo HITL obrigatório para input e ações destrutivas.
  - `register_desktop_tools` para exposição no `CapabilityRegistry`.
- Testes em `crates/auradesk-core/tests/ae_08_desktop_runtime.rs` (2/2 PASS).
