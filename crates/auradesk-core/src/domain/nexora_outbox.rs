//! Domain contracts and state definitions for the durable NEXORA retain outbox.
//!
//! Tracks operational delivery state (`pending`, `submitted`, `completed`, `failed`)
//! with immutable client-generated UUID v4 `operation_id`s and strict payload retention
//! guarantees. This module contains pure types and validation with zero I/O.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::CoreError;

/// Delivery lifecycle state of an outbox operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxState {
    /// Queued locally and awaiting initial submission or scheduled retry.
    Pending,
    /// Accepted by NEXORA async endpoint (`operation_id` registered server-side),
    /// awaiting terminal confirmation via `GET /operations/{id}`.
    Submitted,
    /// Confirmed completed server-side; `payload_json` is cleared.
    Completed,
    /// Terminal failure (`Permanent` or `RetryExhausted`).
    Failed,
}

impl OutboxState {
    /// Stable SQLite/string representation of the state.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Submitted => "submitted",
            Self::Completed => "completed",
            Self::Failed => "failed",
        }
    }

    /// Parse a persisted state string into [`OutboxState`].
    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw {
            "pending" => Ok(Self::Pending),
            "submitted" => Ok(Self::Submitted),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            other => Err(CoreError::validation(
                "state",
                format!("unknown outbox state '{other}'"),
            )),
        }
    }
}

/// Classification of a terminal [`OutboxState::Failed`] outbox record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxFailureKind {
    /// Unrecoverable error (e.g., invalid schema, auth failure, 409 UUID conflict).
    /// Metadata is preserved; payload can be explicitly discarded via controlled cleanup.
    Permanent,
    /// Transient failures exhausted the retry budget; payload MUST remain preserved
    /// indefinitely for manual recovery.
    RetryExhausted,
}

impl OutboxFailureKind {
    /// Stable SQLite/string representation of the failure kind.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Permanent => "permanent",
            Self::RetryExhausted => "retry_exhausted",
        }
    }

    /// Parse a persisted failure kind string into [`OutboxFailureKind`].
    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw {
            "permanent" => Ok(Self::Permanent),
            "retry_exhausted" => Ok(Self::RetryExhausted),
            other => Err(CoreError::validation(
                "failure_kind",
                format!("unknown outbox failure_kind '{other}'"),
            )),
        }
    }
}

/// Persisted record in `nexora_retain_outbox`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxEntry {
    /// Immutable UUID v4 operation identifier reused across retries and recovery.
    pub operation_id: String,
    /// Target NEXORA bank identifier.
    pub bank_id: String,
    /// Optional correlating AuraDesk `agent_runs` ID.
    pub run_id: Option<String>,
    /// Sanitized JSON payload; cleared to `None` when `Completed` or explicitly discarded on `Permanent` failure.
    pub payload_json: Option<String>,
    /// Current lifecycle state.
    pub state: OutboxState,
    /// Present only when `state == OutboxState::Failed`.
    pub failure_kind: Option<OutboxFailureKind>,
    /// Number of delivery attempts started.
    pub attempts: u32,
    /// Last redacted error message, if any.
    pub last_error: Option<String>,
    /// Optional RFC 3339 timestamp after which a `Pending` operation becomes eligible for retry.
    pub next_retry_at: Option<String>,
    /// RFC 3339 UTC timestamp when the operation was enqueued.
    pub created_at: String,
    /// RFC 3339 UTC timestamp of the most recent state update.
    pub updated_at: String,
    /// RFC 3339 UTC timestamp when a terminal state (`Completed` or `Failed`) was reached.
    pub completed_at: Option<String>,
}

/// Input parameters to enqueue a new retain operation in the local outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewOutboxOperation {
    /// Target NEXORA bank identifier (non-empty).
    pub bank_id: String,
    /// Optional correlating AuraDesk `agent_runs` ID.
    pub run_id: Option<String>,
    /// Pre-sanitized JSON payload to deliver.
    pub payload_json: String,
    /// Optional caller-provided UUID v4 `operation_id`; generated when `None`.
    pub operation_id: Option<String>,
}

/// Retention windows used when purging old terminal outbox metadata.
///
/// Operations in [`OutboxState::Pending`], [`OutboxState::Submitted`], and
/// [`OutboxFailureKind::RetryExhausted`] are NEVER automatically purged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxCleanupPolicy {
    /// Days after `completed_at` before `Completed` rows are deleted.
    pub completed_retention_days: i64,
    /// Days after `updated_at` before `Permanent` failure rows are deleted.
    pub permanent_failed_retention_days: i64,
}

impl Default for OutboxCleanupPolicy {
    fn default() -> Self {
        Self {
            completed_retention_days: 7,
            permanent_failed_retention_days: 30,
        }
    }
}

/// Counts of expired terminal records removed by a cleanup sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxCleanupReport {
    /// Number of expired `Completed` entries removed.
    pub completed_deleted: usize,
    /// Number of expired `Permanent` failed entries removed.
    pub permanent_failed_deleted: usize,
}

/// Snapshot of recoverable outbox entries loaded after an AuraDesk restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxRecoveryPlan {
    /// `Pending` operations whose `next_retry_at` is `None` or due (`<= now`).
    pub pending_due: Vec<OutboxEntry>,
    /// `Submitted` operations requiring `GET /operations/{id}` reconciliation.
    pub submitted_in_flight: Vec<OutboxEntry>,
    /// `RetryExhausted` operations preserved for explicit manual recovery.
    pub retry_exhausted_manual: Vec<OutboxEntry>,
}

/// Validate that a caller-supplied `operation_id` is a valid UUID and normalize it to lowercase hyphenated form.
pub fn validate_operation_id(id: &str) -> Result<String, CoreError> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Err(CoreError::validation(
            "operation_id",
            "operation_id must not be empty",
        ));
    }
    let parsed = Uuid::parse_str(trimmed).map_err(|err| {
        CoreError::validation("operation_id", format!("invalid UUID operation_id: {err}"))
    })?;
    Ok(parsed.hyphenated().to_string())
}
