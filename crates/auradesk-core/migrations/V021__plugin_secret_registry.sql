-- V021__plugin_secret_registry.sql
-- Registry of the secret keys each plugin owns.
--
-- The secret values stay in the OS credential store. This table only
-- records WHICH keys belong to a plugin, so that disabling or removing a
-- plugin can revoke every credential it stored, not only the two names
-- that happened to be hardcoded in the revocation path.

CREATE TABLE IF NOT EXISTS plugin_secrets (
  plugin_id TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
  secret_key TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now')),
  PRIMARY KEY (plugin_id, secret_key)
);

CREATE INDEX IF NOT EXISTS idx_plugin_secrets_plugin_id
  ON plugin_secrets(plugin_id);
