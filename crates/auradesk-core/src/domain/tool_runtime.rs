//! Domain contracts for the AuraDesk P0 Coding Agent Tool Runtime.
//!
//! Pure entities, value objects, risk classification, and structured result
//! types without any I/O.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::agent_runtime::CancellationHandle;
use crate::domain::capability_registry::ToolExecutionDecision;

/// Stable error code: invalid or schema-rejected input arguments.
pub const ERR_INVALID_INPUT: &str = "INVALID_INPUT";
/// Stable error code: path attempted to traverse outside the workspace.
pub const ERR_PATH_TRAVERSAL: &str = "PATH_TRAVERSAL";
/// Stable error code: symlink resolves outside the authorized workspace.
pub const ERR_SYMLINK_ESCAPE: &str = "SYMLINK_ESCAPE";
/// Stable error code: requested file, directory, or tool was not found.
pub const ERR_NOT_FOUND: &str = "NOT_FOUND";
/// Stable error code: file or payload exceeds configured byte limit.
pub const ERR_FILE_TOO_LARGE: &str = "FILE_TOO_LARGE";
/// Stable error code: target file changed concurrently or already exists.
pub const ERR_CONCURRENT_MODIFICATION: &str = "CONCURRENT_MODIFICATION";
/// Stable error code: expected source block or diff hunk did not match file.
pub const ERR_PATCH_CONTEXT_MISMATCH: &str = "PATCH_CONTEXT_MISMATCH";
/// Stable error code: command execution exceeded its deadline.
pub const ERR_COMMAND_TIMEOUT: &str = "COMMAND_TIMEOUT";
/// Stable error code: command execution was cancelled via CancellationHandle.
pub const ERR_COMMAND_CANCELLED: &str = "COMMAND_CANCELLED";
/// Stable error code: background process id was not found.
pub const ERR_PROCESS_NOT_FOUND: &str = "PROCESS_NOT_FOUND";
/// Stable error code: blocked by the Policy Engine.
pub const ERR_POLICY_DENIED: &str = "POLICY_DENIED";
/// Stable error code: requires explicit human approval before execution.
pub const ERR_APPROVAL_REQUIRED: &str = "APPROVAL_REQUIRED";
/// Stable error code: underlying execution failed.
pub const ERR_EXECUTION_FAILED: &str = "EXECUTION_FAILED";
/// Stable error code: project test or check convention could not be detected.
pub const ERR_UNSUPPORTED_PROJECT: &str = "UNSUPPORTED_PROJECT";

/// Risk classification assigned to a tool invocation based on tool and args.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolRisk {
    /// Read-only inspection and non-destructive queries.
    Low,
    /// Bounded mutations inside the authorized workspace.
    Medium,
    /// Process control, sensitive paths, or potentially destructive commands.
    High,
    /// Irreversible external actions, releases, or system-level changes.
    Critical,
}

/// Static definition and JSON Schema contract for a runtime tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    /// Canonical tool name exposed to the agent and CapabilityRegistry.
    pub name: String,
    /// Concise English description guiding LLM tool selection and usage.
    pub description: String,
    /// Logical category (`filesystem`, `terminal`, `git`, `verification`).
    pub category: String,
    /// JSON Schema Draft 2020-12 describing expected arguments.
    pub input_schema: Value,
    /// JSON Schema Draft 2020-12 describing structured output data.
    pub output_schema: Value,
    /// Baseline risk level when arguments do not escalate risk.
    pub default_risk: ToolRisk,
    /// Default execution timeout in milliseconds.
    pub default_timeout_ms: u64,
    /// Discovery and pruning tags.
    pub tags: Vec<String>,
}

/// Normalized input passed to the tool runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInput {
    /// Target tool name.
    pub tool_name: String,
    /// JSON object of arguments matching `input_schema`.
    pub args: Value,
}

impl ToolInput {
    /// Construct a new tool input payload.
    pub fn new(tool_name: impl Into<String>, args: Value) -> Self {
        Self {
            tool_name: tool_name.into(),
            args,
        }
    }
}

/// Structured, machine-readable error returned by a tool invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolError {
    /// Stable error code constant (e.g. `PATCH_CONTEXT_MISMATCH`).
    pub code: String,
    /// Human/model-readable diagnostic summary.
    pub message: String,
    /// Optional structured context (e.g. current content, partial stdout).
    pub details: Option<Value>,
    /// Whether the agent can recover by adjusting arguments or reading state.
    pub recoverable: bool,
}

impl ToolError {
    /// Create a structured `ToolError`.
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        details: Option<Value>,
        recoverable: bool,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details,
            recoverable,
        }
    }
}

/// Execution telemetry and policy metadata attached to every `ToolResult`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecutionMetadata {
    /// Executed tool name.
    pub tool_name: String,
    /// Elapsed execution duration in milliseconds.
    pub duration_ms: u64,
    /// Effective risk classification computed from tool name and arguments.
    pub risk: ToolRisk,
    /// Effective Policy Engine decision applied to this call.
    pub decision: ToolExecutionDecision,
    /// Whether any output stream or payload was truncated due to size limits.
    pub truncated: bool,
    /// Process exit code when applicable.
    pub exit_code: Option<i32>,
    /// RFC 3339 start timestamp.
    pub started_at: String,
    /// RFC 3339 finish timestamp.
    pub finished_at: String,
}

/// Unified structured envelope returned by every P0 tool call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    /// Whether the tool completed successfully.
    pub success: bool,
    /// Structured result payload on success.
    pub data: Option<Value>,
    /// Structured error payload on failure.
    pub error: Option<ToolError>,
    /// Execution and policy audit metadata.
    pub metadata: ToolExecutionMetadata,
}

impl ToolResult {
    /// Build a successful `ToolResult`.
    pub fn ok(data: Value, metadata: ToolExecutionMetadata) -> Self {
        Self {
            success: true,
            data: Some(data),
            error: None,
            metadata,
        }
    }

    /// Build a failed `ToolResult`.
    pub fn err(error: ToolError, metadata: ToolExecutionMetadata) -> Self {
        Self {
            success: false,
            data: None,
            error: Some(error),
            metadata,
        }
    }
}

/// Runtime bounds, workspace sandbox, and approval state for a tool call.
#[derive(Debug, Clone)]
pub struct ToolExecutionContext {
    /// Authorized workspace root directory.
    pub workspace_root: PathBuf,
    /// Optional parent agent run identifier.
    pub run_id: Option<String>,
    /// Optional plan step identifier.
    pub step_id: Option<String>,
    /// Optional cooperative cancellation token.
    pub cancellation: Option<CancellationHandle>,
    /// Maximum bytes allowed for single file reads (default: 256 KiB).
    pub max_read_bytes: usize,
    /// Maximum bytes allowed for single file writes (default: 512 KiB).
    pub max_write_bytes: usize,
    /// Maximum bytes captured per command output stream (default: 64 KiB).
    pub max_output_bytes: usize,
    /// Default command timeout in milliseconds (default: 15_000).
    pub default_timeout_ms: u64,
    /// Whether an explicit human approval has been granted for this call.
    pub approved: bool,
}

impl ToolExecutionContext {
    /// Create a default `ToolExecutionContext` anchored at `workspace_root`.
    pub fn new(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: workspace_root.into(),
            run_id: None,
            step_id: None,
            cancellation: None,
            max_read_bytes: 256 * 1024,
            max_write_bytes: 512 * 1024,
            max_output_bytes: 64 * 1024,
            default_timeout_ms: 15_000,
            approved: false,
        }
    }

    /// Mark this execution context as explicitly approved by a human operator.
    pub fn with_approved(mut self, approved: bool) -> Self {
        self.approved = approved;
        self
    }

    /// Attach a cooperative cancellation handle.
    pub fn with_cancellation(mut self, cancellation: CancellationHandle) -> Self {
        self.cancellation = Some(cancellation);
        self
    }
}

/// Classify risk considering both the tool name and its concrete arguments.
pub fn classify_tool_risk(tool_name: &str, args: &Value) -> ToolRisk {
    match tool_name {
        "read_file" | "list_files" | "search_text" | "find_files" | "git_status" | "git_diff"
        | "git_log" | "process_status" | "inspect_result" => ToolRisk::Low,
        "write_file" | "edit_file" | "apply_patch" => {
            let path = args
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_sensitive_write_path(&path) {
                ToolRisk::High
            } else {
                ToolRisk::Medium
            }
        }
        "process_terminate" => ToolRisk::High,
        "run_tests" | "run_checks" => {
            if let Some(custom) = args.get("command").and_then(|v| v.as_str()) {
                classify_command_risk(custom, &[])
            } else {
                ToolRisk::Low
            }
        }
        "run_command" => {
            let cmd = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
            let extra: Vec<String> = args
                .get("args")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            classify_command_risk(cmd, &extra)
        }
        _ => ToolRisk::High,
    }
}

fn is_sensitive_write_path(lower_path: &str) -> bool {
    let sensitive_markers = [
        ".env",
        ".git/",
        "/.git",
        "flake.nix",
        "flake.lock",
        "cargo.lock",
        "id_rsa",
        "id_ed25519",
        "credentials",
        "secret",
        "/etc/",
    ];
    sensitive_markers
        .iter()
        .any(|marker| lower_path.contains(marker))
}

fn classify_command_risk(command: &str, args: &[String]) -> ToolRisk {
    let base = std::path::Path::new(command.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(command.trim())
        .to_ascii_lowercase();

    let full = if args.is_empty() {
        command.trim().to_ascii_lowercase()
    } else {
        format!("{} {}", command.trim(), args.join(" ")).to_ascii_lowercase()
    };

    let critical_patterns = [
        "git push",
        "git reset --hard",
        "rm -rf /",
        "rm -fr /",
        "mkfs",
        "dd if=",
        "nixos-rebuild",
        "systemctl",
        "chmod -r 777",
        "cargo publish",
        "npm publish",
        "pnpm publish",
        "| sh",
        "| bash",
    ];
    if critical_patterns.iter().any(|p| full.contains(p)) {
        return ToolRisk::Critical;
    }

    let high_patterns = [
        "rm ",
        "sudo",
        "su ",
        "kill ",
        "pkill",
        "mv ",
        "chmod",
        "chown",
        "git checkout --",
        "git clean",
        "sh -c",
        "bash -c",
        "docker",
        "podman",
        "nix ",
    ];
    if matches!(
        base.as_str(),
        "rm" | "sudo"
            | "su"
            | "kill"
            | "pkill"
            | "mv"
            | "chmod"
            | "chown"
            | "sh"
            | "bash"
            | "zsh"
            | "dd"
            | "mkfs"
            | "systemctl"
            | "nixos-rebuild"
    ) || high_patterns.iter().any(|p| full.contains(p))
    {
        return ToolRisk::High;
    }

    if matches!(
        base.as_str(),
        "echo"
            | "pwd"
            | "ls"
            | "cat"
            | "head"
            | "tail"
            | "wc"
            | "which"
            | "uname"
            | "true"
            | "false"
            | "date"
            | "sleep"
            | "printf"
    ) {
        return ToolRisk::Low;
    }

    if matches!(
        base.as_str(),
        "cargo" | "pnpm" | "npm" | "pytest" | "python" | "python3" | "node" | "mkdir" | "touch"
            | "git"
    ) {
        return ToolRisk::Medium;
    }

    ToolRisk::High
}

/// Resolve effective execution decision combining argument-aware risk,
/// persisted registry policy, and explicit operator approval.
pub fn resolve_effective_decision(
    risk: ToolRisk,
    registry_decision: ToolExecutionDecision,
    approved: bool,
) -> ToolExecutionDecision {
    if registry_decision == ToolExecutionDecision::Deny {
        return ToolExecutionDecision::Deny;
    }
    if matches!(risk, ToolRisk::High | ToolRisk::Critical)
        || registry_decision == ToolExecutionDecision::RequireApproval
    {
        if approved {
            ToolExecutionDecision::Allow
        } else {
            ToolExecutionDecision::RequireApproval
        }
    } else {
        ToolExecutionDecision::Allow
    }
}
