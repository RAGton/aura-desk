-- V018__agent_run_status.sql
-- The status check of `agent_runs` was written before the runtime state
-- machine had the `paused` and `cancelled` states. A run that was paused or
-- cancelled could not be stored: the Control Center showed a stale state
-- after a restart, and `restore_from_db` had to guess what `blocked` meant.
--
-- SQLite cannot alter a CHECK constraint, so the table is rebuilt.

CREATE TABLE IF NOT EXISTS agent_runs_v018 (
  id TEXT PRIMARY KEY,
  session_id TEXT,
  agent_role TEXT NOT NULL,
  goal TEXT NOT NULL,
  plan_json TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL CHECK (
    status IN (
      'planned',
      'awaiting_approval',
      'running',
      'paused',
      'completed',
      'blocked',
      'failed',
      'cancelled'
    )
  ),
  result_summary TEXT,
  tool_calls_json TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

INSERT OR IGNORE INTO agent_runs_v018 (
  id, session_id, agent_role, goal, plan_json, status, result_summary,
  tool_calls_json, created_at, updated_at
)
SELECT
  id, session_id, agent_role, goal, plan_json,
  CASE
    WHEN status = 'blocked' THEN 'paused'
    ELSE status
  END,
  result_summary, tool_calls_json, created_at, updated_at
FROM agent_runs;

DROP TABLE agent_runs;

ALTER TABLE agent_runs_v018 RENAME TO agent_runs;

CREATE INDEX IF NOT EXISTS idx_agent_runs_created
  ON agent_runs (created_at DESC);
