# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

AuraDesk — desktop productivity app (Tauri 2 + React 18 + SQLite) with an agent engine, MCP stdio server for Hermes, and a local offline voice stack. GPL-3.0-only; external code contributions are frozen until a CLA exists (see `CONTRIBUTING.md`).

## Commands

Dev environment is a Nix flake; `direnv allow .` activates it (`.envrc` → `use flake`). Fallback: `nix develop --command <cmd>`.

**Rust workspace** (`crates/*`)

```bash
cargo fmt --all -- --check                                  # gate
cargo clippy --workspace --all-targets -- -D warnings       # gate
cargo test --workspace --locked                             # gate
cargo test -p auradesk-core --test tasks_service            # one integration test file
cargo test -p auradesk-core --test tasks_service reorder    # one test by name filter
cargo test -p auradesk-core --lib                           # unit tests only
cargo run --bin check-strings                               # gate: no hardcoded UI strings
```

**Frontend** (`apps/web`, pnpm workspace)

```bash
pnpm install --frozen-lockfile
pnpm --filter @auradesk/web lint          # == tsc --noEmit
pnpm --filter @auradesk/web typecheck
pnpm --filter @auradesk/web test          # vitest run
pnpm --filter @auradesk/web test:coverage # v8, thresholds lines/branches 70
pnpm --filter @auradesk/web build         # tsc -b --noEmit && vite build
pnpm --filter @auradesk/web test:e2e      # Playwright, needs a prior `build`
```

Run a single vitest file from `apps/web`: `pnpm exec vitest run src/lib/zip.test.ts`.
Run a single Playwright spec: `pnpm exec playwright test e2e/flows.spec.ts`.

**Desktop app**

```bash
cargo tauri dev          # Vite on :5173 + native shell
cargo tauri build        # bundles; frontend must be built first
```

`tauri.conf.json` drives `beforeDevCommand`/`beforeBuildCommand` automatically.

## Architecture

Three crates, layered. `auradesk-core` is framework-agnostic (imports neither Tauri nor React) so the desktop shell, the MCP server, and tests all drive the same code.

```
crates/auradesk-core/   domain/ → application/ → infrastructure/
                         capabilities.rs  ← single registry consumed by BOTH surfaces
crates/auradesk/        Tauri 2 binary: runtime.rs (window/tray/commands),
                         ipc/ (Tauri commands by domain), hermes.rs, voice.rs
crates/auradesk-mcp/    rmcp stdio JSON-RPC server for Hermes
apps/web/               React + TS + Vite + Tailwind + shadcn-style ui/ primitives
```

**Capability registry is the spine.** `auradesk-core/src/capabilities.rs` declares 19 tools (`get_task`, `propose_create_task`, `approve_proposal`, `today_overview`, …) with JSON Schemas and a `CapabilityKind` of `Tauri` / `Mcp` / `Both`. `dispatch_capability` is the single execution door: the Tauri IPC layer and the MCP server both route through it. A second, richer registry — `application/capability_registry.rs` — *unifies* those built-ins with MCP plugins, skills, memory engines and external APIs into `UnifiedCapability` for the agent engine; it calls into `capabilities.rs` for native tools. Never add a tool path that bypasses the registry.

**Layer rules.** `domain/` holds pure entities and value objects, no I/O. `application/` holds use cases; it depends on `domain` and `infrastructure`, and does no I/O of its own. `infrastructure/` holds SQLite, migrations, tokio scheduler, clock trait, audio, secret store.

**SQLite.** `Db` is a WAL database with one serialized writer (`db.writer()`) plus a pool of 4 read-only connections (`db.reader()`, `query_only = ON`). Reads go through `reader()`; only transactions take the writer. Schema changes go through refinery migrations `crates/auradesk-core/migrations/V###__name.sql` — add a new version, never edit an applied one. `SettingsKey` (`domain/settings_key.rs`) is the exhaustive allowlist of settings keys; a key not in it is rejected at the application layer, and `tests/settings_key_contract.rs` pins the round-trip.

**i18n is enforced, not conventional.** Every user-facing string lives in a locale file — `apps/web/locales/{pt-BR,en}.json` or `crates/auradesk-core/locales/{pt-BR,en}.yml`. `cargo run --bin check-strings` scans `apps/web/src` and the three crate `src` trees and fails the build on a hardcoded sentence. Exemptions go in `crates/auradesk-core/check-strings-allowlist.txt`, one substring per line — never widen it to hide a real violation. MCP capability `description:` fields are English by design (they are read by a model, not a user).

**Frontend ↔ backend boundary.** `apps/web/src/lib/ipc.ts` is the only place that calls Tauri `invoke`. It detects the runtime via `isTauriRuntime()`; in a plain browser it falls back to an in-memory/localStorage engine so the whole UI runs without the native shell. Every new IPC command needs a matching fallback branch in `ipcBrowserAura.ts` / `invokeBrowserFallback`, otherwise the browser build silently returns `null`. Backend and browser implementations must stay behaviorally identical (see ADR-0014 for the parity cases: Daily Plan `{"notes": …}` normalization, calendar-month recurrence, `bundle.json` v2 ZIP backups).

**State.** Page state lives in `apps/web/src/hooks/` (`useTasksController`, `usePomodoroController`, `useAlertsController`); `AppShell.tsx` polls at 30s, pauses when the tab is hidden, and refreshes domains selectively. UI primitives live in `apps/web/src/components/ui/` — reuse them instead of raw markup.

**Agent engine** (ADR-0016). The runtime is in `auradesk-core` (`domain/agent_runtime.rs` + `application/agent_runtime.rs`). A run is a serializable `ExecutionPlan` — an ordered DAG of `PlanStep` with dependencies and approval flags — persisted in `agent_runs.plan_json` and restorable after restart. Tools are reached only through `AgentToolExecutor`; `preflight` returns allow / require-approval / deny before each call, each step has a deadline, and `agent_events` (V017) is the typed audit trail. An identical tool call that already succeeded is refused (`duplicate_tool_call`).

**Propose → Approve.** AI/Hermes never mutate `tasks` or `reminders` directly. They write a proposal (`ProposalsService`, `ia_proposals`); the user approves in the UI; execution is logged to `ia_commands`. `hermes.rs` speaks to the Hermes CLI and parses offline proposals under this rule.

**AI providers** (`crates/auradesk/src/ai.rs`). OpenAI-compatible: OpenAI, MiniMax (`https://api.minimax.io/v1`), Ollama, OpenRouter, custom. The MiniMax M3/M3.1 request recipe is documented in `docs/minimax-m3-recipe.md` and is not optional: static persona prefix + dynamic context in the last user message (prompt cache), `temperature` omitted for M3/M3.1, `reasoning_effort`/`thinking` only for M3.1, budget as `max_completion_tokens`, and the reasoning block persisted in `chat_messages.reasoning_content` and sent back on the next request.

**Voice.** The app owns two rootless Podman containers: Kokoro TTS on `127.0.0.1:8925` and faster-whisper STT on `127.0.0.1:9000`. `scripts/setup_voice_podman.sh` provisions them idempotently; the app can also start them itself. Container-internal ports differ from the host ports (TTS listens on 8880 inside, not 8000) and the STT container needs `ALLOW_ORIGINS` or the webview blocks every response — see the header of `crates/auradesk/src/voice.rs`.

**Tauri CSP** in `crates/auradesk/tauri.conf.json` is hardened; `connect-src` lists exactly the local voice and memory ports. A new local service needs a CSP entry or it is unreachable from the webview.

## Conventions

- Conventional commits, SemVer, one commit per file, push after each change (per the repo's AGENTS.md contract).
- Version `0.2.4` appears in `Cargo.toml` (×3), `package.json` (×2), `crates/auradesk/tauri.conf.json` and `flake.nix` — bump all of them together.
- Release: tag `v*.*.*` triggers `.github/workflows/release.yml` (GitHub Release draft + tauri-action).
- ADR decisions live in `docs/decisions/` (0001–0013) and `docs/architecture/` (ADR-0014, ADR-0016). Non-trivial architecture changes get an ADR.
- `docs/AGENT_ENGINE_STATUS.md` and `docs/UI_OVERHAUL_STATUS.md` record measured state and known divergences between docs and code — check them before assuming a doc is accurate.
