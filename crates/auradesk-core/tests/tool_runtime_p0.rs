//! Security, sandbox, policy, and contract tests for Phase 2 P0 Tool Runtime.
//!
//! Run with: cargo test -p auradesk-core --test tool_runtime_p0 --locked

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

use auradesk_core::application::agents::AgentOrchestratorService;
use auradesk_core::application::capability_registry::{
    CapabilityRegistry, CapabilityRegistryService,
};
use auradesk_core::application::tool_runtime::{ToolRuntimeService, P0_TOOL_NAMES};
use auradesk_core::domain::agent_runtime::CancellationHandle;
use auradesk_core::domain::capability_registry::ToolExecutionDecision;
use auradesk_core::domain::tool_runtime::{
    classify_tool_risk, ToolExecutionContext, ToolInput, ToolRisk, ERR_APPROVAL_REQUIRED,
    ERR_COMMAND_CANCELLED, ERR_COMMAND_TIMEOUT, ERR_CONCURRENT_MODIFICATION, ERR_FILE_TOO_LARGE,
    ERR_PATCH_CONTEXT_MISMATCH, ERR_PATH_TRAVERSAL, ERR_POLICY_DENIED, ERR_SYMLINK_ESCAPE,
    ERR_UNSUPPORTED_PROJECT,
};
use auradesk_core::infrastructure::db::Db;
use serde_json::json;
use uuid::Uuid;

struct TempWorkspace {
    root: PathBuf,
    outside: PathBuf,
}

impl TempWorkspace {
    fn new() -> Self {
        let id = Uuid::new_v4();
        let base = std::env::temp_dir().join(format!("auradesk-p0-test-{id}"));
        let root = base.join("workspace");
        let outside = base.join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        Self { root, outside }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.root.join(rel)).unwrap()
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        if let Some(parent) = self.root.parent() {
            let _ = fs::remove_dir_all(parent);
        }
    }
}

fn setup_registry() -> CapabilityRegistry {
    let mut reg = CapabilityRegistry::new();
    reg.register_builtin_tools();
    reg.register_p0_coding_tools();
    reg
}

#[test]
fn p0_tools_registered_alongside_19_builtin_tools() {
    let db = Db::open_in_memory().unwrap();
    let service = CapabilityRegistryService::load_unified(&db).unwrap();
    let reg = service.registry();

    for name in P0_TOOL_NAMES {
        let cap = reg
            .find(name)
            .unwrap_or_else(|| panic!("missing P0 tool in registry: {name}"));
        assert!(cap.id.starts_with("p0:"));
        assert!(!cap.description.is_empty());
    }

    // All 19 original domain tools remain intact.
    assert!(reg.find("get_task").is_some());
    assert!(reg.find("propose_create_task").is_some());
    assert!(reg.find("approve_proposal").is_some());
    assert!(reg.len() >= 19 + 2 + P0_TOOL_NAMES.len());
}

#[test]
fn path_traversal_blocked() {
    let ws = TempWorkspace::new();
    fs::write(ws.outside.join("secret.txt"), "top-secret").unwrap();

    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("read_file", json!({ "path": "../outside/secret.txt" })),
        &ctx,
    );
    assert!(!res.success);
    assert_eq!(res.error.unwrap().code, ERR_PATH_TRAVERSAL);

    let abs_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("read_file", json!({ "path": "/etc/passwd" })),
        &ctx,
    );
    assert!(!abs_res.success);
    assert_eq!(abs_res.error.unwrap().code, ERR_PATH_TRAVERSAL);

    let write_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "write_file",
            json!({ "path": "../outside/pwned.txt", "content": "nope" }),
        ),
        &ctx,
    );
    assert!(!write_res.success);
    assert_eq!(write_res.error.unwrap().code, ERR_PATH_TRAVERSAL);
    assert!(!ws.outside.join("pwned.txt").exists());
}

#[cfg(unix)]
#[test]
fn symlink_escape_blocked() {
    let ws = TempWorkspace::new();
    let secret = ws.outside.join("outside_secret.txt");
    fs::write(&secret, "secret-data").unwrap();
    std::os::unix::fs::symlink(&secret, ws.root.join("escape_link.txt")).unwrap();
    std::os::unix::fs::symlink(&ws.outside, ws.root.join("escape_dir")).unwrap();

    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let read_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("read_file", json!({ "path": "escape_link.txt" })),
        &ctx,
    );
    assert!(!read_res.success);
    assert_eq!(read_res.error.unwrap().code, ERR_SYMLINK_ESCAPE);

    let write_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "write_file",
            json!({ "path": "escape_dir/hacked.txt", "content": "bad" }),
        ),
        &ctx,
    );
    assert!(!write_res.success);
    assert_eq!(write_res.error.unwrap().code, ERR_SYMLINK_ESCAPE);
    assert!(!ws.outside.join("hacked.txt").exists());
}

#[test]
fn edit_and_apply_patch_reject_divergent_context() {
    let ws = TempWorkspace::new();
    ws.write("src/lib.rs", "fn hello() {\n    println!(\"v1\");\n}\n");

    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let edit_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "edit_file",
            json!({
                "path": "src/lib.rs",
                "old_text": "println!(\"nonexistent\")",
                "new_text": "println!(\"v2\")"
            }),
        ),
        &ctx,
    );
    assert!(!edit_res.success);
    assert_eq!(edit_res.error.unwrap().code, ERR_PATCH_CONTEXT_MISMATCH);

    let bad_patch = "\
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,3 +1,3 @@
 fn hello() {
-    println!(\"wrong\");
+    println!(\"v2\");
 }
";
    let patch_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "apply_patch",
            json!({ "path": "src/lib.rs", "patch": bad_patch }),
        ),
        &ctx,
    );
    assert!(!patch_res.success);
    assert_eq!(patch_res.error.unwrap().code, ERR_PATCH_CONTEXT_MISMATCH);
    assert_eq!(
        ws.read("src/lib.rs"),
        "fn hello() {\n    println!(\"v1\");\n}\n"
    );

    // Valid patch succeeds atomically.
    let good_patch = "\
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,3 +1,3 @@
 fn hello() {
-    println!(\"v1\");
+    println!(\"v2\");
 }
";
    let ok_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "apply_patch",
            json!({ "path": "src/lib.rs", "patch": good_patch }),
        ),
        &ctx,
    );
    assert!(ok_res.success);
    assert_eq!(
        ws.read("src/lib.rs"),
        "fn hello() {\n    println!(\"v2\");\n}\n"
    );
}

#[test]
fn concurrent_modification_detected() {
    let ws = TempWorkspace::new();
    ws.write("config.toml", "version = 1\n");

    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let read_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("read_file", json!({ "path": "config.toml" })),
        &ctx,
    );
    assert!(read_res.success);
    let initial_sha = read_res.data.unwrap()["sha256"]
        .as_str()
        .unwrap()
        .to_string();

    // Simulate another process modifying the file before agent writes.
    ws.write("config.toml", "version = 2\n");

    let stale_write = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "write_file",
            json!({
                "path": "config.toml",
                "content": "version = 3\n",
                "expected_sha256": initial_sha
            }),
        ),
        &ctx,
    );
    assert!(!stale_write.success);
    assert_eq!(stale_write.error.unwrap().code, ERR_CONCURRENT_MODIFICATION);
    assert_eq!(ws.read("config.toml"), "version = 2\n");

    let create_only_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "write_file",
            json!({
                "path": "config.toml",
                "content": "overwrite",
                "create_only": true
            }),
        ),
        &ctx,
    );
    assert!(!create_only_res.success);
    assert_eq!(
        create_only_res.error.unwrap().code,
        ERR_CONCURRENT_MODIFICATION
    );
}

#[test]
fn large_files_rejected_cleanly() {
    let ws = TempWorkspace::new();
    ws.write("big.txt", &"x".repeat(2048));

    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let mut ctx = ToolExecutionContext::new(&ws.root);
    ctx.max_read_bytes = 512;
    ctx.max_write_bytes = 512;

    let read_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("read_file", json!({ "path": "big.txt" })),
        &ctx,
    );
    assert!(!read_res.success);
    assert_eq!(read_res.error.unwrap().code, ERR_FILE_TOO_LARGE);

    let write_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "write_file",
            json!({ "path": "big2.txt", "content": "y".repeat(1024) }),
        ),
        &ctx,
    );
    assert!(!write_res.success);
    assert_eq!(write_res.error.unwrap().code, ERR_FILE_TOO_LARGE);
}

#[test]
fn command_timeout_cancellation_exit_code_and_truncation() {
    let ws = TempWorkspace::new();
    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();

    // 1. Timeout
    let ctx = ToolExecutionContext::new(&ws.root);
    let timeout_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "run_command",
            json!({ "command": "sleep", "args": ["5"], "cwd": "", "timeout_ms": 100 }),
        ),
        &ctx,
    );
    assert!(!timeout_res.success);
    assert_eq!(timeout_res.error.unwrap().code, ERR_COMMAND_TIMEOUT);

    // 2. Cancellation
    let cancel = CancellationHandle::new();
    let cancel_bg = cancel.clone();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        cancel_bg.cancel();
    });
    let cancel_ctx = ToolExecutionContext::new(&ws.root).with_cancellation(cancel);
    let cancel_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "run_command",
            json!({ "command": "sleep", "args": ["5"], "cwd": "", "timeout_ms": 5000 }),
        ),
        &cancel_ctx,
    );
    assert!(!cancel_res.success);
    assert_eq!(cancel_res.error.unwrap().code, ERR_COMMAND_CANCELLED);

    // 3. Real exit code and separate stdout/stderr capture (requires approval for sh -c).
    let approved_ctx = ToolExecutionContext::new(&ws.root).with_approved(true);
    let exit_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "run_command",
            json!({
                "command": "sh",
                "args": ["-c", "echo out-line; echo err-line >&2; exit 7"],
                "cwd": ""
            }),
        ),
        &approved_ctx,
    );
    assert!(exit_res.success);
    assert_eq!(exit_res.metadata.exit_code, Some(7));
    let data = exit_res.data.unwrap();
    assert_eq!(data["exitCode"], 7);
    assert!(data["stdout"].as_str().unwrap().contains("out-line"));
    assert!(data["stderr"].as_str().unwrap().contains("err-line"));

    // 4. Truncation of stdout/stderr
    let mut small_ctx = ToolExecutionContext::new(&ws.root).with_approved(true);
    small_ctx.max_output_bytes = 64;
    let trunc_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "run_command",
            json!({
                "command": "sh",
                "args": ["-c", "i=0; while [ $i -lt 50 ]; do echo '0123456789'; echo 'err987654321' >&2; i=$((i+1)); done"],
                "cwd": ""
            }),
        ),
        &small_ctx,
    );
    assert!(trunc_res.success);
    assert!(trunc_res.metadata.truncated);
    let tdata = trunc_res.data.unwrap();
    assert_eq!(tdata["stdoutTruncated"], true);
    assert_eq!(tdata["stderrTruncated"], true);
    assert!(tdata["stdout"].as_str().unwrap().len() <= 64);
    assert!(tdata["stderr"].as_str().unwrap().len() <= 64);
}

#[test]
fn background_child_process_status_and_terminate() {
    let ws = TempWorkspace::new();
    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root).with_approved(true);

    let spawn_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "run_command",
            json!({
                "command": "sleep",
                "args": ["30"],
                "cwd": "",
                "background": true
            }),
        ),
        &ctx,
    );
    assert!(spawn_res.success);
    let pid_str = spawn_res.data.unwrap()["processId"]
        .as_str()
        .unwrap()
        .to_string();

    let status_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("process_status", json!({ "process_id": pid_str })),
        &ctx,
    );
    assert!(status_res.success);
    assert_eq!(status_res.data.unwrap()["running"], true);

    let term_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("process_terminate", json!({ "process_id": pid_str })),
        &ctx,
    );
    assert!(term_res.success);
    assert_eq!(term_res.data.unwrap()["terminated"], true);

    let after_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("process_status", json!({ "process_id": pid_str })),
        &ctx,
    );
    assert!(after_res.success);
    assert_eq!(after_res.data.unwrap()["running"], false);
}

#[test]
fn git_readonly_preserves_preexisting_changes() {
    let ws = TempWorkspace::new();
    assert!(Command::new("git")
        .args(["init", "-q"])
        .current_dir(&ws.root)
        .status()
        .unwrap()
        .success());
    Command::new("git")
        .args(["config", "user.email", "test@auradesk.local"])
        .current_dir(&ws.root)
        .status()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "AuraDesk Test"])
        .current_dir(&ws.root)
        .status()
        .unwrap();

    ws.write("tracked.txt", "line1\n");
    Command::new("git")
        .args(["add", "tracked.txt"])
        .current_dir(&ws.root)
        .status()
        .unwrap();
    Command::new("git")
        .args(["commit", "-q", "-m", "initial commit"])
        .current_dir(&ws.root)
        .status()
        .unwrap();

    // Pre-existing dirty state: modified tracked + untracked file.
    ws.write("tracked.txt", "line1\nlocal-user-edit\n");
    ws.write("untracked.txt", "keep-me\n");

    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let status_res = runtime.execute(&mut reg, None, ToolInput::new("git_status", json!({})), &ctx);
    assert!(status_res.success);
    let sdata = status_res.data.unwrap();
    assert_eq!(sdata["clean"], false);
    assert_eq!(sdata["modified"][0]["path"], "tracked.txt");
    assert_eq!(sdata["untracked"][0], "untracked.txt");

    let diff_res = runtime.execute(&mut reg, None, ToolInput::new("git_diff", json!({})), &ctx);
    assert!(diff_res.success);
    assert!(diff_res.data.unwrap()["diff"]
        .as_str()
        .unwrap()
        .contains("local-user-edit"));

    let log_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("git_log", json!({ "limit": 5 })),
        &ctx,
    );
    assert!(log_res.success);
    assert_eq!(log_res.data.unwrap()["commits"][0]["subject"], "initial commit");

    // Pre-existing edits must remain untouched.
    assert_eq!(ws.read("tracked.txt"), "line1\nlocal-user-edit\n");
    assert_eq!(ws.read("untracked.txt"), "keep-me\n");
}

#[test]
fn policy_denial_and_argument_aware_approval_enforced() {
    let ws = TempWorkspace::new();
    let db = Db::open_in_memory().unwrap();
    let orchestrator = AgentOrchestratorService::new(&db);
    orchestrator
        .set_tool_policy("read_file", "deny", true)
        .unwrap();

    let mut service = CapabilityRegistryService::load_unified(&db).unwrap();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    ws.write("hello.txt", "hi");
    // Denied by DB policy even though read_file is normally Low risk.
    let denied = runtime.execute(
        service.registry_mut(),
        Some(&db),
        ToolInput::new("read_file", json!({ "path": "hello.txt" })),
        &ctx,
    );
    assert!(!denied.success);
    assert_eq!(denied.metadata.decision, ToolExecutionDecision::Deny);
    assert_eq!(denied.error.unwrap().code, ERR_POLICY_DENIED);

    // Argument-aware risk escalation: write_file to .env requires approval.
    assert_eq!(
        classify_tool_risk("write_file", &json!({ "path": ".env", "content": "KEY=1" })),
        ToolRisk::High
    );
    assert_eq!(
        classify_tool_risk(
            "run_command",
            &json!({ "command": "git", "args": ["push", "origin", "main"], "cwd": "" })
        ),
        ToolRisk::Critical
    );

    let need_approval = runtime.execute(
        service.registry_mut(),
        Some(&db),
        ToolInput::new("write_file", json!({ "path": ".env", "content": "KEY=1" })),
        &ctx,
    );
    assert!(!need_approval.success);
    assert_eq!(
        need_approval.metadata.decision,
        ToolExecutionDecision::RequireApproval
    );
    assert_eq!(need_approval.metadata.risk, ToolRisk::High);
    assert_eq!(need_approval.error.unwrap().code, ERR_APPROVAL_REQUIRED);
    assert!(!ws.root.join(".env").exists());

    // Once approved, it proceeds.
    let approved_ctx = ToolExecutionContext::new(&ws.root).with_approved(true);
    let allowed = runtime.execute(
        service.registry_mut(),
        Some(&db),
        ToolInput::new("write_file", json!({ "path": ".env", "content": "KEY=1" })),
        &approved_ctx,
    );
    assert!(allowed.success);
    assert_eq!(ws.read(".env"), "KEY=1");
}

#[test]
fn search_find_list_and_inspect_result_structured_contracts() {
    let ws = TempWorkspace::new();
    ws.write("src/a.rs", "pub fn needle() {}\n");
    ws.write("src/b.rs", "pub fn other() {}\n");

    let mut reg = setup_registry();
    let runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let list_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("list_files", json!({ "recursive": true })),
        &ctx,
    );
    assert!(list_res.success);
    assert!(!list_res.metadata.started_at.is_empty());
    assert!(!list_res.metadata.finished_at.is_empty());

    let search_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("search_text", json!({ "query": "needle" })),
        &ctx,
    );
    assert!(search_res.success);
    assert_eq!(search_res.data.unwrap()["matches"][0]["path"], "src/a.rs");

    let find_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("find_files", json!({ "pattern": "*.rs" })),
        &ctx,
    );
    assert!(find_res.success);
    assert_eq!(find_res.data.unwrap()["files"].as_array().unwrap().len(), 2);

    let inspect_res = runtime.execute(
        &mut reg,
        None,
        ToolInput::new(
            "inspect_result",
            json!({
                "exit_code": 1,
                "stdout": "",
                "stderr": "error[E0308]: mismatched types\nwarning: unused variable"
            }),
        ),
        &ctx,
    );
    assert!(inspect_res.success);
    let idata = inspect_res.data.unwrap();
    assert_eq!(idata["passed"], false);
    assert_eq!(idata["errorCount"], 1);
    assert_eq!(idata["warningCount"], 1);

    let unsupported_tests = runtime.execute(
        &mut reg,
        None,
        ToolInput::new("run_tests", json!({})),
        &ctx,
    );
    assert!(!unsupported_tests.success);
    assert_eq!(
        unsupported_tests.error.unwrap().code,
        ERR_UNSUPPORTED_PROJECT
    );
}
