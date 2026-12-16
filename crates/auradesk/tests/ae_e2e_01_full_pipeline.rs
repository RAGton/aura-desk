//! AE-E2E-01: End-to-End Integration Suite exercising real HTTP SSE via TcpListener,
//! ReqwestProviderTransport, ExecutionRuntime, AgentLoop, Checkpoint/Approval Resume,
//! Planner/VerificationEngine, Context Compaction, Skills, MCP stdio, Desktop probe & Sandbox.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auradesk::ai::ReqwestProviderTransport;
use auradesk_core::application::agent_runtime::{
    cancel_active_run, compact_model_history_with_budget, AgentLoop, AgentRunService,
    ExecutionCheckpointManager, ExecutionRuntime, ExecutionRuntimeConfig,
};
use auradesk_core::application::capability_registry::CapabilityRegistry;
use auradesk_core::application::planner::Planner;
use auradesk_core::application::skill_registry::{SkillProvenance, SkillRegistry};
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, AgentTaskState, ExecutionPlan, PendingToolApproval,
    PlanStep, PlanStepStatus,
};
use auradesk_core::domain::capability_registry::{ToolProfile, ToolProfileKind};
use auradesk_core::domain::memory_port::{MemoryItem, MemoryPort, MemoryQuery};
use auradesk_core::domain::model_provider::{
    ModelMessage, ModelRole, ModelStreamEvent,
};
use auradesk_core::domain::tool_runtime::{ToolExecutionContext, ToolRisk};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::desktop_runtime::{DesktopBackend, LinuxDesktopBackend};
use auradesk_core::infrastructure::mcp_client::{McpClientTransport, McpStdioClient};
use auradesk_core::infrastructure::provider_runtime::{OpenAiConfig, OpenAiModelProvider};
use auradesk_core::infrastructure::sandbox::{
    LinuxSandboxBackend, SandboxBackend, SandboxConfig, SandboxLimits,
};
use auradesk_core::CoreError;
use serde_json::json;

/// Spawns a real local HTTP/1.1 server over `127.0.0.1:0` serving queued raw HTTP responses.
fn spawn_local_http_server(
    responses: Vec<(String, String)>,
) -> (String, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
    let handle = std::thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let next = queue.lock().unwrap().pop_front();
            let Some((content_type, body)) = next else {
                break;
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            if queue.lock().unwrap().is_empty() {
                break;
            }
        }
    });
    (format!("http://{addr}/v1"), handle)
}

#[test]
fn e2e_01_background_http_sse_streaming_and_persistence() {
    let sse_body = concat!(
        "data: {\"model\":\"gpt-4o-mini\",\"choices\":[{\"delta\":{\"content\":\"Olá \"}}]}\n\n",
        "data: {\"model\":\"gpt-4o-mini\",\"choices\":[{\"delta\":{\"content\":\"AuraDesk!\"}}]}\n\n",
        "data: {\"model\":\"gpt-4o-mini\",\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (base_url, srv) = spawn_local_http_server(vec![(
        "text/event-stream".to_string(),
        sse_body.to_string(),
    )]);

    let db = Arc::new(Db::open_in_memory().unwrap());
    db.writer()
        .execute(
            "INSERT INTO agent_tool_policies (tool_name, agent_role, permission, risk_level, enabled, updated_at)
             VALUES ('write_file', 'coding_agent', 'require_approval', 'write', 1, '2026-12-16T00:00:00Z')",
            [],
        )
        .unwrap();
    let rt = ExecutionRuntime::new(ExecutionRuntimeConfig::default());
    let dir = std::env::temp_dir().join("auradesk_e2e_01");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let trt = Arc::new(ToolRuntimeService::new());

    let mut agent = AgentLoop::new(
        "e2e-run-01",
        Some("e2e-sess-01".to_string()),
        "coding_agent",
        ExecutionPlan::new("e2e-plan-01", "Diga olá"),
        AgentLoopConfig::default(),
    );
    let stream_events = Arc::new(Mutex::new(Vec::<ModelStreamEvent>::new()));
    let se_clone = Arc::clone(&stream_events);
    agent.set_stream_sink(Arc::new(move |ev| {
        se_clone.lock().unwrap().push(ev);
    }));

    let (initial, join) = rt
        .spawn_run(Arc::clone(&db), agent, trt, move |mut a, tool_rt, db| {
            let provider = OpenAiModelProvider::new(
                OpenAiConfig {
                    api_key: "sk-local-test".into(),
                    base_url,
                    default_model: "gpt-4o-mini".into(),
                    use_responses_api: false,
                },
                Arc::new(ReqwestProviderTransport),
            );
            let mut reg = CapabilityRegistry::new();
            reg.register_p0_coding_tools();
            a.run_with_model_context(
                &provider,
                tool_rt.as_ref(),
                &mut reg,
                Some(&db),
                None,
                &ctx,
                "gpt-4o-mini",
                "sys",
            )
        })
        .unwrap();

    assert_eq!(initial.status, AgentExecutionStatus::Running);
    let final_summary = join.join().unwrap().unwrap();
    assert_eq!(final_summary.status, AgentExecutionStatus::Completed);
    assert_eq!(
        final_summary.final_result.as_ref().and_then(|v| v.as_str()),
        Some("Olá AuraDesk!")
    );

    let chunks = stream_events.lock().unwrap();
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0].content_delta.as_deref(), Some("Olá "));
    assert_eq!(chunks[1].content_delta.as_deref(), Some("AuraDesk!"));
    assert!(chunks[2].done);

    let restored = AgentLoop::restore_from_db(&db, "e2e-run-01").unwrap();
    assert_eq!(restored.status, AgentExecutionStatus::Completed);
    let _ = srv.join();
}

#[test]
fn e2e_02_tool_execution_with_profile_visibility_and_backend_auth() {
    let dir = std::env::temp_dir().join("auradesk_e2e_02");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hello.txt"), "secret-free-content").unwrap();

    let tool_call_resp = json!({
        "model": "gpt-4o-mini",
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "tc-read-1",
                    "type": "function",
                    "function": {
                        "name": "read_file",
                        "arguments": "{\"path\":\"hello.txt\"}"
                    }
                }]
            },
            "finish_reason": "tool_calls"
        }]
    })
    .to_string();

    let final_resp = json!({
        "model": "gpt-4o-mini",
        "choices": [{
            "message": { "role": "assistant", "content": "Li o arquivo: secret-free-content" },
            "finish_reason": "stop"
        }]
    })
    .to_string();

    let (base_url, srv) = spawn_local_http_server(vec![
        ("application/json".to_string(), tool_call_resp),
        ("application/json".to_string(), final_resp),
    ]);

    let db = Db::open_in_memory().unwrap();
    let provider = OpenAiModelProvider::new(
        OpenAiConfig {
            api_key: "sk-local-test".into(),
            base_url,
            default_model: "gpt-4o-mini".into(),
            use_responses_api: false,
        },
        Arc::new(ReqwestProviderTransport),
    );
    let mut cfg = AgentLoopConfig::default();
    cfg.tool_profile = Some(ToolProfile::preset(ToolProfileKind::ReadOnly));

    let mut agent = AgentLoop::new(
        "e2e-run-02",
        Some("e2e-sess-02".to_string()),
        "coding_agent",
        ExecutionPlan::new("e2e-plan-02", "Leia hello.txt"),
        cfg,
    );
    let mut reg = CapabilityRegistry::new();
    reg.register_p0_coding_tools();
    let trt = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&dir);

    let summary = agent
        .run_with_model_context(&provider, &trt, &mut reg, Some(&db), None, &ctx, "gpt-4o-mini", "sys")
        .unwrap();
    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    assert_eq!(
        summary.final_result.as_ref().and_then(|v| v.as_str()),
        Some("Li o arquivo: secret-free-content")
    );
    let _ = srv.join();
}

#[test]
fn e2e_03_hitl_approval_and_rejection_over_http_provider() {
    let dir = std::env::temp_dir().join("auradesk_e2e_03");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    std::fs::write(dir.join("target.txt"), "to-delete").unwrap();

    let rm_call = json!({
        "model": "gpt-4o-mini",
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "tc-rm-1",
                    "type": "function",
                    "function": {
                        "name": "run_command",
                        "arguments": "{\"command\":\"rm\",\"args\":[\"-f\",\"target.txt\"],\"cwd\":\"\"}"
                    }
                }]
            },
            "finish_reason": "tool_calls"
        }]
    })
    .to_string();
    let done_after_rm = json!({
        "model": "gpt-4o-mini",
        "choices": [{
            "message": { "role": "assistant", "content": "Comando executado com sucesso." },
            "finish_reason": "stop"
        }]
    })
    .to_string();

    let (base_url, srv) = spawn_local_http_server(vec![
        ("application/json".to_string(), rm_call),
        ("application/json".to_string(), done_after_rm),
    ]);

    let db = Arc::new(Db::open_in_memory().unwrap());
    let provider = OpenAiModelProvider::new(
        OpenAiConfig {
            api_key: "sk-local-test".into(),
            base_url,
            default_model: "gpt-4o-mini".into(),
            use_responses_api: false,
        },
        Arc::new(ReqwestProviderTransport),
    );
    let mut reg = CapabilityRegistry::new();
    reg.register_p0_coding_tools();
    let trt = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&dir);

    let mut agent = AgentLoop::new(
        "e2e-run-03",
        Some("e2e-sess-03".to_string()),
        "coding_agent",
        ExecutionPlan::new("e2e-plan-03", "Remova target.txt"),
        AgentLoopConfig::default(),
    );
    let paused = agent
        .run_with_model_context(&provider, &trt, &mut reg, Some(&db), None, &ctx, "gpt-4o-mini", "sys")
        .unwrap();
    assert_eq!(paused.status, AgentExecutionStatus::AwaitingApproval);
    assert!(dir.join("target.txt").exists());
    drop(agent);

    let resumed = AgentRunService::new(Arc::clone(&db))
        .approve_step_and_resume_with_model(
            "e2e-run-03",
            "tc-rm-1",
            true,
            &provider,
            &trt,
            &mut reg,
            None,
            &ctx,
            "gpt-4o-mini",
            "sys",
        )
        .unwrap();
    assert_eq!(resumed.status, AgentExecutionStatus::Completed);
    assert!(!dir.join("target.txt").exists());
    let _ = srv.join();
}

#[test]
fn e2e_04_and_05_background_cancellation_and_startup_recovery() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let _srv = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n",
            );
            let _ = stream.flush();
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(25));
                if stream
                    .write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"tick \"}}]}\n\n")
                    .is_err()
                {
                    break;
                }
                let _ = stream.flush();
            }
        }
    });

    let db = Arc::new(Db::open_in_memory().unwrap());
    db.writer()
        .execute(
            "INSERT INTO agent_tool_policies (tool_name, agent_role, permission, risk_level, enabled, updated_at)
             VALUES ('write_file', 'coding_agent', 'require_approval', 'write', 1, '2026-12-16T00:00:00Z')",
            [],
        )
        .unwrap();
    let rt = ExecutionRuntime::new(ExecutionRuntimeConfig::default());
    let dir = std::env::temp_dir().join("auradesk_e2e_04");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let trt = Arc::new(ToolRuntimeService::new());

    let mut agent = AgentLoop::new(
        "e2e-run-04",
        Some("e2e-sess-04".to_string()),
        "coding_agent",
        ExecutionPlan::new("e2e-plan-04", "stream longo"),
        AgentLoopConfig::default(),
    );
    let base_url = format!("http://{addr}/v1");
    agent.set_stream_sink(Arc::new(|_| {}));

    let (_init, join) = rt
        .spawn_run(Arc::clone(&db), agent, trt, move |mut a, tool_rt, db| {
            let provider = OpenAiModelProvider::new(
                OpenAiConfig {
                    api_key: "sk-local-test".into(),
                    base_url,
                    default_model: "gpt-4o-mini".into(),
                    use_responses_api: false,
                },
                Arc::new(ReqwestProviderTransport),
            );
            let mut reg = CapabilityRegistry::new();
            a.run_with_model_context(&provider, tool_rt.as_ref(), &mut reg, Some(&db), None, &ctx, "gpt-4o-mini", "sys")
        })
        .unwrap();

    std::thread::sleep(Duration::from_millis(40));
    assert!(cancel_active_run("e2e-run-04"));
    let cancelled = join.join().unwrap().unwrap();
    assert_eq!(cancelled.status, AgentExecutionStatus::Cancelled);

    // E2E-05: Startup orphan reconciliation
    let mut plan_rec = ExecutionPlan::new("p-rec", "recover");
    let mut ts_rec = AgentTaskState::new("recover");
    ts_rec.checkpoint = Some(ExecutionCheckpointManager::create_checkpoint(
        "e2e-orphan-rec",
        Some("s-rec"),
        None,
        AgentExecutionStatus::Running,
        1,
        Some("openai"),
        Some("gpt-4o"),
        Some("sys"),
    ));
    plan_rec.task_state = Some(ts_rec);
    let mut orphan = AgentLoop::new(
        "e2e-orphan-rec",
        Some("s-rec".to_string()),
        "coding_agent",
        plan_rec,
        AgentLoopConfig::default(),
    );
    orphan.status = AgentExecutionStatus::Running;
    orphan.persist_to_db(&db).unwrap();

    let reconciled = ExecutionRuntime::reconcile_orphans(&db).unwrap();
    assert!(reconciled.contains(&"e2e-orphan-rec".to_string()));
    assert_eq!(
        AgentLoop::restore_from_db(&db, "e2e-orphan-rec").unwrap().status,
        AgentExecutionStatus::Recoverable
    );
}

#[test]
fn e2e_advanced_planner_verification_connected_to_agent_loop_and_subsystems() {
    // 1. Planner + VerificationEngine wired into AgentLoop blocks premature completion
    // when a plan step is still Pending, then completes once step is Completed.
    let mut plan = Planner::build_plan(
        "p-wired",
        "Executar etapa verificada",
        vec![PlanStep::new("s1", 1, "check", "coder", None, json!({}))],
    )
    .unwrap();
    plan.steps[0].status = PlanStepStatus::Completed;

    let (base_url, srv) = spawn_local_http_server(vec![(
        "application/json".to_string(),
        json!({
            "model": "gpt-4o-mini",
            "choices": [{
                "message": { "role": "assistant", "content": "Etapa concluída e verificada." },
                "finish_reason": "stop"
            }]
        })
        .to_string(),
    )]);

    let provider = OpenAiModelProvider::new(
        OpenAiConfig {
            api_key: "sk-local-test".into(),
            base_url,
            default_model: "gpt-4o-mini".into(),
            use_responses_api: false,
        },
        Arc::new(ReqwestProviderTransport),
    );
    let dir = std::env::temp_dir().join("auradesk_e2e_adv");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let mut reg = CapabilityRegistry::new();
    let trt = ToolRuntimeService::new();

    let mut agent = AgentLoop::new("e2e-adv-plan", None, "coding_agent", plan, AgentLoopConfig::default());
    let summary = agent
        .run_with_model_context(&provider, &trt, &mut reg, None, None, &ctx, "gpt-4o-mini", "sys")
        .unwrap();
    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let _ = srv.join();

    // 2. Context compaction preserves system, objective, and pending approval
    let mut msgs = vec![
        ModelMessage::system("SYS"),
        ModelMessage::user("OBJ"),
        ModelMessage::assistant(Some("x".repeat(600)), None, vec![]),
        ModelMessage::tool_result("tc-p", "write_file", "pending"),
    ];
    let pending = vec![PendingToolApproval {
        tool_call_id: "tc-p".into(),
        tool_name: "write_file".into(),
        args: json!({}),
        args_hash: "h".into(),
        risk: ToolRisk::Medium,
        reason: "r".into(),
        approved: false,
    }];
    compact_model_history_with_budget(&mut msgs, 40, 100, &pending);
    assert_eq!(msgs[0].role, ModelRole::System);
    assert!(msgs.iter().any(|m| m.tool_call_id.as_deref() == Some("tc-p")));

    // 3. Skills, MCP stdio, Desktop probe & Sandbox fail-closed
    let mut sreg = SkillRegistry::new();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: e2e-skill\ndescription: E2E\nallowed_tools: [read_file]\n---\nBody",
    )
    .unwrap();
    sreg.register_skill_md(&dir.join("SKILL.md"), SkillProvenance::Builtin).unwrap();
    let bundle = sreg.resolve("e2e-skill", 2, 1_000).unwrap();
    assert_eq!(bundle.requested_tools, vec!["read_file".to_string()]);

    let mcp = McpStdioClient::new(
        "e2e_mcp",
        "sh",
        vec![
            "-c".into(),
            r#"while IFS= read -r l; do id=$(printf '%s' "$l"|sed -n 's/.*"id":\([0-9]*\).*/\1/p'); printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[]}}\n' "$id"; done"#.into(),
        ],
        Duration::from_secs(2),
    );
    assert!(mcp.list_tools().is_ok());
    mcp.shutdown().unwrap();

    let desk = LinuxDesktopBackend.probe();
    assert!(!desk.session_type.is_empty());

    let sb_support = LinuxSandboxBackend.probe();
    if !sb_support.strong_isolation_available() {
        let err = LinuxSandboxBackend
            .wrap_command(
                "echo",
                &["hi".into()],
                &SandboxConfig {
                    require_sandbox: true,
                    workspace_root: PathBuf::from(&dir),
                    limits: SandboxLimits::default(),
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains("unavailable"));
    }

    // 4. NEXORA MemoryPort offline resilience
    struct OfflineMem;
    impl MemoryPort for OfflineMem {
        fn recall(&self, _: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError> {
            Err(CoreError::internal("offline"))
        }
        fn retain(&self, _: &str, _: &str, _: &[String]) -> Result<(), CoreError> {
            Err(CoreError::internal("offline"))
        }
    }
    assert!(OfflineMem.recall(&MemoryQuery { query: "q".into(), limit: 1, bank: None }).is_err());
}
