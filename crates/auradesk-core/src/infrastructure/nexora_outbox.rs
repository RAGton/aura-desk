//! SQLite operational outbox repository for durable NEXORA retain delivery.
//!
//! Stores only delivery state, retry metadata, and in-flight sanitized payloads
//! in `nexora_retain_outbox` (`V021__nexora_retain_outbox.sql`). Never touches
//! `local_memories` and never replaces NEXORA as cognitive memory.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row};
use uuid::Uuid;

use crate::domain::nexora_outbox::{
    validate_operation_id, NewOutboxOperation, OutboxCleanupPolicy, OutboxCleanupReport,
    OutboxEntry, OutboxFailureKind, OutboxRecoveryPlan, OutboxState,
};
use crate::infrastructure::db::{Db, DbError};
use crate::CoreError;

const SELECT_COLS: &str = "operation_id, bank_id, run_id, payload_json, state, failure_kind, attempts, last_error, next_retry_at, created_at, updated_at, completed_at";

/// SQLite repository managing `nexora_retain_outbox` state transitions and recovery.
pub struct NexoraOutboxRepository<'a> {
    db: &'a Db,
}

impl<'a> NexoraOutboxRepository<'a> {
    /// Construct a repository backed by `db`.
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Persist a new retain operation in `Pending` state before any network call.
    ///
    /// Generates a fresh UUID v4 when `operation_id` is `None`, or validates and
    /// normalizes the caller-supplied UUID. Duplicate `operation_id` returns
    /// [`CoreError::Conflict`].
    pub fn enqueue(&self, input: NewOutboxOperation) -> Result<OutboxEntry, CoreError> {
        let bank_id = input.bank_id.trim().to_string();
        if bank_id.is_empty() {
            return Err(CoreError::validation(
                "bank_id",
                "bank_id must not be empty",
            ));
        }

        let payload_trimmed = input.payload_json.trim();
        if payload_trimmed.is_empty() {
            return Err(CoreError::validation(
                "payload_json",
                "payload_json must not be empty",
            ));
        }
        serde_json::from_str::<serde_json::Value>(payload_trimmed).map_err(|err| {
            CoreError::validation("payload_json", format!("payload_json must be valid JSON: {err}"))
        })?;

        let op_id = match input.operation_id {
            Some(ref raw) => validate_operation_id(raw)?,
            None => Uuid::new_v4().hyphenated().to_string(),
        };
        let run_id = input
            .run_id
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty());

        let now = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        let insert_res = conn.execute(
            "INSERT INTO nexora_retain_outbox
                (operation_id, bank_id, run_id, payload_json, state, failure_kind, attempts, last_error, next_retry_at, created_at, updated_at, completed_at)
             VALUES (?1, ?2, ?3, ?4, 'pending', NULL, 0, NULL, NULL, ?5, ?5, NULL)",
            params![op_id, bank_id, run_id, payload_trimmed, now],
        );

        match insert_res {
            Ok(_) => Self::fetch_row(&conn, &op_id)?
                .ok_or_else(|| CoreError::internal("inserted outbox row disappeared")),
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == ErrorCode::ConstraintViolation =>
            {
                Err(CoreError::conflict(
                    "nexora_retain_outbox",
                    format!("operation_id '{op_id}' already exists"),
                ))
            }
            Err(err) => Err(DbError::from(err).into()),
        }
    }

    /// Fetch a single outbox entry by `operation_id`.
    pub fn get(&self, operation_id: &str) -> Result<Option<OutboxEntry>, CoreError> {
        let op_id = validate_operation_id(operation_id)?;
        let conn = self.db.reader();
        Self::fetch_row(&conn, &op_id)
    }

    /// List up to `limit` entries currently in `state`, oldest first.
    pub fn list_by_state(
        &self,
        state: OutboxState,
        limit: usize,
    ) -> Result<Vec<OutboxEntry>, CoreError> {
        let cap = limit.clamp(1, 500) as i64;
        let conn = self.db.reader();
        let sql = format!(
            "SELECT {SELECT_COLS} FROM nexora_retain_outbox WHERE state = ?1 ORDER BY created_at ASC LIMIT ?2"
        );
        let mut stmt = conn.prepare(&sql).map_err(DbError::from)?;
        let rows = stmt
            .query_map(params![state.as_str(), cap], Self::row_to_entry)
            .map_err(DbError::from)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| DbError::from(e).into())
    }

    /// Transition `Pending -> Submitted`, incrementing `attempts` and preserving `operation_id` and `payload_json`.
    pub fn mark_submitted(&self, operation_id: &str) -> Result<OutboxEntry, CoreError> {
        let op_id = validate_operation_id(operation_id)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        let changed = conn
            .execute(
                "UPDATE nexora_retain_outbox
                 SET state = 'submitted',
                     attempts = attempts + 1,
                     next_retry_at = NULL,
                     updated_at = ?2
                 WHERE operation_id = ?1 AND state = 'pending'",
                params![op_id, now],
            )
            .map_err(DbError::from)?;

        if changed == 0 {
            return Err(Self::classify_cas_failure(&conn, &op_id, OutboxState::Submitted));
        }

        Self::fetch_row(&conn, &op_id)?
            .ok_or_else(|| CoreError::not_found("nexora_retain_outbox", op_id))
    }

    /// Transition `Submitted -> Completed`, clearing `payload_json` immediately per retention policy.
    pub fn mark_completed(&self, operation_id: &str) -> Result<OutboxEntry, CoreError> {
        let op_id = validate_operation_id(operation_id)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        let changed = conn
            .execute(
                "UPDATE nexora_retain_outbox
                 SET state = 'completed',
                     payload_json = NULL,
                     failure_kind = NULL,
                     last_error = NULL,
                     next_retry_at = NULL,
                     updated_at = ?2,
                     completed_at = ?2
                 WHERE operation_id = ?1 AND state = 'submitted'",
                params![op_id, now],
            )
            .map_err(DbError::from)?;

        if changed == 0 {
            return Err(Self::classify_cas_failure(&conn, &op_id, OutboxState::Completed));
        }

        Self::fetch_row(&conn, &op_id)?
            .ok_or_else(|| CoreError::not_found("nexora_retain_outbox", op_id))
    }

    /// Record a transient delivery or server-poll failure from `Pending` or `Submitted`.
    ///
    /// Keeps the exact same `operation_id` and preserves `payload_json`. When `attempts`
    /// reaches `max_attempts`, transitions to `Failed` with [`OutboxFailureKind::RetryExhausted`]
    /// while keeping `payload_json` intact for manual recovery.
    pub fn record_retryable_failure(
        &self,
        operation_id: &str,
        error_message: &str,
        max_attempts: u32,
        backoff_secs: i64,
    ) -> Result<OutboxEntry, CoreError> {
        let op_id = validate_operation_id(operation_id)?;
        let effective_max = max_attempts.max(1);
        let now_dt = Utc::now();
        let now = now_dt.to_rfc3339();
        let clean_error = error_message.trim();
        let mut conn = self.db.writer();
        let tx = conn.transaction().map_err(DbError::from)?;

        let current = Self::fetch_row(&tx, &op_id)?
            .ok_or_else(|| CoreError::not_found("nexora_retain_outbox", &op_id))?;

        let next_attempts = match current.state {
            OutboxState::Pending => current.attempts.saturating_add(1),
            OutboxState::Submitted => current.attempts.max(1),
            OutboxState::Completed | OutboxState::Failed => {
                return Err(CoreError::conflict(
                    "nexora_retain_outbox",
                    format!(
                        "cannot record retryable failure for operation '{}' in state '{}'",
                        op_id,
                        current.state.as_str()
                    ),
                ));
            }
        };

        if next_attempts >= effective_max {
            tx.execute(
                "UPDATE nexora_retain_outbox
                 SET state = 'failed',
                     failure_kind = 'retry_exhausted',
                     attempts = ?2,
                     last_error = ?3,
                     next_retry_at = NULL,
                     updated_at = ?4,
                     completed_at = ?4
                 WHERE operation_id = ?1",
                params![op_id, next_attempts, clean_error, now],
            )
            .map_err(DbError::from)?;
        } else {
            let next_retry = (now_dt + Duration::seconds(backoff_secs.max(0))).to_rfc3339();
            tx.execute(
                "UPDATE nexora_retain_outbox
                 SET state = 'pending',
                     failure_kind = NULL,
                     attempts = ?2,
                     last_error = ?3,
                     next_retry_at = ?4,
                     updated_at = ?5
                 WHERE operation_id = ?1",
                params![op_id, next_attempts, clean_error, next_retry, now],
            )
            .map_err(DbError::from)?;
        }

        let updated = Self::fetch_row(&tx, &op_id)?
            .ok_or_else(|| CoreError::not_found("nexora_retain_outbox", &op_id))?;
        tx.commit().map_err(DbError::from)?;
        Ok(updated)
    }

    /// Transition `Pending` or `Submitted` to terminal `Failed` with [`OutboxFailureKind::Permanent`].
    ///
    /// Preserves metadata and `payload_json` until explicitly discarded via
    /// [`Self::discard_failed_payload`].
    pub fn mark_failed_permanent(
        &self,
        operation_id: &str,
        error_message: &str,
    ) -> Result<OutboxEntry, CoreError> {
        let op_id = validate_operation_id(operation_id)?;
        let now = Utc::now().to_rfc3339();
        let clean_error = error_message.trim();
        let conn = self.db.writer();
        let changed = conn
            .execute(
                "UPDATE nexora_retain_outbox
                 SET state = 'failed',
                     failure_kind = 'permanent',
                     last_error = ?2,
                     next_retry_at = NULL,
                     updated_at = ?3,
                     completed_at = ?3
                 WHERE operation_id = ?1 AND state IN ('pending', 'submitted')",
                params![op_id, clean_error, now],
            )
            .map_err(DbError::from)?;

        if changed == 0 {
            return Err(Self::classify_cas_failure(&conn, &op_id, OutboxState::Failed));
        }

        Self::fetch_row(&conn, &op_id)?
            .ok_or_else(|| CoreError::not_found("nexora_retain_outbox", op_id))
    }

    /// Controlled payload discard, allowed ONLY for `Failed` entries with [`OutboxFailureKind::Permanent`].
    ///
    /// Preserves metadata (`operation_id`, `bank_id`, `last_error`, `completed_at`). Refuses
    /// [`OutboxFailureKind::RetryExhausted`] and active entries so undelivered retry-exhausted
    /// payloads are never silently lost.
    pub fn discard_failed_payload(&self, operation_id: &str) -> Result<OutboxEntry, CoreError> {
        let op_id = validate_operation_id(operation_id)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        let changed = conn
            .execute(
                "UPDATE nexora_retain_outbox
                 SET payload_json = NULL,
                     updated_at = ?2
                 WHERE operation_id = ?1 AND state = 'failed' AND failure_kind = 'permanent'",
                params![op_id, now],
            )
            .map_err(DbError::from)?;

        if changed == 0 {
            return match Self::fetch_row(&conn, &op_id)? {
                None => Err(CoreError::not_found("nexora_retain_outbox", op_id)),
                Some(entry) => Err(CoreError::conflict(
                    "nexora_retain_outbox",
                    format!(
                        "payload discard refused for state='{}', failure_kind='{:?}'",
                        entry.state.as_str(),
                        entry.failure_kind
                    ),
                )),
            };
        }

        Self::fetch_row(&conn, &op_id)?
            .ok_or_else(|| CoreError::not_found("nexora_retain_outbox", op_id))
    }

    /// Manually requeue a `Failed` entry that still retains its `payload_json`, keeping the exact same UUID.
    pub fn requeue_for_manual_recovery(&self, operation_id: &str) -> Result<OutboxEntry, CoreError> {
        let op_id = validate_operation_id(operation_id)?;
        let now = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        let changed = conn
            .execute(
                "UPDATE nexora_retain_outbox
                 SET state = 'pending',
                     failure_kind = NULL,
                     attempts = 0,
                     next_retry_at = NULL,
                     completed_at = NULL,
                     updated_at = ?2
                 WHERE operation_id = ?1 AND state = 'failed' AND payload_json IS NOT NULL",
                params![op_id, now],
            )
            .map_err(DbError::from)?;

        if changed == 0 {
            return match Self::fetch_row(&conn, &op_id)? {
                None => Err(CoreError::not_found("nexora_retain_outbox", op_id)),
                Some(entry) if entry.payload_json.is_none() => Err(CoreError::conflict(
                    "nexora_retain_outbox",
                    format!("cannot recover operation '{op_id}' without payload"),
                )),
                Some(entry) => Err(CoreError::conflict(
                    "nexora_retain_outbox",
                    format!(
                        "manual recovery requires failed state, found '{}'",
                        entry.state.as_str()
                    ),
                )),
            };
        }

        Self::fetch_row(&conn, &op_id)?
            .ok_or_else(|| CoreError::not_found("nexora_retain_outbox", op_id))
    }

    /// Load pending due entries, in-flight submitted entries, and retry-exhausted entries for crash recovery.
    pub fn load_recovery_plan(
        &self,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<OutboxRecoveryPlan, CoreError> {
        let cap = limit.clamp(1, 500) as i64;
        let now_iso = now.to_rfc3339();
        let conn = self.db.reader();

        let pending_sql = format!(
            "SELECT {SELECT_COLS} FROM nexora_retain_outbox
             WHERE state = 'pending' AND (next_retry_at IS NULL OR next_retry_at <= ?1)
             ORDER BY created_at ASC LIMIT ?2"
        );
        let submitted_sql = format!(
            "SELECT {SELECT_COLS} FROM nexora_retain_outbox
             WHERE state = 'submitted'
             ORDER BY created_at ASC LIMIT ?1"
        );
        let exhausted_sql = format!(
            "SELECT {SELECT_COLS} FROM nexora_retain_outbox
             WHERE state = 'failed' AND failure_kind = 'retry_exhausted'
             ORDER BY created_at ASC LIMIT ?1"
        );

        let pending_due = {
            let mut stmt = conn.prepare(&pending_sql).map_err(DbError::from)?;
            let rows = stmt
                .query_map(params![now_iso, cap], Self::row_to_entry)
                .map_err(DbError::from)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)?
        };
        let submitted_in_flight = {
            let mut stmt = conn.prepare(&submitted_sql).map_err(DbError::from)?;
            let rows = stmt
                .query_map(params![cap], Self::row_to_entry)
                .map_err(DbError::from)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)?
        };
        let retry_exhausted_manual = {
            let mut stmt = conn.prepare(&exhausted_sql).map_err(DbError::from)?;
            let rows = stmt
                .query_map(params![cap], Self::row_to_entry)
                .map_err(DbError::from)?;
            rows.collect::<Result<Vec<_>, _>>().map_err(DbError::from)?
        };

        Ok(OutboxRecoveryPlan {
            pending_due,
            submitted_in_flight,
            retry_exhausted_manual,
        })
    }

    /// Remove expired `Completed` and `Permanent` failed metadata rows according to `policy`.
    ///
    /// Never removes `Pending`, `Submitted`, or `RetryExhausted` rows.
    pub fn purge_expired(
        &self,
        policy: &OutboxCleanupPolicy,
        now: DateTime<Utc>,
    ) -> Result<OutboxCleanupReport, CoreError> {
        let completed_cutoff =
            (now - Duration::days(policy.completed_retention_days.max(0))).to_rfc3339();
        let permanent_cutoff =
            (now - Duration::days(policy.permanent_failed_retention_days.max(0))).to_rfc3339();

        let mut conn = self.db.writer();
        let tx = conn.transaction().map_err(DbError::from)?;

        let completed_deleted = tx
            .execute(
                "DELETE FROM nexora_retain_outbox
                 WHERE state = 'completed' AND completed_at IS NOT NULL AND completed_at < ?1",
                params![completed_cutoff],
            )
            .map_err(DbError::from)?;

        let permanent_failed_deleted = tx
            .execute(
                "DELETE FROM nexora_retain_outbox
                 WHERE state = 'failed' AND failure_kind = 'permanent' AND updated_at < ?1",
                params![permanent_cutoff],
            )
            .map_err(DbError::from)?;

        tx.commit().map_err(DbError::from)?;
        Ok(OutboxCleanupReport {
            completed_deleted,
            permanent_failed_deleted,
        })
    }

    fn fetch_row(conn: &Connection, op_id: &str) -> Result<Option<OutboxEntry>, CoreError> {
        let sql = format!("SELECT {SELECT_COLS} FROM nexora_retain_outbox WHERE operation_id = ?1");
        let row = conn
            .query_row(&sql, params![op_id], Self::row_to_entry)
            .optional()
            .map_err(DbError::from)?;
        Ok(row)
    }

    fn row_to_entry(row: &Row<'_>) -> rusqlite::Result<OutboxEntry> {
        let state_raw: String = row.get(4)?;
        let kind_raw: Option<String> = row.get(5)?;
        let attempts_i64: i64 = row.get(6)?;

        let state = OutboxState::parse(&state_raw).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                4,
                rusqlite::types::Type::Text,
                Box::new(e),
            )
        })?;
        let failure_kind = kind_raw
            .as_deref()
            .map(OutboxFailureKind::parse)
            .transpose()
            .map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    5,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;

        Ok(OutboxEntry {
            operation_id: row.get(0)?,
            bank_id: row.get(1)?,
            run_id: row.get(2)?,
            payload_json: row.get(3)?,
            state,
            failure_kind,
            attempts: u32::try_from(attempts_i64.max(0)).unwrap_or(u32::MAX),
            last_error: row.get(7)?,
            next_retry_at: row.get(8)?,
            created_at: row.get(9)?,
            updated_at: row.get(10)?,
            completed_at: row.get(11)?,
        })
    }

    fn classify_cas_failure(
        conn: &Connection,
        op_id: &str,
        target: OutboxState,
    ) -> CoreError {
        match Self::fetch_row(conn, op_id) {
            Ok(None) => CoreError::not_found("nexora_retain_outbox", op_id),
            Ok(Some(entry)) => CoreError::conflict(
                "nexora_retain_outbox",
                format!(
                    "invalid transition '{}' -> '{}' for operation '{}'",
                    entry.state.as_str(),
                    target.as_str(),
                    op_id
                ),
            ),
            Err(err) => err,
        }
    }
}
