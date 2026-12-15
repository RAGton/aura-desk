#![allow(missing_docs)]
//! ADR-0018: Automatic Model Discovery & Capabilities Catalog.
//!
//! Queries provider model-listing endpoints using credentials resolved strictly
//! inside the backend (`SecretStore`), deduplicates models, preserves manual
//! models, and records tri-state (`Option<bool>`) capabilities with explicit
//! source and confidence metadata — never inferring capabilities from model
//! names alone.

use std::collections::HashSet;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::application::providers::ProviderRecord;
use crate::domain::model_provider::{ModelError, ModelErrorKind};
use crate::infrastructure::provider_runtime::HttpRequestHeader;

/// Origin of a model's reported capability flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilitiesSource {
    ProviderApi,
    OfficialMetadata,
    VerifiedTest,
    Unknown,
}

/// Confidence level associated with a model's reported capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilitiesConfidence {
    High,
    Medium,
    Low,
    Unknown,
}

/// Typed catalog entry for a discovered (or manually preserved) model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredModel {
    pub provider_id: String,
    pub model_id: String,
    pub display_name: String,
    pub supports_tools: Option<bool>,
    pub supports_reasoning: Option<bool>,
    pub supports_vision: Option<bool>,
    pub supports_streaming: Option<bool>,
    pub context_window: Option<u64>,
    pub capabilities_source: CapabilitiesSource,
    pub capabilities_confidence: CapabilitiesConfidence,
}

/// Result returned by `provider_list_models`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDiscoveryResult {
    pub provider_id: String,
    pub provider_kind: String,
    pub fetched_at: String,
    pub models: Vec<DiscoveredModel>,
    pub manual_only: bool,
    pub note: Option<String>,
}

/// HTTP GET transport abstraction for model discovery.
pub trait ProviderHttpGetTransport: Send + Sync {
    fn get_json(&self, url: &str, headers: &[HttpRequestHeader]) -> Result<(u16, Value), ModelError>;
}

/// Discover models for a registered [`ProviderRecord`] using its backend secret.
pub fn discover_provider_models(
    record: &ProviderRecord,
    secret: Option<&str>,
    transport: &dyn ProviderHttpGetTransport,
) -> Result<ModelDiscoveryResult, ModelError> {
    let kind = record.kind.trim().to_ascii_lowercase();
    let fetched_at = Utc::now().to_rfc3339();
    let clean_secret = secret.map(str::trim).filter(|s| !s.is_empty());

    match kind.as_str() {
        "openai" => {
            let key = clean_secret.ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::AuthFailed,
                    format!("provider '{}' (openai) requires an API key in SecretStore", record.name),
                    false,
                )
            })?;
            let base = resolve_base(record.base_url.as_deref(), "https://api.openai.com/v1")?;
            let url = format!("{}/models", base.trim_end_matches('/'));
            let headers = vec![HttpRequestHeader::new("Authorization", format!("Bearer {key}"))];
            let (status, body) = transport.get_json(&url, &headers)?;
            let models = parse_openai_models_response(status, &body, &record.id, "openai")?;
            Ok(ModelDiscoveryResult {
                provider_id: record.id.clone(),
                provider_kind: kind,
                fetched_at,
                models,
                manual_only: false,
                note: None,
            })
        }
        "openrouter" => {
            let base = resolve_base(record.base_url.as_deref(), "https://openrouter.ai/api/v1")?;
            let url = format!("{}/models", base.trim_end_matches('/'));
            let mut headers = vec![
                HttpRequestHeader::new("HTTP-Referer", "https://auradesk.local"),
                HttpRequestHeader::new("X-Title", "AuraDesk"),
            ];
            if let Some(key) = clean_secret {
                headers.push(HttpRequestHeader::new("Authorization", format!("Bearer {key}")));
            }
            let (status, body) = transport.get_json(&url, &headers)?;
            let models = parse_openrouter_models_response(status, &body, &record.id)?;
            Ok(ModelDiscoveryResult {
                provider_id: record.id.clone(),
                provider_kind: kind,
                fetched_at,
                models,
                manual_only: false,
                note: None,
            })
        }
        "ollama" => {
            let base = resolve_base(record.base_url.as_deref(), "http://127.0.0.1:11434")?;
            let normalized = base.trim_end_matches('/').trim_end_matches("/v1");
            let url = format!("{normalized}/api/tags");
            let mut headers = Vec::new();
            if let Some(key) = clean_secret {
                headers.push(HttpRequestHeader::new("Authorization", format!("Bearer {key}")));
            }
            let (status, body) = transport.get_json(&url, &headers)?;
            let models = parse_ollama_tags_response(status, &body, &record.id)?;
            Ok(ModelDiscoveryResult {
                provider_id: record.id.clone(),
                provider_kind: kind,
                fetched_at,
                models,
                manual_only: false,
                note: None,
            })
        }
        "minimax" => {
            let key = clean_secret.ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::AuthFailed,
                    format!("provider '{}' (minimax) requires an API key in SecretStore", record.name),
                    false,
                )
            })?;
            let base = resolve_base(record.base_url.as_deref(), "https://api.minimax.io/v1")?;
            let url = format!("{}/models", base.trim_end_matches('/'));
            let headers = vec![HttpRequestHeader::new("Authorization", format!("Bearer {key}"))];
            let (status, body) = transport.get_json(&url, &headers)?;
            if status == 404 || status == 405 {
                let manual_models = build_manual_fallback_models(record);
                return Ok(ModelDiscoveryResult {
                    provider_id: record.id.clone(),
                    provider_kind: kind,
                    fetched_at,
                    models: manual_models,
                    manual_only: true,
                    note: Some(
                        "MiniMax endpoint does not expose /v1/models; keeping configured models."
                            .to_string(),
                    ),
                });
            }
            let models = parse_openai_models_response(status, &body, &record.id, "minimax")?;
            Ok(ModelDiscoveryResult {
                provider_id: record.id.clone(),
                provider_kind: kind,
                fetched_at,
                models,
                manual_only: false,
                note: None,
            })
        }
        "custom" => {
            let base = record
                .base_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ModelError::new(
                        ModelErrorKind::InvalidRequest,
                        format!("custom provider '{}' requires a valid base_url", record.name),
                        false,
                    )
                })?;
            validate_http_url(base)?;
            let url = format!("{}/models", base.trim_end_matches('/'));
            let mut headers = Vec::new();
            if let Some(key) = clean_secret {
                headers.push(HttpRequestHeader::new("Authorization", format!("Bearer {key}")));
            }
            let (status, body) = transport.get_json(&url, &headers)?;
            let models = parse_openai_models_response(status, &body, &record.id, "custom")?;
            Ok(ModelDiscoveryResult {
                provider_id: record.id.clone(),
                provider_kind: kind,
                fetched_at,
                models,
                manual_only: false,
                note: None,
            })
        }
        _ => Ok(ModelDiscoveryResult {
            provider_id: record.id.clone(),
            provider_kind: kind,
            fetched_at,
            models: build_manual_fallback_models(record),
            manual_only: true,
            note: Some("Provider uses manual model configuration.".to_string()),
        }),
    }
}

fn build_manual_fallback_models(record: &ProviderRecord) -> Vec<DiscoveredModel> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for candidate in record
        .default_model
        .iter()
        .chain(record.models.iter())
    {
        let id = candidate.trim();
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        out.push(DiscoveredModel {
            provider_id: record.id.clone(),
            model_id: id.to_string(),
            display_name: id.to_string(),
            supports_tools: None,
            supports_reasoning: None,
            supports_vision: None,
            supports_streaming: None,
            context_window: None,
            capabilities_source: CapabilitiesSource::Unknown,
            capabilities_confidence: CapabilitiesConfidence::Unknown,
        });
    }
    out
}

fn resolve_base(raw: Option<&str>, default_url: &str) -> Result<String, ModelError> {
    let chosen = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_url);
    validate_http_url(chosen)?;
    Ok(chosen.to_string())
}

fn validate_http_url(url: &str) -> Result<(), ModelError> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRequest,
            format!("invalid base_url '{url}': must start with http:// or https://"),
            false,
        ));
    }
    Ok(())
}

fn map_discovery_http_error(provider: &str, status: u16, body: &Value) -> ModelError {
    let detail = body
        .pointer("/error/message")
        .or_else(|| body.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("model discovery failed");
    let (kind, retryable) = match status {
        401 | 403 => (ModelErrorKind::AuthFailed, false),
        429 => (ModelErrorKind::RateLimited, true),
        400 | 404 | 422 => (ModelErrorKind::InvalidRequest, false),
        500..=599 => (ModelErrorKind::Unavailable, true),
        _ => (ModelErrorKind::Internal, false),
    };
    ModelError::new(kind, format!("{provider} HTTP {status}: {detail}"), retryable)
}

fn parse_openai_models_response(
    status: u16,
    body: &Value,
    provider_id: &str,
    provider_label: &str,
) -> Result<Vec<DiscoveredModel>, ModelError> {
    if status != 200 {
        return Err(map_discovery_http_error(provider_label, status, body));
    }
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                format!("{provider_label}: missing 'data' array in /models response"),
                false,
            )
        })?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in data {
        let Some(id) = item.get("id").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        let display_name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_string();
        out.push(DiscoveredModel {
            provider_id: provider_id.to_string(),
            model_id: id.to_string(),
            display_name,
            supports_tools: None,
            supports_reasoning: None,
            supports_vision: None,
            supports_streaming: None,
            context_window: item.get("context_length").and_then(Value::as_u64),
            capabilities_source: CapabilitiesSource::ProviderApi,
            capabilities_confidence: CapabilitiesConfidence::Unknown,
        });
    }
    Ok(out)
}

fn parse_openrouter_models_response(
    status: u16,
    body: &Value,
    provider_id: &str,
) -> Result<Vec<DiscoveredModel>, ModelError> {
    if status != 200 {
        return Err(map_discovery_http_error("openrouter", status, body));
    }
    let data = body
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                "openrouter: missing 'data' array in /models response",
                false,
            )
        })?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in data {
        let Some(id) = item.get("id").and_then(Value::as_str).map(str::trim) else {
            continue;
        };
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        let display_name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_string();

        let params: Option<Vec<&str>> = item
            .get("supported_parameters")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(Value::as_str).collect());

        let supports_tools = params
            .as_ref()
            .map(|p| p.iter().any(|s| *s == "tools" || *s == "tool_choice"));
        let supports_reasoning = params
            .as_ref()
            .map(|p| p.iter().any(|s| *s == "reasoning" || *s == "include_reasoning"));
        let supports_vision = item
            .pointer("/architecture/input_modalities")
            .and_then(Value::as_array)
            .map(|mods| mods.iter().filter_map(Value::as_str).any(|m| m == "image"));

        let has_declared_caps =
            supports_tools.is_some() || supports_reasoning.is_some() || supports_vision.is_some();

        out.push(DiscoveredModel {
            provider_id: provider_id.to_string(),
            model_id: id.to_string(),
            display_name,
            supports_tools,
            supports_reasoning,
            supports_vision,
            supports_streaming: Some(true),
            context_window: item.get("context_length").and_then(Value::as_u64),
            capabilities_source: CapabilitiesSource::ProviderApi,
            capabilities_confidence: if has_declared_caps {
                CapabilitiesConfidence::High
            } else {
                CapabilitiesConfidence::Unknown
            },
        });
    }
    Ok(out)
}

fn parse_ollama_tags_response(
    status: u16,
    body: &Value,
    provider_id: &str,
) -> Result<Vec<DiscoveredModel>, ModelError> {
    if status != 200 {
        return Err(map_discovery_http_error("ollama", status, body));
    }
    let list = body
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                "ollama: missing 'models' array in /api/tags response",
                false,
            )
        })?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in list {
        let id = item
            .get("name")
            .or_else(|| item.get("model"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        out.push(DiscoveredModel {
            provider_id: provider_id.to_string(),
            model_id: id.to_string(),
            display_name: id.to_string(),
            supports_tools: None,
            supports_reasoning: None,
            supports_vision: None,
            supports_streaming: Some(true),
            context_window: None,
            capabilities_source: CapabilitiesSource::ProviderApi,
            capabilities_confidence: CapabilitiesConfidence::Unknown,
        });
    }
    Ok(out)
}
