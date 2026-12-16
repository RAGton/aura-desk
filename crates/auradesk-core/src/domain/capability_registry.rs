//! Unified Capability Registry domain types (Issue #25).
//!
//! Provides the single source of truth for all tools reachable by AuraDesk,
//! spanning native Rust tools, MCP stdio/HTTP servers, skills (SKILL.md),
//! plugins, external APIs, terminal, browser, and memory engines.

#![allow(missing_docs)]

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Source category providing a capability.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilitySourceKind {
    /// Native Rust implementation inside crates/auradesk-core.
    Native,
    /// Model Context Protocol over stdio child process.
    McpStdio,
    /// Model Context Protocol over HTTP Server-Sent Events.
    McpHttp,
    /// Executable procedure or skill guideline (SKILL.md).
    Skill,
    /// External plugin or integration.
    Plugin,
    /// Memory engines (LightRAG knowledge graph or Hindsight recall).
    Memory,
    /// External REST or gRPC API.
    Api,
    /// Host terminal / shell execution.
    Terminal,
    /// Headless or desktop browser automation.
    Browser,
    /// Host desktop integration or accessibility surface.
    DesktopApp,
}

impl CapabilitySourceKind {
    /// Canonical string identifier for the source kind.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::McpStdio => "mcp_stdio",
            Self::McpHttp => "mcp_http",
            Self::Skill => "skill",
            Self::Plugin => "plugin",
            Self::Memory => "memory",
            Self::Api => "api",
            Self::Terminal => "terminal",
            Self::Browser => "browser",
            Self::DesktopApp => "desktop_app",
        }
    }
}

/// Detailed origin of a capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySource {
    /// Source kind.
    pub kind: CapabilitySourceKind,
    /// Identifier of the provider (e.g., `github`, `caveman`).
    pub identifier: String,
    /// Friendly display label.
    pub display_name: String,
    /// Optional command line or endpoint URI.
    pub uri: Option<String>,
}

/// Operational availability of a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityStatus {
    /// Ready for execution.
    Available,
    /// Disabled by user configuration or plugin status.
    Disabled,
    /// Operating with degraded capabilities or partial connectivity.
    Degraded,
    /// Failed health checks or crashed.
    Error,
}

/// Access and confirmation policy for a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityPermission {
    /// Read-only / safe actions executed automatically without friction.
    Auto,
    /// Requires user approval via Propose -> Approve cycle before mutation.
    RequireApproval,
    /// Can only create a proposal draft, never execute directly.
    ProposeOnly,
    /// Explicitly blocked by user or administrator policy.
    Blocked,
}

/// Approval policy requirements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalPolicy {
    /// Always allowed without interactive confirmation.
    AlwaysAllow,
    /// Structured proposal awaiting user review.
    ProposeApprove,
    /// Critical modal confirmation required.
    RequireExplicitConfirm,
}

/// Effective decision for running a tool, resolved by merging the persisted
/// operator policy (`agent_tool_policies`) with the capability's own
/// registration metadata.
///
/// The registry executor consults this before every call so a tool the
/// operator denied can never reach its handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecutionDecision {
    /// The tool may run without any human interaction.
    Allow,
    /// The tool must not run until a human approves that specific step.
    RequireApproval,
    /// The tool must not run at all.
    Deny,
}

/// Telemetry and usage metrics for a capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ToolUsageMetrics {
    /// Total times this tool was invoked.
    pub call_count: u64,
    /// Successful invocations.
    pub success_count: u64,
    /// Failed invocations.
    pub failure_count: u64,
    /// Cumulative execution time in milliseconds.
    pub total_latency_ms: u64,
    /// Average latency in milliseconds.
    pub avg_latency_ms: u64,
    /// ISO 8601 timestamp of last invocation.
    pub last_used_at: Option<String>,
    /// Last error string if any.
    pub last_error: Option<String>,
}

impl ToolUsageMetrics {
    /// Update usage metrics with the outcome of a new invocation.
    pub fn record_call(
        &mut self,
        success: bool,
        latency_ms: u64,
        error: Option<String>,
        now_iso: &str,
    ) {
        self.call_count += 1;
        if success {
            self.success_count += 1;
        } else {
            self.failure_count += 1;
            self.last_error = error;
        }
        self.total_latency_ms = self.total_latency_ms.saturating_add(latency_ms);
        self.avg_latency_ms = self.total_latency_ms / self.call_count.max(1);
        self.last_used_at = Some(now_iso.to_string());
    }
}

/// Unified capability definition spanning all sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedCapability {
    /// Unique identifier across workspace (e.g., `native:list_tasks`, `mcp:github:create_issue`).
    pub id: String,
    /// Invocation name exposed to the LLM (e.g., `list_tasks`).
    pub name: String,
    /// Human-readable description explaining purpose, arguments, and return value.
    pub description: String,
    /// Origin providing this capability.
    pub source: CapabilitySource,
    /// JSON Schema Draft 2020-12 describing the arguments object.
    pub input_schema: Value,
    /// Optional JSON Schema Draft 2020-12 describing the result.
    pub output_schema: Option<Value>,
    /// Current operational availability.
    pub status: CapabilityStatus,
    /// Security and execution permission level.
    pub permission: CapabilityPermission,
    /// Individual timeout in milliseconds. Defaults to 10_000 (10s).
    pub timeout_ms: u64,
    /// Approval policy.
    pub approval_policy: ApprovalPolicy,
    /// Usage telemetry.
    pub metrics: ToolUsageMetrics,
    /// Semantic search tags used by the Context Engine for tool pruning.
    pub tags: Vec<String>,
}

impl UnifiedCapability {
    /// Estimate the token cost of this tool's definition and schema when injected into a prompt.
    pub fn estimate_schema_tokens(&self) -> usize {
        let schema_len = self.input_schema.to_string().len();
        let desc_len = self.description.len();
        let name_len = self.name.len();
        // ~4 characters per token heuristic
        ((schema_len + desc_len + name_len) / 4).max(15)
    }
}

/// Result of executing a tool in an isolated context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecutionResult {
    /// Unique tool ID.
    pub tool_id: String,
    /// Tool function name.
    pub tool_name: String,
    /// Whether execution succeeded.
    pub success: bool,
    /// JSON output or error payload.
    pub output: Value,
    /// Error message if execution failed.
    pub error: Option<String>,
    /// Execution latency in milliseconds.
    pub latency_ms: u64,
}

/// Criteria for contextually selecting relevant tools (*Tool Pruning*).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolSelectionCriteria {
    /// Raw user intent or prompt for semantic and keyword matching.
    pub intent: String,
    /// Maximum number of tools to select. Default: 5.
    pub max_tools: usize,
    /// Maximum token budget reserved for tool schemas. Default: 1500.
    pub max_schema_tokens: usize,
    /// Tool IDs or names that MUST be included regardless of score.
    pub required_tools: Vec<String>,
    /// Optional restriction to specific source kinds.
    pub allowed_sources: Option<Vec<CapabilitySourceKind>>,
}

impl Default for ToolSelectionCriteria {
    fn default() -> Self {
        Self {
            intent: String::new(),
            max_tools: 5,
            max_schema_tokens: 1500,
            required_tools: Vec::new(),
            allowed_sources: None,
        }
    }
}

/// A selected capability paired with its relevance score for telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedCapability {
    /// The capability selected.
    pub capability: UnifiedCapability,
    /// Computed relevance score based on intent match.
    pub relevance_score: u32,
    /// Whether this capability was explicitly required by the caller.
    pub is_required: bool,
}

/// Compositional visibility profiles controlling which tool schemas are
/// exposed to the model (never grants runtime execution authorization).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolProfileKind {
    /// Read-only inspection tools only.
    ReadOnly,
    /// Minimal coding toolset (`read_file`, `write_file`, `edit_file`, `run_command`).
    Minimal,
    /// Filesystem read/write/edit/search tools without shell execution.
    FileTools,
    /// All non-destructive tools (no `run_command` or `process_terminate`).
    NonDestructive,
    /// Full coding agent toolset (default).
    FullCoding,
    /// Explicit allowlist or denylist configured by caller.
    Custom,
}

/// Visibility profile applied before sending tool declarations to the model.
///
/// `enabled_tools` and `disabled_tools` are mutually exclusive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolProfile {
    /// Base profile kind.
    pub kind: ToolProfileKind,
    /// Explicit allowlist of tool names (mutually exclusive with `disabled_tools`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_tools: Option<Vec<String>>,
    /// Explicit denylist of tool names (mutually exclusive with `enabled_tools`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled_tools: Option<Vec<String>>,
    /// Additional tool names requested by an active Skill (visibility only).
    #[serde(default)]
    pub skill_requested_tools: Vec<String>,
}

impl Default for ToolProfile {
    fn default() -> Self {
        Self {
            kind: ToolProfileKind::FullCoding,
            enabled_tools: None,
            disabled_tools: None,
            skill_requested_tools: Vec::new(),
        }
    }
}

impl ToolProfile {
    /// Create a named preset profile.
    pub fn preset(kind: ToolProfileKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// Validate that `enabled_tools` and `disabled_tools` are not both set.
    pub fn validate(&self) -> Result<(), String> {
        if self.enabled_tools.is_some() && self.disabled_tools.is_some() {
            return Err(
                "ToolProfile cannot specify both enabled_tools and disabled_tools".to_string(),
            );
        }
        Ok(())
    }
}

/// Result of resolving a [`ToolProfile`] against [`CapabilityRegistry`] and model capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCapabilities {
    /// Profile kind applied.
    pub profile_kind: ToolProfileKind,
    /// Capabilities visible to the model (still gated by Permission Manager at runtime).
    pub visible: Vec<UnifiedCapability>,
    /// Tool names excluded by profile, availability, or model capability.
    pub excluded_names: Vec<String>,
}
