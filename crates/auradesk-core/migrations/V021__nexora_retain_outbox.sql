-- Operational outbox for durable, idempotent async retain to NEXORA.
-- NOT a cognitive memory store; tracks only in-flight delivery state and recovery metadata.
CREATE TABLE IF NOT EXISTS nexora_retain_outbox (
    operation_id   TEXT PRIMARY KEY,
    bank_id        TEXT NOT NULL,
    run_id         TEXT,
    payload_json   TEXT,
    state          TEXT NOT NULL CHECK (state IN ('pending', 'submitted', 'completed', 'failed')),
    failure_kind   TEXT CHECK (failure_kind IS NULL OR failure_kind IN ('permanent', 'retry_exhausted')),
    attempts       INTEGER NOT NULL DEFAULT 0,
    last_error     TEXT,
    next_retry_at  TEXT,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL,
    completed_at   TEXT
);

CREATE INDEX IF NOT EXISTS idx_nexora_outbox_state_retry
    ON nexora_retain_outbox (state, next_retry_at);

CREATE INDEX IF NOT EXISTS idx_nexora_outbox_bank_state
    ON nexora_retain_outbox (bank_id, state);
