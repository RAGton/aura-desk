//! Provider-agnostic LLM contract for the AuraDesk Agent Engine.
//!
//! Pure domain types and trait definitions without HTTP, SDK, or Tauri coupling.

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::ai::{ReasoningEffort, ThinkingMode};

/// Conversational role in a model request or history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    /// System instructions establishing agent behavior.
    System,
    /// User task or input message.
    User,
    /// Model assistant turn (may include text, reasoning_content, and tool_calls).
    Assistant,
    /// Structured output of an executed tool associated with `tool_call_id`.
    Tool,
}

/// Structured tool invocation emitted by a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelToolCall {
    /// Provider-assigned identifier linking tool results back to this call.
    pub id: String,
    /// Registered tool name.
    pub name: String,
    /// Parsed JSON arguments object.
    pub arguments: Value,
}

/// Single message in a model conversation, preserving `reasoning_content` separately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMessage {
    /// Message role.
    pub role: ModelRole,
    /// Visible message content (never mixed with `reasoning_content`).
    pub content: Option<String>,
    /// Separate model thinking/reasoning block (required by MiniMax M3/M3.1).
    #[serde(default)]
    pub reasoning_content: Option<String>,
    /// Structured tool calls emitted on an assistant turn.
    #[serde(default)]
    pub tool_calls: Vec<ModelToolCall>,
    /// Call identifier when `role == ModelRole::Tool`.
    #[serde(default)]
    pub tool_call_id: Option<String>,
    /// Tool name when `role == ModelRole::Tool`.
    #[serde(default)]
    pub name: Option<String>,
}

impl ModelMessage {
    /// Construct a system prompt message.
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ModelRole::System,
            content: Some(content.into()),
            reasoning_content: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    /// Construct a user message.
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ModelRole::User,
            content: Some(content.into()),
            reasoning_content: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    /// Construct an assistant message keeping `reasoning_content` separate from `content`.
    pub fn assistant(
        content: Option<String>,
        reasoning_content: Option<String>,
        tool_calls: Vec<ModelToolCall>,
    ) -> Self {
        Self {
            role: ModelRole::Assistant,
            content,
            reasoning_content,
            tool_calls,
            tool_call_id: None,
            name: None,
        }
    }

    /// Construct a tool result message bound to `tool_call_id`.
    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: ModelRole::Tool,
            content: Some(content.into()),
            reasoning_content: None,
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }
}

/// Tool schema exposed to a `ModelProvider`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelToolSpec {
    /// Canonical tool name.
    pub name: String,
    /// Concise description of purpose and constraints.
    pub description: String,
    /// JSON Schema Draft 2020-12 parameter specification.
    pub parameters: Value,
}

/// Provider-independent generation request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRequest {
    /// Target model identifier (e.g. `MiniMax-M3.1-Flash`).
    pub model: String,
    /// Conversation history.
    pub messages: Vec<ModelMessage>,
    /// Available tools authorized for this run.
    #[serde(default)]
    pub tools: Vec<ModelToolSpec>,
    /// Optional completion token budget.
    pub max_tokens: Option<u32>,
    /// Optional sampling temperature (ignored by MiniMax M3/M3.1 adapter).
    pub temperature: Option<f32>,
    /// Optional reasoning effort for thinking-capable models.
    pub reasoning_effort: Option<ReasoningEffort>,
    /// Optional thinking mode for thinking-capable models.
    pub thinking: Option<ThinkingMode>,
}

/// Token accounting returned by a model provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    /// Input prompt tokens.
    pub prompt_tokens: u64,
    /// Generated output tokens (including reasoning tokens when billed).
    pub completion_tokens: u64,
    /// Total tokens reported by the provider.
    pub total_tokens: u64,
}

/// Normalized response from a `ModelProvider`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelResponse {
    /// Visible assistant text, if any.
    pub content: Option<String>,
    /// Separate reasoning block, if returned by the provider.
    pub reasoning_content: Option<String>,
    /// Structured tool calls requested by the model.
    #[serde(default)]
    pub tool_calls: Vec<ModelToolCall>,
    /// Provider finish reason (e.g. `stop`, `tool_calls`, `length`).
    pub finish_reason: Option<String>,
    /// Token usage telemetry when reported.
    pub usage: Option<TokenUsage>,
    /// Concrete model name reported by the provider.
    pub model: Option<String>,
}

/// Classification of failures returned by a `ModelProvider`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelErrorKind {
    /// Provider unreachable or returned 5xx.
    Unavailable,
    /// Rate limit / quota exceeded (HTTP 429).
    RateLimited,
    /// Authentication or authorization failure (HTTP 401/403).
    AuthFailed,
    /// Invalid request payload or unsupported parameters (HTTP 400/422).
    InvalidRequest,
    /// Provider returned unparseable or structurally invalid JSON.
    MalformedResponse,
    /// Request timed out waiting for provider.
    Timeout,
    /// Request was cancelled mid-flight via CancellationHandle.
    Cancelled,
    /// Unexpected internal adapter error.
    Internal,
}

/// Incremental chunk emitted during streaming model generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStreamChunk {
    /// Incremental assistant text delta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_delta: Option<String>,
    /// Incremental reasoning/thinking delta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_delta: Option<String>,
    /// True on the final terminal chunk of the turn.
    pub done: bool,
}

/// Event emitted to `auradesk://agent-stream` with run and iteration correlation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStreamEvent {
    /// Agent run identifier.
    pub run_id: String,
    /// Loop iteration number.
    pub iteration: u32,
    /// Monotonic chunk sequence within the iteration.
    pub sequence: u64,
    /// Incremental assistant text delta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_delta: Option<String>,
    /// Incremental reasoning/thinking delta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_delta: Option<String>,
    /// True on the final terminal chunk of the turn.
    pub done: bool,
}

/// Error returned by `ModelProvider::generate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelError {
    /// Structured error category.
    pub kind: ModelErrorKind,
    /// Diagnostic message.
    pub message: String,
    /// Whether retrying the request may succeed.
    pub retryable: bool,
}

impl ModelError {
    /// Construct a new `ModelError`.
    pub fn new(kind: ModelErrorKind, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            kind,
            message: message.into(),
            retryable,
        }
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)
    }
}

impl std::error::Error for ModelError {}

/// Synchronous provider contract consumed by `AgentLoop`.
pub trait ModelProvider {
    /// Execute a single completion turn against the underlying model backend.
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError>;

    /// Whether this provider supports incremental streaming for the configured model.
    fn supports_streaming(&self) -> bool {
        false
    }

    /// Execute a streaming completion turn, invoking `on_chunk` for each delta.
    /// Defaults to a single non-streaming `generate` call with synthetic delta emission.
    fn generate_streaming(
        &self,
        request: &ModelRequest,
        cancellation: Option<&crate::domain::agent_runtime::CancellationHandle>,
        on_chunk: &mut dyn FnMut(ModelStreamChunk),
    ) -> Result<ModelResponse, ModelError> {
        if cancellation.is_some_and(|c| c.is_cancelled()) {
            return Err(ModelError::new(
                ModelErrorKind::Cancelled,
                "Request cancelled before provider call",
                false,
            ));
        }
        let resp = self.generate(request)?;
        if let Some(ref reasoning) = resp.reasoning_content {
            if !reasoning.is_empty() {
                on_chunk(ModelStreamChunk {
                    content_delta: None,
                    reasoning_delta: Some(reasoning.clone()),
                    done: false,
                });
            }
        }
        if let Some(ref content) = resp.content {
            if !content.is_empty() {
                on_chunk(ModelStreamChunk {
                    content_delta: Some(content.clone()),
                    reasoning_delta: None,
                    done: false,
                });
            }
        }
        on_chunk(ModelStreamChunk {
            content_delta: None,
            reasoning_delta: None,
            done: true,
        });
        Ok(resp)
    }
}
