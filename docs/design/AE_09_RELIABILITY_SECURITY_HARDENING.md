# AE-09 — Reliability, Security & Production Hardening

**Status:** Implementado e validado (`cargo check --workspace`, `ae_09_security_hardening`)  
**Data:** 2026-12-16  
**Decisão:** `DEC-15`.

## Entregas
- Novo módulo `crates/auradesk-core/src/infrastructure/sandbox.rs`:
  - `SandboxBackend`, `SandboxConfig`, `SandboxLimits`, `SandboxSupport`, `LinuxSandboxBackend`.
  - Probe real do ambiente Linux/NixOS (`bwrap`, `unshare`, `prlimit`, namespaces de usuário não-privilegiados).
  - Política **fail-closed** quando `require_sandbox = true` e o host não possui `bwrap`/user-namespaces (observado no shell NixOS atual: `unshare` e `prlimit` presentes, `bwrap` ausente).
- `SecretScanner::redact` (`domain/secret_scanner.rs`) usado transversalmente em erros de streaming (`AE-03`) e truncamento de ferramentas (`AE-04`).
- Suíte de abuso e hardening em `crates/auradesk-core/tests/ae_09_security_hardening.rs`.
