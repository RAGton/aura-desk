# Changelog

All notable changes to AuraDesk are documented in this file.

## [0.2.4] - 2026-12-02

### Added
- **MiniMax M3/M3.1 request recipe (`crates/auradesk/src/ai.rs`, `crates/auradesk-core/src/domain/ai.rs`)**: the system prompt is now split into a **static prefix** (`build_aura_static_system_prompt`) and a **dynamic block** (`build_aura_dynamic_context`) that is injected in the last user message, so the provider-side prompt cache keeps hitting. The request body is built per provider by `build_chat_body`: `temperature` is omitted for MiniMax M3/M3.1 (those models always sample with 1 and reject the parameter), `reasoning_effort` and `thinking` are sent only for M3.1 (the Flash variant always reasons and answers HTTP 400 on `thinking.type=disabled`), and the token budget travels as `max_completion_tokens` on MiniMax.
- **Thinking block persistence (`crates/auradesk-core/migrations/V020__chat_reasoning_content.sql`)**: `chat_messages.reasoning_content` keeps the model's reasoning apart from the answer, and the whole assistant message is sent back on the next request as the MiniMax API requires.
- **Generation settings**: `ai.temperature` (default 0.2), `ai.max_tokens`, `ai.reasoning_effort` (`low`…`max`) and `ai.thinking` (`adaptive`/`disabled`), exposed in Settings → AI with pt-BR/en labels.
- **Recipe documentation (`docs/minimax-m3-recipe.md`)**: the MiniMax M3.1 efficiency recipe (system prompt base, task template, efficiency principles, prompt caching, interleaved thinking, reference agent) with the map of every rule to the file and symbol that implements it.

### Changed
- **The default model of the MiniMax provider is now `MiniMax-M3.1-Flash`** (`crates/auradesk-core/src/domain/ai.rs`), the model the request recipe targets. An explicit `ai.model` setting still wins.

### Fixed
- **Agent loop could repeat an identical tool call (`crates/auradesk-core/src/application/agent_runtime.rs`)**: a call with the same tool and the same arguments is now refused as `duplicate_tool_call` after it succeeded, so a side effect is never executed twice. Failing tools can still be retried.
- **Tool list order was not stable (`crates/auradesk-core/src/application/capability_registry.rs`)**: the selection now breaks ties by tool id and name, keeping the cached request prefix identical between turns.

## [Unreleased]

## [0.2.3] - 2026-12-01

### Fixed
- **Local speech recognition was unreachable from the app (`crates/auradesk/src/voice.rs`, `scripts/setup_voice_podman.sh`)**: the Whisper container was started without `ALLOW_ORIGINS`, so the service answered without `Access-Control-Allow-Origin`. The Tauri webview reads every response as a network failure, the health probe failed, and the app silently fell back to the browser `SpeechRecognition` API — which WebKitGTK does not implement — leaving the assistant deaf and mute. The container is now created with `ALLOW_ORIGINS=["*"]`, and a container started by an older version is detected (missing CORS header) and recreated automatically, by the app and by the setup script.

## [0.2.2] - 2026-11-18

### Added
- **Persistent Crash & Diagnostic Logs (`crates/auradesk/src/logging.rs`)**:
  - Added early log file initialization at `<data_dir>/logs/auradesk.log`, persistent panic hook writing `<data_dir>/logs/auradesk-crash.log`, Win32 native `MessageBoxW` error dialog on fatal startup errors (instead of silent exits under `windows_subsystem = "windows"`), plus **Settings → Updates & Crash Logs** live log tail viewer and **"Open logs folder"** action (`app_get_logs_tail`, `app_open_logs_dir`).
- **GitHub Releases Auto-Updater (`crates/auradesk-core/src/domain/updater.rs`, `crates/auradesk/src/updater.rs`)**:
  - Added automatic GitHub Releases update checking (`12s` after boot and every `6h`, toggleable via `updates.auto_update` / `V007__auto_update_settings.sql`), semver comparison blocking pre-releases/downgrades, strict trusted download URL validation, mandatory `SHA256SUMS.txt` digest verification, and detached silent NSIS `/S` (or MSI `/passive`) self-update + automatic app relaunch on Windows.
  - Added live updater status banner (`auradesk://update-status`) in `AppShell.tsx`, manual check/install controls in `SettingsPage.tsx`, and `"Check for updates..."` system tray menu entry.

### Fixed
- **Windows Per-User Installer Mode (`crates/auradesk/tauri.conf.json`)**: Switched NSIS `installMode` to `currentUser` (`%LOCALAPPDATA%\AuraDesk`) so users no longer hit Admin UAC shortcut locks (`Acesso Negado ao Arquivo`) on OneDrive Desktop shortcuts or silent self-update restarts.
- **Single Published GitHub Release (`/.github/workflows/release.yml`)**: Restructured the release pipeline into `create-release` → `release-auradesk` → `publish-release` so multi-OS builds attach to one release, generate and upload `SHA256SUMS.txt`, and publish automatically (`draft: false`) so `/releases/latest` works out of the box.

## [0.2.1] - 2026-11-18

### Fixed
- **Tauri IPC Main-Thread Deadlock Prevention (`crates/auradesk/src/ipc.rs`)**: Converted synchronous window-manipulating Tauri IPC commands (`pomodoro_complete`, `pomodoro_abandon`, `reminders_create`, `reminders_dismiss`, `reminders_snooze`, `settings_set`, `alerts_*`, `desktop_apply_monitor_preference`, `desktop_toggle_compact`, `desktop_show_main`) to `async` with `tauri::async_runtime::spawn_blocking`, preventing `run_on_main_thread` UI stalls.
- **UI/Theme/CI Polish**:
  - Synchronized header quick-toggles for theme (`app.theme`) and locale (`app.locale`) cleanly into `SettingsPage` (`externalTheme` / `externalLocale`).
  - Improved `Toast` contrast backdrop (`bg-aura-overlay/95`, `backdrop-blur-md`) and `TaskCard` footer wrapping (`flex-wrap`).
  - Updated `.github/workflows/ci.yml` (`check-rust`) to build `@auradesk/web` prior to `cargo clippy` across Linux, Windows, and macOS runners.

## [0.2.0] - 2026-11-18

### Added
- **Phase 4 — Hermes Agent Integration & Audit (`#17`)**:
  - Added in-app **Hermes AI** tab (`apps/web/src/features/hermes-chat/HermesChatPanel.tsx`) featuring a conversational composer, offline intent parser (`cria tarefa` / `create task`, `lembrete` / `remind me`, `resumo` / `summary`), optional live `hermes` CLI streaming (`auradesk://hermes-stream`), and full browser localStorage fallback.
  - Added **Edit & Approve** (`modifications` override payload for title & priority) and decision notes in the Proposal Approval Queue (`proposals_approve`, `proposals_list_recent`, `proposals_reject`).
  - Added the **IA Command Audit Log** viewer backed by SQLite `ia_commands` (`ia_commands_list`) and updated `proposals` badge sync (`auradesk://proposals-updated`).
  - Added local **16-bit mono PCM WAV** audio capture (`apps/web/src/lib/wav.ts`) persisted via `audio_capture_save` into `<data_dir>/voice-captures/`.
- **Phase 3 — Desktop Integration (`#16`)**:
  - Added **Compact Floating Mode** (`/compact`, always-on-top mini widget), multi-monitor window placement with fallback strategies (`primary_then_hide`, `primary`, `hide`), `--tray` startup flag, upgraded system tray menu (`Show`, `Compact Mode`, `Open Hermes Proposals`, `Pause Alerts`, `Quit`), autostart toggles (Windows Registry Run / Linux XDG desktop entry), and OS suspend/resume wake-up recovery (`WakeSignal` + Win32 `WM_POWERBROADCAST`).
- **Phase 2 — Health, Validation & Test Hygiene (`#15`)**:
  - Switched `report_summary` read-only queries to SQLite WAL `db.reader()`, added React Router v7 future flags, Playwright local Chrome/Edge auto-detection, task input validation (`estimate_min`, `due_at`), async unmount guards, and expanded controller/page unit test coverage.
- **Phase 1 / 1.5 — Stabilization & Design System (`#14`, `#1`–`#13`)**:
  - Added SQLite WAL 4-connection reader pool, SQL-level task filtering and transactional Kanban batch reorder, `.zip` backup export/import interoperability, fail-safe Alert Lock screen emergency unlock (`Ctrl+Shift+U`), external Alert Modal (`alert-popup`), Pomodoro-aware routines, and the Aura Glass Design System (`pt-BR` / `en`).

## [0.1.0] - 2026-10-16

### Added
- Initial AuraDesk Foundation: Tauri 2 desktop host (`auradesk`), core Rust library (`auradesk-core`) with `V001`–`V003` SQLite migrations and 19 spec capabilities, stdio MCP server (`auradesk-mcp`), React/Vite frontend (`apps/web`), and CI/Release workflows.
