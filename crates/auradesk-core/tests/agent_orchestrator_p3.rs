//! Acceptance tests for Phase 3: ModelProvider + AgentLoop orchestrator
//! (`OBSERVE -> PLAN -> ACT -> VERIFY -> REPLAN`) and MiniMax M3/M3.1 adapter.
//!
//! Run with: cargo test -p auradesk-core --test agent_orchestrator_p3 --locked

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use auradesk_core::application::agent_runtime::{AgentLoop, AgentRunService};
use auradesk_core::application::agents::AgentOrchestratorService;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentCycleStage, AgentEventType, AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::ai::{ReasoningEffort, ThinkingMode};
use auradesk_core::domain::model_provider::{
    ModelError, ModelErrorKind, ModelMessage, ModelProvider, ModelRequest, ModelResponse,
    ModelRole, ModelToolCall, TokenUsage,
};
use auradesk_core::domain::tool_runtime::{
    ToolExecutionContext, ToolResult, ERR_INVALID_INPUT, ERR_NOT_FOUND, ERR_POLICY_DENIED,
};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::minimax_provider::{
    MiniMaxConfig, MiniMaxModelProvider, MiniMaxTransport,
};
use serde_json::{json, Value};
use uuid::Uuid;

struct TempWs {
    root: PathBuf,
}

impl TempWs {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("auradesk-p3-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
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

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct MockProvider {
    turns: Mutex<VecDeque<Result<ModelResponse, ModelError>>>,
    seen_requests: Arc<Mutex<Vec<ModelRequest>>>,
    delay_ms: u64,
}

impl MockProvider {
    fn new(turns: Vec<Result<ModelResponse, ModelError>>) -> Self {
        Self {
            turns: Mutex::new(VecDeque::from(turns)),
            seen_requests: Arc::new(Mutex::new(Vec::new())),
            delay_ms: 0,
        }
    }

    fn with_delay(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    fn requests(&self) -> Vec<ModelRequest> {
        self.seen_requests.lock().unwrap().clone()
    }
}

impl ModelProvider for MockProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        self.seen_requests.lock().unwrap().push(request.clone());
        if self.delay_ms > 0 {
            thread::sleep(Duration::from_millis(self.delay_ms));
        }
        self.turns
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| {
                Err(ModelError::new(
                    ModelErrorKind::Internal,
                    "MockProvider exhausted",
                    false,
                ))
            })
    }
}

fn resp_text(text: &str, reasoning: Option<&str>) -> Result<ModelResponse, ModelError> {
    Ok(ModelResponse {
        content: Some(text.to_string()),
        reasoning_content: reasoning.map(str::to_string),
        tool_calls: Vec::new(),
        finish_reason: Some("stop".to_string()),
        usage: Some(TokenUsage {
            prompt_tokens: 10,
            completion_tokens: 5,
            total_tokens: 15,
        }),
        model: Some("MiniMax-M3.1-Flash".to_string()),
    })
}

fn resp_calls(
    calls: Vec<(&str, &str, Value)>,
    reasoning: Option<&str>,
) -> Result<ModelResponse, ModelError> {
    Ok(ModelResponse {
        content: None,
        reasoning_content: reasoning.map(str::to_string),
        tool_calls: calls
            .into_iter()
            .map(|(id, name, arguments)| ModelToolCall {
                id: id.to_string(),
                name: name.to_string(),
                arguments,
            })
            .collect(),
        finish_reason: Some("tool_calls".to_string()),
        usage: None,
        model: Some("MiniMax-M3.1-Flash".to_string()),
    })
}

fn make_agent(run_id: &str, goal: &str, config: AgentLoopConfig) -> AgentLoop {
    AgentLoop::new(
        run_id,
        None,
        "coding_agent",
        ExecutionPlan::new(format!("plan-{run_id}"), goal),
        config,
    )
}

#[test]
fn case_01_textual_response_without_tool_call() {
    let ws = TempWs::new();
    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let provider = MockProvider::new(vec![resp_text("Resposta direta verificada.", None)]);
    let mut agent = make_agent("run-01", "Explique o objetivo", AgentLoopConfig::default());

    let summary = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System prompt",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    assert_eq!(summary.final_result, Some(json!("Resposta direta verificada.")));
    let ts = agent.plan.task_state.as_ref().unwrap();
    assert_eq!(ts.stage, AgentCycleStage::Completed);
    assert_eq!(ts.termination_reason.as_deref(), Some("completed_direct_response"));
    assert!(ts.evidence.is_empty());
}

#[test]
fn case_02_and_15_and_16_single_tool_call_id_evidence_and_persistence() {
    let ws = TempWs::new();
    ws.write("src/main.rs", "fn main() { println!(\"ok\"); }\n");

    let db = Arc::new(Db::open_in_memory().unwrap());
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let provider = MockProvider::new(vec![
        resp_calls(
            vec![("call_read_1", "read_file", json!({ "path": "src/main.rs" }))],
            Some("Need to inspect main.rs first."),
        ),
        resp_text("src/main.rs prints ok.", None),
    ]);

    let mut agent = make_agent("run-02", "Leia src/main.rs", AgentLoopConfig::default());
    let summary = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System prompt",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let ts = agent.plan.task_state.as_ref().unwrap();
    assert_eq!(ts.termination_reason.as_deref(), Some("completed_with_evidence"));
    assert_eq!(ts.evidence.len(), 1);
    assert_eq!(ts.evidence[0].tool_call_id, "call_read_1");
    assert!(ts.evidence[0].success);

    // Tool result message associated with exact tool_call_id.
    let tool_msg = ts
        .messages
        .iter()
        .find(|m| m.role == ModelRole::Tool)
        .unwrap();
    assert_eq!(tool_msg.tool_call_id.as_deref(), Some("call_read_1"));
    let parsed_tr: ToolResult = serde_json::from_str(tool_msg.content.as_deref().unwrap()).unwrap();
    assert!(parsed_tr.success);
    assert!(parsed_tr.data.unwrap()["content"]
        .as_str()
        .unwrap()
        .contains("println!"));

    // Persisted and restorable from SQLite.
    let restored = AgentLoop::restore_from_db(&db, "run-02").unwrap();
    assert_eq!(restored.status, AgentExecutionStatus::Completed);
    assert_eq!(restored.plan.task_state.as_ref().unwrap().evidence.len(), 1);
    let events = AgentRunService::new(Arc::clone(&db))
        .list_events(Some("run-02"), 50)
        .unwrap();
    assert!(events.iter().any(|e| e.event_type == "tool_invoked"));
    assert!(events.iter().any(|e| e.event_type == "run_completed"));
}

#[test]
fn case_03_and_17_multiple_tool_calls_and_partial_failure() {
    let ws = TempWs::new();
    ws.write("exists.txt", "hello");

    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let provider = MockProvider::new(vec![
        resp_calls(
            vec![
                ("call_a", "read_file", json!({ "path": "exists.txt" })),
                ("call_b", "read_file", json!({ "path": "missing.txt" })),
            ],
            None,
        ),
        resp_text("exists.txt found; missing.txt does not exist.", None),
    ]);

    let mut agent = make_agent("run-03", "Compare exists e missing", AgentLoopConfig::default());
    let summary = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let ts = agent.plan.task_state.as_ref().unwrap();
    assert_eq!(ts.evidence.len(), 2);
    assert!(ts.evidence[0].success);
    assert!(!ts.evidence[1].success);
    assert_eq!(ts.evidence[1].error_code.as_deref(), Some(ERR_NOT_FOUND));

    let reqs = provider.requests();
    let second_turn_msgs = &reqs[1].messages;
    let tool_msgs: Vec<&ModelMessage> = second_turn_msgs
        .iter()
        .filter(|m| m.role == ModelRole::Tool)
        .collect();
    assert_eq!(tool_msgs.len(), 2);
    assert_eq!(tool_msgs[0].tool_call_id.as_deref(), Some("call_a"));
    assert_eq!(tool_msgs[1].tool_call_id.as_deref(), Some("call_b"));
}

#[test]
fn case_04_05_08_09_invalid_args_unknown_tool_failure_and_replan() {
    let ws = TempWs::new();
    ws.write("real.txt", "verified-content");

    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let provider = MockProvider::new(vec![
        // Invalid args (missing path), unknown tool, and missing file.
        resp_calls(
            vec![
                ("c1", "read_file", json!({})),
                ("c2", "nonexistent_tool", json!({})),
                ("c3", "read_file", json!({ "path": "nope.txt" })),
            ],
            None,
        ),
        // Replans after observing structured errors and reads real.txt.
        resp_calls(vec![("c4", "read_file", json!({ "path": "real.txt" }))], None),
        resp_text("Recovered and read real.txt: verified-content", None),
    ]);

    let mut agent = make_agent("run-04", "Recuperar apos erros", AgentLoopConfig::default());
    let summary = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let ts = agent.plan.task_state.as_ref().unwrap();
    assert_eq!(ts.evidence.len(), 4);
    assert_eq!(ts.evidence[0].error_code.as_deref(), Some(ERR_INVALID_INPUT));
    assert_eq!(ts.evidence[1].error_code.as_deref(), Some(ERR_NOT_FOUND));
    assert_eq!(ts.evidence[2].error_code.as_deref(), Some(ERR_NOT_FOUND));
    assert!(ts.evidence[3].success);
}

#[test]
fn case_06_policy_engine_denial_enforced() {
    let ws = TempWs::new();
    ws.write("secret.txt", "abc");

    let db = Db::open_in_memory().unwrap();
    AgentOrchestratorService::new(&db)
        .set_tool_policy("read_file", "deny", true)
        .unwrap();

    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let provider = MockProvider::new(vec![
        resp_calls(vec![("c_deny", "read_file", json!({ "path": "secret.txt" }))], None),
        resp_text("read_file was denied by policy.", None),
    ]);

    let mut agent = make_agent("run-06", "Ler secret.txt", AgentLoopConfig::default());
    let summary = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let ts = agent.plan.task_state.as_ref().unwrap();
    assert_eq!(ts.evidence[0].error_code.as_deref(), Some(ERR_POLICY_DENIED));
}

#[test]
fn case_07_pending_approval_bound_to_exact_args_and_resumes() {
    let ws = TempWs::new();
    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let provider = MockProvider::new(vec![
        resp_calls(
            vec![(
                "call_env",
                "write_file",
                json!({ "path": ".env", "content": "TOKEN=safe" }),
            )],
            None,
        ),
        resp_text("Wrote .env after approval.", None),
    ]);

    let mut agent = make_agent("run-07", "Criar .env", AgentLoopConfig::default());
    let paused = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(paused.status, AgentExecutionStatus::AwaitingApproval);
    assert!(!ws.root.join(".env").exists());
    assert_eq!(
        agent.plan.task_state.as_ref().unwrap().pending_approvals.len(),
        1
    );

    // Tampering with pending args must fail hash verification.
    let mut tampered = AgentLoop::restore_from_db(&db, "run-07").unwrap();
    tampered.plan.task_state.as_mut().unwrap().pending_approvals[0].args =
        json!({ "path": ".env", "content": "TOKEN=evil" });
    assert!(tampered.approve_pending_tool_call("call_env").is_err());

    // Approving original call allows execution on resume.
    agent.approve_pending_tool_call("call_env").unwrap();
    let resumed = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(resumed.status, AgentExecutionStatus::Completed);
    assert_eq!(ws.read(".env"), "TOKEN=safe");
    assert!(agent
        .events
        .iter()
        .any(|e| e.event_type == AgentEventType::AwaitingApproval));
    assert!(agent
        .events
        .iter()
        .any(|e| e.event_type == AgentEventType::Resumed));
}

#[test]
fn case_10_11_12_13_no_progress_max_iterations_deadline_and_cancellation() {
    let ws = TempWs::new();
    ws.write("f.txt", "data");
    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    // 10. Repeated identical call without progress
    let repeat_provider = MockProvider::new(vec![
        resp_calls(vec![("r1", "read_file", json!({ "path": "f.txt" }))], None),
        resp_calls(vec![("r2", "read_file", json!({ "path": "f.txt" }))], None),
        resp_calls(vec![("r3", "read_file", json!({ "path": "f.txt" }))], None),
    ]);
    let repeat_cfg = AgentLoopConfig {
        max_no_progress_repeats: 2,
        ..Default::default()
    };
    let mut a1 = make_agent("run-10", "Loop", repeat_cfg);
    let s1 = a1
        .run_with_model(
            &repeat_provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();
    assert_eq!(s1.status, AgentExecutionStatus::Failed);
    assert_eq!(
        a1.plan.task_state.as_ref().unwrap().termination_reason.as_deref(),
        Some("no_progress_repeated_tool_call")
    );

    // 11. Max iterations limit
    let iter_provider = MockProvider::new(vec![
        resp_calls(vec![("i1", "list_files", json!({}))], None),
        resp_calls(vec![("i2", "find_files", json!({ "pattern": "*.txt" }))], None),
        resp_calls(vec![("i3", "read_file", json!({ "path": "f.txt" }))], None),
    ]);
    let iter_cfg = AgentLoopConfig {
        max_iterations: 2,
        ..Default::default()
    };
    let mut a2 = make_agent("run-11", "Iter limit", iter_cfg);
    let s2 = a2
        .run_with_model(
            &iter_provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();
    assert_eq!(s2.status, AgentExecutionStatus::Failed);
    assert_eq!(
        a2.plan.task_state.as_ref().unwrap().termination_reason.as_deref(),
        Some("max_iterations_exceeded")
    );

    // 12. Deadline exceeded
    let slow_provider = MockProvider::new(vec![
        resp_calls(vec![("d1", "list_files", json!({}))], None),
        resp_text("too late", None),
    ])
    .with_delay(80);
    let dl_cfg = AgentLoopConfig {
        total_deadline_ms: 40,
        ..Default::default()
    };
    let mut a3 = make_agent("run-12", "Deadline", dl_cfg);
    let s3 = a3
        .run_with_model(
            &slow_provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();
    assert_eq!(s3.status, AgentExecutionStatus::Failed);
    assert_eq!(
        a3.plan.task_state.as_ref().unwrap().termination_reason.as_deref(),
        Some("deadline_exceeded")
    );

    // 13. Cancellation
    let cancel_provider = MockProvider::new(vec![
        resp_calls(vec![("x1", "list_files", json!({}))], None),
        resp_text("should not run", None),
    ])
    .with_delay(80);
    let mut a4 = make_agent("run-13", "Cancel", AgentLoopConfig::default());
    let handle = a4.cancel_handle();
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        handle.cancel();
    });
    let s4 = a4
        .run_with_model(
            &cancel_provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();
    assert_eq!(s4.status, AgentExecutionStatus::Cancelled);
}

#[test]
fn case_14_reasoning_content_preserved_separately_across_turns() {
    let ws = TempWs::new();
    ws.write("doc.md", "notes");
    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let provider = MockProvider::new(vec![
        resp_calls(
            vec![("t1", "read_file", json!({ "path": "doc.md" }))],
            Some("PRIVATE_THOUGHT_STEP_1"),
        ),
        resp_text("Done.", Some("PRIVATE_THOUGHT_STEP_2")),
    ]);

    let mut agent = make_agent("run-14", "Read doc", AgentLoopConfig::default());
    let summary = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            None,
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(summary.final_result, Some(json!("Done.")));
    let reqs = provider.requests();
    let assistant_turn1 = reqs[1]
        .messages
        .iter()
        .find(|m| m.role == ModelRole::Assistant)
        .unwrap();
    assert_eq!(
        assistant_turn1.reasoning_content.as_deref(),
        Some("PRIVATE_THOUGHT_STEP_1")
    );
    assert!(assistant_turn1.content.is_none());
}

#[test]
fn case_18_provider_unavailable_and_malformed_response() {
    let ws = TempWs::new();
    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    for (id, kind) in [
        ("run-18a", ModelErrorKind::Unavailable),
        ("run-18b", ModelErrorKind::MalformedResponse),
    ] {
        let provider = MockProvider::new(vec![Err(ModelError::new(kind, "boom", true))]);
        let mut agent = make_agent(id, "Fail cleanly", AgentLoopConfig::default());
        let summary = agent
            .run_with_model(
                &provider,
                &tool_runtime,
                reg_svc.registry_mut(),
                None,
                &ctx,
                "MiniMax-M3.1-Flash",
                "System",
            )
            .unwrap();
        assert_eq!(summary.status, AgentExecutionStatus::Failed);
        assert!(summary.error.is_some());
    }
}

struct FakeMiniMaxTransport {
    captured_bodies: Arc<Mutex<Vec<Value>>>,
    responses: Mutex<VecDeque<(u16, Value)>>,
}

impl FakeMiniMaxTransport {
    fn new(responses: Vec<(u16, Value)>) -> Self {
        Self {
            captured_bodies: Arc::new(Mutex::new(Vec::new())),
            responses: Mutex::new(VecDeque::from(responses)),
        }
    }
}

impl MiniMaxTransport for FakeMiniMaxTransport {
    fn post_chat_completions(
        &self,
        _url: &str,
        _api_key: &str,
        body: &Value,
    ) -> Result<(u16, Value), ModelError> {
        self.captured_bodies.lock().unwrap().push(body.clone());
        Ok(self.responses.lock().unwrap().pop_front().unwrap())
    }
}

#[test]
fn minimax_adapter_enforces_m31_recipe_and_tool_calling_roundtrip() {
    let ws = TempWs::new();
    ws.write("README.md", "AuraDesk Harness");
    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let transport = FakeMiniMaxTransport::new(vec![
        (
            200,
            json!({
                "model": "MiniMax-M3.1-Flash",
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": "",
                        "reasoning_content": "Inspect README first.",
                        "tool_calls": [{
                            "id": "mm_call_1",
                            "type": "function",
                            "function": {
                                "name": "read_file",
                                "arguments": "{\"path\":\"README.md\"}"
                            }
                        }]
                    }
                }],
                "usage": { "prompt_tokens": 20, "completion_tokens": 12, "total_tokens": 32 }
            }),
        ),
        (
            200,
            json!({
                "model": "MiniMax-M3.1-Flash",
                "choices": [{
                    "finish_reason": "stop",
                    "message": {
                        "role": "assistant",
                        "content": "README says AuraDesk Harness.",
                        "reasoning_content": "Verified content."
                    }
                }]
            }),
        ),
    ]);

    let captured = Arc::clone(&transport.captured_bodies);
    let provider = MiniMaxModelProvider::new(MiniMaxConfig::new("test-nonprod-key"), transport);

    // Direct request check for M3.1 recipe fields.
    let cfg = AgentLoopConfig {
        max_tokens: Some(1024),
        ..Default::default()
    };
    let mut agent = make_agent("run-mm", "Read README.md", cfg);
    let summary = agent
        .run_with_model(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    assert_eq!(
        summary.final_result,
        Some(json!("README says AuraDesk Harness."))
    );

    let bodies = captured.lock().unwrap();
    assert_eq!(bodies.len(), 2);
    // M3/M3.1 recipe: no temperature, max_completion_tokens present, tools serialized.
    assert!(bodies[0].get("temperature").is_none());
    assert_eq!(bodies[0]["max_completion_tokens"], 1024);
    assert!(bodies[0]["tools"].as_array().unwrap().len() >= 16);

    // Second turn must preserve reasoning_content on assistant message and link tool_call_id.
    let turn2_msgs = bodies[1]["messages"].as_array().unwrap();
    let assistant_msg = turn2_msgs
        .iter()
        .find(|m| m["role"] == "assistant")
        .unwrap();
    assert_eq!(assistant_msg["reasoning_content"], "Inspect README first.");
    let tool_msg = turn2_msgs.iter().find(|m| m["role"] == "tool").unwrap();
    assert_eq!(tool_msg["tool_call_id"], "mm_call_1");

    // Verify M3.1 thinking disabled -> adaptive fallback and error mappings.
    let err_transport = FakeMiniMaxTransport::new(vec![
        (401, json!({ "error": { "message": "bad key" } })),
        (429, json!({ "error": { "message": "rate limit" } })),
        (
            200,
            json!({
                "choices": [{ "message": { "role": "assistant", "tool_calls": [{ "id": "1", "function": { "name": "read_file", "arguments": "{broken" } }] } }]
            }),
        ),
    ]);
    let err_provider =
        MiniMaxModelProvider::new(MiniMaxConfig::new("test-nonprod-key"), err_transport);
    let req = ModelRequest {
        model: "MiniMax-M3.1-Flash".to_string(),
        messages: vec![ModelMessage::user("hi")],
        tools: Vec::new(),
        max_tokens: Some(512),
        temperature: Some(0.5),
        reasoning_effort: Some(ReasoningEffort::High),
        thinking: Some(ThinkingMode::Disabled),
    };
    let body = auradesk_core::infrastructure::minimax_provider::build_minimax_request_body(&req);
    assert!(body.get("temperature").is_none());
    assert_eq!(body["reasoning_effort"], "high");
    assert_eq!(body["thinking"]["type"], "adaptive");

    assert_eq!(
        err_provider.generate(&req).unwrap_err().kind,
        ModelErrorKind::AuthFailed
    );
    assert_eq!(
        err_provider.generate(&req).unwrap_err().kind,
        ModelErrorKind::RateLimited
    );
    assert_eq!(
        err_provider.generate(&req).unwrap_err().kind,
        ModelErrorKind::MalformedResponse
    );
}
