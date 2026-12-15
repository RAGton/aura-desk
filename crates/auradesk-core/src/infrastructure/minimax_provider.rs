//! MiniMax M3/M3.1 OpenAI-compatible wire adapter implementing `ModelProvider`.
//!
//! Enforces the MiniMax M3/M3.1 request recipe (`docs/minimax-m3-recipe.md`):
//! - omits `temperature` on M3/M3.1 models;
//! - sends `max_completion_tokens` on M3/M3.1;
//! - sets `reasoning_effort` and `thinking` (`disabled` falls back to `adaptive`);
//! - preserves `reasoning_content` separately from visible `content` across turns.

use serde_json::{json, Value};

use crate::domain::ai::ThinkingMode;
use crate::domain::model_provider::{
    ModelError, ModelErrorKind, ModelMessage, ModelProvider, ModelRequest, ModelResponse,
    ModelRole, ModelToolCall, TokenUsage,
};

/// Transport abstraction decoupling wire serialization from HTTP client crates.
pub trait MiniMaxTransport {
    /// Send a POST request to `{base_url}/chat/completions` and return `(http_status, json_body)`.
    fn post_chat_completions(
        &self,
        url: &str,
        api_key: &str,
        body: &Value,
    ) -> Result<(u16, Value), ModelError>;
}

/// Configuration for `MiniMaxModelProvider`.
#[derive(Debug, Clone)]
pub struct MiniMaxConfig {
    /// Base URL without trailing slash (default: `https://api.minimax.io/v1`).
    pub base_url: String,
    /// Bearer API key.
    pub api_key: String,
    /// Default model when `ModelRequest::model` is empty.
    pub default_model: String,
}

impl MiniMaxConfig {
    /// Create a MiniMax configuration targeting the official endpoint.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            base_url: "https://api.minimax.io/v1".to_string(),
            api_key: api_key.into(),
            default_model: "MiniMax-M3.1-Flash".to_string(),
        }
    }
}

/// `ModelProvider` adapter backed by MiniMax's `/chat/completions` protocol.
pub struct MiniMaxModelProvider<T: MiniMaxTransport> {
    config: MiniMaxConfig,
    transport: T,
}

impl<T: MiniMaxTransport> MiniMaxModelProvider<T> {
    /// Construct a new `MiniMaxModelProvider` with the supplied config and transport.
    pub fn new(config: MiniMaxConfig, transport: T) -> Self {
        Self { config, transport }
    }
}

impl<T: MiniMaxTransport> ModelProvider for MiniMaxModelProvider<T> {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        if self.config.api_key.trim().is_empty() {
            return Err(ModelError::new(
                ModelErrorKind::AuthFailed,
                "MiniMax API key is missing",
                false,
            ));
        }

        let effective_model = if request.model.trim().is_empty() {
            self.config.default_model.clone()
        } else {
            request.model.clone()
        };

        let mut normalized_req = request.clone();
        normalized_req.model = effective_model;
        let body = build_minimax_request_body(&normalized_req);

        let url = format!(
            "{}/chat/completions",
            self.config.base_url.trim_end_matches('/')
        );
        let (status, raw_body) =
            self.transport
                .post_chat_completions(&url, &self.config.api_key, &body)?;
        parse_minimax_response(status, &raw_body)
    }
}

/// Serialize a `ModelRequest` into a MiniMax M3/M3.1 `/chat/completions` JSON body.
pub fn build_minimax_request_body(request: &ModelRequest) -> Value {
    let lower_model = request.model.to_ascii_lowercase();
    let is_m3 = lower_model.contains("m3");
    let is_m31 = lower_model.contains("m3.1");

    let messages: Vec<Value> = request.messages.iter().map(serialize_message).collect();

    let mut body = json!({
        "model": request.model,
        "messages": messages,
    });

    if !is_m3 {
        if let Some(temp) = request.temperature {
            body["temperature"] = json!(temp);
        }
    }

    if let Some(max_tokens) = request.max_tokens {
        if is_m3 {
            body["max_completion_tokens"] = json!(max_tokens);
        } else {
            body["max_tokens"] = json!(max_tokens);
        }
    }

    if is_m31 {
        if let Some(effort) = request.reasoning_effort {
            body["reasoning_effort"] = json!(effort.as_str());
        }
        if let Some(thinking) = request.thinking {
            let effective = match thinking {
                // M3.1-Flash rejects `disabled` with HTTP 400.
                ThinkingMode::Disabled => ThinkingMode::Adaptive,
                other => other,
            };
            body["thinking"] = json!({ "type": effective.as_str() });
        }
    }

    if !request.tools.is_empty() {
        let tools: Vec<Value> = request
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    }
                })
            })
            .collect();
        body["tools"] = Value::Array(tools);
    }

    body
}

fn serialize_message(msg: &ModelMessage) -> Value {
    let role_str = match msg.role {
        ModelRole::System => "system",
        ModelRole::User => "user",
        ModelRole::Assistant => "assistant",
        ModelRole::Tool => "tool",
    };

    let mut entry = json!({
        "role": role_str,
        "content": msg.content.as_deref().unwrap_or("")
    });

    if msg.role == ModelRole::Assistant {
        if let Some(ref reasoning) = msg.reasoning_content {
            if !reasoning.is_empty() {
                entry["reasoning_content"] = json!(reasoning);
            }
        }
        if !msg.tool_calls.is_empty() {
            let calls: Vec<Value> = msg
                .tool_calls
                .iter()
                .map(|c| {
                    let args_str = serde_json::to_string(&c.arguments)
                        .unwrap_or_else(|_| "{}".to_string());
                    json!({
                        "id": c.id,
                        "type": "function",
                        "function": {
                            "name": c.name,
                            "arguments": args_str
                        }
                    })
                })
                .collect();
            entry["tool_calls"] = Value::Array(calls);
        }
    }

    if msg.role == ModelRole::Tool {
        if let Some(ref call_id) = msg.tool_call_id {
            entry["tool_call_id"] = json!(call_id);
        }
        if let Some(ref name) = msg.name {
            entry["name"] = json!(name);
        }
    }

    entry
}

/// Parse an HTTP response `(status, json)` from MiniMax into a normalized `ModelResponse`.
pub fn parse_minimax_response(status: u16, body: &Value) -> Result<ModelResponse, ModelError> {
    if status != 200 {
        let api_msg = body
            .pointer("/error/message")
            .and_then(|v| v.as_str())
            .or_else(|| body.pointer("/base_resp/status_msg").and_then(|v| v.as_str()))
            .unwrap_or("MiniMax HTTP error")
            .to_string();
        return Err(match status {
            401 | 403 => ModelError::new(ModelErrorKind::AuthFailed, api_msg, false),
            429 => ModelError::new(ModelErrorKind::RateLimited, api_msg, true),
            400 | 422 => ModelError::new(ModelErrorKind::InvalidRequest, api_msg, false),
            500..=599 => ModelError::new(ModelErrorKind::Unavailable, api_msg, true),
            _ => ModelError::new(ModelErrorKind::Internal, api_msg, false),
        });
    }

    let message = body.pointer("/choices/0/message").ok_or_else(|| {
        ModelError::new(
            ModelErrorKind::MalformedResponse,
            "Missing choices[0].message in MiniMax response",
            false,
        )
    })?;

    let content = message
        .get("content")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty());

    let reasoning_content = message
        .get("reasoning_content")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .filter(|s| !s.is_empty());

    let mut tool_calls = Vec::new();
    if let Some(raw_calls) = message.get("tool_calls").and_then(|v| v.as_array()) {
        for (idx, raw_call) in raw_calls.iter().enumerate() {
            let id = raw_call
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("call_{idx}"));

            let func = raw_call.get("function").ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::MalformedResponse,
                    format!("Missing function object in tool_calls[{idx}]"),
                    false,
                )
            })?;

            let name = func
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    ModelError::new(
                        ModelErrorKind::MalformedResponse,
                        format!("Missing function.name in tool_calls[{idx}]"),
                        false,
                    )
                })?
                .to_string();

            let arguments = match func.get("arguments") {
                Some(Value::String(s)) => {
                    let trimmed = s.trim();
                    if trimmed.is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str::<Value>(trimmed).map_err(|e| {
                            ModelError::new(
                                ModelErrorKind::MalformedResponse,
                                format!("Malformed JSON in tool_calls[{idx}].function.arguments: {e}"),
                                false,
                            )
                        })?
                    }
                }
                Some(v @ Value::Object(_)) => v.clone(),
                None => json!({}),
                Some(_) => {
                    return Err(ModelError::new(
                        ModelErrorKind::MalformedResponse,
                        format!("Invalid arguments type in tool_calls[{idx}]"),
                        false,
                    ))
                }
            };

            tool_calls.push(ModelToolCall {
                id,
                name,
                arguments,
            });
        }
    }

    let finish_reason = body
        .pointer("/choices/0/finish_reason")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let usage = body.get("usage").and_then(|u| {
        Some(TokenUsage {
            prompt_tokens: u.get("prompt_tokens")?.as_u64()?,
            completion_tokens: u.get("completion_tokens")?.as_u64()?,
            total_tokens: u.get("total_tokens")?.as_u64()?,
        })
    });

    let model = body
        .get("model")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Ok(ModelResponse {
        content,
        reasoning_content,
        tool_calls,
        finish_reason,
        usage,
        model,
    })
}
