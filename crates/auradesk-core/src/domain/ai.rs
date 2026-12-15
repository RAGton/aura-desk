//! Multi-provider AI domain types, presets, and Aura persona prompt builder.

#![allow(missing_docs)]

use crate::CoreError;
use serde::{Deserialize, Serialize};

/// Supported AI provider backends for Aura.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    Auto,
    OpenAi,
    Anthropic,
    Gemini,
    MiniMax,
    Ollama,
    OpenRouter,
    Groq,
    HermesCli,
    CodexCli,
    Custom,
    Offline,
}

impl AiProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::MiniMax => "minimax",
            Self::Ollama => "ollama",
            Self::OpenRouter => "openrouter",
            Self::Groq => "groq",
            Self::HermesCli => "hermes_cli",
            Self::CodexCli => "codex_cli",
            Self::Custom => "custom",
            Self::Offline => "offline",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "openai" | "codex" => Self::OpenAi,
            "anthropic" | "claude" => Self::Anthropic,
            "gemini" | "google" => Self::Gemini,
            "minimax" => Self::MiniMax,
            "ollama" => Self::Ollama,
            "openrouter" => Self::OpenRouter,
            "groq" => Self::Groq,
            "hermes" | "hermes_cli" => Self::HermesCli,
            "codex_cli" => Self::CodexCli,
            "custom" => Self::Custom,
            "offline" => Self::Offline,
            _ => Self::Auto,
        }
    }

    /// Default OpenAI-compatible base URL for HTTP providers.
    pub fn default_base_url(&self) -> Option<&'static str> {
        match self {
            Self::OpenAi => Some("https://api.openai.com/v1"),
            Self::Anthropic => Some("https://api.anthropic.com/v1"),
            Self::Gemini => Some("https://generativelanguage.googleapis.com/v1beta/openai"),
            Self::MiniMax => Some("https://api.minimax.io/v1"),
            Self::Ollama => Some("http://127.0.0.1:11434/v1"),
            Self::OpenRouter => Some("https://openrouter.ai/api/v1"),
            Self::Groq => Some("https://api.groq.com/openai/v1"),
            _ => None,
        }
    }

    /// Default model identifier for HTTP providers when `ai.model` is empty.
    pub fn default_model(&self) -> Option<&'static str> {
        match self {
            Self::OpenAi => Some("gpt-4.1-mini"),
            Self::Anthropic => Some("claude-sonnet-4-5"),
            Self::Gemini => Some("gemini-2.5-flash"),
            Self::MiniMax => Some("MiniMax-M3.1-Flash"),
            Self::Ollama => Some("llama3.2"),
            Self::OpenRouter => Some("openai/gpt-4.1-mini"),
            Self::Groq => Some("llama-3.3-70b-versatile"),
            _ => None,
        }
    }

    /// Whether this provider uses an HTTP OpenAI-compatible `/chat/completions` endpoint.
    pub fn is_http_openai_compatible(&self) -> bool {
        matches!(
            self,
            Self::OpenAi
                | Self::Anthropic
                | Self::Gemini
                | Self::MiniMax
                | Self::Ollama
                | Self::OpenRouter
                | Self::Groq
                | Self::Custom
        )
    }

    /// Environment variable name checked as fallback when `ai.api_key` setting is blank.
    pub fn env_api_key_name(&self) -> Option<&'static str> {
        match self {
            Self::OpenAi => Some("OPENAI_API_KEY"),
            Self::Anthropic => Some("ANTHROPIC_API_KEY"),
            Self::Gemini => Some("GEMINI_API_KEY"),
            Self::MiniMax => Some("MINIMAX_API_KEY"),
            Self::OpenRouter => Some("OPENROUTER_API_KEY"),
            Self::Groq => Some("GROQ_API_KEY"),
            Self::Custom => Some("AURA_API_KEY"),
            _ => None,
        }
    }
}

/// Reasoning effort accepted by thinking-capable models.
///
/// MiniMax M3.1-Flash accepts `low`, `medium`, `high`, `xhigh` and `max`;
/// the vendor default is `max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningEffort {
    Low,
    Medium,
    High,
    XHigh,
    Max,
}

impl ReasoningEffort {
    /// Wire value sent to the provider.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::XHigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// Parse a configured value. Unknown values fall back to `max`.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "low" => Self::Low,
            "medium" => Self::Medium,
            "high" => Self::High,
            "xhigh" | "extra_high" => Self::XHigh,
            "max" => Self::Max,
            _ => return None,
        })
    }
}

/// Thinking mode for models with an explicit `thinking` block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThinkingMode {
    /// Let the model decide how much to think (MiniMax M3.1 `adaptive`).
    Adaptive,
    /// Turn the thinking block off. MiniMax M3.1-Flash rejects this with
    /// HTTP 400 because it always reasons.
    Disabled,
}

impl ThinkingMode {
    /// Wire value sent to the provider (`thinking.type`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Adaptive => "adaptive",
            Self::Disabled => "disabled",
        }
    }

    /// Parse a configured value. Unknown values fall back to `adaptive`.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "adaptive" | "auto" | "enabled" => Self::Adaptive,
            "disabled" | "off" | "none" => Self::Disabled,
            _ => return None,
        })
    }
}

/// Persisted chat message stored in `chat_messages`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    /// The model's reasoning block, kept apart from the answer.
    ///
    /// MiniMax M3.1 / M3 return the thinking on the `reasoning_content` field
    /// of the OpenAI-compatible response, and the vendor requires the whole
    /// assistant message -- including that field -- to be sent back on the
    /// next request so the chain of thought and the prompt cache stay valid.
    #[serde(default)]
    pub reasoning_content: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub area_id: Option<String>,
    pub created_at: String,
}

/// Input for appending a chat message.
#[derive(Debug, Clone)]
pub struct NewChatMessage {
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub reasoning_content: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub area_id: Option<String>,
}

/// Authoritative persisted memory/execution binding category for a `chat_session`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionScopeKind {
    #[default]
    Global,
    Project,
    Bot,
}

impl SessionScopeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Project => "project",
            Self::Bot => "bot",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "global" => Ok(Self::Global),
            "project" => Ok(Self::Project),
            "bot" => Ok(Self::Bot),
            other => Err(CoreError::validation(
                "scope_kind",
                format!("unsupported chat_session scope_kind: {other}"),
            )),
        }
    }
}

/// Persistent session binding specifying whether a session belongs to global,
/// a specific project, or a specific persisted agent bot.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBinding {
    pub scope_kind: SessionScopeKind,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub allow_global_read: bool,
}

impl SessionBinding {
    pub fn global() -> Self {
        Self {
            scope_kind: SessionScopeKind::Global,
            project_id: None,
            bot_id: None,
            allow_global_read: false,
        }
    }

    pub fn project(project_id: impl Into<String>, allow_global_read: bool) -> Self {
        Self {
            scope_kind: SessionScopeKind::Project,
            project_id: Some(project_id.into()),
            bot_id: None,
            allow_global_read,
        }
    }

    pub fn bot(
        bot_ref: impl Into<String>,
        allow_global_read: bool,
        shared_project_id: Option<String>,
    ) -> Self {
        Self {
            scope_kind: SessionScopeKind::Bot,
            project_id: shared_project_id,
            bot_id: Some(bot_ref.into()),
            allow_global_read,
        }
    }
}

/// Persistent conversation session with Context Engine telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSession {
    pub id: String,
    pub title: String,
    pub status: String,
    pub semantic_summary: String,
    pub context_state: String,
    pub compression_state: String,
    pub compression_count: i64,
    pub estimated_tokens: i64,
    pub token_budget: i64,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub associated_memories: Vec<String>,
    pub tools_used: Vec<String>,
    pub message_count: i64,
    pub last_message_preview: Option<String>,
    #[serde(default)]
    pub scope_kind: SessionScopeKind,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub bot_id: Option<String>,
    #[serde(default)]
    pub allow_global_read: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_activity_at: String,
}

/// Static prefix of Aura's system prompt.
///
/// Everything here is byte-identical across turns for a given locale and
/// custom persona. That matters for prompt caching: the provider caches the
/// `System → Tools → Messages` prefix, so a head that never changes means the
/// cached tokens are reused instead of being billed again on every turn.
///
/// The dynamic part of the context (workspace snapshot, retrieved memories,
/// RAG hits, compressed summary) must **not** be concatenated here — it goes
/// to [`build_aura_dynamic_context`] and is injected in the last user
/// message, so the cached prefix stays intact.
pub fn build_aura_static_system_prompt(locale: &str, custom_prompt: Option<&str>) -> String {
    let is_en = locale.trim().to_ascii_lowercase().starts_with("en");
    let mut prompt = if is_en {
        String::from(
            "You are Aura, the user's personal AI assistant inside AuraDesk. \
             Be conversational, direct, practical, and honest—offer constructive opinions and \
             proactive tips when you notice a better approach, especially in software engineering, \
             cybersecurity, studies, and daily productivity. Keep answers concise and actionable.",
        )
    } else {
        String::from(
            "Você é a Aura, assistente pessoal de IA do usuário dentro do AuraDesk. \
             Seja conversacional, direta, prática e sincera — dê opiniões construtivas e dicas \
             proativas quando enxergar uma abordagem melhor, especialmente em programação, \
             cibersegurança, estudos e produtividade diária. Mantenha respostas objetivas e úteis.",
        )
    };

    if let Some(extra) = custom_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        prompt.push_str("\n\n");
        prompt.push_str(extra);
    }

    prompt
}

/// Dynamic context block injected at the end of the current user message.
///
/// Keeping it out of the system prompt preserves the cached prefix; keeping it
/// in the last message keeps the model looking at fresh ground truth when it
/// answers, instead of stale context buried at the top of the prompt.
pub fn build_aura_dynamic_context(live_context: &str) -> String {
    let trimmed = live_context.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    format!("\n\n[contexto_atual]\n{trimmed}")
}

/// Build the system prompt for Aura grounded in live workspace state and optional user persona.
///
/// Legacy helper that still joins the static prefix and the dynamic context.
/// New request builders use [`build_aura_static_system_prompt`] plus
/// [`build_aura_dynamic_context`] so the cached prefix never changes.
pub fn build_aura_system_prompt(
    locale: &str,
    live_context: &str,
    custom_prompt: Option<&str>,
) -> String {
    let mut prompt = build_aura_static_system_prompt(locale, custom_prompt);
    let dynamic = build_aura_dynamic_context(live_context);
    if !dynamic.is_empty() {
        prompt.push_str(&dynamic);
    }
    prompt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_provider_aliases_and_resolves_presets() {
        assert_eq!(AiProviderKind::from_str("codex"), AiProviderKind::OpenAi);
        assert_eq!(AiProviderKind::from_str("MiniMax"), AiProviderKind::MiniMax);
        assert_eq!(
            AiProviderKind::MiniMax.default_base_url(),
            Some("https://api.minimax.io/v1")
        );
        assert_eq!(
            AiProviderKind::Ollama.default_base_url(),
            Some("http://127.0.0.1:11434/v1")
        );
        assert!(AiProviderKind::OpenAi.is_http_openai_compatible());
        assert!(!AiProviderKind::HermesCli.is_http_openai_compatible());
    }

    #[test]
    fn builds_localized_aura_system_prompt_with_live_context() {
        let pt = build_aura_system_prompt("pt-BR", "ctx_pt", Some("persona_rust"));
        assert!(pt.contains("Aura"));
        assert!(pt.contains("ctx_pt"));
        assert!(pt.contains("persona_rust"));

        let en = build_aura_system_prompt("en", "ctx_en", None);
        assert!(en.contains("Aura"));
        assert!(en.contains("ctx_en"));
        assert_ne!(pt, en);
    }

    #[test]
    fn static_system_prompt_never_carries_the_dynamic_context() {
        let first = build_aura_static_system_prompt("pt-BR", Some("persona_rust"));
        let second = build_aura_static_system_prompt("pt-BR", Some("persona_rust"));

        // The cached prefix has to be byte-identical between turns, so the
        // static builder cannot depend on anything that changes per turn.
        assert_eq!(first, second);
        assert!(first.contains("persona_rust"));
        assert!(!first.contains("contexto_atual"));
    }

    #[test]
    fn dynamic_context_is_separate_from_the_static_prefix() {
        let static_prompt = build_aura_static_system_prompt("pt-BR", None);
        let dynamic = build_aura_dynamic_context("tarefa: revisar contrato");

        assert!(dynamic.contains("tarefa: revisar contrato"));
        assert!(!static_prompt.contains("tarefa: revisar contrato"));
        assert!(build_aura_dynamic_context("   ").is_empty());
    }

    #[test]
    fn parses_reasoning_effort_and_thinking_mode() {
        assert_eq!(
            ReasoningEffort::from_str("xhigh"),
            Some(ReasoningEffort::XHigh)
        );
        assert_eq!(ReasoningEffort::from_str("MAX"), Some(ReasoningEffort::Max));
        assert_eq!(ReasoningEffort::from_str("nope"), None);
        assert_eq!(ReasoningEffort::High.as_str(), "high");

        assert_eq!(
            ThinkingMode::from_str("adaptive"),
            Some(ThinkingMode::Adaptive)
        );
        assert_eq!(ThinkingMode::from_str("off"), Some(ThinkingMode::Disabled));
        assert_eq!(ThinkingMode::from_str("nope"), None);
        assert_eq!(ThinkingMode::Adaptive.as_str(), "adaptive");
    }
}
