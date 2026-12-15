//! Project-aware test, lint/typecheck, and result inspection tools.

use serde_json::{json, Value};

use crate::domain::tool_runtime::{
    ToolError, ToolExecutionContext, ERR_INVALID_INPUT, ERR_UNSUPPORTED_PROJECT,
};
use crate::infrastructure::tool_runtime::terminal::{run_command, ProcessManager};
use crate::infrastructure::tool_runtime::{relative_display, resolve_workspace_path};

/// Detect project test runner convention and execute tests.
pub fn run_tests(
    args: &Value,
    ctx: &ToolExecutionContext,
    manager: &ProcessManager,
) -> Result<(Value, bool, Option<i32>), ToolError> {
    let cwd_raw = args.get("cwd").and_then(|v| v.as_str()).unwrap_or("");
    let target_dir = resolve_workspace_path(&ctx.workspace_root, cwd_raw)?;
    let target = args.get("target").and_then(|v| v.as_str()).map(str::trim);

    let (runner, command, cmd_args) = detect_test_command(&target_dir, target)?;

    let mut run_args = json!({
        "command": command,
        "args": cmd_args,
        "cwd": relative_display(&crate::infrastructure::tool_runtime::canonical_workspace(&ctx.workspace_root)?, &target_dir)
    });
    if let Some(t) = args.get("timeout_ms").and_then(|v| v.as_u64()) {
        run_args["timeout_ms"] = json!(t);
    }

    let (cmd_data, truncated, exit_code) = run_command(&run_args, ctx, manager)?;
    let passed = exit_code == Some(0);

    Ok((
        json!({
            "runner": runner,
            "command": command,
            "args": cmd_args,
            "passed": passed,
            "exitCode": exit_code,
            "stdout": cmd_data["stdout"],
            "stderr": cmd_data["stderr"],
            "truncated": truncated
        }),
        truncated,
        exit_code,
    ))
}

/// Detect project lint/typecheck/format convention and execute checks.
pub fn run_checks(
    args: &Value,
    ctx: &ToolExecutionContext,
    manager: &ProcessManager,
) -> Result<(Value, bool, Option<i32>), ToolError> {
    let cwd_raw = args.get("cwd").and_then(|v| v.as_str()).unwrap_or("");
    let target_dir = resolve_workspace_path(&ctx.workspace_root, cwd_raw)?;
    let kind = args
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("default");

    let (runner, command, cmd_args) = detect_check_command(&target_dir, kind)?;

    let mut run_args = json!({
        "command": command,
        "args": cmd_args,
        "cwd": relative_display(&crate::infrastructure::tool_runtime::canonical_workspace(&ctx.workspace_root)?, &target_dir)
    });
    if let Some(t) = args.get("timeout_ms").and_then(|v| v.as_u64()) {
        run_args["timeout_ms"] = json!(t);
    }

    let (cmd_data, truncated, exit_code) = run_command(&run_args, ctx, manager)?;
    let passed = exit_code == Some(0);

    Ok((
        json!({
            "runner": runner,
            "kind": kind,
            "command": command,
            "args": cmd_args,
            "passed": passed,
            "exitCode": exit_code,
            "stdout": cmd_data["stdout"],
            "stderr": cmd_data["stderr"],
            "truncated": truncated
        }),
        truncated,
        exit_code,
    ))
}

/// Parse command or background process output into structured diagnostics.
pub fn inspect_result(
    args: &Value,
    ctx: &ToolExecutionContext,
    manager: &ProcessManager,
) -> Result<(Value, bool), ToolError> {
    let (stdout, stderr, exit_code, truncated) =
        if let Some(pid) = args.get("process_id").and_then(|v| v.as_str()) {
            let (_running, code, out, err, trunc) = manager.status(pid, ctx.max_output_bytes)?;
            (out, err, code, trunc)
        } else {
            let out = args
                .get("stdout")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let err = args
                .get("stderr")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let code = args
                .get("exit_code")
                .and_then(|v| v.as_i64())
                .map(|c| c as i32);
            (out, err, code, false)
        };

    if stdout.is_empty() && stderr.is_empty() && exit_code.is_none() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            "Provide process_id or stdout/stderr/exit_code to inspect",
            None,
            true,
        ));
    }

    let mut error_lines = Vec::new();
    let mut warning_count: usize = 0;

    for line in stderr.lines().chain(stdout.lines()) {
        let lower = line.to_ascii_lowercase();
        if lower.contains("error") || lower.contains("failed") || lower.contains("panic") {
            if error_lines.len() < 25 {
                error_lines.push(line.to_string());
            }
        } else if lower.contains("warning") {
            warning_count += 1;
        }
    }

    let passed = exit_code.map(|c| c == 0).unwrap_or(error_lines.is_empty());
    let summary = if passed {
        format!("PASSED (exit_code={:?}, warnings={warning_count})", exit_code)
    } else {
        format!(
            "FAILED (exit_code={:?}, errors={}, warnings={warning_count})",
            exit_code,
            error_lines.len()
        )
    };

    Ok((
        json!({
            "passed": passed,
            "exitCode": exit_code,
            "errorCount": error_lines.len(),
            "warningCount": warning_count,
            "errorLines": error_lines,
            "summary": summary
        }),
        truncated,
    ))
}

fn detect_test_command(
    dir: &std::path::Path,
    target: Option<&str>,
) -> Result<(&'static str, &'static str, Vec<String>), ToolError> {
    if dir.join("Cargo.toml").exists() {
        let mut args = vec!["test".to_string(), "--locked".to_string()];
        if let Some(t) = target.filter(|s| !s.is_empty()) {
            args.push(t.to_string());
        }
        return Ok(("cargo", "cargo", args));
    }
    if dir.join("pnpm-lock.yaml").exists() && dir.join("package.json").exists() {
        let mut args = vec!["test".to_string()];
        if let Some(t) = target.filter(|s| !s.is_empty()) {
            args.push(t.to_string());
        }
        return Ok(("pnpm", "pnpm", args));
    }
    if dir.join("package.json").exists() {
        let mut args = vec!["test".to_string()];
        if let Some(t) = target.filter(|s| !s.is_empty()) {
            args.push("--".to_string());
            args.push(t.to_string());
        }
        return Ok(("npm", "npm", args));
    }
    if dir.join("pyproject.toml").exists() || dir.join("pytest.ini").exists() {
        let mut args = Vec::new();
        if let Some(t) = target.filter(|s| !s.is_empty()) {
            args.push(t.to_string());
        }
        return Ok(("pytest", "pytest", args));
    }
    Err(ToolError::new(
        ERR_UNSUPPORTED_PROJECT,
        "No supported test runner convention detected (Cargo.toml, package.json, pyproject.toml)",
        Some(json!({ "cwd": dir.display().to_string() })),
        true,
    ))
}

fn detect_check_command(
    dir: &std::path::Path,
    kind: &str,
) -> Result<(&'static str, &'static str, Vec<String>), ToolError> {
    if dir.join("Cargo.toml").exists() {
        let args = match kind {
            "clippy" => vec![
                "clippy".to_string(),
                "--all-targets".to_string(),
                "--".to_string(),
                "-D".to_string(),
                "warnings".to_string(),
            ],
            "fmt" => vec![
                "fmt".to_string(),
                "--all".to_string(),
                "--".to_string(),
                "--check".to_string(),
            ],
            _ => vec!["check".to_string(), "--locked".to_string()],
        };
        return Ok(("cargo", "cargo", args));
    }
    if dir.join("pnpm-lock.yaml").exists() && dir.join("package.json").exists() {
        let script = match kind {
            "lint" => "lint",
            _ => "typecheck",
        };
        return Ok(("pnpm", "pnpm", vec![script.to_string()]));
    }
    if dir.join("package.json").exists() {
        let script = match kind {
            "lint" => "lint",
            _ => "typecheck",
        };
        return Ok(("npm", "npm", vec!["run".to_string(), script.to_string()]));
    }
    Err(ToolError::new(
        ERR_UNSUPPORTED_PROJECT,
        "No supported check runner convention detected (Cargo.toml, package.json)",
        Some(json!({ "cwd": dir.display().to_string() })),
        true,
    ))
}
