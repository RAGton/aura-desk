//! Infrastructure runtime for P0 Coding Agent tools.
//!
//! Provides workspace-sandboxed filesystem operations, bounded terminal process
//! execution, read-only git inspection, and project-aware verification runners.

pub mod filesystem;
pub mod git;
pub mod terminal;
pub mod verification;

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::domain::tool_runtime::{
    ToolError, ERR_EXECUTION_FAILED, ERR_INVALID_INPUT, ERR_NOT_FOUND, ERR_PATH_TRAVERSAL,
    ERR_SYMLINK_ESCAPE,
};

/// Canonicalize `workspace_root` safely.
pub(crate) fn canonical_workspace(workspace_root: &Path) -> Result<PathBuf, ToolError> {
    std::fs::canonicalize(workspace_root).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to canonicalize workspace root: {e}"),
            Some(json!({ "workspaceRoot": workspace_root.display().to_string() })),
            false,
        )
    })
}

/// Normalize lexical path relative to `canonical_root`, rejecting `..` escapes
/// and absolute paths outside the workspace.
fn lexical_resolve(canonical_root: &Path, requested: &str) -> Result<PathBuf, ToolError> {
    if requested.trim().is_empty() {
        return Ok(canonical_root.to_path_buf());
    }

    let req_path = Path::new(requested);
    let mut stack: Vec<std::ffi::OsString> = Vec::new();

    if req_path.is_absolute() {
        // Accept absolute paths only when lexically inside workspace_root or canonical_root.
        let stripped = req_path.strip_prefix(canonical_root).map_err(|_| {
            ToolError::new(
                ERR_PATH_TRAVERSAL,
                format!("Absolute path outside workspace: {requested}"),
                Some(json!({ "path": requested })),
                true,
            )
        })?;
        for comp in stripped.components() {
            push_component(&mut stack, comp, requested)?;
        }
    } else {
        for comp in req_path.components() {
            push_component(&mut stack, comp, requested)?;
        }
    }

    let mut out = canonical_root.to_path_buf();
    for seg in stack {
        out.push(seg);
    }
    Ok(out)
}

fn push_component(
    stack: &mut Vec<std::ffi::OsString>,
    comp: Component<'_>,
    requested: &str,
) -> Result<(), ToolError> {
    match comp {
        Component::CurDir => Ok(()),
        Component::Normal(seg) => {
            stack.push(seg.to_os_string());
            Ok(())
        }
        Component::ParentDir => {
            if stack.pop().is_none() {
                return Err(ToolError::new(
                    ERR_PATH_TRAVERSAL,
                    format!("Path traversal outside workspace blocked: {requested}"),
                    Some(json!({ "path": requested })),
                    true,
                ));
            }
            Ok(())
        }
        Component::RootDir | Component::Prefix(_) => Err(ToolError::new(
            ERR_PATH_TRAVERSAL,
            format!("Invalid path root outside workspace: {requested}"),
            Some(json!({ "path": requested })),
            true,
        )),
    }
}

/// Check every existing prefix component of `candidate` for symlink escapes.
fn check_symlink_components(canonical_root: &Path, candidate: &Path) -> Result<(), ToolError> {
    let rel = match candidate.strip_prefix(canonical_root) {
        Ok(r) => r,
        Err(_) => {
            return Err(ToolError::new(
                ERR_PATH_TRAVERSAL,
                "Path escaped workspace root",
                None,
                true,
            ))
        }
    };

    let mut cur = canonical_root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    let resolved = std::fs::canonicalize(&cur).map_err(|e| {
                        ToolError::new(
                            ERR_SYMLINK_ESCAPE,
                            format!("Unresolvable symlink inside workspace: {e}"),
                            Some(json!({ "path": cur.display().to_string() })),
                            true,
                        )
                    })?;
                    if !resolved.starts_with(canonical_root) {
                        return Err(ToolError::new(
                            ERR_SYMLINK_ESCAPE,
                            format!(
                                "Symlink escape blocked: {} -> {}",
                                cur.display(),
                                resolved.display()
                            ),
                            Some(json!({
                                "symlink": cur.display().to_string(),
                                "target": resolved.display().to_string()
                            })),
                            true,
                        ));
                    }
                }
            }
            Err(_) => break,
        }
    }
    Ok(())
}

/// Resolve an existing file or directory strictly inside `workspace_root`.
pub(crate) fn resolve_workspace_path(
    workspace_root: &Path,
    requested: &str,
) -> Result<PathBuf, ToolError> {
    let canonical_root = canonical_workspace(workspace_root)?;
    let candidate = lexical_resolve(&canonical_root, requested)?;
    check_symlink_components(&canonical_root, &candidate)?;

    if !candidate.exists() {
        return Err(ToolError::new(
            ERR_NOT_FOUND,
            format!("Path not found: {requested}"),
            Some(json!({ "path": requested })),
            true,
        ));
    }

    let resolved = std::fs::canonicalize(&candidate).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to resolve path {requested}: {e}"),
            None,
            true,
        )
    })?;

    if !resolved.starts_with(&canonical_root) {
        return Err(ToolError::new(
            ERR_SYMLINK_ESCAPE,
            format!("Resolved path escaped workspace: {requested}"),
            Some(json!({ "path": requested })),
            true,
        ));
    }
    Ok(resolved)
}

/// Resolve a target path for writing (file may not exist yet) strictly inside `workspace_root`.
pub(crate) fn resolve_workspace_path_for_write(
    workspace_root: &Path,
    requested: &str,
) -> Result<PathBuf, ToolError> {
    if requested.trim().is_empty() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            "Target path must not be empty",
            None,
            true,
        ));
    }

    let canonical_root = canonical_workspace(workspace_root)?;
    let candidate = lexical_resolve(&canonical_root, requested)?;
    check_symlink_components(&canonical_root, &candidate)?;

    // Walk up until we find an existing ancestor and verify its canonical path.
    let mut existing = candidate.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        if let Some(name) = existing.file_name() {
            tail.push(name.to_os_string());
        }
        if !existing.pop() {
            return Err(ToolError::new(
                ERR_PATH_TRAVERSAL,
                format!("Invalid write path: {requested}"),
                None,
                true,
            ));
        }
    }

    let canonical_ancestor = std::fs::canonicalize(&existing).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to resolve parent directory: {e}"),
            None,
            true,
        )
    })?;

    if !canonical_ancestor.starts_with(&canonical_root) {
        return Err(ToolError::new(
            ERR_SYMLINK_ESCAPE,
            format!("Write target parent escaped workspace: {requested}"),
            Some(json!({ "path": requested })),
            true,
        ));
    }

    let mut final_path = canonical_ancestor;
    for seg in tail.into_iter().rev() {
        final_path.push(seg);
    }
    Ok(final_path)
}

/// Format a path relative to `canonical_root` with forward slashes.
pub(crate) fn relative_display(canonical_root: &Path, target: &Path) -> String {
    target
        .strip_prefix(canonical_root)
        .unwrap_or(target)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Compute lowercase hex SHA-256 digest of bytes.
pub(crate) fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Write `content` atomically to `target` via a same-directory temp file + rename.
pub(crate) fn atomic_write(target: &Path, content: &[u8]) -> Result<(), ToolError> {
    let parent = target.parent().ok_or_else(|| {
        ToolError::new(
            ERR_INVALID_INPUT,
            "Target path has no parent directory",
            None,
            false,
        )
    })?;
    std::fs::create_dir_all(parent).map_err(|e| {
        ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Failed to create parent directories: {e}"),
            None,
            false,
        )
    })?;

    let tmp_path = parent.join(format!(".auradesk-tmp-{}", Uuid::new_v4()));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp_path)?;
        file.write_all(content)?;
        file.sync_all()?;
        std::fs::rename(&tmp_path, target)?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ToolError::new(
            ERR_EXECUTION_FAILED,
            format!("Atomic write failed: {e}"),
            Some(json!({ "path": target.display().to_string() })),
            false,
        ));
    }
    Ok(())
}

/// Convert bytes to UTF-8 (lossy) and truncate safely on a char boundary.
pub(crate) fn truncate_utf8(bytes: &[u8], max_bytes: usize) -> (String, bool) {
    if bytes.len() <= max_bytes {
        return (String::from_utf8_lossy(bytes).into_owned(), false);
    }
    let slice = &bytes[..max_bytes];
    let text = String::from_utf8_lossy(slice);
    // String::from_utf8_lossy owns valid UTF-8, trim any trailing replacement char caused by split.
    let mut end = text.len();
    if end > 0 && text.ends_with('\u{FFFD}') {
        end = end.saturating_sub('\u{FFFD}'.len_utf8());
    }
    (text[..end].to_string(), true)
}
