-- V017__agent_events.sql
-- Persistent audit trail for autonomous agent runs.
-- The `AgentExecutionEvent` stream used to live in memory only, so a run
-- could not be reconstructed after a restart. Every emitted event is stored
-- here with its run/session/step context.

CREATE TABLE IF NOT EXISTS agent_events (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL,
  session_id TEXT,
  agent_role TEXT,
  event_type TEXT NOT NULL,
  step_id TEXT,
  tool_name TEXT,
  detail_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_agent_events_run_created
  ON agent_events (run_id, created_at);
