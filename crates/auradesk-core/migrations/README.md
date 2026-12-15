# AuraDesk SQLite Migrations (`crates/auradesk-core/migrations`)

Migrations are embedded and executed sequentially via `auradesk_core::infrastructure::migrate` using `refinery`-style `V###__description.sql` versioning on top of SQLite WAL mode.

## Applied Versions

| Version | File | Summary |
| --- | --- | --- |
| V001 | [`V001__init.sql`](V001__init.sql) | Initial AuraDesk relational schema (core entities: projects, tasks, routines, reminders, alerts_pending, notifications, pomodoro_sessions, daily_plans, settings, audit logs, and indexes). |
| V002 | [`V002__github_issues.sql`](V002__github_issues.sql) | Adds `github_issues` table and 4 supporting indexes (`idx_github_issues_task`, `idx_github_issues_repo`, `idx_github_issues_state`, `idx_github_issues_unlinked`) linking optional GitHub Issues 1:1 with `tasks` (ADR-0013). |
| V003 | [`V003__block_screen_setting.sql`](V003__block_screen_setting.sql) | Seeds default `('reminders.block_screen', 'false')` row into `settings` via `INSERT OR IGNORE`. |
| V020 | [`V020__chat_reasoning_content.sql`](V020__chat_reasoning_content.sql) | Adds `chat_messages.reasoning_content` so the model's thinking block is persisted and sent back on the next request, as the MiniMax M3/M3.1 API requires. |
| V021 | [`V021__nexora_retain_outbox.sql`](V021__nexora_retain_outbox.sql) | Adds `nexora_retain_outbox` operational outbox table and supporting indexes for durable, idempotent async retain delivery to NEXORA. |
| V022 | [`V022__chat_session_bindings.sql`](V022__chat_session_bindings.sql) | Adds immutable `scope_kind`, `project_id`, `bot_id`, and `allow_global_read` session bindings to `chat_sessions`, preserving legacy sessions as global. |

> The table above is not exhaustive: V004–V019 were added during the agent
> engine work and are not listed here.

## Phase 1 Stabilization Policy

No schema migrations were added or altered during Phase 1 stabilization:

- Daily Plan compatibility uses canonical JSON encoding (`{"notes": ...}`) inside the existing `daily_plans.payload` `TEXT` column.
- SQLite read-only pooling (`Db::reader()`) configures `PRAGMA query_only = ON` and `busy_timeout = 5000` at the connection layer without changing table definitions.
- Any future schema evolution (e.g., user scoping, cloud sync metadata, encrypted vault entries) must be introduced as a versioned `V004__*.sql` migration with corresponding rollback/compatibility tests in `auradesk-core`.
