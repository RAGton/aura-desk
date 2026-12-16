//! Application service for the P0 Coding Agent Tool Runtime.
//!
//! Separates capability discovery, Policy Engine authorization, runtime
//! execution, and structured result normalization while reusing
//! `CapabilityRegistry` as the single spine.

use std::sync::Arc;
use std::time::Instant;

use chrono::Utc;
use serde_json::{json, Value};

use crate::application::capability_registry::{
    decide_tool_execution, CapabilityRegistry, ToolPolicyService,
};
use crate::capabilities::validate_against_schema;
use crate::domain::capability_registry::{
    ApprovalPolicy, CapabilityPermission, CapabilitySource, CapabilitySourceKind, CapabilityStatus,
    ToolExecutionDecision, ToolUsageMetrics, UnifiedCapability,
};
use crate::domain::tool_runtime::{
    classify_tool_risk, resolve_effective_decision, ToolDefinition, ToolError,
    ToolExecutionContext, ToolExecutionMetadata, ToolInput, ToolResult, ToolRisk,
    ERR_APPROVAL_REQUIRED, ERR_INVALID_INPUT, ERR_NOT_FOUND, ERR_POLICY_DENIED,
};
use crate::infrastructure::db::Db;
use crate::infrastructure::tool_runtime::terminal::ProcessManager;
use crate::infrastructure::tool_runtime::{filesystem, git, terminal, verification};

/// Canonical names of all 16 P0 Coding Agent tools.
pub const P0_TOOL_NAMES: &[&str] = &[
    "read_file",
    "list_files",
    "search_text",
    "find_files",
    "write_file",
    "edit_file",
    "apply_patch",
    "run_command",
    "process_status",
    "process_terminate",
    "git_status",
    "git_diff",
    "git_log",
    "run_tests",
    "run_checks",
    "inspect_result",
];

fn schema_obj(properties: Value, required: &[&str]) -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false
    })
}

struct ToolDefSpec<'a> {
    name: &'a str,
    description: &'a str,
    category: &'a str,
    input_schema: Value,
    output_schema: Value,
    default_risk: ToolRisk,
    default_timeout_ms: u64,
    tags: &'a [&'a str],
}

fn def(spec: ToolDefSpec<'_>) -> ToolDefinition {
    ToolDefinition {
        name: spec.name.to_string(),
        description: spec.description.to_string(),
        category: spec.category.to_string(),
        input_schema: spec.input_schema,
        output_schema: spec.output_schema,
        default_risk: spec.default_risk,
        default_timeout_ms: spec.default_timeout_ms,
        tags: spec.tags.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// Return all 16 P0 tool definitions with validated JSON Schemas.
pub fn p0_tool_definitions() -> Vec<ToolDefinition> {
    let generic_out = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object"
    });

    vec![
        def(ToolDefSpec {
            name: "read_file",
            description: "Read a UTF-8 text file or a 1-based line range inside the authorized workspace. Returns content and sha256 digest.",
            category: "filesystem",
            input_schema: schema_obj(
                json!({
                    "path": { "type": "string" },
                    "start_line": { "type": "integer", "minimum": 1 },
                    "end_line": { "type": "integer", "minimum": 1 },
                    "max_bytes": { "type": "integer", "minimum": 1 }
                }),
                &["path"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["filesystem", "read", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "list_files",
            description: "List files and directories inside the authorized workspace with bounded depth/entries.",
            category: "filesystem",
            input_schema: schema_obj(
                json!({
                    "path": { "type": "string" },
                    "recursive": { "type": "boolean" },
                    "max_entries": { "type": "integer", "minimum": 1, "maximum": 2000 }
                }),
                &[],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["filesystem", "list", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "search_text",
            description: "Search literal text or regex across workspace files without reading binaries or huge files.",
            category: "filesystem",
            input_schema: schema_obj(
                json!({
                    "query": { "type": "string", "minLength": 1 },
                    "path": { "type": "string" },
                    "regex": { "type": "boolean" },
                    "max_matches": { "type": "integer", "minimum": 1, "maximum": 500 }
                }),
                &["query"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 10_000,
            tags: &["filesystem", "search", "grep", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "find_files",
            description: "Find workspace file paths matching a glob pattern (*, ?, **).",
            category: "filesystem",
            input_schema: schema_obj(
                json!({
                    "pattern": { "type": "string", "minLength": 1 },
                    "path": { "type": "string" },
                    "max_results": { "type": "integer", "minimum": 1, "maximum": 2000 }
                }),
                &["pattern"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["filesystem", "find", "glob", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "write_file",
            description: "Atomically write a file inside the workspace with optional expected_sha256 concurrency check or create_only guard.",
            category: "filesystem",
            input_schema: schema_obj(
                json!({
                    "path": { "type": "string" },
                    "content": { "type": "string" },
                    "expected_sha256": { "type": "string" },
                    "create_only": { "type": "boolean" }
                }),
                &["path", "content"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Medium,
            default_timeout_ms: 5_000,
            tags: &["filesystem", "write", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "edit_file",
            description: "Replace an exact block of text inside a workspace file after verifying current content and optional expected_sha256.",
            category: "filesystem",
            input_schema: schema_obj(
                json!({
                    "path": { "type": "string" },
                    "old_text": { "type": "string", "minLength": 1 },
                    "new_text": { "type": "string" },
                    "expected_sha256": { "type": "string" },
                    "replace_all": { "type": "boolean" }
                }),
                &["path", "old_text", "new_text"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Medium,
            default_timeout_ms: 5_000,
            tags: &["filesystem", "edit", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "apply_patch",
            description: "Apply a unified diff patch atomically to a workspace file, verifying every hunk context and deletion line.",
            category: "filesystem",
            input_schema: schema_obj(
                json!({
                    "path": { "type": "string" },
                    "patch": { "type": "string", "minLength": 1 },
                    "expected_sha256": { "type": "string" }
                }),
                &["path", "patch"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Medium,
            default_timeout_ms: 5_000,
            tags: &["filesystem", "patch", "diff", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "run_command",
            description: "Execute a command directly with explicit workspace cwd, timeout, bounded stdout/stderr, and Policy Engine approval checks.",
            category: "terminal",
            input_schema: schema_obj(
                json!({
                    "command": { "type": "string", "minLength": 1 },
                    "args": { "type": "array", "items": { "type": "string" } },
                    "cwd": { "type": "string" },
                    "timeout_ms": { "type": "integer", "minimum": 50, "maximum": 120000 },
                    "background": { "type": "boolean" }
                }),
                &["command", "cwd"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::High,
            default_timeout_ms: 15_000,
            tags: &["terminal", "command", "exec", "coding", "p0"],
        }),
        def(ToolDefSpec {
            name: "process_status",
            description: "Inspect status, exit code, and bounded stdout/stderr of a managed background process.",
            category: "terminal",
            input_schema: schema_obj(
                json!({
                    "process_id": { "type": "string", "minLength": 1 }
                }),
                &["process_id"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["terminal", "process", "status", "p0"],
        }),
        def(ToolDefSpec {
            name: "process_terminate",
            description: "Terminate and reap a managed background child process.",
            category: "terminal",
            input_schema: schema_obj(
                json!({
                    "process_id": { "type": "string", "minLength": 1 }
                }),
                &["process_id"],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::High,
            default_timeout_ms: 5_000,
            tags: &["terminal", "process", "kill", "p0"],
        }),
        def(ToolDefSpec {
            name: "git_status",
            description: "Inspect git working tree status (branch, staged, modified, untracked) read-only.",
            category: "git",
            input_schema: schema_obj(json!({}), &[]),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["git", "status", "read", "p0"],
        }),
        def(ToolDefSpec {
            name: "git_diff",
            description: "Inspect staged or unstaged git diff read-only with bounded output.",
            category: "git",
            input_schema: schema_obj(
                json!({
                    "staged": { "type": "boolean" },
                    "path": { "type": "string" },
                    "max_bytes": { "type": "integer", "minimum": 1 }
                }),
                &[],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["git", "diff", "read", "p0"],
        }),
        def(ToolDefSpec {
            name: "git_log",
            description: "Inspect recent git commits read-only.",
            category: "git",
            input_schema: schema_obj(
                json!({
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "path": { "type": "string" }
                }),
                &[],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["git", "log", "history", "p0"],
        }),
        def(ToolDefSpec {
            name: "run_tests",
            description: "Detect project test conventions (Cargo, pnpm/npm, pytest) and run tests.",
            category: "verification",
            input_schema: schema_obj(
                json!({
                    "target": { "type": "string" },
                    "cwd": { "type": "string" },
                    "timeout_ms": { "type": "integer", "minimum": 50, "maximum": 120000 }
                }),
                &[],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 60_000,
            tags: &["verification", "test", "cargo", "p0"],
        }),
        def(ToolDefSpec {
            name: "run_checks",
            description: "Detect project check/lint/typecheck conventions (cargo check/clippy/fmt, pnpm/npm typecheck/lint) and run them.",
            category: "verification",
            input_schema: schema_obj(
                json!({
                    "kind": { "type": "string", "enum": ["default", "clippy", "fmt", "lint", "typecheck"] },
                    "cwd": { "type": "string" },
                    "timeout_ms": { "type": "integer", "minimum": 50, "maximum": 120000 }
                }),
                &[],
            ),
            output_schema: generic_out.clone(),
            default_risk: ToolRisk::Low,
            default_timeout_ms: 60_000,
            tags: &["verification", "check", "lint", "p0"],
        }),
        def(ToolDefSpec {
            name: "inspect_result",
            description: "Analyze command or process output to extract pass/fail status, error lines, warning count, and summary.",
            category: "verification",
            input_schema: schema_obj(
                json!({
                    "process_id": { "type": "string" },
                    "stdout": { "type": "string" },
                    "stderr": { "type": "string" },
                    "exit_code": { "type": "integer" }
                }),
                &[],
            ),
            output_schema: generic_out,
            default_risk: ToolRisk::Low,
            default_timeout_ms: 5_000,
            tags: &["verification", "inspect", "diagnostics", "p0"],
        }),
    ]
}

/// Discovery phase: register all 16 P0 Coding Agent tools into the unified `CapabilityRegistry`.
pub fn register_p0_tools(registry: &mut CapabilityRegistry) {
    for def in p0_tool_definitions() {
        let source_kind = match def.category.as_str() {
            "terminal" => CapabilitySourceKind::Terminal,
            _ => CapabilitySourceKind::Native,
        };
        let (permission, approval_policy) = match def.default_risk {
            ToolRisk::Low | ToolRisk::Medium => {
                (CapabilityPermission::Auto, ApprovalPolicy::AlwaysAllow)
            }
            ToolRisk::High | ToolRisk::Critical => (
                CapabilityPermission::RequireApproval,
                ApprovalPolicy::RequireExplicitConfirm,
            ),
        };

        registry.register(UnifiedCapability {
            id: format!("p0:{}", def.name),
            name: def.name.clone(),
            description: def.description,
            source: CapabilitySource {
                kind: source_kind,
                identifier: format!("p0_{}", def.category),
                display_name: format!("AuraDesk P0 ({})", def.name),
                uri: None,
            },
            input_schema: def.input_schema,
            output_schema: Some(def.output_schema),
            status: CapabilityStatus::Available,
            permission,
            timeout_ms: def.default_timeout_ms,
            approval_policy,
            metrics: ToolUsageMetrics::default(),
            tags: def.tags,
        });
    }
}

/// Orchestrates P0 tool discovery, authorization, execution, and result normalization.
#[derive(Default, Clone)]
pub struct ToolRuntimeService {
    process_manager: Arc<ProcessManager>,
}

impl ToolRuntimeService {
    /// Create a new `ToolRuntimeService` with an isolated `ProcessManager`.
    pub fn new() -> Self {
        Self {
            process_manager: Arc::new(ProcessManager::new()),
        }
    }

    /// Terminate all active child processes managed by this runtime.
    pub fn terminate_all_processes(&self) -> usize {
        self.process_manager.terminate_all()
    }

    /// Authorization phase: validate schema, classify argument-aware risk, and evaluate Policy Engine.
    pub fn authorize(
        &self,
        registry: &CapabilityRegistry,
        db: Option<&Db>,
        input: &ToolInput,
        ctx: &ToolExecutionContext,
    ) -> Result<(ToolRisk, ToolExecutionDecision), ToolError> {
        let capability = registry.find(&input.tool_name).ok_or_else(|| {
            ToolError::new(
                ERR_NOT_FOUND,
                format!("Tool '{}' is not registered in CapabilityRegistry", input.tool_name),
                Some(json!({ "toolName": input.tool_name })),
                false,
            )
        })?;

        if capability.status != CapabilityStatus::Available {
            return Err(ToolError::new(
                ERR_POLICY_DENIED,
                format!("Tool '{}' is not available ({:?})", capability.name, capability.status),
                Some(json!({ "toolName": capability.name })),
                false,
            ));
        }

        if let Err(err) = validate_against_schema(&capability.input_schema, &input.args) {
            return Err(ToolError::new(
                ERR_INVALID_INPUT,
                format!("Schema validation failed for '{}': {err}", capability.name),
                Some(json!({ "toolName": capability.name })),
                true,
            ));
        }

        let risk = classify_tool_risk(&capability.name, &input.args);
        let policy = match db {
            Some(db_ref) => ToolPolicyService::new(db_ref)
                .load_policy(&capability.name)
                .map_err(|e| {
                    ToolError::new(
                        ERR_POLICY_DENIED,
                        format!("Failed to load tool policy: {e}"),
                        None,
                        false,
                    )
                })?,
            None => None,
        };

        let registry_decision = if policy.is_none() && capability.id == "p0:run_command" {
            // `run_command` risk is argument-dependent; defer to `classify_tool_risk`
            // unless an explicit operator policy exists in SQLite.
            ToolExecutionDecision::Allow
        } else {
            decide_tool_execution(policy.as_ref(), Some(capability))
        };
        let effective = resolve_effective_decision(risk, registry_decision, ctx.approved);
        Ok((risk, effective))
    }

    /// Execution + Normalization phase: run authorized P0 tool and return structured `ToolResult`.
    pub fn execute(
        &self,
        registry: &mut CapabilityRegistry,
        db: Option<&Db>,
        input: ToolInput,
        ctx: &ToolExecutionContext,
    ) -> ToolResult {
        let started = Instant::now();
        let started_at = Utc::now().to_rfc3339();

        let (risk, decision) = match self.authorize(registry, db, &input, ctx) {
            Ok(pair) => pair,
            Err(err) => {
                let meta = build_metadata(
                    &input.tool_name,
                    started,
                    classify_tool_risk(&input.tool_name, &input.args),
                    ToolExecutionDecision::Deny,
                    false,
                    None,
                    started_at,
                );
                return ToolResult::err(err, meta);
            }
        };

        match decision {
            ToolExecutionDecision::Deny => {
                let err = ToolError::new(
                    ERR_POLICY_DENIED,
                    format!("Execution of '{}' denied by Policy Engine", input.tool_name),
                    Some(json!({ "toolName": input.tool_name, "risk": risk })),
                    false,
                );
                let meta = build_metadata(
                    &input.tool_name,
                    started,
                    risk,
                    decision,
                    false,
                    None,
                    started_at,
                );
                return ToolResult::err(err, meta);
            }
            ToolExecutionDecision::RequireApproval => {
                let err = ToolError::new(
                    ERR_APPROVAL_REQUIRED,
                    format!(
                        "Execution of '{}' requires explicit operator approval (risk={:?})",
                        input.tool_name, risk
                    ),
                    Some(json!({ "toolName": input.tool_name, "risk": risk })),
                    true,
                );
                let meta = build_metadata(
                    &input.tool_name,
                    started,
                    risk,
                    decision,
                    false,
                    None,
                    started_at,
                );
                return ToolResult::err(err, meta);
            }
            ToolExecutionDecision::Allow => {}
        }

        let exec_outcome: Result<(Value, bool, Option<i32>), ToolError> =
            match input.tool_name.as_str() {
                "read_file" => filesystem::read_file(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "list_files" => filesystem::list_files(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "search_text" => filesystem::search_text(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "find_files" => filesystem::find_files(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "write_file" => filesystem::write_file(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "edit_file" => filesystem::edit_file(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "apply_patch" => filesystem::apply_patch(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "run_command" => terminal::run_command(&input.args, ctx, &self.process_manager),
                "process_status" => terminal::process_status(&input.args, ctx, &self.process_manager),
                "process_terminate" => terminal::process_terminate(&input.args, &self.process_manager),
                "git_status" => git::git_status(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "git_diff" => git::git_diff(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "git_log" => git::git_log(&input.args, ctx).map(|(v, t)| (v, t, None)),
                "run_tests" => verification::run_tests(&input.args, ctx, &self.process_manager),
                "run_checks" => verification::run_checks(&input.args, ctx, &self.process_manager),
                "inspect_result" => {
                    verification::inspect_result(&input.args, ctx, &self.process_manager)
                        .map(|(v, t)| (v, t, None))
                }
                _ => {
                    if let (Some(cap), Some(db_ref)) = (
                        crate::capabilities::find_capability(&input.tool_name),
                        db,
                    ) {
                        crate::capabilities::dispatch_capability(db_ref, cap.name, input.args.clone())
                            .map(|v| (v, false, None))
                            .map_err(|e| {
                                ToolError::new("CAPABILITY_ERROR", e.to_string(), None, false)
                            })
                    } else {
                        Err(ToolError::new(
                            ERR_NOT_FOUND,
                            format!("Tool '{}' is not available in ToolRuntime", input.tool_name),
                            None,
                            false,
                        ))
                    }
                }
            };

        let elapsed_ms = started.elapsed().as_millis() as u64;
        match exec_outcome {
            Ok((data, truncated, exit_code)) => {
                registry.record_execution(&input.tool_name, true, elapsed_ms, None);
                let meta = build_metadata(
                    &input.tool_name,
                    started,
                    risk,
                    decision,
                    truncated,
                    exit_code,
                    started_at,
                );
                ToolResult::ok(data, meta)
            }
            Err(err) => {
                registry.record_execution(
                    &input.tool_name,
                    false,
                    elapsed_ms,
                    Some(format!("{}: {}", err.code, err.message)),
                );
                let meta = build_metadata(
                    &input.tool_name,
                    started,
                    risk,
                    decision,
                    false,
                    None,
                    started_at,
                );
                ToolResult::err(err, meta)
            }
        }
    }
}

fn build_metadata(
    tool_name: &str,
    started: Instant,
    risk: ToolRisk,
    decision: ToolExecutionDecision,
    truncated: bool,
    exit_code: Option<i32>,
    started_at: String,
) -> ToolExecutionMetadata {
    ToolExecutionMetadata {
        tool_name: tool_name.to_string(),
        duration_ms: started.elapsed().as_millis() as u64,
        risk,
        decision,
        truncated,
        exit_code,
        started_at,
        finished_at: Utc::now().to_rfc3339(),
    }
}
