-- V019__ai_providers_and_credentials.sql
-- Provider and credential registry.
--
-- Before this migration AuraDesk kept a single provider configuration in the
-- `settings` table (`ai.provider`, `ai.base_url`, `ai.model`, `ai.api_key`).
-- Switching provider overwrote the previous configuration, and a provider
-- could only hold one key.
--
-- This migration adds the registry: many providers, many credentials per
-- provider, and the state each of them is in. The secret itself is never
-- written here: `secret_ref` points at the entry in the OS keyring
-- (SecretStore), so the database only holds metadata.

CREATE TABLE IF NOT EXISTS ai_providers (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  base_url TEXT,
  default_model TEXT,
  models_json TEXT NOT NULL DEFAULT '[]',
  priority INTEGER NOT NULL DEFAULT 100,
  enabled INTEGER NOT NULL DEFAULT 1,
  supports_tools INTEGER NOT NULL DEFAULT 1,
  supports_vision INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'unknown',
  last_error TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_providers_priority
  ON ai_providers (enabled, priority);

CREATE TABLE IF NOT EXISTS ai_credentials (
  id TEXT PRIMARY KEY,
  provider_id TEXT NOT NULL,
  label TEXT NOT NULL,
  priority INTEGER NOT NULL DEFAULT 100,
  enabled INTEGER NOT NULL DEFAULT 1,
  -- Key of the secret in the SecretStore. The secret is never stored here.
  secret_ref TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'unknown',
  unavailable_until TEXT,
  last_error TEXT,
  last_used_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_ai_credentials_provider
  ON ai_credentials (provider_id, enabled, priority);

-- The provider selected by the user, when it is one of the registered ones.
INSERT OR IGNORE INTO settings (key, value, updated_at)
SELECT 'ai.active_provider_id', '""', datetime('now')
WHERE NOT EXISTS (
  SELECT 1 FROM settings WHERE key = 'ai.active_provider_id'
);
