//! Integration tests for UX-AGENT-06B:
//! Verifies `ReasoningEffort` parsing (`extra_high` -> `XHigh`), forwarding through
//! `AgentLoopConfig -> AgentLoop -> ModelRequest -> MiniMaxModelProvider`, and
//! omission on models without reasoning-effort support.

use std::sync::{Arc, Mutex};

use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::ai::ReasoningEffort;
use auradesk_core::domain::model_provider::ModelError;
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::minimax_provider::{
    MiniMaxConfig, MiniMaxModelProvider, MiniMaxTransport,
};
use serde_json::{json, Value};

#[derive(Clone)]
struct CaptureTransport {
    bodies: Arc<Mutex<Vec<Value>>>,
}

impl MiniMaxTransport for CaptureTransport {
    fn post_chat_completions(
        &self,
        _url: &str,
        _api_key: &str,
        body: &Value,
    ) -> Result<(u16, Value), ModelError> {
        self.bodies.lock().unwrap().push(body.clone());
        Ok((
            200,
            json!({
                "model": body["model"],
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "ok" }
                }]
            }),
        ))
    }
}

#[test]
fn agent_loop_forwards_reasoning_effort_to_supported_model_and_omits_for_unsupported() {
    assert_eq!(
        ReasoningEffort::from_str("extra_high"),
        Some(ReasoningEffort::XHigh)
    );
    assert_eq!(ReasoningEffort::from_str("xhigh"), Some(ReasoningEffort::XHigh));
    assert_eq!(ReasoningEffort::from_str("low"), Some(ReasoningEffort::Low));
    assert_eq!(
        ReasoningEffort::from_str("medium"),
        Some(ReasoningEffort::Medium)
    );
    assert_eq!(ReasoningEffort::from_str("high"), Some(ReasoningEffort::High));

    let db = Db::open_in_memory().unwrap();
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ws = std::env::temp_dir();
    let ctx = ToolExecutionContext::new(&ws);

    let bodies = Arc::new(Mutex::new(Vec::new()));
    let provider = MiniMaxModelProvider::new(
        MiniMaxConfig::new("test-key"),
        CaptureTransport {
            bodies: Arc::clone(&bodies),
        },
    );

    // 1. Supported model (MiniMax-M3.1) with extra_high (XHigh) -> sends "reasoning_effort": "xhigh"
    let mut agent_m31 = AgentLoop::new(
        "run-effort-m31",
        None,
        "coding_agent",
        ExecutionPlan::new("plan-m31", "Test reasoning effort"),
        AgentLoopConfig {
            reasoning_effort: ReasoningEffort::from_str("extra_high"),
            ..AgentLoopConfig::default()
        },
    );
    let summary_m31 = agent_m31
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            "MiniMax-M3.1",
            "System",
        )
        .unwrap();
    assert_eq!(summary_m31.status, AgentExecutionStatus::Completed);

    // 2. Non-M3.1 model (MiniMax-M2.5) -> must omit reasoning_effort
    let mut agent_m25 = AgentLoop::new(
        "run-effort-m25",
        None,
        "coding_agent",
        ExecutionPlan::new("plan-m25", "Test unsupported model"),
        AgentLoopConfig {
            reasoning_effort: Some(ReasoningEffort::High),
            ..AgentLoopConfig::default()
        },
    );
    let summary_m25 = agent_m25
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            "MiniMax-M2.5",
            "System",
        )
        .unwrap();
    assert_eq!(summary_m25.status, AgentExecutionStatus::Completed);

    let recorded = bodies.lock().unwrap();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0]["model"], json!("MiniMax-M3.1"));
    assert_eq!(recorded[0]["reasoning_effort"], json!("xhigh"));
    assert_eq!(recorded[1]["model"], json!("MiniMax-M2.5"));
    assert!(
        recorded[1].get("reasoning_effort").is_none(),
        "unsupported model must not receive reasoning_effort"
    );
}
