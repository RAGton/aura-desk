//! OS-level Sandbox Backend abstraction (`AE-09`, `DEC-15`).
//!
//! Probes real Linux/NixOS host capabilities (`bwrap`, `unshare`, `prlimit`,
//! unprivileged user namespaces) and enforces fail-closed semantics when
//! `require_sandbox = true` and isolation cannot be guaranteed.

use std::path::PathBuf;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Resource limits applied to sandboxed child processes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxLimits {
    /// Maximum CPU time in seconds (`RLIMIT_CPU`).
    pub max_cpu_seconds: Option<u64>,
    /// Maximum address space / memory in bytes (`RLIMIT_AS`).
    pub max_memory_bytes: Option<u64>,
    /// Maximum number of child processes (`RLIMIT_NPROC`).
    pub max_processes: Option<u64>,
    /// Disable network access inside the sandbox (`--unshare-net`).
    pub disable_network: bool,
    /// Mount host root read-only (`--ro-bind / /`) with writable workspace bind.
    pub read_only_root: bool,
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            max_cpu_seconds: Some(60),
            max_memory_bytes: Some(1024 * 1024 * 1024),
            max_processes: Some(32),
            disable_network: true,
            read_only_root: true,
        }
    }
}

/// Configuration for executing a command inside [`SandboxBackend`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxConfig {
    /// If true, fail closed when OS isolation is unavailable on the host.
    pub require_sandbox: bool,
    /// Authorized workspace root mounted read-write inside the sandbox.
    pub workspace_root: PathBuf,
    /// Resource and network limits.
    pub limits: SandboxLimits,
}

/// Detected OS sandbox capabilities on the current host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxSupport {
    /// Whether Bubblewrap (`bwrap`) is installed on `PATH`.
    pub bwrap_available: bool,
    /// Whether `unshare` is installed on `PATH`.
    pub unshare_available: bool,
    /// Whether `prlimit` is installed on `PATH`.
    pub prlimit_available: bool,
    /// Whether unprivileged user namespaces are permitted by the kernel.
    pub user_namespaces_supported: bool,
}

impl SandboxSupport {
    /// Whether strong filesystem + namespace isolation is available.
    pub fn strong_isolation_available(&self) -> bool {
        (self.bwrap_available || self.unshare_available) && self.user_namespaces_supported
    }
}

/// Abstraction over OS-level process sandboxing.
pub trait SandboxBackend: Send + Sync {
    /// Probe real host sandbox support.
    fn probe(&self) -> SandboxSupport;

    /// Wrap `(program, args)` in the sandbox or fail closed if required and unavailable.
    fn wrap_command(
        &self,
        program: &str,
        args: &[String],
        config: &SandboxConfig,
    ) -> Result<(String, Vec<String>), CoreError>;
}

/// Linux / NixOS sandbox backend using `bwrap` / `unshare` + `prlimit`.
#[derive(Debug, Default)]
pub struct LinuxSandboxBackend;

impl LinuxSandboxBackend {
    /// Wrap `(program, args)` using a pre-probed [`SandboxSupport`] snapshot.
    pub fn wrap_with_support(
        support: &SandboxSupport,
        program: &str,
        args: &[String],
        config: &SandboxConfig,
    ) -> Result<(String, Vec<String>), CoreError> {
        let mut inner_prog = program.to_string();
        let mut inner_args = args.to_vec();

        if support.prlimit_available
            && (config.limits.max_cpu_seconds.is_some()
                || config.limits.max_memory_bytes.is_some()
                || config.limits.max_processes.is_some())
        {
            let mut prlimit_args = Vec::new();
            if let Some(cpu) = config.limits.max_cpu_seconds {
                prlimit_args.push(format!("--cpu={cpu}"));
            }
            if let Some(mem) = config.limits.max_memory_bytes {
                prlimit_args.push(format!("--as={mem}"));
            }
            if let Some(nproc) = config.limits.max_processes {
                prlimit_args.push(format!("--nproc={nproc}"));
            }
            prlimit_args.push("--".to_string());
            prlimit_args.push(inner_prog);
            prlimit_args.extend(inner_args);
            inner_prog = "prlimit".to_string();
            inner_args = prlimit_args;
        }

        if support.bwrap_available && support.user_namespaces_supported {
            let ws = config.workspace_root.to_string_lossy().to_string();
            let mut bwrap_args = vec!["--die-with-parent".to_string(), "--unshare-pid".to_string()];
            if config.limits.disable_network {
                bwrap_args.push("--unshare-net".to_string());
            }
            if config.limits.read_only_root {
                bwrap_args.extend(["--ro-bind".to_string(), "/".to_string(), "/".to_string()]);
            }
            bwrap_args.extend(["--bind".to_string(), ws.clone(), ws]);
            bwrap_args.push("--".to_string());
            bwrap_args.push(inner_prog);
            bwrap_args.extend(inner_args);
            return Ok(("bwrap".to_string(), bwrap_args));
        }

        if support.unshare_available && support.user_namespaces_supported {
            let mut unshare_args = vec!["--user".to_string(), "--pid".to_string(), "--fork".to_string()];
            if config.limits.disable_network {
                unshare_args.push("--net".to_string());
            }
            unshare_args.push("--".to_string());
            unshare_args.push(inner_prog);
            unshare_args.extend(inner_args);
            return Ok(("unshare".to_string(), unshare_args));
        }

        if config.require_sandbox {
            return Err(CoreError::validation(
                "sandbox",
                "OS sandbox required (require_sandbox=true) but Bubblewrap/user-namespaces are unavailable on this host",
            ));
        }

        Ok((inner_prog, inner_args))
    }
}

impl SandboxBackend for LinuxSandboxBackend {
    fn probe(&self) -> SandboxSupport {
        let bwrap_available = command_on_path("bwrap");
        let unshare_available = command_on_path("unshare");
        let prlimit_available = command_on_path("prlimit");
        let user_namespaces_supported = if unshare_available {
            Command::new("unshare")
                .args(["--user", "--", "true"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        } else {
            false
        };
        SandboxSupport {
            bwrap_available,
            unshare_available,
            prlimit_available,
            user_namespaces_supported,
        }
    }

    fn wrap_command(
        &self,
        program: &str,
        args: &[String],
        config: &SandboxConfig,
    ) -> Result<(String, Vec<String>), CoreError> {
        let support = self.probe();
        Self::wrap_with_support(&support, program, args, config)
    }
}

fn command_on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join(bin).is_file())
        })
        .unwrap_or(false)
}
