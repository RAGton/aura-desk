//! Typed error definitions and secret-safe redaction for [`crate::nexora::NexoraClient`].

use std::fmt;

use auradesk_core::domain::secret_scanner::{SecretScanResult, SecretScanner};
use auradesk_core::CoreError;

const MAX_ERROR_DETAIL_BYTES: usize = 256;

/// Typed errors produced by [`crate::nexora::NexoraClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NexoraError {
    /// Invalid URL, insecure remote transport, or missing required credential.
    InvalidConfig(String),
    /// Caller-provided request violated contract invariants (e.g. missing UUID, non-async retain, secret detected).
    InvalidRequest(String),
    /// HTTP 401 unauthorized.
    Unauthorized { request_id: String, detail: String },
    /// HTTP 409 conflict (e.g. reused `operation_id` on different bank or operation type).
    Conflict { request_id: String, detail: String },
    /// HTTP 429 rate limited.
    RateLimited {
        request_id: String,
        retry_after_secs: Option<u64>,
        detail: String,
    },
    /// HTTP 5xx server error.
    ServerError {
        status: u16,
        request_id: String,
        detail: String,
    },
    /// HTTP 3xx redirect blocked to prevent credential forwarding to another host.
    RedirectBlocked { status: u16, request_id: String },
    /// Other non-2xx HTTP status (4xx).
    HttpStatus {
        status: u16,
        request_id: String,
        detail: String,
    },
    /// Per-operation request timeout exceeded.
    Timeout {
        request_id: String,
        operation: String,
    },
    /// Connection or transport failure.
    Network { request_id: String, detail: String },
    /// Server returned 2xx with invalid or incompatible JSON.
    InvalidJson { request_id: String, detail: String },
    /// Circuit breaker open; caller should degrade gracefully without hitting NEXORA.
    CircuitOpen { retry_after_ms: u64 },
}

impl NexoraError {
    /// Whether retrying an idempotent request may succeed.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Timeout { .. }
                | Self::Network { .. }
                | Self::RateLimited { .. }
                | Self::ServerError { .. }
        )
    }

    /// Map into framework-agnostic [`CoreError`].
    pub fn to_core_error(&self) -> CoreError {
        match self {
            Self::InvalidConfig(msg) | Self::InvalidRequest(msg) => {
                CoreError::validation("nexora", msg.clone())
            }
            Self::RedirectBlocked { .. } => CoreError::validation("nexora", self.to_string()),
            Self::Conflict { detail, .. } => CoreError::conflict("nexora", detail.clone()),
            Self::HttpStatus { status: 404, detail, .. } => {
                CoreError::not_found("nexora", detail.clone())
            }
            _ => CoreError::internal(self.to_string()),
        }
    }
}

impl fmt::Display for NexoraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidConfig(msg) => write!(f, "nexora config error: {msg}"),
            Self::InvalidRequest(msg) => write!(f, "nexora request error: {msg}"),
            Self::Unauthorized { request_id, detail } => {
                write!(f, "nexora 401 unauthorized (req={request_id}): {detail}")
            }
            Self::Conflict { request_id, detail } => {
                write!(f, "nexora 409 conflict (req={request_id}): {detail}")
            }
            Self::RateLimited {
                request_id,
                retry_after_secs,
                detail,
            } => write!(
                f,
                "nexora 429 rate limited (req={request_id}, retry_after={retry_after_secs:?}): {detail}"
            ),
            Self::ServerError {
                status,
                request_id,
                detail,
            } => write!(f, "nexora {status} server error (req={request_id}): {detail}"),
            Self::RedirectBlocked { status, request_id } => {
                write!(f, "nexora http {status} redirect blocked (req={request_id})")
            }
            Self::HttpStatus {
                status,
                request_id,
                detail,
            } => write!(f, "nexora http {status} (req={request_id}): {detail}"),
            Self::Timeout {
                request_id,
                operation,
            } => write!(f, "nexora timeout on {operation} (req={request_id})"),
            Self::Network { request_id, detail } => {
                write!(f, "nexora network error (req={request_id}): {detail}")
            }
            Self::InvalidJson { request_id, detail } => {
                write!(f, "nexora invalid json (req={request_id}): {detail}")
            }
            Self::CircuitOpen { retry_after_ms } => {
                write!(f, "nexora circuit open (retry_after_ms={retry_after_ms})")
            }
        }
    }
}

impl std::error::Error for NexoraError {}

/// Strip configured credentials and scanned secrets from untrusted error text before formatting or logging.
pub(crate) fn redact_detail(raw: &str, api_key: Option<&str>) -> String {
    let mut cleaned = raw.trim().to_string();
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        if cleaned.contains(key) {
            cleaned = cleaned.replace(key, "[redacted]");
        }
    }
    match SecretScanner::new().scan(&cleaned) {
        SecretScanResult::Safe => truncate_utf8(&cleaned, MAX_ERROR_DETAIL_BYTES),
        SecretScanResult::SensitiveDetected { .. } | SecretScanResult::ScanError { .. } => {
            "[redacted sensitive error detail]".to_string()
        }
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &s[..end])
}
