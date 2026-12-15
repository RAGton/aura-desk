#![allow(missing_docs)]
//! ADR-0017: Multi-Provider Runtime — resolver, factory, and protocol adapters.
//!
//! Decouples `AgentLoop` and Tauri IPC (`agents_run_with_model`) from any single
//! vendor implementation. Resolves the active or session-bound provider from
//! `ProviderRegistry` + `SecretStore`, validates configuration without silent
//! fallbacks, and constructs the concrete `ModelProvider` adapter:
//! - `minimax` -> `MiniMaxModelProvider`
//! - `openai` -> `OpenAiModelProvider` (Chat Completions + Responses API)
//! - `openrouter` -> `OpenRouterModelProvider`
//! - `ollama` -> `OllamaModelProvider` (native `/api/chat`)
//! - `custom` -> `CustomOpenAiModelProvider` (OpenAI-compatible `/chat/completions`)

use std::sync::Arc;

use serde_json::{json, Value};

use crate::application::chat::ChatService;
use crate::application::providers::{ProviderRecord, ProviderRegistry};
use crate::domain::ai::{ReasoningEffort, ThinkingMode};
use crate::domain::model_provider::{
    ModelError, ModelErrorKind, ModelMessage, ModelProvider, ModelRequest, ModelResponse,
    ModelRole, ModelToolCall, TokenUsage,
};
use crate::infrastructure::db::Db;
use crate::infrastructure::minimax_provider::{
    MiniMaxConfig, MiniMaxModelProvider, MiniMaxTransport,
};
use crate::infrastructure::secret_store::SecretStore;

/// Single HTTP header passed to [`ProviderHttpTransport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequestHeader {
    pub name: String,
    pub value: String,
}

impl HttpRequestHeader {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

/// Transport abstraction for all HTTP-backed provider adapters.
///
/// Decouples wire protocol serialization and parsing in `auradesk-core` from
/// concrete HTTP clients (`reqwest` in `crates/auradesk`) and allows real local
/// HTTP server integration tests.
pub trait ProviderHttpTransport: Send + Sync {
    fn post_json(
        &self,
        url: &str,
        headers: &[HttpRequestHeader],
        body: &Value,
    ) -> Result<(u16, Value), ModelError>;
}

/// Bridge adapting [`ProviderHttpTransport`] to [`MiniMaxTransport`].
struct MiniMaxTransportBridge {
    transport: Arc<dyn ProviderHttpTransport>,
}

impl MiniMaxTransport for MiniMaxTransportBridge {
    fn post_chat_completions(
        &self,
        url: &str,
        api_key: &str,
        body: &Value,
    ) -> Result<(u16, Value), ModelError> {
        let headers = vec![HttpRequestHeader::new(
            "Authorization",
            format!("Bearer {api_key}"),
        )];
        self.transport.post_json(url, &headers, body)
    }
}

/// Resolved runtime provider ready for `AgentLoop::run_with_model_context`.
pub struct ResolvedAgentProvider {
    pub provider_id: String,
    pub provider_name: String,
    pub kind: String,
    pub model: String,
    pub base_url: String,
    pub provider: Box<dyn ModelProvider>,
}

/// Configuration for [`OpenAiModelProvider`].
#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    pub base_url: String,
    pub api_key: String,
    pub default_model: String,
    pub use_responses_api: bool,
}

impl OpenAiConfig {
    pub fn new(api_key: impl Into<String>, default_model: impl Into<String>) -> Self {
        Self {
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: api_key.into(),
            default_model: default_model.into(),
            use_responses_api: false,
        }
    }
}

/// OpenAI adapter supporting Chat Completions (`/chat/completions`) and Responses (`/responses`).
pub struct OpenAiModelProvider {
    config: OpenAiConfig,
    transport: Arc<dyn ProviderHttpTransport>,
}

impl OpenAiModelProvider {
    pub fn new(config: OpenAiConfig, transport: Arc<dyn ProviderHttpTransport>) -> Self {
        Self { config, transport }
    }

    fn supports_reasoning(model: &str) -> bool {
        let m = model.trim().to_ascii_lowercase();
        m.starts_with("o1")
            || m.starts_with("o3")
            || m.starts_with("o4")
            || m.starts_with("gpt-5")
    }

    fn clamp_effort(effort: ReasoningEffort) -> &'static str {
        match effort {
            ReasoningEffort::Low => "low",
            ReasoningEffort::Medium => "medium",
            ReasoningEffort::High | ReasoningEffort::XHigh | ReasoningEffort::Max => "high",
        }
    }
}

impl ModelProvider for OpenAiModelProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        if self.config.api_key.trim().is_empty() {
            return Err(ModelError::new(
                ModelErrorKind::AuthFailed,
                "OpenAI API key is missing",
                false,
            ));
        }
        let model = resolve_model_name(&request.model, &self.config.default_model)?;
        let base = self.config.base_url.trim_end_matches('/');
        let headers = vec![HttpRequestHeader::new(
            "Authorization",
            format!("Bearer {}", self.config.api_key),
        )];

        if self.config.use_responses_api || base.ends_with("/responses") {
            let url = if base.ends_with("/responses") {
                base.to_string()
            } else {
                format!("{base}/responses")
            };
            let body = build_openai_responses_body(&model, request);
            let (status, resp_body) = self.transport.post_json(&url, &headers, &body)?;
            return parse_openai_responses_response(status, &resp_body, "openai");
        }

        let url = format!("{base}/chat/completions");
        let is_reasoning = Self::supports_reasoning(&model);
        let mut body = build_openai_compat_chat_body(&model, request, true, !is_reasoning);
        if is_reasoning {
            if let Some(max_tokens) = request.max_tokens {
                body["max_completion_tokens"] = json!(max_tokens);
            }
            if let Some(effort) = request.reasoning_effort {
                body["reasoning_effort"] = json!(Self::clamp_effort(effort));
            }
        } else if let Some(max_tokens) = request.max_tokens {
            body["max_tokens"] = json!(max_tokens);
        }

        let (status, resp_body) = self.transport.post_json(&url, &headers, &body)?;
        parse_openai_chat_response(status, &resp_body, "openai")
    }
}

/// Configuration for [`OpenRouterModelProvider`].
#[derive(Debug, Clone)]
pub struct OpenRouterConfig {
    pub base_url: String,
    pub api_key: String,
    pub default_model: String,
    pub referer: String,
    pub title: String,
}

impl OpenRouterConfig {
    pub fn new(api_key: impl Into<String>, default_model: impl Into<String>) -> Self {
        Self {
            base_url: "https://openrouter.ai/api/v1".to_string(),
            api_key: api_key.into(),
            default_model: default_model.into(),
            referer: "https://auradesk.local".to_string(),
            title: "AuraDesk".to_string(),
        }
    }
}

/// OpenRouter adapter (`/chat/completions` with `HTTP-Referer`, `X-Title`, and `reasoning.effort`).
pub struct OpenRouterModelProvider {
    config: OpenRouterConfig,
    transport: Arc<dyn ProviderHttpTransport>,
}

impl OpenRouterModelProvider {
    pub fn new(config: OpenRouterConfig, transport: Arc<dyn ProviderHttpTransport>) -> Self {
        Self { config, transport }
    }

    fn supports_reasoning(model: &str) -> bool {
        let m = model.trim().to_ascii_lowercase();
        m.contains("o1")
            || m.contains("o3")
            || m.contains("o4")
            || m.contains("gpt-5")
            || m.contains("deepseek-r1")
            || m.contains("thinking")
            || m.contains("m3.1")
            || m.contains("claude-3.7")
            || m.contains("claude-4")
    }
}

impl ModelProvider for OpenRouterModelProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        if self.config.api_key.trim().is_empty() {
            return Err(ModelError::new(
                ModelErrorKind::AuthFailed,
                "OpenRouter API key is missing",
                false,
            ));
        }
        let model = resolve_model_name(&request.model, &self.config.default_model)?;
        let url = format!("{}/chat/completions", self.config.base_url.trim_end_matches('/'));
        let headers = vec![
            HttpRequestHeader::new("Authorization", format!("Bearer {}", self.config.api_key)),
            HttpRequestHeader::new("HTTP-Referer", self.config.referer.clone()),
            HttpRequestHeader::new("X-Title", self.config.title.clone()),
        ];

        let mut body = build_openai_compat_chat_body(&model, request, true, true);
        if let Some(max_tokens) = request.max_tokens {
            body["max_tokens"] = json!(max_tokens);
        }
        if Self::supports_reasoning(&model) {
            if let Some(effort) = request.reasoning_effort {
                let wire = match effort {
                    ReasoningEffort::Low => "low",
                    ReasoningEffort::Medium => "medium",
                    ReasoningEffort::High | ReasoningEffort::XHigh | ReasoningEffort::Max => "high",
                };
                body["reasoning"] = json!({ "effort": wire });
            }
        }

        let (status, resp_body) = self.transport.post_json(&url, &headers, &body)?;
        parse_openai_chat_response(status, &resp_body, "openrouter")
    }
}

/// Configuration for [`OllamaModelProvider`].
#[derive(Debug, Clone)]
pub struct OllamaConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub default_model: String,
    pub supports_tools: bool,
}

impl OllamaConfig {
    pub fn new(default_model: impl Into<String>) -> Self {
        Self {
            base_url: "http://127.0.0.1:11434".to_string(),
            api_key: None,
            default_model: default_model.into(),
            supports_tools: true,
        }
    }
}

/// Native Ollama adapter (`POST /api/chat`, optional auth, explicit tool-support handling).
pub struct OllamaModelProvider {
    config: OllamaConfig,
    transport: Arc<dyn ProviderHttpTransport>,
}

impl OllamaModelProvider {
    pub fn new(config: OllamaConfig, transport: Arc<dyn ProviderHttpTransport>) -> Self {
        Self { config, transport }
    }
}

impl ModelProvider for OllamaModelProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        let model = resolve_model_name(&request.model, &self.config.default_model)?;
        let normalized_base = self
            .config
            .base_url
            .trim_end_matches('/')
            .trim_end_matches("/v1");
        let url = format!("{normalized_base}/api/chat");

        let mut headers = Vec::new();
        if let Some(key) = self.config.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            headers.push(HttpRequestHeader::new("Authorization", format!("Bearer {key}")));
        }

        let messages: Vec<Value> = request
            .messages
            .iter()
            .map(serialize_ollama_message)
            .collect();

        let mut body = json!({
            "model": model,
            "messages": messages,
            "stream": false,
        });

        let mut options = serde_json::Map::new();
        if let Some(max_tokens) = request.max_tokens {
            options.insert("num_predict".to_string(), json!(max_tokens));
        }
        if let Some(temp) = request.temperature {
            options.insert("temperature".to_string(), json!(temp));
        }
        if !options.is_empty() {
            body["options"] = Value::Object(options);
        }

        if self.config.supports_tools && !request.tools.is_empty() {
            body["tools"] = serialize_openai_tools(&request.tools);
        }

        let (status, resp_body) = self.transport.post_json(&url, &headers, &body)?;
        parse_ollama_chat_response(status, &resp_body)
    }
}

/// Configuration for [`CustomOpenAiModelProvider`].
#[derive(Debug, Clone)]
pub struct CustomOpenAiConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub default_model: String,
    pub supports_tools: bool,
}

/// Generic OpenAI-compatible adapter for self-hosted/custom servers.
pub struct CustomOpenAiModelProvider {
    config: CustomOpenAiConfig,
    transport: Arc<dyn ProviderHttpTransport>,
}

impl CustomOpenAiModelProvider {
    pub fn new(config: CustomOpenAiConfig, transport: Arc<dyn ProviderHttpTransport>) -> Self {
        Self { config, transport }
    }
}

impl ModelProvider for CustomOpenAiModelProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        validate_base_url(&self.config.base_url)?;
        let model = resolve_model_name(&request.model, &self.config.default_model)?;
        let url = format!("{}/chat/completions", self.config.base_url.trim_end_matches('/'));
        let mut headers = Vec::new();
        if let Some(key) = self.config.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            headers.push(HttpRequestHeader::new("Authorization", format!("Bearer {key}")));
        }

        let mut body =
            build_openai_compat_chat_body(&model, request, self.config.supports_tools, true);
        if let Some(max_tokens) = request.max_tokens {
            body["max_tokens"] = json!(max_tokens);
        }

        let (status, resp_body) = self.transport.post_json(&url, &headers, &body)?;
        parse_openai_chat_response(status, &resp_body, "custom")
    }
}

/// Central provider resolver and adapter factory.
pub struct ProviderRuntimeResolver;

impl ProviderRuntimeResolver {
    /// Resolve the effective provider for a run (session preference -> active provider -> priority)
    /// and construct its concrete `ModelProvider` adapter.
    ///
    /// Never performs silent fallback when a registered provider fails validation or authentication.
    pub fn resolve(
        db: &Db,
        secret_store: &SecretStore,
        transport: Arc<dyn ProviderHttpTransport>,
        session_id: Option<&str>,
        requested_model: Option<&str>,
    ) -> Result<ResolvedAgentProvider, ModelError> {
        let registry = ProviderRegistry::new(db, secret_store);
        let registered = registry.list().map_err(|e| {
            ModelError::new(
                ModelErrorKind::Internal,
                format!("failed to load providers: {e}"),
                false,
            )
        })?;

        let (session_provider, session_model) = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|sid| ChatService::new(db).get_session(sid).ok().flatten())
            .map(|s| (s.provider, s.model))
            .unwrap_or((None, None));

        // Legacy single-provider compatibility ONLY when zero providers are registered.
        if registered.is_empty() {
            let api_key = secret_store
                .get_secret("ai.minimax.api_key")
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| std::env::var("MINIMAX_API_KEY").ok())
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    ModelError::new(
                        ModelErrorKind::AuthFailed,
                        "no provider registered and no legacy MiniMax API key configured",
                        false,
                    )
                })?;
            let cfg = MiniMaxConfig::new(api_key);
            let model = pick_non_empty(requested_model)
                .or_else(|| pick_non_empty(session_model.as_deref()))
                .unwrap_or_else(|| cfg.default_model.clone());
            let base_url = cfg.base_url.clone();
            let provider = Box::new(MiniMaxModelProvider::new(
                cfg,
                MiniMaxTransportBridge { transport },
            ));
            return Ok(ResolvedAgentProvider {
                provider_id: "legacy-minimax".to_string(),
                provider_name: "MiniMax (legacy)".to_string(),
                kind: "minimax".to_string(),
                model,
                base_url,
                provider,
            });
        }

        let enabled: Vec<&ProviderRecord> = registered.iter().filter(|p| p.enabled).collect();
        if enabled.is_empty() {
            return Err(ModelError::new(
                ModelErrorKind::Unavailable,
                "all registered providers are disabled",
                false,
            ));
        }

        let active_id = registry.active_provider_id();
        let chosen = select_provider(&enabled, session_provider.as_deref(), active_id.as_deref())?;

        let secret = resolve_provider_secret(chosen, secret_store);
        let model = pick_non_empty(requested_model)
            .or_else(|| pick_non_empty(session_model.as_deref()))
            .or_else(|| pick_non_empty(chosen.default_model.as_deref()))
            .or_else(|| chosen.models.first().and_then(|m| pick_non_empty(Some(m))))
            .ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::InvalidRequest,
                    format!("provider '{}' has no model configured", chosen.name),
                    false,
                )
            })?;

        build_provider_adapter(chosen, secret, model, transport)
    }
}

fn select_provider<'a>(
    enabled: &[&'a ProviderRecord],
    session_provider: Option<&str>,
    active_provider_id: Option<&str>,
) -> Result<&'a ProviderRecord, ModelError> {
    if let Some(sp) = pick_non_empty(session_provider).filter(|s| s != "offline" && s != "agent_engine") {
        let lower = sp.to_ascii_lowercase();
        if let Some(found) = enabled
            .iter()
            .find(|p| p.id == sp || p.kind.eq_ignore_ascii_case(&lower) || p.name.eq_ignore_ascii_case(&lower))
        {
            return Ok(*found);
        }
        return Err(ModelError::new(
            ModelErrorKind::InvalidRequest,
            format!("session provider '{sp}' is not registered or is disabled"),
            false,
        ));
    }

    if let Some(aid) = pick_non_empty(active_provider_id) {
        if let Some(found) = enabled.iter().find(|p| p.id == aid) {
            return Ok(*found);
        }
    }

    enabled
        .iter()
        .min_by_key(|p| p.priority)
        .copied()
        .ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::Unavailable,
                "no enabled provider available",
                false,
            )
        })
}

fn resolve_provider_secret(provider: &ProviderRecord, secret_store: &SecretStore) -> Option<String> {
    let mut creds: Vec<_> = provider.credentials.iter().filter(|c| c.enabled).collect();
    creds.sort_by_key(|c| c.priority);
    for cred in creds {
        let key = format!("ai:credential:{}", cred.id);
        if let Ok(Some(secret)) = secret_store.get_secret(&key) {
            if !secret.trim().is_empty() {
                return Some(secret);
            }
        }
    }
    None
}

/// Construct the concrete [`ModelProvider`] adapter for a registered [`ProviderRecord`].
pub fn build_provider_adapter(
    record: &ProviderRecord,
    secret: Option<String>,
    model: String,
    transport: Arc<dyn ProviderHttpTransport>,
) -> Result<ResolvedAgentProvider, ModelError> {
    let kind = record.kind.trim().to_ascii_lowercase();
    let base_override = pick_non_empty(record.base_url.as_deref());
    if let Some(ref url) = base_override {
        validate_base_url(url)?;
    }

    match kind.as_str() {
        "minimax" => {
            let api_key = secret.ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::AuthFailed,
                    format!("provider '{}' (minimax) requires an API key in SecretStore", record.name),
                    false,
                )
            })?;
            let mut cfg = MiniMaxConfig::new(api_key);
            if let Some(url) = base_override {
                cfg.base_url = url;
            }
            cfg.default_model = model.clone();
            let base_url = cfg.base_url.clone();
            Ok(ResolvedAgentProvider {
                provider_id: record.id.clone(),
                provider_name: record.name.clone(),
                kind,
                model,
                base_url,
                provider: Box::new(MiniMaxModelProvider::new(
                    cfg,
                    MiniMaxTransportBridge { transport },
                )),
            })
        }
        "openai" => {
            let api_key = secret.ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::AuthFailed,
                    format!("provider '{}' (openai) requires an API key in SecretStore", record.name),
                    false,
                )
            })?;
            let mut cfg = OpenAiConfig::new(api_key, model.clone());
            if let Some(url) = base_override {
                cfg.use_responses_api = url.trim_end_matches('/').ends_with("/responses");
                cfg.base_url = url;
            }
            let base_url = cfg.base_url.clone();
            Ok(ResolvedAgentProvider {
                provider_id: record.id.clone(),
                provider_name: record.name.clone(),
                kind,
                model,
                base_url,
                provider: Box::new(OpenAiModelProvider::new(cfg, transport)),
            })
        }
        "openrouter" => {
            let api_key = secret.ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::AuthFailed,
                    format!(
                        "provider '{}' (openrouter) requires an API key in SecretStore",
                        record.name
                    ),
                    false,
                )
            })?;
            let mut cfg = OpenRouterConfig::new(api_key, model.clone());
            if let Some(url) = base_override {
                cfg.base_url = url;
            }
            let base_url = cfg.base_url.clone();
            Ok(ResolvedAgentProvider {
                provider_id: record.id.clone(),
                provider_name: record.name.clone(),
                kind,
                model,
                base_url,
                provider: Box::new(OpenRouterModelProvider::new(cfg, transport)),
            })
        }
        "ollama" => {
            let mut cfg = OllamaConfig::new(model.clone());
            if let Some(url) = base_override {
                cfg.base_url = url;
            }
            cfg.api_key = secret;
            cfg.supports_tools = record.supports_tools;
            let base_url = cfg.base_url.clone();
            Ok(ResolvedAgentProvider {
                provider_id: record.id.clone(),
                provider_name: record.name.clone(),
                kind,
                model,
                base_url,
                provider: Box::new(OllamaModelProvider::new(cfg, transport)),
            })
        }
        "custom" => {
            let base_url = base_override.ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::InvalidRequest,
                    format!("custom provider '{}' requires a valid base_url", record.name),
                    false,
                )
            })?;
            let cfg = CustomOpenAiConfig {
                base_url: base_url.clone(),
                api_key: secret,
                default_model: model.clone(),
                supports_tools: record.supports_tools,
            };
            Ok(ResolvedAgentProvider {
                provider_id: record.id.clone(),
                provider_name: record.name.clone(),
                kind,
                model,
                base_url,
                provider: Box::new(CustomOpenAiModelProvider::new(cfg, transport)),
            })
        }
        other => Err(ModelError::new(
            ModelErrorKind::InvalidRequest,
            format!("unsupported provider kind '{other}' for Agent Engine runtime"),
            false,
        )),
    }
}

fn pick_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("offline"))
        .map(str::to_string)
}

fn resolve_model_name(requested: &str, default_model: &str) -> Result<String, ModelError> {
    let m = if requested.trim().is_empty() {
        default_model.trim()
    } else {
        requested.trim()
    };
    if m.is_empty() {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRequest,
            "model name must not be empty",
            false,
        ));
    }
    Ok(m.to_string())
}

fn validate_base_url(url: &str) -> Result<(), ModelError> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRequest,
            format!("invalid base_url '{trimmed}': must start with http:// or https://"),
            false,
        ));
    }
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or("");
    if after_scheme.is_empty() || after_scheme.starts_with('/') || after_scheme.contains(char::is_whitespace) {
        return Err(ModelError::new(
            ModelErrorKind::InvalidRequest,
            format!("invalid base_url '{trimmed}': missing host"),
            false,
        ));
    }
    Ok(())
}

fn serialize_openai_tools(tools: &[crate::domain::model_provider::ModelToolSpec]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    }
                })
            })
            .collect(),
    )
}

fn serialize_openai_message(msg: &ModelMessage) -> Value {
    let role = match msg.role {
        ModelRole::System => "system",
        ModelRole::User => "user",
        ModelRole::Assistant => "assistant",
        ModelRole::Tool => "tool",
    };
    let mut entry = json!({
        "role": role,
        "content": msg.content.as_deref().unwrap_or(""),
    });
    if msg.role == ModelRole::Assistant && !msg.tool_calls.is_empty() {
        entry["tool_calls"] = Value::Array(
            msg.tool_calls
                .iter()
                .map(|c| {
                    let args = serde_json::to_string(&c.arguments).unwrap_or_else(|_| "{}".to_string());
                    json!({
                        "id": c.id,
                        "type": "function",
                        "function": {
                            "name": c.name,
                            "arguments": args,
                        }
                    })
                })
                .collect(),
        );
    }
    if msg.role == ModelRole::Tool {
        if let Some(ref id) = msg.tool_call_id {
            entry["tool_call_id"] = json!(id);
        }
        if let Some(ref name) = msg.name {
            entry["name"] = json!(name);
        }
    }
    entry
}

fn build_openai_compat_chat_body(
    model: &str,
    request: &ModelRequest,
    include_tools: bool,
    include_temperature: bool,
) -> Value {
    let messages: Vec<Value> = request.messages.iter().map(serialize_openai_message).collect();
    let mut body = json!({
        "model": model,
        "messages": messages,
    });
    if include_temperature {
        if let Some(temp) = request.temperature {
            body["temperature"] = json!(temp);
        }
    }
    if include_tools && !request.tools.is_empty() {
        body["tools"] = serialize_openai_tools(&request.tools);
    }
    body
}

fn build_openai_responses_body(model: &str, request: &ModelRequest) -> Value {
    let input: Vec<Value> = request
        .messages
        .iter()
        .map(|m| {
            let role = match m.role {
                ModelRole::System => "developer",
                ModelRole::User => "user",
                ModelRole::Assistant => "assistant",
                ModelRole::Tool => "user",
            };
            json!({
                "role": role,
                "content": m.content.as_deref().unwrap_or(""),
            })
        })
        .collect();
    let mut body = json!({
        "model": model,
        "input": input,
    });
    if let Some(max_tokens) = request.max_tokens {
        body["max_output_tokens"] = json!(max_tokens);
    }
    if OpenAiModelProvider::supports_reasoning(model) {
        if let Some(effort) = request.reasoning_effort {
            body["reasoning"] = json!({ "effort": OpenAiModelProvider::clamp_effort(effort) });
        }
    }
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(
            request
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    })
                })
                .collect(),
        );
    }
    body
}

fn serialize_ollama_message(msg: &ModelMessage) -> Value {
    let role = match msg.role {
        ModelRole::System => "system",
        ModelRole::User => "user",
        ModelRole::Assistant => "assistant",
        ModelRole::Tool => "tool",
    };
    let mut entry = json!({
        "role": role,
        "content": msg.content.as_deref().unwrap_or(""),
    });
    if msg.role == ModelRole::Assistant && !msg.tool_calls.is_empty() {
        entry["tool_calls"] = Value::Array(
            msg.tool_calls
                .iter()
                .map(|c| {
                    json!({
                        "function": {
                            "name": c.name,
                            "arguments": c.arguments,
                        }
                    })
                })
                .collect(),
        );
    }
    entry
}

fn map_http_error(provider: &str, status: u16, body: &Value) -> ModelError {
    let detail = body
        .pointer("/error/message")
        .or_else(|| body.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("request failed");
    let (kind, retryable) = match status {
        401 | 403 => (ModelErrorKind::AuthFailed, false),
        429 => (ModelErrorKind::RateLimited, true),
        400 | 404 | 422 => (ModelErrorKind::InvalidRequest, false),
        500..=599 => (ModelErrorKind::Unavailable, true),
        _ => (ModelErrorKind::Internal, false),
    };
    ModelError::new(kind, format!("{provider} HTTP {status}: {detail}"), retryable)
}

fn parse_openai_chat_response(
    status: u16,
    body: &Value,
    provider: &str,
) -> Result<ModelResponse, ModelError> {
    if status != 200 {
        return Err(map_http_error(provider, status, body));
    }
    let choice = body
        .pointer("/choices/0")
        .ok_or_else(|| {
            ModelError::new(
                ModelErrorKind::MalformedResponse,
                format!("{provider}: missing choices[0]"),
                false,
            )
        })?;
    let message = choice.get("message").ok_or_else(|| {
        ModelError::new(
            ModelErrorKind::MalformedResponse,
            format!("{provider}: missing choices[0].message"),
            false,
        )
    })?;

    let content = message
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_string);
    let reasoning_content = message
        .get("reasoning_content")
        .or_else(|| message.get("reasoning"))
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut tool_calls = Vec::new();
    if let Some(arr) = message.get("tool_calls").and_then(Value::as_array) {
        for (idx, tc) in arr.iter().enumerate() {
            let id = tc
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("call_{idx}"));
            let name = tc
                .pointer("/function/name")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    ModelError::new(
                        ModelErrorKind::MalformedResponse,
                        format!("{provider}: tool_call missing function.name"),
                        false,
                    )
                })?
                .to_string();
            let args_raw = tc.pointer("/function/arguments");
            let arguments = match args_raw {
                Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                Some(v) if v.is_object() => v.clone(),
                _ => json!({}),
            };
            tool_calls.push(ModelToolCall { id, name, arguments });
        }
    }

    let usage = body.get("usage").map(|u| TokenUsage {
        prompt_tokens: u.get("prompt_tokens").and_then(Value::as_u64).unwrap_or(0),
        completion_tokens: u.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0),
        total_tokens: u.get("total_tokens").and_then(Value::as_u64).unwrap_or(0),
    });

    Ok(ModelResponse {
        content,
        reasoning_content,
        tool_calls,
        finish_reason: choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .map(str::to_string),
        usage,
        model: body.get("model").and_then(Value::as_str).map(str::to_string),
    })
}

fn parse_openai_responses_response(
    status: u16,
    body: &Value,
    provider: &str,
) -> Result<ModelResponse, ModelError> {
    if status != 200 {
        return Err(map_http_error(provider, status, body));
    }
    let mut text_parts = Vec::new();
    let mut tool_calls = Vec::new();
    if let Some(output) = body.get("output").and_then(Value::as_array) {
        for (idx, item) in output.iter().enumerate() {
            match item.get("type").and_then(Value::as_str) {
                Some("message") => {
                    if let Some(parts) = item.get("content").and_then(Value::as_array) {
                        for p in parts {
                            if let Some(t) = p.get("text").and_then(Value::as_str) {
                                text_parts.push(t.to_string());
                            }
                        }
                    }
                }
                Some("function_call") => {
                    if let Some(name) = item.get("name").and_then(Value::as_str) {
                        let id = item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("call_{idx}"));
                        let arguments = match item.get("arguments") {
                            Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                            Some(v) if v.is_object() => v.clone(),
                            _ => json!({}),
                        };
                        tool_calls.push(ModelToolCall {
                            id,
                            name: name.to_string(),
                            arguments,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let content = if text_parts.is_empty() {
        body.get("output_text").and_then(Value::as_str).map(str::to_string)
    } else {
        Some(text_parts.join("\n"))
    };
    let usage = body.get("usage").map(|u| TokenUsage {
        prompt_tokens: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
        completion_tokens: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        total_tokens: u.get("total_tokens").and_then(Value::as_u64).unwrap_or(0),
    });

    Ok(ModelResponse {
        content,
        reasoning_content: None,
        tool_calls,
        finish_reason: body.get("status").and_then(Value::as_str).map(str::to_string),
        usage,
        model: body.get("model").and_then(Value::as_str).map(str::to_string),
    })
}

fn parse_ollama_chat_response(status: u16, body: &Value) -> Result<ModelResponse, ModelError> {
    if status != 200 {
        return Err(map_http_error("ollama", status, body));
    }
    let message = body.get("message").ok_or_else(|| {
        ModelError::new(
            ModelErrorKind::MalformedResponse,
            "ollama: missing message object",
            false,
        )
    })?;
    let content = message
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_string);
    let reasoning_content = message
        .get("thinking")
        .and_then(Value::as_str)
        .map(str::to_string);

    let mut tool_calls = Vec::new();
    if let Some(arr) = message.get("tool_calls").and_then(Value::as_array) {
        for (idx, tc) in arr.iter().enumerate() {
            if let Some(name) = tc.pointer("/function/name").and_then(Value::as_str) {
                let arguments = tc
                    .pointer("/function/arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                tool_calls.push(ModelToolCall {
                    id: format!("ollama_call_{idx}"),
                    name: name.to_string(),
                    arguments,
                });
            }
        }
    }

    let prompt_tokens = body
        .get("prompt_eval_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let completion_tokens = body.get("eval_count").and_then(Value::as_u64).unwrap_or(0);
    let usage = (prompt_tokens > 0 || completion_tokens > 0).then_some(TokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens: prompt_tokens + completion_tokens,
    });

    Ok(ModelResponse {
        content,
        reasoning_content,
        tool_calls,
        finish_reason: body
            .get("done_reason")
            .and_then(Value::as_str)
            .map(str::to_string),
        usage,
        model: body.get("model").and_then(Value::as_str).map(str::to_string),
    })
}

#[allow(dead_code)]
fn _keep_thinking_mode_import(_: ThinkingMode) {}
