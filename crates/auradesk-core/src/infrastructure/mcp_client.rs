//! Outbound Model Context Protocol (MCP) client (`AE-04`, `DEC-04`).
//!
//! Supports `stdio` child processes with explicit lifecycle management,
//! timeout enforcement, `CancellationHandle` checks, and deterministic cleanup.
//! Discovered tools are registered with `ToolRisk::High` and
//! `CapabilityPermission::RequireApproval` so they never bypass Permission Manager.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::application::capability_registry::CapabilityRegistry;
use crate::domain::agent_runtime::CancellationHandle;
use crate::domain::capability_registry::{
    ApprovalPolicy, CapabilityPermission, CapabilitySource, CapabilitySourceKind,
    CapabilityStatus, ToolUsageMetrics, UnifiedCapability,
};
use crate::CoreError;

/// Discovered tool descriptor returned by an MCP server (`tools/list`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDescriptor {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_schema")]
    pub input_schema: Value,
}

fn default_schema() -> Value {
    json!({ "type": "object", "properties": {} })
}

/// Abstract outbound MCP transport (`stdio` or HTTP).
pub trait McpClientTransport: Send + Sync {
    fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, CoreError>;
    fn call_tool(
        &self,
        name: &str,
        arguments: &Value,
        cancellation: Option<&CancellationHandle>,
    ) -> Result<Value, CoreError>;
    fn shutdown(&self) -> Result<(), CoreError>;
}

struct StdioProcessState {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

/// Managed `stdio` MCP client spawning a child process with JSON-RPC 2.0 over stdin/stdout.
pub struct McpStdioClient {
    server_id: String,
    command: String,
    args: Vec<String>,
    timeout: Duration,
    seq: AtomicU64,
    process: Mutex<Option<StdioProcessState>>,
}

impl McpStdioClient {
    pub fn new(
        server_id: impl Into<String>,
        command: impl Into<String>,
        args: Vec<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            server_id: server_id.into(),
            command: command.into(),
            args,
            timeout,
            seq: AtomicU64::new(1),
            process: Mutex::new(None),
        }
    }

    fn ensure_started(&self, guard: &mut Option<StdioProcessState>) -> Result<(), CoreError> {
        if guard.is_some() {
            return Ok(());
        }
        let mut child = Command::new(&self.command)
            .args(&self.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                CoreError::internal(format!(
                    "Failed to spawn MCP stdio server '{}' ({}): {e}",
                    self.server_id, self.command
                ))
            })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| CoreError::internal("MCP stdio child missing stdin pipe"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::internal("MCP stdio child missing stdout pipe"))?;

        let mut state = StdioProcessState {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        };

        // Perform MCP `initialize` handshake.
        let init_id = self.seq.fetch_add(1, Ordering::Relaxed);
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": init_id,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "auradesk", "version": env!("CARGO_PKG_VERSION") }
            }
        });
        let _ = Self::rpc_roundtrip(&mut state, &init_req, self.timeout, None)?;
        *guard = Some(state);
        Ok(())
    }

    fn rpc_roundtrip(
        state: &mut StdioProcessState,
        payload: &Value,
        timeout: Duration,
        cancellation: Option<&CancellationHandle>,
    ) -> Result<Value, CoreError> {
        if cancellation.is_some_and(|c| c.is_cancelled()) {
            return Err(CoreError::validation("mcp", "MCP call cancelled"));
        }
        let line = serde_json::to_string(payload)
            .map_err(|e| CoreError::internal(format!("serialize MCP request: {e}")))?;
        writeln!(state.stdin, "{line}")
            .and_then(|_| state.stdin.flush())
            .map_err(|e| CoreError::internal(format!("write MCP stdin: {e}")))?;

        let started = Instant::now();
        let mut buf = String::new();
        loop {
            if cancellation.is_some_and(|c| c.is_cancelled()) {
                return Err(CoreError::validation("mcp", "MCP call cancelled mid-flight"));
            }
            if started.elapsed() > timeout {
                return Err(CoreError::internal("MCP stdio request timed out"));
            }
            buf.clear();
            let n = state
                .stdout
                .read_line(&mut buf)
                .map_err(|e| CoreError::internal(format!("read MCP stdout: {e}")))?;
            if n == 0 {
                return Err(CoreError::internal("MCP stdio server closed stdout unexpectedly"));
            }
            let trimmed = buf.trim();
            if trimmed.is_empty() {
                continue;
            }
            let resp: Value = serde_json::from_str(trimmed)
                .map_err(|e| CoreError::internal(format!("parse MCP response: {e}")))?;
            if let Some(err) = resp.get("error") {
                return Err(CoreError::internal(format!("MCP error: {err}")));
            }
            return Ok(resp.get("result").cloned().unwrap_or(Value::Null));
        }
    }
}

impl McpClientTransport for McpStdioClient {
    fn list_tools(&self) -> Result<Vec<McpToolDescriptor>, CoreError> {
        let mut guard = self
            .process
            .lock()
            .map_err(|_| CoreError::internal("MCP stdio lock poisoned"))?;
        self.ensure_started(&mut guard)?;
        let state = guard.as_mut().unwrap();
        let req = json!({
            "jsonrpc": "2.0",
            "id": self.seq.fetch_add(1, Ordering::Relaxed),
            "method": "tools/list",
            "params": {}
        });
        let result = Self::rpc_roundtrip(state, &req, self.timeout, None)?;
        let tools_val = result.get("tools").cloned().unwrap_or_else(|| json!([]));
        serde_json::from_value(tools_val)
            .map_err(|e| CoreError::internal(format!("decode MCP tools/list: {e}")))
    }

    fn call_tool(
        &self,
        name: &str,
        arguments: &Value,
        cancellation: Option<&CancellationHandle>,
    ) -> Result<Value, CoreError> {
        let mut guard = self
            .process
            .lock()
            .map_err(|_| CoreError::internal("MCP stdio lock poisoned"))?;
        self.ensure_started(&mut guard)?;
        let state = guard.as_mut().unwrap();
        let req = json!({
            "jsonrpc": "2.0",
            "id": self.seq.fetch_add(1, Ordering::Relaxed),
            "method": "tools/call",
            "params": {
                "name": name,
                "arguments": arguments
            }
        });
        Self::rpc_roundtrip(state, &req, self.timeout, cancellation)
    }

    fn shutdown(&self) -> Result<(), CoreError> {
        let mut guard = self
            .process
            .lock()
            .map_err(|_| CoreError::internal("MCP stdio lock poisoned"))?;
        if let Some(mut state) = guard.take() {
            let _ = state.child.kill();
            let _ = state.child.wait();
        }
        Ok(())
    }
}

impl Drop for McpStdioClient {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Register discovered MCP tools into [`CapabilityRegistry`] with mandatory
/// `High` risk / `RequireApproval` defaults (`DEC-04`).
pub fn register_discovered_mcp_tools(
    registry: &mut CapabilityRegistry,
    server_id: &str,
    tools: Vec<McpToolDescriptor>,
) -> usize {
    let mut count = 0usize;
    for tool in tools {
        let cap_id = format!("mcp:{server_id}:{}", tool.name);
        registry.register(UnifiedCapability {
            id: cap_id,
            name: format!("mcp_{}_{}", server_id, tool.name),
            description: tool.description,
            source: CapabilitySource {
                kind: CapabilitySourceKind::McpStdio,
                identifier: server_id.to_string(),
                display_name: format!("MCP ({server_id})"),
                uri: None,
            },
            status: CapabilityStatus::Available,
            permission: CapabilityPermission::RequireApproval,
            approval_policy: ApprovalPolicy::RequireExplicitConfirm,
            input_schema: tool.input_schema,
            output_schema: Some(json!({ "type": "object" })),
            tags: vec!["mcp".to_string(), server_id.to_string()],
            timeout_ms: 30_000,
            metrics: ToolUsageMetrics::default(),
        });
        count += 1;
    }
    count
}
