//! Read-only Git inspection tools for the P0 Coding Agent.

use std::process::Command;

use serde_json::{json, Value};

use crate::domain::tool_runtime::{
    ToolError, ToolExecutionContext, ERR_EXECUTION_FAILED, ERR_INVALID_INPUT,
};
use crate::infrastructure::tool_runtime::{
    canonical_workspace, relative_display, resolve_workspace_path, truncate_utf8,
};

fn run_git_readonly(
    ctx: &ToolExecutionContext,
    git_args: &[&str],
) -> Result<(std::process::Output, String), ToolError> {
    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let output = Command::new("git")
        .arg("--no-optional-locks")
        .args(git_args)
        .current_dir(&canonical_root)
        .output()
        .map_err(|e| {
            ToolError::new(
                ERR_EXECUTION_FAILED,
                format!("Failed to execute git: {e}"),
                None,
                true,
            )
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("git command failed: {stderr}"),
            Some(json!({
                "exitCode": output.status.code(),
                "stderr": stderr
            })),
            true,
        ));
    }

    Ok((
        output,
        canonical_root.to_string_lossy().into_owned(),
    ))
}

/// Inspect repository status (`git status --porcelain=v1 -b`) without mutating anything.
pub fn git_status(_args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let (output, _) = run_git_readonly(ctx, &["status", "--porcelain=v1", "-b"])?;
    let stdout = String::from_utf8_lossy(&output.stdout);

    let mut branch: Option<String> = None;
    let mut staged = Vec::new();
    let mut modified = Vec::new();
    let mut untracked = Vec::new();

    for line in stdout.lines() {
        if let Some(header) = line.strip_prefix("## ") {
            branch = Some(header.to_string());
            continue;
        }
        if line.len() < 3 {
            continue;
        }
        let bytes = line.as_bytes();
        let index_status = bytes[0] as char;
        let worktree_status = bytes[1] as char;
        let path = line[3..].trim().to_string();

        if index_status == '?' && worktree_status == '?' {
            untracked.push(path);
            continue;
        }
        if index_status != ' ' {
            staged.push(json!({ "status": index_status.to_string(), "path": path }));
        }
        if worktree_status != ' ' {
            modified.push(json!({ "status": worktree_status.to_string(), "path": path }));
        }
    }

    let clean = staged.is_empty() && modified.is_empty() && untracked.is_empty();
    Ok((
        json!({
            "branch": branch,
            "clean": clean,
            "staged": staged,
            "modified": modified,
            "untracked": untracked
        }),
        false,
    ))
}

/// Inspect unstaged or staged diff without modifying files.
pub fn git_diff(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let staged = args
        .get("staged")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let max_bytes = args
        .get("max_bytes")
        .and_then(|v| v.as_u64())
        .map(|v| (v as usize).min(ctx.max_output_bytes))
        .unwrap_or(ctx.max_output_bytes);

    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let rel_filter = match args.get("path").and_then(|v| v.as_str()) {
        Some(p) if !p.trim().is_empty() => {
            let resolved = resolve_workspace_path(&ctx.workspace_root, p)?;
            Some(relative_display(&canonical_root, &resolved))
        }
        _ => None,
    };

    let mut cmd_args: Vec<&str> = vec!["diff", "--no-color"];
    if staged {
        cmd_args.push("--cached");
    }
    if let Some(ref p) = rel_filter {
        cmd_args.push("--");
        cmd_args.push(p.as_str());
    }

    let (output, _) = run_git_readonly(ctx, &cmd_args)?;
    let (diff, truncated) = truncate_utf8(&output.stdout, max_bytes);

    Ok((
        json!({
            "staged": staged,
            "path": rel_filter,
            "diff": diff,
            "truncated": truncated
        }),
        truncated,
    ))
}

/// Inspect recent commit history (`git log`).
pub fn git_log(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(10)
        .clamp(1, 100);
    let limit_str = limit.to_string();

    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let rel_filter = match args.get("path").and_then(|v| v.as_str()) {
        Some(p) if !p.trim().is_empty() => {
            let resolved = resolve_workspace_path(&ctx.workspace_root, p)?;
            Some(relative_display(&canonical_root, &resolved))
        }
        _ => None,
    };

    let mut cmd_args = vec![
        "log",
        "-n",
        limit_str.as_str(),
        "--format=%H\x1f%an\x1f%aI\x1f%s",
    ];
    if let Some(ref p) = rel_filter {
        cmd_args.push("--");
        cmd_args.push(p.as_str());
    }

    let output = Command::new("git")
        .arg("--no-optional-locks")
        .args(&cmd_args)
        .current_dir(&canonical_root)
        .output()
        .map_err(|e| {
            ToolError::new(
                ERR_EXECUTION_FAILED,
                format!("Failed to run git log: {e}"),
                None,
                true,
            )
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        // Empty repo with no commits yet is a valid empty log, not a crash.
        if stderr.contains("does not have any commits yet") {
            return Ok((json!({ "commits": [] }), false));
        }
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            format!("git log failed: {stderr}"),
            None,
            true,
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut commits = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split('\x1f').collect();
        if parts.len() == 4 {
            commits.push(json!({
                "hash": parts[0],
                "author": parts[1],
                "date": parts[2],
                "subject": parts[3]
            }));
        }
    }

    Ok((json!({ "commits": commits }), false))
}
