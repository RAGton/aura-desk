//! Provider and credential registry.
//!
//! AuraDesk can hold many providers at the same time, and many credentials
//! per provider. The registry answers one question for the request path:
//! *which provider and which credential should serve this request, and in
//! which order the alternatives are tried*.
//!
//! The secret itself never reaches the database: a credential only keeps the
//! reference to the entry in the [`SecretStore`], and the record that leaves
//! this module never carries the secret — only a hint of it.

#![allow(missing_docs)]

use chrono::{Duration, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::application::settings::SettingsService;
use crate::domain::ai::AiProviderKind;
use crate::domain::settings_key::SettingsKey;
use crate::infrastructure::db::Db;
use crate::infrastructure::secret_store::SecretStore;
use crate::CoreError;

/// Operational state of a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderStatus {
    /// Never used, or the state was reset.
    Unknown,
    /// The last request succeeded.
    Ok,
    /// The last request failed but the provider is still usable.
    Degraded,
    /// The last request failed in a way that needs attention.
    Error,
}

impl ProviderStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Ok => "ok",
            Self::Degraded => "degraded",
            Self::Error => "error",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "ok" => Self::Ok,
            "degraded" => Self::Degraded,
            "error" => Self::Error,
            _ => Self::Unknown,
        }
    }
}

/// Operational state of a single credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialStatus {
    /// Never used.
    Unknown,
    /// The last request with this credential succeeded.
    Ok,
    /// The credential hit a rate limit or a quota and is cooling down.
    RateLimited,
    /// The credential was rejected (invalid or forbidden).
    Invalid,
    /// The credential was refused for lack of credit.
    Exhausted,
    /// The last request failed for a reason that is not about the credential.
    Error,
}

impl CredentialStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Ok => "ok",
            Self::RateLimited => "rate_limited",
            Self::Invalid => "invalid",
            Self::Exhausted => "exhausted",
            Self::Error => "error",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "ok" => Self::Ok,
            "rate_limited" => Self::RateLimited,
            "invalid" => Self::Invalid,
            "exhausted" => Self::Exhausted,
            "error" => Self::Error,
            _ => Self::Unknown,
        }
    }
}

/// The failure categories the request path has to tell apart.
///
/// Not every failure means the same thing, and they do not lead to the same
/// action: a rejected key must be replaced, a timeout must be retried, and a
/// malformed request must never be repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderErrorKind {
    /// 401 — the credential was rejected.
    InvalidCredential,
    /// 403 — the credential is not allowed to do this.
    Forbidden,
    /// 429 — the request was rate limited.
    RateLimited,
    /// The account ran out of credit or quota.
    QuotaExhausted,
    /// The request timed out.
    Timeout,
    /// The provider could not be reached.
    Connection,
    /// 5xx — the provider failed on its side.
    ServerError,
    /// The model does not exist or is not available for this account.
    ModelUnavailable,
    /// 400/422 — the request itself is wrong.
    RequestInvalid,
    /// The provider refused the content of the request.
    ContentRefused,
    /// The failure could not be classified.
    Unknown,
}

impl ProviderErrorKind {
    /// Stable name of the failure category.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::InvalidCredential => "invalid_credential",
            Self::Forbidden => "forbidden",
            Self::RateLimited => "rate_limited",
            Self::QuotaExhausted => "quota_exhausted",
            Self::Timeout => "timeout",
            Self::Connection => "connection",
            Self::ServerError => "server_error",
            Self::ModelUnavailable => "model_unavailable",
            Self::RequestInvalid => "request_invalid",
            Self::ContentRefused => "content_refused",
            Self::Unknown => "unknown",
        }
    }

    /// Classify an HTTP failure.
    ///
    /// The status code gives the category; the body only breaks the tie
    /// between a rate limit and a spent quota, because the two are handled
    /// differently.
    pub fn classify(status: Option<u16>, body: &str) -> Self {
        let lower = body.to_ascii_lowercase();
        if let Some(code) = status {
            match code {
                401 => return Self::InvalidCredential,
                403 => return Self::Forbidden,
                429 => {
                    if lower.contains("insufficient_quota")
                        || lower.contains("quota")
                        || lower.contains("credit")
                        || lower.contains("billing")
                    {
                        return Self::QuotaExhausted;
                    }
                    return Self::RateLimited;
                }
                400 | 422 => {
                    if lower.contains("content") || lower.contains("safety") {
                        return Self::ContentRefused;
                    }
                    return Self::RequestInvalid;
                }
                404 => return Self::ModelUnavailable,
                408 => return Self::Timeout,
                _ => {}
            }
            if (500..600).contains(&code) {
                return Self::ServerError;
            }
        }
        if lower.contains("timeout") || lower.contains("timed out") {
            return Self::Timeout;
        }
        if lower.contains("connection") || lower.contains("dns") || lower.contains("connect") {
            return Self::Connection;
        }
        Self::Unknown
    }

    /// Whether the failure means the credential itself must be replaced.
    pub fn rotates_credential(&self) -> bool {
        matches!(
            self,
            Self::InvalidCredential | Self::Forbidden | Self::RateLimited | Self::QuotaExhausted
        )
    }

    /// Whether the same credential may be tried again.
    pub fn retries_same_credential(&self) -> bool {
        matches!(self, Self::Timeout | Self::Connection | Self::ServerError)
    }

    /// Whether the request must not be repeated at all.
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::RequestInvalid | Self::ContentRefused)
    }

    /// How long the credential is put aside after this failure.
    pub fn cooldown(&self) -> Option<Duration> {
        match self {
            // A rejected key stays rejected until it is edited.
            Self::InvalidCredential | Self::Forbidden => None,
            Self::RateLimited => Some(Duration::seconds(60)),
            Self::QuotaExhausted => Some(Duration::hours(1)),
            _ => None,
        }
    }
}

/// One registered provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRecord {
    pub id: String,
    pub name: String,
    /// Provider kind (`openai`, `anthropic`, `gemini`, ...).
    pub kind: String,
    pub base_url: Option<String>,
    pub default_model: Option<String>,
    /// Models the provider is known to serve.
    pub models: Vec<String>,
    /// Lower value is tried first.
    pub priority: i64,
    pub enabled: bool,
    pub supports_tools: bool,
    pub supports_vision: bool,
    pub status: ProviderStatus,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// The credentials of this provider. Never carries a secret.
    pub credentials: Vec<CredentialRecord>,
}

/// One credential of a provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialRecord {
    pub id: String,
    pub provider_id: String,
    pub label: String,
    /// Lower value is tried first.
    pub priority: i64,
    pub enabled: bool,
    pub status: CredentialStatus,
    /// When the credential becomes usable again.
    pub unavailable_until: Option<String>,
    pub last_error: Option<String>,
    pub last_used_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// The masked form of the secret. The full secret is never returned.
    pub secret_hint: String,
}

/// Input to create or update a provider.
#[derive(Debug, Clone, Default)]
pub struct ProviderInput {
    pub id: Option<String>,
    pub name: String,
    pub kind: String,
    pub base_url: Option<String>,
    pub default_model: Option<String>,
    pub models: Vec<String>,
    pub priority: Option<i64>,
    pub enabled: Option<bool>,
    pub supports_tools: Option<bool>,
    pub supports_vision: Option<bool>,
}

/// Input to register a credential.
#[derive(Debug, Clone, Default)]
pub struct CredentialInput {
    pub id: Option<String>,
    pub provider_id: String,
    pub label: String,
    pub secret: String,
    pub priority: Option<i64>,
    pub enabled: Option<bool>,
}

/// One candidate to serve a request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCandidate {
    pub provider_id: String,
    pub provider_name: String,
    pub kind: String,
    pub base_url: Option<String>,
    pub model: Option<String>,
    /// The credential to use, when the provider needs one.
    pub credential_id: Option<String>,
    pub credential_label: Option<String>,
    /// The secret itself. Only the request path ever sees this.
    pub secret: Option<String>,
    pub supports_tools: bool,
    pub priority: i64,
}

/// What a request needs, so the registry can pick a compatible provider.
#[derive(Debug, Clone, Default)]
pub struct ProviderRequest {
    /// The model the user asked for, when there is one.
    pub preferred_model: Option<String>,
    /// Whether the request needs the provider to support tool calls.
    pub needs_tools: bool,
    /// The provider the user selected, when there is one.
    pub preferred_provider_id: Option<String>,
}

/// The registry of providers and credentials.
pub struct ProviderRegistry<'a> {
    db: &'a Db,
    secret_store: &'a SecretStore,
}

impl<'a> ProviderRegistry<'a> {
    pub fn new(db: &'a Db, secret_store: &'a SecretStore) -> Self {
        Self { db, secret_store }
    }

    /// List every provider with its credentials.
    pub fn list(&self) -> Result<Vec<ProviderRecord>, CoreError> {
        let conn = self.db.reader();
        let mut stmt = conn
            .prepare(
                "SELECT id, name, kind, base_url, default_model, models_json, priority, enabled,
                        supports_tools, supports_vision, status, last_error, created_at, updated_at
                 FROM ai_providers
                 ORDER BY priority ASC, created_at ASC",
            )
            .map_err(|e| CoreError::internal(format!("providers list prepare: {e}")))?;
        let rows = stmt
            .query_map([], |row| {
                let models_raw: String = row.get(5)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    models_raw,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, String>(12)?,
                    row.get::<_, String>(13)?,
                ))
            })
            .map_err(|e| CoreError::internal(format!("providers list query: {e}")))?;

        let mut providers: Vec<ProviderRecord> = Vec::new();
        for row in rows {
            let (
                id,
                name,
                kind,
                base_url,
                default_model,
                models_raw,
                priority,
                enabled,
                supports_tools,
                supports_vision,
                status,
                last_error,
                created_at,
                updated_at,
            ) = row.map_err(|e| CoreError::internal(format!("providers list row: {e}")))?;
            let models: Vec<String> = serde_json::from_str(&models_raw).unwrap_or_default();
            providers.push(ProviderRecord {
                id,
                name,
                kind,
                base_url,
                default_model,
                models,
                priority,
                enabled: enabled != 0,
                supports_tools: supports_tools != 0,
                supports_vision: supports_vision != 0,
                status: ProviderStatus::from_db(&status),
                last_error,
                created_at,
                updated_at,
                credentials: Vec::new(),
            });
        }
        drop(stmt);
        drop(conn);

        for provider in providers.iter_mut() {
            provider.credentials = self.list_credentials(&provider.id)?;
        }
        Ok(providers)
    }

    /// The credentials of one provider.
    pub fn list_credentials(&self, provider_id: &str) -> Result<Vec<CredentialRecord>, CoreError> {
        let conn = self.db.reader();
        let mut stmt = conn
            .prepare(
                "SELECT id, provider_id, label, priority, enabled, secret_ref, status,
                        unavailable_until, last_error, last_used_at, created_at, updated_at
                 FROM ai_credentials
                 WHERE provider_id = ?1
                 ORDER BY priority ASC, created_at ASC",
            )
            .map_err(|e| CoreError::internal(format!("credentials list prepare: {e}")))?;
        let rows = stmt
            .query_map(params![provider_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                ))
            })
            .map_err(|e| CoreError::internal(format!("credentials list query: {e}")))?;

        let mut out = Vec::new();
        for row in rows {
            let (
                id,
                provider_id,
                label,
                priority,
                enabled,
                secret_ref,
                status,
                unavailable_until,
                last_error,
                last_used_at,
                created_at,
                updated_at,
            ) = row.map_err(|e| CoreError::internal(format!("credentials list row: {e}")))?;
            out.push(CredentialRecord {
                secret_hint: self.secret_hint(&secret_ref),
                id,
                provider_id,
                label,
                priority,
                enabled: enabled != 0,
                status: CredentialStatus::from_db(&status),
                unavailable_until,
                last_error,
                last_used_at,
                created_at,
                updated_at,
            });
        }
        Ok(out)
    }

    /// Create or update a provider.
    pub fn upsert_provider(&self, input: ProviderInput) -> Result<ProviderRecord, CoreError> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(CoreError::validation(
                "name",
                "provider name cannot be empty",
            ));
        }
        let kind = AiProviderKind::from_str(&input.kind);
        if kind == AiProviderKind::Auto {
            return Err(CoreError::validation("kind", "unknown provider kind"));
        }
        let now_iso = Utc::now().to_rfc3339();
        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("prov-{}", Uuid::new_v4()));

        let base_url = input
            .base_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| kind.default_base_url().map(str::to_string));
        let default_model = input
            .default_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| kind.default_model().map(str::to_string));

        let models_json = serde_json::to_string(&input.models).unwrap_or_else(|_| "[]".into());
        let priority = input.priority.unwrap_or(100);
        let enabled = input.enabled.unwrap_or(true);
        let supports_tools = input.supports_tools.unwrap_or(true);
        let supports_vision = input.supports_vision.unwrap_or(false);

        let conn = self.db.writer();
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM ai_providers WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .ok();
        match existing {
            Some(_) => {
                conn.execute(
                    "UPDATE ai_providers
                     SET name = ?1, kind = ?2, base_url = ?3, default_model = ?4, models_json = ?5,
                         priority = ?6, enabled = ?7, supports_tools = ?8, supports_vision = ?9,
                         updated_at = ?10
                     WHERE id = ?11",
                    params![
                        name,
                        kind.as_str(),
                        base_url,
                        default_model,
                        models_json,
                        priority,
                        enabled as i64,
                        supports_tools as i64,
                        supports_vision as i64,
                        now_iso,
                        id
                    ],
                )
                .map_err(|e| CoreError::internal(format!("provider update: {e}")))?;
            }
            None => {
                conn.execute(
                    "INSERT INTO ai_providers (
                        id, name, kind, base_url, default_model, models_json, priority, enabled,
                        supports_tools, supports_vision, status, last_error, created_at, updated_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'unknown', NULL, ?11, ?11)",
                    params![
                        id,
                        name,
                        kind.as_str(),
                        base_url,
                        default_model,
                        models_json,
                        priority,
                        enabled as i64,
                        supports_tools as i64,
                        supports_vision as i64,
                        now_iso
                    ],
                )
                .map_err(|e| CoreError::internal(format!("provider insert: {e}")))?;
            }
        }
        drop(conn);

        self.list()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CoreError::internal("provider not found after upsert"))
    }

    /// Remove a provider and every credential it owns.
    pub fn delete_provider(&self, provider_id: &str) -> Result<(), CoreError> {
        let credentials = self.list_credentials(provider_id)?;
        for credential in credentials {
            let _ = self
                .secret_store
                .delete_secret(&format!("ai:credential:{}", credential.id));
        }
        let conn = self.db.writer();
        conn.execute(
            "DELETE FROM ai_credentials WHERE provider_id = ?1",
            params![provider_id],
        )
        .map_err(|e| CoreError::internal(format!("delete provider credentials: {e}")))?;
        conn.execute(
            "DELETE FROM ai_providers WHERE id = ?1",
            params![provider_id],
        )
        .map_err(|e| CoreError::internal(format!("delete provider: {e}")))?;
        Ok(())
    }

    /// Register a credential. The secret goes to the secret store, never to
    /// the database.
    pub fn add_credential(&self, input: CredentialInput) -> Result<CredentialRecord, CoreError> {
        let provider_id = input.provider_id.trim().to_string();
        if provider_id.is_empty() {
            return Err(CoreError::validation(
                "provider_id",
                "provider_id cannot be empty",
            ));
        }
        let secret = input.secret.trim().to_string();
        if secret.is_empty() {
            return Err(CoreError::validation(
                "secret",
                "the credential cannot be empty",
            ));
        }
        let provider = self
            .list()?
            .into_iter()
            .find(|p| p.id == provider_id)
            .ok_or_else(|| CoreError::not_found("ai_provider", &provider_id))?;

        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("cred-{}", Uuid::new_v4()));
        let label = input
            .label
            .trim()
            .to_string()
            .if_empty_or_default(&format!("key-{}", &id[5..9]));
        let priority = input.priority.unwrap_or(100);
        let enabled = input.enabled.unwrap_or(true);
        let now_iso = Utc::now().to_rfc3339();
        let secret_ref = format!("ai:credential:{id}");

        self.secret_store
            .set_secret(&secret_ref, &secret)
            .map_err(|e| CoreError::internal(format!("store credential: {e}")))?;

        let conn = self.db.writer();
        conn.execute(
            "INSERT INTO ai_credentials (
                id, provider_id, label, priority, enabled, secret_ref, status,
                unavailable_until, last_error, last_used_at, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'unknown', NULL, NULL, NULL, ?7, ?7)",
            params![
                id,
                provider_id,
                label,
                priority,
                enabled as i64,
                secret_ref,
                now_iso
            ],
        )
        .map_err(|e| CoreError::internal(format!("credential insert: {e}")))?;
        drop(conn);

        let _ = provider;
        self.list_credentials(&provider_id)?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| CoreError::internal("credential not found after insert"))
    }

    /// Update the metadata of a credential. The secret is never changed here.
    pub fn update_credential(
        &self,
        credential_id: &str,
        label: Option<&str>,
        enabled: Option<bool>,
        priority: Option<i64>,
    ) -> Result<CredentialRecord, CoreError> {
        let conn = self.db.writer();
        let current: Option<(String, String)> = conn
            .query_row(
                "SELECT provider_id, label FROM ai_credentials WHERE id = ?1",
                params![credential_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let (provider_id, current_label) =
            current.ok_or_else(|| CoreError::not_found("ai_credential", credential_id))?;
        let next_label = label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or(current_label);
        let now_iso = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE ai_credentials
             SET label = ?1,
                 enabled = COALESCE(?2, enabled),
                 priority = COALESCE(?3, priority),
                 -- A credential that is enabled again becomes usable.
                 status = CASE WHEN ?2 = 1 THEN 'unknown' ELSE status END,
                 unavailable_until = CASE WHEN ?2 = 1 THEN NULL ELSE unavailable_until END,
                 last_error = CASE WHEN ?2 = 1 THEN NULL ELSE last_error END,
                 updated_at = ?4
             WHERE id = ?5",
            params![
                next_label,
                enabled.map(|v| v as i64),
                priority,
                now_iso,
                credential_id
            ],
        )
        .map_err(|e| CoreError::internal(format!("credential update: {e}")))?;
        drop(conn);

        self.list_credentials(&provider_id)?
            .into_iter()
            .find(|c| c.id == credential_id)
            .ok_or_else(|| CoreError::not_found("ai_credential", credential_id))
    }

    /// Replace the secret of a credential.
    pub fn rotate_credential_secret(
        &self,
        credential_id: &str,
        secret: &str,
    ) -> Result<CredentialRecord, CoreError> {
        let clean = secret.trim();
        if clean.is_empty() {
            return Err(CoreError::validation(
                "secret",
                "the credential cannot be empty",
            ));
        }
        let conn = self.db.writer();
        let provider_id: Option<String> = conn
            .query_row(
                "SELECT provider_id FROM ai_credentials WHERE id = ?1",
                params![credential_id],
                |r| r.get(0),
            )
            .ok();
        let provider_id =
            provider_id.ok_or_else(|| CoreError::not_found("ai_credential", credential_id))?;
        drop(conn);

        let secret_ref = format!("ai:credential:{credential_id}");
        self.secret_store
            .set_secret(&secret_ref, clean)
            .map_err(|e| CoreError::internal(format!("store credential: {e}")))?;

        let now_iso = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        conn.execute(
            "UPDATE ai_credentials
             SET status = 'unknown', unavailable_until = NULL, last_error = NULL, updated_at = ?1
             WHERE id = ?2",
            params![now_iso, credential_id],
        )
        .map_err(|e| CoreError::internal(format!("credential rotate: {e}")))?;
        drop(conn);

        self.list_credentials(&provider_id)?
            .into_iter()
            .find(|c| c.id == credential_id)
            .ok_or_else(|| CoreError::not_found("ai_credential", credential_id))
    }

    /// Remove a credential and its secret.
    pub fn delete_credential(&self, credential_id: &str) -> Result<(), CoreError> {
        let _ = self
            .secret_store
            .delete_secret(&format!("ai:credential:{credential_id}"));
        let conn = self.db.writer();
        conn.execute(
            "DELETE FROM ai_credentials WHERE id = ?1",
            params![credential_id],
        )
        .map_err(|e| CoreError::internal(format!("credential delete: {e}")))?;
        Ok(())
    }

    /// The providers and credentials that may serve a request, in the order
    /// they have to be tried.
    ///
    /// The order follows the priority the user set. A credential that is
    /// cooling down is skipped, and a provider that cannot support the
    /// request is never offered.
    pub fn resolve_candidates(
        &self,
        request: &ProviderRequest,
    ) -> Result<Vec<ProviderCandidate>, CoreError> {
        let providers = self.list()?;
        let now = Utc::now();
        let mut candidates: Vec<ProviderCandidate> = Vec::new();

        for provider in providers {
            if !provider.enabled {
                continue;
            }
            if request.needs_tools && !provider.supports_tools {
                // Never fall back silently to a model that cannot run the
                // tools the request needs.
                continue;
            }
            if let Some(preferred) = request.preferred_provider_id.as_deref() {
                if !preferred.is_empty() && preferred != provider.id {
                    continue;
                }
            }
            let kind = AiProviderKind::from_str(&provider.kind);
            let model = request
                .preferred_model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| provider.default_model.clone());

            let usable: Vec<&CredentialRecord> = provider
                .credentials
                .iter()
                .filter(|c| c.enabled)
                // A refused credential stays out until it is edited or its
                // secret is replaced.
                .filter(|c| c.status != CredentialStatus::Invalid)
                .filter(|c| match &c.unavailable_until {
                    Some(until) => {
                        let until_ts = chrono::DateTime::parse_from_rfc3339(until)
                            .map(|t| t.with_timezone(&Utc))
                            .unwrap_or(now);
                        until_ts <= now
                    }
                    None => true,
                })
                .collect();

            if usable.is_empty() {
                // A provider without a key is still usable when it does not
                // need one (a local model, a CLI).
                if kind == AiProviderKind::Ollama
                    || kind == AiProviderKind::HermesCli
                    || kind == AiProviderKind::CodexCli
                {
                    candidates.push(ProviderCandidate {
                        provider_id: provider.id.clone(),
                        provider_name: provider.name.clone(),
                        kind: provider.kind.clone(),
                        base_url: provider.base_url.clone(),
                        model: model.clone(),
                        credential_id: None,
                        credential_label: None,
                        secret: None,
                        supports_tools: provider.supports_tools,
                        priority: provider.priority,
                    });
                }
                continue;
            }

            for credential in usable {
                let secret = self
                    .secret_store
                    .get_secret(&format!("ai:credential:{}", credential.id))
                    .ok()
                    .flatten();
                candidates.push(ProviderCandidate {
                    provider_id: provider.id.clone(),
                    provider_name: provider.name.clone(),
                    kind: provider.kind.clone(),
                    base_url: provider.base_url.clone(),
                    model: model.clone(),
                    credential_id: Some(credential.id.clone()),
                    credential_label: Some(credential.label.clone()),
                    secret,
                    supports_tools: provider.supports_tools,
                    priority: provider.priority,
                });
            }
        }

        // The priority of the provider comes first, then the priority of the
        // credential: the credential list is already sorted by the service.
        candidates.sort_by(|a, b| a.priority.cmp(&b.priority));
        Ok(candidates)
    }

    /// Record the outcome of a request made with a candidate.
    ///
    /// A rejected key is put aside, a rate limited key is put on hold until
    /// the cooldown ends, and a success clears the state of the credential.
    pub fn record_outcome(
        &self,
        candidate: &ProviderCandidate,
        outcome: Result<(), ProviderErrorKind>,
    ) -> Result<(), CoreError> {
        let now = Utc::now();
        let now_iso = now.to_rfc3339();
        let conn = self.db.writer();

        if let Some(credential_id) = candidate.credential_id.as_deref() {
            match outcome {
                Ok(()) => {
                    conn.execute(
                        "UPDATE ai_credentials
                         SET status = 'ok', last_error = NULL, unavailable_until = NULL,
                             last_used_at = ?1, updated_at = ?1
                         WHERE id = ?2",
                        params![now_iso, credential_id],
                    )
                    .map_err(|e| CoreError::internal(format!("credential ok: {e}")))?;
                }
                Err(kind) => {
                    let status = match kind {
                        ProviderErrorKind::InvalidCredential | ProviderErrorKind::Forbidden => {
                            CredentialStatus::Invalid
                        }
                        ProviderErrorKind::RateLimited => CredentialStatus::RateLimited,
                        ProviderErrorKind::QuotaExhausted => CredentialStatus::Exhausted,
                        _ => CredentialStatus::Error,
                    };
                    let unavailable_until = kind.cooldown().map(|d| (now + d).to_rfc3339());
                    conn.execute(
                        "UPDATE ai_credentials
                         SET status = ?1, last_error = ?2, unavailable_until = ?3,
                             last_used_at = ?4, updated_at = ?4
                         WHERE id = ?5",
                        params![
                            status.as_str(),
                            kind.as_str(),
                            unavailable_until,
                            now_iso,
                            credential_id
                        ],
                    )
                    .map_err(|e| CoreError::internal(format!("credential error: {e}")))?;
                }
            }
        }

        match outcome {
            Ok(()) => {
                conn.execute(
                    "UPDATE ai_providers SET status = 'ok', last_error = NULL, updated_at = ?1
                     WHERE id = ?2",
                    params![now_iso, candidate.provider_id],
                )
                .map_err(|e| CoreError::internal(format!("provider ok: {e}")))?;
            }
            Err(kind) => {
                let status = if kind.rotates_credential() {
                    ProviderStatus::Degraded
                } else {
                    ProviderStatus::Error
                };
                conn.execute(
                    "UPDATE ai_providers SET status = ?1, last_error = ?2, updated_at = ?3
                     WHERE id = ?4",
                    params![
                        status.as_str(),
                        kind.as_str(),
                        now_iso,
                        candidate.provider_id
                    ],
                )
                .map_err(|e| CoreError::internal(format!("provider error: {e}")))?;
            }
        }
        Ok(())
    }

    /// The provider the user selected, when it is a registered one.
    pub fn active_provider_id(&self) -> Option<String> {
        let settings = SettingsService::new(self.db);
        let value = settings.get(SettingsKey::AiActiveProviderId).ok()??;
        let raw = match value {
            Value::String(s) => s,
            Value::Null => return None,
            other => other.to_string(),
        };
        let clean = raw.trim().to_string();
        if clean.is_empty() {
            None
        } else {
            Some(clean)
        }
    }

    /// Select the provider that serves the requests.
    pub fn set_active_provider(&self, provider_id: Option<&str>) -> Result<(), CoreError> {
        let settings = SettingsService::new(self.db);
        settings.set(
            SettingsKey::AiActiveProviderId,
            match provider_id {
                Some(id) if !id.trim().is_empty() => Value::String(id.trim().to_string()),
                _ => Value::String(String::new()),
            },
        )
    }

    /// A masked version of the secret, safe to show in the interface.
    fn secret_hint(&self, secret_ref: &str) -> String {
        let secret = self
            .secret_store
            .get_secret(secret_ref)
            .ok()
            .flatten()
            .unwrap_or_default();
        let trimmed = secret.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        let chars: Vec<char> = trimmed.chars().collect();
        if chars.len() <= 8 {
            return "••••".to_string();
        }
        let head: String = chars.iter().take(4).collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    }
}

/// Small helper to keep the default label of a credential readable.
trait IfEmptyOrDefault {
    fn if_empty_or_default(self, fallback: &str) -> String;
}

impl IfEmptyOrDefault for String {
    fn if_empty_or_default(self, fallback: &str) -> String {
        if self.trim().is_empty() {
            fallback.to_string()
        } else {
            self
        }
    }
}

/// How many times the same candidate is tried before moving on.
pub const MAX_ATTEMPTS_PER_CANDIDATE: usize = 3;

/// The first backoff between two attempts of the same candidate.
pub const BASE_BACKOFF_MS: u64 = 500;

/// The longest backoff between two attempts.
pub const MAX_BACKOFF_MS: u64 = 8_000;

/// The wait before the next attempt of the same candidate.
///
/// The wait grows exponentially and never passes the ceiling, so a provider
/// that keeps failing cannot hold the request forever.
pub fn backoff_delay_ms(attempt: usize) -> u64 {
    let factor = 1u64 << attempt.min(4);
    BASE_BACKOFF_MS.saturating_mul(factor).min(MAX_BACKOFF_MS)
}

/// The wait the provider asked for, when it sent a `Retry-After` header.
pub fn retry_after_delay_ms(header: Option<&str>) -> Option<u64> {
    let raw = header?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(seconds) = raw.parse::<u64>() {
        return Some(seconds.saturating_mul(1_000).min(MAX_BACKOFF_MS));
    }
    // An HTTP date is accepted but the exact clock is not worth the parsing
    // here: the ceiling is used instead.
    Some(MAX_BACKOFF_MS)
}
