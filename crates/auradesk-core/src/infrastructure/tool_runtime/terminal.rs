//! Bounded terminal command execution and managed child process lifecycle.

use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use uuid::Uuid;

use crate::domain::tool_runtime::{
    ToolError, ToolExecutionContext, ERR_COMMAND_CANCELLED, ERR_COMMAND_TIMEOUT,
    ERR_EXECUTION_FAILED, ERR_INVALID_INPUT, ERR_PROCESS_NOT_FOUND,
};
use crate::infrastructure::tool_runtime::{
    canonical_workspace, relative_display, resolve_workspace_path, truncate_utf8,
};

const MAX_COMMAND_TIMEOUT_MS: u64 = 120_000;
const POLL_INTERVAL_MS: u64 = 10;

#[derive(Default)]
struct StreamBuffer {
    bytes: Vec<u8>,
    truncated: bool,
}

fn spawn_stream_reader<R: Read + Send + 'static>(
    mut reader: R,
    max_bytes: usize,
) -> (Arc<Mutex<StreamBuffer>>, JoinHandle<()>) {
    let buf = Arc::new(Mutex::new(StreamBuffer::default()));
    let buf_clone = Arc::clone(&buf);
    let handle = std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut guard) = buf_clone.lock() {
                        let remaining = max_bytes.saturating_sub(guard.bytes.len());
                        if remaining > 0 {
                            let take = n.min(remaining);
                            guard.bytes.extend_from_slice(&chunk[..take]);
                            if take < n {
                                guard.truncated = true;
                            }
                        } else {
                            guard.truncated = true;
                        }
                    }
                }
            }
        }
    });
    (buf, handle)
}

/// Managed background process entry tracked by `ProcessManager`.
pub struct ManagedProcess {
    child: Child,
    stdout_buf: Arc<Mutex<StreamBuffer>>,
    stderr_buf: Arc<Mutex<StreamBuffer>>,
    stdout_reader: Option<JoinHandle<()>>,
    stderr_reader: Option<JoinHandle<()>>,
    exit_code: Option<i32>,
    command: String,
}

impl ManagedProcess {
    fn refresh(&mut self) -> Result<bool, ToolError> {
        if self.exit_code.is_some() {
            return Ok(false);
        }
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.exit_code = Some(status.code().unwrap_or(-1));
                if let Some(h) = self.stdout_reader.take() {
                    let _ = h.join();
                }
                if let Some(h) = self.stderr_reader.take() {
                    let _ = h.join();
                }
                Ok(false)
            }
            Ok(None) => Ok(true),
            Err(e) => Err(ToolError::new(
                ERR_EXECUTION_FAILED,
                format!("Failed to poll process status: {e}"),
                None,
                true,
            )),
        }
    }

    fn snapshot_streams(&self, max_bytes: usize) -> (String, bool, String, bool) {
        let (stdout, out_trunc) = match self.stdout_buf.lock() {
            Ok(g) => {
                let (s, t) = truncate_utf8(&g.bytes, max_bytes);
                (s, t || g.truncated)
            }
            Err(_) => (String::new(), false),
        };
        let (stderr, err_trunc) = match self.stderr_buf.lock() {
            Ok(g) => {
                let (s, t) = truncate_utf8(&g.bytes, max_bytes);
                (s, t || g.truncated)
            }
            Err(_) => (String::new(), false),
        };
        (stdout, out_trunc, stderr, err_trunc)
    }
}

/// Thread-safe registry of background child processes spawned by `run_command`.
#[derive(Default)]
pub struct ProcessManager {
    processes: Mutex<HashMap<String, ManagedProcess>>,
}

impl ProcessManager {
    /// Create a new empty `ProcessManager`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot status of a managed process, returning `(running, exit_code, stdout, stderr, truncated)`.
    pub fn status(
        &self,
        process_id: &str,
        max_bytes: usize,
    ) -> Result<(bool, Option<i32>, String, String, bool), ToolError> {
        let mut guard = self.processes.lock().map_err(|_| {
            ToolError::new(ERR_EXECUTION_FAILED, "Process manager lock poisoned", None, false)
        })?;
        let proc = guard.get_mut(process_id).ok_or_else(|| {
            ToolError::new(
                ERR_PROCESS_NOT_FOUND,
                format!("Unknown process_id: {process_id}"),
                Some(json!({ "processId": process_id })),
                true,
            )
        })?;
        let running = proc.refresh()?;
        let (stdout, out_trunc, stderr, err_trunc) = proc.snapshot_streams(max_bytes);
        Ok((
            running,
            proc.exit_code,
            stdout,
            stderr,
            out_trunc || err_trunc,
        ))
    }

    /// Terminate a managed background process and reap it.
    pub fn terminate(&self, process_id: &str) -> Result<(Option<i32>, String), ToolError> {
        let mut guard = self.processes.lock().map_err(|_| {
            ToolError::new(ERR_EXECUTION_FAILED, "Process manager lock poisoned", None, false)
        })?;
        let proc = guard.get_mut(process_id).ok_or_else(|| {
            ToolError::new(
                ERR_PROCESS_NOT_FOUND,
                format!("Unknown process_id: {process_id}"),
                Some(json!({ "processId": process_id })),
                true,
            )
        })?;

        if proc.exit_code.is_none() {
            let _ = proc.child.kill();
            if let Ok(status) = proc.child.wait() {
                proc.exit_code = Some(status.code().unwrap_or(-1));
            }
        }
        if let Some(h) = proc.stdout_reader.take() {
            let _ = h.join();
        }
        if let Some(h) = proc.stderr_reader.take() {
            let _ = h.join();
        }
        Ok((proc.exit_code, proc.command.clone()))
    }

    /// Terminate all still-running managed child processes and reap them.
    pub fn terminate_all(&self) -> usize {
        let Ok(mut guard) = self.processes.lock() else {
            return 0;
        };
        let mut terminated = 0usize;
        for proc in guard.values_mut() {
            if proc.exit_code.is_none() {
                let _ = proc.child.kill();
                if let Ok(status) = proc.child.wait() {
                    proc.exit_code = Some(status.code().unwrap_or(-1));
                }
                if let Some(h) = proc.stdout_reader.take() {
                    let _ = h.join();
                }
                if let Some(h) = proc.stderr_reader.take() {
                    let _ = h.join();
                }
                terminated += 1;
            }
        }
        terminated
    }
}

/// Execute a command directly (without implicit shell) inside a validated workspace `cwd`.
pub fn run_command(
    args: &Value,
    ctx: &ToolExecutionContext,
    manager: &ProcessManager,
) -> Result<(Value, bool, Option<i32>), ToolError> {
    let command = args
        .get("command")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ToolError::new(
                ERR_INVALID_INPUT,
                "Missing required string argument: command",
                None,
                true,
            )
        })?;

    let cwd_raw = args.get("cwd").and_then(|v| v.as_str()).ok_or_else(|| {
        ToolError::new(
            ERR_INVALID_INPUT,
            "Missing required string argument: cwd",
            None,
            true,
        )
    })?;
    let canonical_root = canonical_workspace(&ctx.workspace_root)?;
    let cwd = resolve_workspace_path(&ctx.workspace_root, cwd_raw)?;
    if !cwd.is_dir() {
        return Err(ToolError::new(
            ERR_INVALID_INPUT,
            format!("cwd is not a directory: {cwd_raw}"),
            None,
            true,
        ));
    }

    let cmd_args: Vec<String> = match args.get("args") {
        None => Vec::new(),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|v| {
                v.as_str().map(str::to_string).ok_or_else(|| {
                    ToolError::new(
                        ERR_INVALID_INPUT,
                        "All elements in args must be strings",
                        None,
                        true,
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => {
            return Err(ToolError::new(
                ERR_INVALID_INPUT,
                "args must be an array of strings",
                None,
                true,
            ))
        }
    };

    let background = args
        .get("background")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let timeout_ms = args
        .get("timeout_ms")
        .and_then(|v| v.as_u64())
        .unwrap_or(ctx.default_timeout_ms)
        .clamp(50, MAX_COMMAND_TIMEOUT_MS);

    let mut child = Command::new(command)
        .args(&cmd_args)
        .current_dir(&cwd)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            ToolError::new(
                ERR_EXECUTION_FAILED,
                format!("Failed to spawn command '{command}': {e}"),
                Some(json!({ "command": command })),
                true,
            )
        })?;

    let pid = child.id();
    let stdout_pipe = child.stdout.take().ok_or_else(|| {
        ToolError::new(ERR_EXECUTION_FAILED, "Missing child stdout pipe", None, false)
    })?;
    let stderr_pipe = child.stderr.take().ok_or_else(|| {
        ToolError::new(ERR_EXECUTION_FAILED, "Missing child stderr pipe", None, false)
    })?;

    let (stdout_buf, stdout_reader) = spawn_stream_reader(stdout_pipe, ctx.max_output_bytes);
    let (stderr_buf, stderr_reader) = spawn_stream_reader(stderr_pipe, ctx.max_output_bytes);

    if background {
        let process_id = format!("proc-{}", Uuid::new_v4());
        let managed = ManagedProcess {
            child,
            stdout_buf,
            stderr_buf,
            stdout_reader: Some(stdout_reader),
            stderr_reader: Some(stderr_reader),
            exit_code: None,
            command: command.to_string(),
        };
        let mut guard = manager.processes.lock().map_err(|_| {
            ToolError::new(ERR_EXECUTION_FAILED, "Process manager lock poisoned", None, false)
        })?;
        guard.insert(process_id.clone(), managed);
        return Ok((
            json!({
                "processId": process_id,
                "pid": pid,
                "status": "running",
                "cwd": relative_display(&canonical_root, &cwd)
            }),
            false,
            None,
        ));
    }

    let start = Instant::now();
    let timeout = Duration::from_millis(timeout_ms);
    let exit_status = loop {
        if let Some(cancel) = &ctx.cancellation {
            if cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                let (stdout, _, stderr, _) = snapshot_pair(&stdout_buf, &stderr_buf, ctx.max_output_bytes);
                return Err(ToolError::new(
                    ERR_COMMAND_CANCELLED,
                    format!("Command '{command}' cancelled"),
                    Some(json!({ "stdout": stdout, "stderr": stderr })),
                    true,
                ));
            }
        }

        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_reader.join();
                    let _ = stderr_reader.join();
                    let (stdout, _, stderr, _) =
                        snapshot_pair(&stdout_buf, &stderr_buf, ctx.max_output_bytes);
                    return Err(ToolError::new(
                        ERR_COMMAND_TIMEOUT,
                        format!("Command '{command}' timed out after {timeout_ms}ms"),
                        Some(json!({
                            "timeoutMs": timeout_ms,
                            "stdout": stdout,
                            "stderr": stderr
                        })),
                        true,
                    ));
                }
                std::thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(ToolError::new(
                    ERR_EXECUTION_FAILED,
                    format!("Failed waiting for command '{command}': {e}"),
                    None,
                    true,
                ));
            }
        }
    };

    let _ = stdout_reader.join();
    let _ = stderr_reader.join();

    let code = exit_status.code().unwrap_or(-1);
    let (stdout, out_trunc, stderr, err_trunc) =
        snapshot_pair(&stdout_buf, &stderr_buf, ctx.max_output_bytes);
    let truncated = out_trunc || err_trunc;

    Ok((
        json!({
            "command": command,
            "cwd": relative_display(&canonical_root, &cwd),
            "exitCode": code,
            "stdout": stdout,
            "stderr": stderr,
            "stdoutTruncated": out_trunc,
            "stderrTruncated": err_trunc,
            "timedOut": false
        }),
        truncated,
        Some(code),
    ))
}

fn snapshot_pair(
    stdout_buf: &Arc<Mutex<StreamBuffer>>,
    stderr_buf: &Arc<Mutex<StreamBuffer>>,
    max_bytes: usize,
) -> (String, bool, String, bool) {
    let (stdout, out_trunc) = match stdout_buf.lock() {
        Ok(g) => {
            let (s, t) = truncate_utf8(&g.bytes, max_bytes);
            (s, t || g.truncated)
        }
        Err(_) => (String::new(), false),
    };
    let (stderr, err_trunc) = match stderr_buf.lock() {
        Ok(g) => {
            let (s, t) = truncate_utf8(&g.bytes, max_bytes);
            (s, t || g.truncated)
        }
        Err(_) => (String::new(), false),
    };
    (stdout, out_trunc, stderr, err_trunc)
}

/// Inspect a background process managed by `ProcessManager`.
pub fn process_status(
    args: &Value,
    ctx: &ToolExecutionContext,
    manager: &ProcessManager,
) -> Result<(Value, bool, Option<i32>), ToolError> {
    let process_id = args
        .get("process_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            ToolError::new(
                ERR_INVALID_INPUT,
                "Missing required string argument: process_id",
                None,
                true,
            )
        })?;
    let (running, exit_code, stdout, stderr, truncated) =
        manager.status(process_id, ctx.max_output_bytes)?;
    Ok((
        json!({
            "processId": process_id,
            "running": running,
            "exitCode": exit_code,
            "stdout": stdout,
            "stderr": stderr,
            "truncated": truncated
        }),
        truncated,
        exit_code,
    ))
}

/// Terminate a background process managed by `ProcessManager`.
pub fn process_terminate(
    args: &Value,
    manager: &ProcessManager,
) -> Result<(Value, bool, Option<i32>), ToolError> {
    let process_id = args
        .get("process_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            ToolError::new(
                ERR_INVALID_INPUT,
                "Missing required string argument: process_id",
                None,
                true,
            )
        })?;
    let (exit_code, command) = manager.terminate(process_id)?;
    Ok((
        json!({
            "processId": process_id,
            "command": command,
            "terminated": true,
            "exitCode": exit_code
        }),
        false,
        exit_code,
    ))
}
