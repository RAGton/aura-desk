-- V022__chat_session_bindings.sql
-- Authoritative, immutable binding of chat_sessions to global, project, or specialized agent context.
-- Existing legacy sessions default safely to scope_kind = 'global' with NULL project_id/bot_id and allow_global_read = 0.

ALTER TABLE chat_sessions
    ADD COLUMN scope_kind TEXT NOT NULL DEFAULT 'global'
    CHECK (scope_kind IN ('global', 'project', 'bot'));

ALTER TABLE chat_sessions
    ADD COLUMN project_id TEXT
    REFERENCES projects(id) ON DELETE SET NULL;

ALTER TABLE chat_sessions
    ADD COLUMN bot_id TEXT
    REFERENCES agent_bots(id) ON DELETE SET NULL;

ALTER TABLE chat_sessions
    ADD COLUMN allow_global_read INTEGER NOT NULL DEFAULT 0
    CHECK (allow_global_read IN (0, 1));

CREATE INDEX IF NOT EXISTS idx_chat_sessions_scope_project
    ON chat_sessions (scope_kind, project_id);

CREATE INDEX IF NOT EXISTS idx_chat_sessions_scope_bot
    ON chat_sessions (scope_kind, bot_id);

CREATE TRIGGER IF NOT EXISTS trg_chat_sessions_binding_insert_check
BEFORE INSERT ON chat_sessions
BEGIN
    SELECT CASE
        WHEN NEW.scope_kind = 'global' AND (NEW.project_id IS NOT NULL OR NEW.bot_id IS NOT NULL)
            THEN RAISE(ABORT, 'global chat_session cannot bind project_id or bot_id')
        WHEN NEW.scope_kind = 'project' AND (NEW.project_id IS NULL OR NEW.bot_id IS NOT NULL)
            THEN RAISE(ABORT, 'project chat_session requires project_id and forbids bot_id')
        WHEN NEW.scope_kind = 'bot' AND NEW.bot_id IS NULL
            THEN RAISE(ABORT, 'bot chat_session requires bot_id')
    END;
END;

CREATE TRIGGER IF NOT EXISTS trg_chat_sessions_binding_immutable
BEFORE UPDATE OF scope_kind, project_id, bot_id ON chat_sessions
BEGIN
    SELECT CASE
        WHEN NEW.scope_kind != OLD.scope_kind
            THEN RAISE(ABORT, 'chat_sessions.scope_kind is immutable')
        WHEN (OLD.project_id IS NULL AND NEW.project_id IS NOT NULL)
             OR (OLD.project_id IS NOT NULL AND NEW.project_id IS NOT NULL AND NEW.project_id != OLD.project_id)
            THEN RAISE(ABORT, 'chat_sessions.project_id is immutable')
        WHEN (OLD.bot_id IS NULL AND NEW.bot_id IS NOT NULL)
             OR (OLD.bot_id IS NOT NULL AND NEW.bot_id IS NOT NULL AND NEW.bot_id != OLD.bot_id)
            THEN RAISE(ABORT, 'chat_sessions.bot_id is immutable')
    END;
END;
