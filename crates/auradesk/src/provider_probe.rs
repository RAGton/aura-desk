//! Probe a provider with a minimal request.
//!
//! Reuses ADR-0017 (`build_provider_adapter` + `ProviderHttpTransport`) so
//! connection tests honor each provider's real endpoint, authentication, headers,
//! and model-specific payload rules without duplicating protocol logic.

use std::sync::Arc;

use auradesk_core::application::providers::{ProviderErrorKind, ProviderRecord, ProviderStatus};
use auradesk_core::domain::model_provider::{ModelError, ModelErrorKind, ModelMessage, ModelRequest};
use auradesk_core::infrastructure::provider_runtime::{
    build_provider_adapter, ProviderHttpTransport,
};
use serde::Serialize;

/// The outcome of a probe.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProbeResult {
    /// Whether the provider answered.
    pub ok: bool,
    /// The failure category, when the probe failed.
    pub kind: Option<String>,
    /// A short message for the interface.
    pub message: String,
    /// The model that answered.
    pub model: Option<String>,
}

/// Probe a registered [`ProviderRecord`] using its configured model, optional
/// secret from `SecretStore`, and the shared ADR-0017 `ProviderHttpTransport`.
pub fn probe_provider(
    record: &ProviderRecord,
    secret: Option<String>,
    transport: Arc<dyn ProviderHttpTransport>,
) -> ProviderProbeResult {
    let clean_secret = secret
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let Some(model) = resolve_probe_model(record) else {
        return ProviderProbeResult {
            ok: false,
            kind: Some(ProviderErrorKind::RequestInvalid.as_str().to_string()),
            message: format!("provider '{}' has no model configured", record.name),
            model: None,
        };
    };

    let resolved = match build_provider_adapter(record, clean_secret.clone(), model.clone(), transport)
    {
        Ok(adapter) => adapter,
        Err(err) => {
            return ProviderProbeResult {
                ok: false,
                kind: Some(map_error_kind(&err).as_str().to_string()),
                message: sanitize_message(&err.message, clean_secret.as_deref()),
                model: Some(model),
            };
        }
    };

    let request = ModelRequest {
        model: resolved.model.clone(),
        messages: vec![ModelMessage::user("ping")],
        tools: Vec::new(),
        max_tokens: Some(16),
        temperature: None,
        reasoning_effort: None,
        thinking: None,
    };

    match resolved.provider.generate(&request) {
        Ok(resp) => {
            let has_content = resp
                .content
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            let has_reasoning = resp
                .reasoning_content
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty());
            let answered = has_content || has_reasoning || !resp.tool_calls.is_empty();
            let reported_model = resp.model.filter(|m| !m.trim().is_empty()).or(Some(resolved.model));

            if answered {
                ProviderProbeResult {
                    ok: true,
                    kind: None,
                    message: "the provider answered".to_string(),
                    model: reported_model,
                }
            } else {
                ProviderProbeResult {
                    ok: false,
                    kind: Some(ProviderErrorKind::Unknown.as_str().to_string()),
                    message: "the provider answered with an empty message".to_string(),
                    model: reported_model,
                }
            }
        }
        Err(err) => ProviderProbeResult {
            ok: false,
            kind: Some(map_error_kind(&err).as_str().to_string()),
            message: sanitize_message(&err.message, clean_secret.as_deref()),
            model: Some(resolved.model),
        },
    }
}

/// Ask the provider for a minimal response using `ReqwestProviderTransport`.
pub fn probe(
    kind: &str,
    base_url: Option<&str>,
    model: Option<&str>,
    secret: Option<&str>,
) -> Result<ProviderProbeResult, String> {
    let clean_model = model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let record = ProviderRecord {
        id: format!("probe-{kind}"),
        name: kind.to_string(),
        kind: kind.to_string(),
        base_url: base_url.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
        default_model: clean_model.clone(),
        models: clean_model.into_iter().collect(),
        priority: 0,
        enabled: true,
        supports_tools: false,
        supports_vision: false,
        status: ProviderStatus::Unknown,
        last_error: None,
        created_at: String::new(),
        updated_at: String::new(),
        credentials: Vec::new(),
    };

    Ok(probe_provider(
        &record,
        secret.map(str::to_string),
        Arc::new(crate::ai::ReqwestProviderTransport),
    ))
}

fn resolve_probe_model(record: &ProviderRecord) -> Option<String> {
    record
        .default_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            record
                .models
                .iter()
                .map(|m| m.trim())
                .find(|m| !m.is_empty())
                .map(str::to_string)
        })
}

fn map_error_kind(err: &ModelError) -> ProviderErrorKind {
    match err.kind {
        ModelErrorKind::AuthFailed => {
            if err.message.contains("HTTP 403") {
                ProviderErrorKind::Forbidden
            } else {
                ProviderErrorKind::InvalidCredential
            }
        }
        ModelErrorKind::RateLimited => ProviderErrorKind::RateLimited,
        ModelErrorKind::Timeout => ProviderErrorKind::Timeout,
        ModelErrorKind::Unavailable => {
            let lower = err.message.to_ascii_lowercase();
            if lower.contains("provider request failed") || lower.contains("connection") {
                ProviderErrorKind::Connection
            } else {
                ProviderErrorKind::ServerError
            }
        }
        ModelErrorKind::InvalidRequest => ProviderErrorKind::RequestInvalid,
        ModelErrorKind::MalformedResponse
        | ModelErrorKind::Cancelled
        | ModelErrorKind::Internal => ProviderErrorKind::Unknown,
    }
}

fn sanitize_message(message: &str, secret: Option<&str>) -> String {
    let mut cleaned = message.trim().to_string();
    if let Some(sec) = secret.map(str::trim).filter(|s| !s.is_empty()) {
        if cleaned.contains(sec) {
            cleaned = cleaned.replace(sec, "[REDACTED]");
        }
    }
    const MAX_LEN: usize = 240;
    if cleaned.chars().count() > MAX_LEN {
        let mut out: String = cleaned.chars().take(MAX_LEN).collect();
        out.push_str("...");
        out
    } else {
        cleaned
    }
}
