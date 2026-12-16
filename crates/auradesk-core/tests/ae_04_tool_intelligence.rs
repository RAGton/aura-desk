//! AE-04: Tool Profiles, Visibility vs Authorization, Output Truncation,
//! Concurrency Policy & Outbound MCP Client tests.

use std::time::Duration;

use auradesk_core::application::agent_runtime::can_execute_parallel_batch;
use auradesk_core::application::capability_registry::{
    CapabilityRegistry, CapabilityVisibilityResolver,
};
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::capability_registry::{
    CapabilityPermission, ToolProfile, ToolProfileKind,
};
use auradesk_core::domain::model_provider::ModelToolCall;
use auradesk_core::domain::tool_runtime::{
    ToolConcurrencyPolicy, ToolExecutionContext, ToolInput, ToolOutputTruncator,
    TruncationStrategy, ERR_POLICY_DENIED,
};
use auradesk_core::infrastructure::mcp_client::{
    register_discovered_mcp_tools, McpClientTransport, McpStdioClient, McpToolDescriptor,
};
use serde_json::json;

#[test]
fn tool_profile_controls_visibility_and_rejects_conflicting_lists() {
    let mut reg = CapabilityRegistry::new();
    reg.register_p0_coding_tools();

    let ro = CapabilityVisibilityResolver::resolve(
        &reg,
        &ToolProfile::preset(ToolProfileKind::ReadOnly),
        true,
    )
    .unwrap();
    assert!(ro.visible.iter().any(|c| c.name == "read_file"));
    assert!(!ro.visible.iter().any(|c| c.name == "write_file"));
    assert!(!ro.visible.iter().any(|c| c.name == "run_command"));

    let no_tools = CapabilityVisibilityResolver::resolve(
        &reg,
        &ToolProfile::preset(ToolProfileKind::FullCoding),
        false,
    )
    .unwrap();
    assert!(no_tools.visible.is_empty());

    let invalid = ToolProfile {
        kind: ToolProfileKind::Custom,
        enabled_tools: Some(vec!["read_file".into()]),
        disabled_tools: Some(vec!["write_file".into()]),
        skill_requested_tools: vec![],
    };
    assert!(CapabilityVisibilityResolver::resolve(&reg, &invalid, true).is_err());
}

#[test]
fn visibility_never_bypasses_runtime_authorization() {
    let mut reg = CapabilityRegistry::new();
    reg.register_p0_coding_tools();

    // Even when `run_command` is visible in Minimal profile, backend authorization
    // still blocks dangerous flags / requires approval.
    let minimal = CapabilityVisibilityResolver::resolve(
        &reg,
        &ToolProfile::preset(ToolProfileKind::Minimal),
        true,
    )
    .unwrap();
    assert!(minimal.visible.iter().any(|c| c.name == "run_command"));

    let dir = std::env::temp_dir().join("auradesk_ae04_auth");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let trt = ToolRuntimeService::new();

    let res = trt.execute(
        &mut reg,
        None,
        ToolInput::new("run_command", json!({ "command": "rm", "args": ["-rf", "/"], "cwd": "" })),
        &ctx,
    );
    assert!(!res.success);
    let code = res.error.unwrap().code;
    assert!(
        code == ERR_POLICY_DENIED || code == auradesk_core::domain::tool_runtime::ERR_APPROVAL_REQUIRED,
        "unexpected error code: {code}"
    );
}

#[test]
fn output_truncator_redacts_secrets_and_emits_explicit_notice() {
    let raw = format!(
        "HEADER sk-proj-Qr7Lm9Np2Xz4Bv8Kw3Jy6Ht5Fc1Gd0Sa2Ve8Ui\n{}",
        "A".repeat(2000)
    );
    let prepared = ToolOutputTruncator::prepare(&raw, 60, TruncationStrategy::HeadAndTail);
    assert!(prepared.metadata.truncated);
    assert!(!prepared.raw_output_redacted.contains("sk-proj-Qr7Lm9Np2Xz4Bv8Kw3Jy6Ht5Fc1Gd0Sa2Ve8Ui"));
    assert!(prepared.model_output.contains("[REDACTED:"));
    assert!(prepared.model_output.contains("[OUTPUT TRUNCATED:"));
}

#[test]
fn concurrency_policy_blocks_parallel_mutations_and_excess_reads() {
    let reads = vec![
        ModelToolCall { id: "1".into(), name: "read_file".into(), arguments: json!({}) },
        ModelToolCall { id: "2".into(), name: "read_file".into(), arguments: json!({}) },
    ];
    assert!(can_execute_parallel_batch(&reads));

    let mixed = vec![
        ModelToolCall { id: "1".into(), name: "read_file".into(), arguments: json!({}) },
        ModelToolCall { id: "2".into(), name: "write_file".into(), arguments: json!({}) },
    ];
    assert!(!can_execute_parallel_batch(&mixed));
    assert!(!ToolConcurrencyPolicy::for_tool("run_command").is_parallel_safe());
}

#[test]
fn mcp_stdio_client_discovers_calls_and_cleans_up_child_process() {
    // Lightweight inline POSIX sh JSON-RPC 2.0 server responding to initialize, tools/list, tools/call.
    let script = r#"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *initialize*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}\n' "$id"
      ;;
    *tools/list*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"echo","description":"Echo args"}]}}\n' "$id"
      ;;
    *tools/call*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"ok":true}}\n' "$id"
      ;;
  esac
done
"#;
    let client = McpStdioClient::new(
        "test_mcp",
        "sh",
        vec!["-c".to_string(), script.to_string()],
        Duration::from_secs(3),
    );
    let tools = client.list_tools().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "echo");

    let call_res = client.call_tool("echo", &json!({"msg": "hi"}), None).unwrap();
    assert_eq!(call_res["ok"], true);
    client.shutdown().unwrap();

    // Verify registered MCP tools default to RequireApproval (never bypass Permission Manager).
    let mut reg = CapabilityRegistry::new();
    let count = register_discovered_mcp_tools(
        &mut reg,
        "test_mcp",
        vec![McpToolDescriptor {
            name: "echo".into(),
            description: "Echo".into(),
            input_schema: json!({"type": "object"}),
        }],
    );
    assert_eq!(count, 1);
    let cap = reg.find("mcp_test_mcp_echo").unwrap();
    assert_eq!(cap.permission, CapabilityPermission::RequireApproval);
}
