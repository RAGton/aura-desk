//! Workspace-sandboxed filesystem tools for the P0 Coding Agent.

use std::path::Path;

use regex::Regex;
use serde_json::{json, Value};

use crate::domain::tool_runtime::{
    ToolError, ToolExecutionContext, ERR_CONCURRENT_MODIFICATION, ERR_EXECUTION_FAILED,
    ERR_FILE_TOO_LARGE, ERR_INVALID_INPUT, ERR_NOT_FOUND, ERR_PATCH_CONTEXT_MISMATCH,
};
use crate::infrastructure::tool_runtime::{
    atomic_write, canonical_workspace, relative_display, resolve_workspace_path,
    resolve_workspace_path_for_write, sha256_bytes, truncate_utf8,
};

const DEFAULT_LIST_ENTRIES: usize = 200;
const DEFAULT_SEARCH_MATCHES: usize = 100;
const DEFAULT_FIND_RESULTS: usize = 200;

/// Read a file (optionally by 1-based line range) within `ctx.workspace_root`.
pub fn read_file(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let req_path = req_str(args, "path")?;
    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let path = resolve_workspace_path(&ctx.workspace_root, req_path)?;

    let meta = std::fs::metadata(&path).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to stat file: {e}"),
            None,
            true,
        )
    })?;
    if !meta.is_file() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            format!("Path is not a regular file: {req_path}"),
            None,
            true,
        ));
    }

    let max_bytes = args
        .get("max_bytes")
        .and_then(|v| v.as_u64())
        .map(|v| (v as usize).min(ctx.max_read_bytes))
        .unwrap_or(ctx.max_read_bytes);

    let file_len = meta.len() as usize;
    let start_line = args
        .get("start_line")
        .and_then(|v| v.as_u64())
        .map(|v| v.max(1) as usize);
    let end_line = args
        .get("end_line")
        .and_then(|v| v.as_u64())
        .map(|v| v.max(1) as usize);

    if file_len > max_bytes && start_line.is_none() && end_line.is_none() {
        return Err(ToolError::new(
            ERR_FILE_TOO_LARGE,
            format!(
                "File size ({file_len} bytes) exceeds max_read_bytes ({max_bytes} bytes); specify start_line/end_line"
            ),
            Some(json!({
                "path": relative_display(&canonical_root, &path),
                "sizeBytes": file_len,
                "maxReadBytes": max_bytes
            })),
            true,
        ));
    }

    let bytes = std::fs::read(&path).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to read file: {e}"),
            None,
            true,
        )
    })?;
    let sha256 = sha256_bytes(&bytes);
    let full_text = String::from_utf8_lossy(&bytes);
    let all_lines: Vec<&str> = full_text.lines().collect();
    let total_lines = all_lines.len();

    let (selected_text, actual_start, actual_end) = match (start_line, end_line) {
        (Some(s), Some(e)) => {
            if e < s {
                return Err(ToolError::new(
                    ERR_INVALID_INPUT,
                    "end_line must be >= start_line",
                    None,
                    true,
                ));
            }
            let s_idx = s.saturating_sub(1).min(total_lines);
            let e_idx = e.min(total_lines);
            (all_lines[s_idx..e_idx].join("\n"), s, e_idx)
        }
        (Some(s), None) => {
            let s_idx = s.saturating_sub(1).min(total_lines);
            (all_lines[s_idx..].join("\n"), s, total_lines)
        }
        (None, Some(e)) => {
            let e_idx = e.min(total_lines);
            (all_lines[..e_idx].join("\n"), 1, e_idx)
        }
        (None, None) => (full_text.into_owned(), 1, total_lines),
    };

    let (content, truncated) = truncate_utf8(selected_text.as_bytes(), max_bytes);

    Ok((
        json!({
            "path": relative_display(&canonical_root, &path),
            "content": content,
            "sha256": sha256,
            "totalLines": total_lines,
            "startLine": actual_start,
            "endLine": actual_end,
            "truncated": truncated
        }),
        truncated,
    ))
}

/// List directory entries inside `ctx.workspace_root`.
pub fn list_files(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let req_path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let recursive = args
        .get("recursive")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let max_entries = args
        .get("max_entries")
        .and_then(|v| v.as_u64())
        .map(|v| v.clamp(1, 2000) as usize)
        .unwrap_or(DEFAULT_LIST_ENTRIES);

    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let dir = resolve_workspace_path(&ctx.workspace_root, req_path)?;
    if !dir.is_dir() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            format!("Path is not a directory: {req_path}"),
            None,
            true,
        ));
    }

    let mut entries = Vec::new();
    let mut truncated = false;
    collect_entries(
        &canonical_root,
        &dir,
        recursive,
        max_entries,
        &mut entries,
        &mut truncated,
    )?;

    Ok((
        json!({
            "path": relative_display(&canonical_root, &dir),
            "entries": entries,
            "truncated": truncated
        }),
        truncated,
    ))
}

fn collect_entries(
    canonical_root: &Path,
    dir: &Path,
    recursive: bool,
    max_entries: usize,
    out: &mut Vec<Value>,
    truncated: &mut bool,
) -> Result<(), ToolError> {
    let mut read_dir: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| {
            ToolError::new(
                ERR_EXECUTION_FAILED,
                format!("Failed to read directory: {e}"),
                None,
                true,
            )
        })?
        .filter_map(Result::ok)
        .collect();
    read_dir.sort_by_key(|e| e.file_name());

    for entry in read_dir {
        if out.len() >= max_entries {
            *truncated = true;
            return Ok(());
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if recursive && matches!(name_str.as_ref(), ".git" | "target" | "node_modules") {
            continue;
        }
        let path = entry.path();
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            // Never follow symlinks pointing outside workspace.
            if let Ok(resolved) = std::fs::canonicalize(&path) {
                if !resolved.starts_with(canonical_root) {
                    continue;
                }
            } else {
                continue;
            }
        }
        let is_dir = path.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        out.push(json!({
            "path": relative_display(canonical_root, &path),
            "isDir": is_dir,
            "size": size
        }));

        if recursive && is_dir {
            collect_entries(canonical_root, &path, true, max_entries, out, truncated)?;
            if *truncated {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Search text or regex pattern across files inside `ctx.workspace_root`.
pub fn search_text(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let query = req_str(args, "query")?;
    if query.is_empty() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            "query must not be empty",
            None,
            true,
        ));
    }
    let req_path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let use_regex = args.get("regex").and_then(|v| v.as_bool()).unwrap_or(false);
    let max_matches = args
        .get("max_matches")
        .and_then(|v| v.as_u64())
        .map(|v| v.clamp(1, 500) as usize)
        .unwrap_or(DEFAULT_SEARCH_MATCHES);

    let regex = if use_regex {
        Some(Regex::new(query).map_err(|e| {
            ToolError::new(
                ERR_INVALID_INPUT,
                format!("Invalid regex pattern: {e}"),
                None,
                true,
            )
        })?)
    } else {
        None
    };

    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let start = resolve_workspace_path(&ctx.workspace_root, req_path)?;
    let mut matches = Vec::new();
    let mut truncated = false;

    walk_files_safe(
        &canonical_root,
        &start,
        &mut |file_path| {
            if matches.len() >= max_matches {
                truncated = true;
                return false;
            }
            let Ok(meta) = std::fs::metadata(file_path) else {
                return true;
            };
            if meta.len() as usize > ctx.max_read_bytes {
                return true;
            }
            let Ok(bytes) = std::fs::read(file_path) else {
                return true;
            };
            if bytes.contains(&0) {
                return true;
            }
            let text = String::from_utf8_lossy(&bytes);
            let rel = relative_display(&canonical_root, file_path);
            for (idx, line) in text.lines().enumerate() {
                let hit = match &regex {
                    Some(re) => re.is_match(line),
                    None => line.contains(query),
                };
                if hit {
                    let (snippet, _) = truncate_utf8(line.as_bytes(), 512);
                    matches.push(json!({
                        "path": rel,
                        "line": idx + 1,
                        "text": snippet
                    }));
                    if matches.len() >= max_matches {
                        truncated = true;
                        return false;
                    }
                }
            }
            true
        },
    )?;

    Ok((
        json!({
            "query": query,
            "matches": matches,
            "truncated": truncated
        }),
        truncated,
    ))
}

/// Find files matching a glob pattern inside `ctx.workspace_root`.
pub fn find_files(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let pattern = req_str(args, "pattern")?;
    let req_path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
    let max_results = args
        .get("max_results")
        .and_then(|v| v.as_u64())
        .map(|v| v.clamp(1, 2000) as usize)
        .unwrap_or(DEFAULT_FIND_RESULTS);

    let regex = glob_to_regex(pattern)?;
    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let start = resolve_workspace_path(&ctx.workspace_root, req_path)?;

    let mut files = Vec::new();
    let mut truncated = false;
    walk_files_safe(&canonical_root, &start, &mut |file_path| {
        if files.len() >= max_results {
            truncated = true;
            return false;
        }
        let rel = relative_display(&canonical_root, file_path);
        let file_name = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if regex.is_match(&rel) || regex.is_match(file_name) {
            files.push(rel);
        }
        true
    })?;

    Ok((
        json!({
            "pattern": pattern,
            "files": files,
            "truncated": truncated
        }),
        truncated,
    ))
}

/// Write file contents atomically with optional concurrency precondition (`expected_sha256` / `create_only`).
pub fn write_file(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let req_path = req_str(args, "path")?;
    let content = req_str(args, "content")?;
    let expected_sha256 = args.get("expected_sha256").and_then(|v| v.as_str());
    let create_only = args
        .get("create_only")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if content.len() > ctx.max_write_bytes {
        return Err(ToolError::new(
            ERR_FILE_TOO_LARGE,
            format!(
                "Content size ({} bytes) exceeds max_write_bytes ({} bytes)",
                content.len(),
                ctx.max_write_bytes
            ),
            Some(json!({
                "sizeBytes": content.len(),
                "maxWriteBytes": ctx.max_write_bytes
            })),
            true,
        ));
    }

    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let target = resolve_workspace_path_for_write(&ctx.workspace_root, req_path)?;

    if target.exists() {
        if create_only {
            return Err(ToolError::new(
                ERR_CONCURRENT_MODIFICATION,
                format!("File already exists and create_only is true: {req_path}"),
                Some(json!({ "path": relative_display(&canonical_root, &target) })),
                true,
            ));
        }
        if let Some(expected) = expected_sha256 {
            let current_bytes = std::fs::read(&target).map_err(|e| {
                ToolError::new(
                    ERR_EXECUTION_FAILED,
                    format!("Failed to read existing file for precondition check: {e}"),
                    None,
                    true,
                )
            })?;
            let current_sha = sha256_bytes(&current_bytes);
            if current_sha != expected {
                return Err(ToolError::new(
                    ERR_CONCURRENT_MODIFICATION,
                    "File changed concurrently: expected_sha256 does not match current file",
                    Some(json!({
                        "path": relative_display(&canonical_root, &target),
                        "expectedSha256": expected,
                        "currentSha256": current_sha
                    })),
                    true,
                ));
            }
        }
    }

    atomic_write(&target, content.as_bytes())?;
    let new_sha = sha256_bytes(content.as_bytes());

    Ok((
        json!({
            "path": relative_display(&canonical_root, &target),
            "bytesWritten": content.len(),
            "sha256": new_sha
        }),
        false,
    ))
}

/// Edit a file by exact text replacement, rejecting missing/ambiguous matches or stale SHA-256.
pub fn edit_file(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let req_path = req_str(args, "path")?;
    let old_text = req_str(args, "old_text")?;
    let new_text = req_str(args, "new_text")?;
    let expected_sha256 = args.get("expected_sha256").and_then(|v| v.as_str());
    let replace_all = args
        .get("replace_all")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if old_text.is_empty() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            "old_text must not be empty",
            None,
            true,
        ));
    }

    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let target = resolve_workspace_path(&ctx.workspace_root, req_path)?;
    let current_bytes = std::fs::read(&target).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to read file: {e}"),
            None,
            true,
        )
    })?;
    let current_sha = sha256_bytes(&current_bytes);

    if let Some(expected) = expected_sha256 {
        if current_sha != expected {
            return Err(ToolError::new(
                ERR_CONCURRENT_MODIFICATION,
                "File changed concurrently: expected_sha256 does not match current file",
                Some(json!({
                    "path": relative_display(&canonical_root, &target),
                    "expectedSha256": expected,
                    "currentSha256": current_sha
                })),
                true,
            ));
        }
    }

    let current_text = String::from_utf8(current_bytes).map_err(|_| {
        ToolError::new(
            ERR_INVALID_INPUT,
            "Cannot edit non-UTF-8 binary file",
            None,
            false,
        )
    })?;

    let match_count = current_text.matches(old_text).count();
    if match_count == 0 {
        return Err(ToolError::new(
            ERR_PATCH_CONTEXT_MISMATCH,
            "Expected old_text block not found in file",
            Some(json!({
                "path": relative_display(&canonical_root, &target),
                "currentSha256": current_sha
            })),
            true,
        ));
    }
    if !replace_all && match_count > 1 {
        return Err(ToolError::new(
            ERR_PATCH_CONTEXT_MISMATCH,
            format!("old_text matched {match_count} times; provide more context or set replace_all"),
            Some(json!({
                "path": relative_display(&canonical_root, &target),
                "matchCount": match_count
            })),
            true,
        ));
    }

    let updated = if replace_all {
        current_text.replace(old_text, new_text)
    } else {
        current_text.replacen(old_text, new_text, 1)
    };

    if updated.len() > ctx.max_write_bytes {
        return Err(ToolError::new(
            ERR_FILE_TOO_LARGE,
            format!(
                "Updated content ({} bytes) exceeds max_write_bytes ({} bytes)",
                updated.len(),
                ctx.max_write_bytes
            ),
            None,
            true,
        ));
    }

    atomic_write(&target, updated.as_bytes())?;
    let new_sha = sha256_bytes(updated.as_bytes());

    Ok((
        json!({
            "path": relative_display(&canonical_root, &target),
            "replacements": if replace_all { match_count } else { 1 },
            "sha256": new_sha
        }),
        false,
    ))
}

/// Apply a unified diff patch to a file atomically with strict context verification.
pub fn apply_patch(args: &Value, ctx: &ToolExecutionContext) -> Result<(Value, bool), ToolError> {
    let req_path = req_str(args, "path")?;
    let patch_text = req_str(args, "patch")?;
    let expected_sha256 = args.get("expected_sha256").and_then(|v| v.as_str());

    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let target = resolve_workspace_path(&ctx.workspace_root, req_path)?;
    let current_bytes = std::fs::read(&target).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to read file: {e}"),
            None,
            true,
        )
    })?;
    let current_sha = sha256_bytes(&current_bytes);

    if let Some(expected) = expected_sha256 {
        if current_sha != expected {
            return Err(ToolError::new(
                ERR_CONCURRENT_MODIFICATION,
                "File changed concurrently before apply_patch",
                Some(json!({
                    "path": relative_display(&canonical_root, &target),
                    "expectedSha256": expected,
                    "currentSha256": current_sha
                })),
                true,
            ));
        }
    }

    let current_text = String::from_utf8(current_bytes).map_err(|_| {
        ToolError::new(
            ERR_INVALID_INPUT,
            "Cannot patch non-UTF-8 binary file",
            None,
            false,
        )
    })?;
    let had_trailing_newline = current_text.ends_with('\n');
    let orig_lines: Vec<&str> = current_text.lines().collect();

    let hunks = parse_unified_hunks(patch_text)?;
    if hunks.is_empty() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            "Patch contained no @@ hunks",
            None,
            true,
        ));
    }

    let mut out_lines: Vec<String> = Vec::with_capacity(orig_lines.len());
    let mut cursor: usize = 0;

    for (hunk_idx, hunk) in hunks.iter().enumerate() {
        let start_idx = hunk.old_start.saturating_sub(1);
        if start_idx < cursor || start_idx > orig_lines.len() {
            return Err(ToolError::new(
                ERR_PATCH_CONTEXT_MISMATCH,
                format!("Hunk {} start line {} out of bounds", hunk_idx + 1, hunk.old_start),
                Some(json!({ "hunk": hunk_idx + 1, "line": hunk.old_start })),
                true,
            ));
        }

        while cursor < start_idx {
            out_lines.push(orig_lines[cursor].to_string());
            cursor += 1;
        }

        for op in &hunk.ops {
            match op {
                HunkOp::Context(expected) => {
                    let actual = orig_lines.get(cursor).copied().unwrap_or("");
                    if cursor >= orig_lines.len() || actual != expected {
                        return Err(ToolError::new(
                            ERR_PATCH_CONTEXT_MISMATCH,
                            format!(
                                "Context mismatch at line {} in hunk {}",
                                cursor + 1,
                                hunk_idx + 1
                            ),
                            Some(json!({
                                "line": cursor + 1,
                                "expected": expected,
                                "actual": actual
                            })),
                            true,
                        ));
                    }
                    out_lines.push(actual.to_string());
                    cursor += 1;
                }
                HunkOp::Delete(expected) => {
                    let actual = orig_lines.get(cursor).copied().unwrap_or("");
                    if cursor >= orig_lines.len() || actual != expected {
                        return Err(ToolError::new(
                            ERR_PATCH_CONTEXT_MISMATCH,
                            format!(
                                "Deletion mismatch at line {} in hunk {}",
                                cursor + 1,
                                hunk_idx + 1
                            ),
                            Some(json!({
                                "line": cursor + 1,
                                "expected": expected,
                                "actual": actual
                            })),
                            true,
                        ));
                    }
                    cursor += 1;
                }
                HunkOp::Add(line) => {
                    out_lines.push(line.clone());
                }
            }
        }
    }

    while cursor < orig_lines.len() {
        out_lines.push(orig_lines[cursor].to_string());
        cursor += 1;
    }

    let mut result_text = out_lines.join("\n");
    if had_trailing_newline && !result_text.is_empty() {
        result_text.push('\n');
    }

    if result_text.len() > ctx.max_write_bytes {
        return Err(ToolError::new(
            ERR_FILE_TOO_LARGE,
            "Patched file exceeds max_write_bytes",
            None,
            true,
        ));
    }

    atomic_write(&target, result_text.as_bytes())?;
    let new_sha = sha256_bytes(result_text.as_bytes());

    Ok((
        json!({
            "path": relative_display(&canonical_root, &target),
            "hunksApplied": hunks.len(),
            "sha256": new_sha
        }),
        false,
    ))
}

enum HunkOp {
    Context(String),
    Delete(String),
    Add(String),
}

struct UnifiedHunk {
    old_start: usize,
    ops: Vec<HunkOp>,
}

fn parse_unified_hunks(patch: &str) -> Result<Vec<UnifiedHunk>, ToolError> {
    let header_re = Regex::new(r"^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@").unwrap();
    let mut hunks = Vec::new();
    let mut current: Option<UnifiedHunk> = None;

    for raw_line in patch.lines() {
        if (raw_line.starts_with("--- ") || raw_line.starts_with("+++ ")) && current.is_none() {
            continue;
        }
        if let Some(caps) = header_re.captures(raw_line) {
            if let Some(prev) = current.take() {
                hunks.push(prev);
            }
            let old_start: usize = caps[1].parse().map_err(|_| {
                ToolError::new(ERR_INVALID_INPUT, "Invalid hunk line number", None, true)
            })?;
            current = Some(UnifiedHunk {
                old_start: old_start.max(1),
                ops: Vec::new(),
            });
            continue;
        }

        if let Some(hunk) = current.as_mut() {
            if let Some(rest) = raw_line.strip_prefix(' ') {
                hunk.ops.push(HunkOp::Context(rest.to_string()));
            } else if let Some(rest) = raw_line.strip_prefix('-') {
                hunk.ops.push(HunkOp::Delete(rest.to_string()));
            } else if let Some(rest) = raw_line.strip_prefix('+') {
                hunk.ops.push(HunkOp::Add(rest.to_string()));
            } else if raw_line == "\\ No newline at end of file" {
                continue;
            } else if raw_line.is_empty() {
                hunk.ops.push(HunkOp::Context(String::new()));
            } else {
                return Err(ToolError::new(
                    ERR_INVALID_INPUT,
                    format!("Malformed unified diff line: {raw_line}"),
                    None,
                    true,
                ));
            }
        }
    }

    if let Some(last) = current {
        hunks.push(last);
    }
    Ok(hunks)
}

fn walk_files_safe(
    canonical_root: &Path,
    start: &Path,
    visitor: &mut dyn FnMut(&Path) -> bool,
) -> Result<(), ToolError> {
    if !start.exists() {
        return Err(ToolError::new(
            ERR_NOT_FOUND,
            "Search root not found",
            None,
            true,
        ));
    }
    if start.is_file() {
        let _ = visitor(start);
        return Ok(());
    }

    let mut stack = vec![start.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut entries: Vec<_> = match std::fs::read_dir(&dir) {
            Ok(rd) => rd.filter_map(Result::ok).collect(),
            Err(_) => continue,
        };
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if matches!(name_str.as_ref(), ".git" | "target" | "node_modules") {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                let Ok(resolved) = std::fs::canonicalize(&path) else {
                    continue;
                };
                if !resolved.starts_with(canonical_root) {
                    continue;
                }
            }
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() && !visitor(&path) {
                return Ok(());
            }
        }
    }
    Ok(())
}

fn glob_to_regex(pattern: &str) -> Result<Regex, ToolError> {
    let mut regex = String::from("^");
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    regex.push_str(".*");
                    i += 2;
                    if i < chars.len() && chars[i] == '/' {
                        i += 1;
                    }
                    continue;
                }
                regex.push_str("[^/]*");
            }
            '?' => regex.push_str("[^/]"),
            c => regex.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    regex.push('$');
    Regex::new(&regex).map_err(|e| {
        ToolError::new(
            ERR_INVALID_INPUT,
            format!("Invalid glob pattern: {e}"),
            None,
            true,
        )
    })
}

fn req_str<'a>(args: &'a Value, field: &str) -> Result<&'a str, ToolError> {
    args.get(field).and_then(|v| v.as_str()).ok_or_else(|| {
        ToolError::new(
            ERR_INVALID_INPUT,
            format!("Missing required string argument: {field}"),
            Some(json!({ "field": field })),
            true,
        )
    })
}
