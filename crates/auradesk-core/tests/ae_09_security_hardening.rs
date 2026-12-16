//! AE-09: Reliability, Security & Production Hardening tests.

use std::path::PathBuf;

use auradesk_core::application::capability_registry::CapabilityRegistry;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::secret_scanner::SecretScanner;
use auradesk_core::domain::tool_runtime::{
    ToolExecutionContext, ToolInput, ERR_APPROVAL_REQUIRED, ERR_PATH_TRAVERSAL, ERR_POLICY_DENIED,
};
use auradesk_core::infrastructure::sandbox::{
    LinuxSandboxBackend, SandboxBackend, SandboxConfig, SandboxLimits, SandboxSupport,
};
use serde_json::json;

#[test]
fn sandbox_fails_closed_when_required_and_host_lacks_isolation() {
    let unsupported = SandboxSupport {
        bwrap_available: false,
        unshare_available: true,
        prlimit_available: true,
        user_namespaces_supported: false,
    };
    let cfg = SandboxConfig {
        require_sandbox: true,
        workspace_root: PathBuf::from("/tmp/ws"),
        limits: SandboxLimits::default(),
    };
    let err = LinuxSandboxBackend::wrap_with_support(
        &unsupported,
        "echo",
        &["hi".into()],
        &cfg,
    )
    .unwrap_err();
    assert!(err.to_string().contains("unavailable"));
}

#[test]
fn sandbox_wraps_with_bwrap_and_prlimit_when_supported() {
    let supported = SandboxSupport {
        bwrap_available: true,
        unshare_available: true,
        prlimit_available: true,
        user_namespaces_supported: true,
    };
    let cfg = SandboxConfig {
        require_sandbox: true,
        workspace_root: PathBuf::from("/tmp/ws"),
        limits: SandboxLimits::default(),
    };
    let (prog, args) = LinuxSandboxBackend::wrap_with_support(
        &supported,
        "cargo",
        &["test".into()],
        &cfg,
    )
    .unwrap();
    assert_eq!(prog, "bwrap");
    assert!(args.contains(&"--unshare-net".to_string()));
    assert!(args.contains(&"--ro-bind".to_string()));
    assert!(args.contains(&"prlimit".to_string()));
    assert!(args.contains(&"cargo".to_string()));

    // Also verify real host probe runs without panicking.
    let _probe = LinuxSandboxBackend.probe();
}

#[test]
fn abuse_suite_blocks_traversal_and_sensitive_commands_and_redacts_secrets() {
    let dir = std::env::temp_dir().join("auradesk_ae09_abuse");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let trt = ToolRuntimeService::new();
    let mut reg = CapabilityRegistry::new();
    reg.register_p0_coding_tools();

    // Path traversal blocked
    let trav = trt.execute(
        &mut reg,
        None,
        ToolInput::new("read_file", json!({ "path": "../../../etc/passwd" })),
        &ctx,
    );
    assert!(!trav.success);
    assert_eq!(trav.error.unwrap().code, ERR_PATH_TRAVERSAL);

    // Dangerous command never auto-allowed
    let rm = trt.execute(
        &mut reg,
        None,
        ToolInput::new("run_command", json!({ "command": "rm", "args": ["-rf", "/"], "cwd": "" })),
        &ctx,
    );
    assert!(!rm.success);
    let code = rm.error.unwrap().code;
    assert!(code == ERR_APPROVAL_REQUIRED || code == ERR_POLICY_DENIED);

    // Secret redaction strips credentials
    let scanner = SecretScanner::new();
    let redacted = scanner.redact("token=ghp_k9M2pQ8rT4vW7zN3xJ6bL1cH5dF0sA9eU2iO");
    assert!(!redacted.contains("ghp_k9M2pQ8rT4vW7zN3xJ6bL1cH5dF0sA9eU2iO"));
    assert!(redacted.contains("[REDACTED:"));
}
