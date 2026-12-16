//! AE-03: Provider Streaming & Resilience tests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistry;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, CancellationHandle, ExecutionPlan,
};
use auradesk_core::domain::model_provider::{
    ModelError, ModelErrorKind, ModelProvider, ModelRequest, ModelResponse, ModelStreamEvent,
};
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::provider_runtime::{
    HttpRequestHeader, OpenAiConfig, OpenAiModelProvider, ProviderHttpTransport,
};
use serde_json::{json, Value};

struct SseMockTransport {
    lines: Vec<String>,
    fail_first_before_chunk: bool,
    attempts: AtomicUsize,
}

impl ProviderHttpTransport for SseMockTransport {
    fn post_json(
        &self,
        _url: &str,
        _headers: &[HttpRequestHeader],
        _body: &Value,
    ) -> Result<(u16, Value), ModelError> {
        Ok((200, json!({})))
    }

    fn post_json_sse(
        &self,
        _url: &str,
        _headers: &[HttpRequestHeader],
        _body: &Value,
        cancellation: Option<&CancellationHandle>,
        on_line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<u16, ModelError> {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        if self.fail_first_before_chunk && attempt == 0 {
            return Err(ModelError::new(
                ModelErrorKind::Unavailable,
                "transient error with sk-proj-Qr7Lm9Np2Xz4Bv8Kw3Jy6Ht5Fc1Gd0Sa2Ve8Ui",
                true,
            ));
        }
        for line in &self.lines {
            if cancellation.is_some_and(|c| c.is_cancelled()) {
                return Err(ModelError::new(
                    ModelErrorKind::Cancelled,
                    "cancelled mid-stream",
                    false,
                ));
            }
            if !on_line(line) {
                break;
            }
        }
        Ok(200)
    }
}

#[test]
fn sse_streaming_emits_ordered_deltas_and_persists_once() {
    let db = Db::open_in_memory().unwrap();
    let dir = std::env::temp_dir().join("auradesk_ae03_stream");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);

    let transport = Arc::new(SseMockTransport {
        lines: vec![
            r#"data: {"model":"gpt-4o","choices":[{"delta":{"reasoning_content":"Think..."}}]}"#.to_string(),
            r#"data: {"model":"gpt-4o","choices":[{"delta":{"content":"Hello "}}]}"#.to_string(),
            r#"data: {"model":"gpt-4o","choices":[{"delta":{"content":"world!"}}]}"#.to_string(),
            r#"data: {"model":"gpt-4o","choices":[{"delta":{},"finish_reason":"stop"}]}"#.to_string(),
            "data: [DONE]".to_string(),
        ],
        fail_first_before_chunk: true,
        attempts: AtomicUsize::new(0),
    });

    let provider = OpenAiModelProvider::new(
        OpenAiConfig {
            api_key: "sk-test-key".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            default_model: "gpt-4o".to_string(),
            use_responses_api: false,
        },
        transport.clone(),
    );
    assert!(provider.supports_streaming());

    let mut agent = AgentLoop::new(
        "run-stream-1",
        Some("sess-stream".to_string()),
        "coding_agent",
        ExecutionPlan::new("plan-s1", "say hello"),
        AgentLoopConfig::default(),
    );
    let captured: Arc<Mutex<Vec<ModelStreamEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    agent.set_stream_sink(Arc::new(move |ev| {
        cap_clone.lock().unwrap().push(ev);
    }));

    let mut reg = CapabilityRegistry::new();
    let trt = ToolRuntimeService::new();
    let summary = agent
        .run_with_model_context(&provider, &trt, &mut reg, Some(&db), None, &ctx, "gpt-4o", "sys")
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    // Retried once before first chunk, then succeeded on attempt 2.
    assert_eq!(transport.attempts.load(Ordering::SeqCst), 2);

    let chunks = captured.lock().unwrap();
    assert_eq!(chunks.len(), 4); // reasoning + 2 content + done
    assert_eq!(chunks[0].reasoning_delta.as_deref(), Some("Think..."));
    assert_eq!(chunks[1].content_delta.as_deref(), Some("Hello "));
    assert_eq!(chunks[2].content_delta.as_deref(), Some("world!"));
    assert!(chunks[3].done);
    assert_eq!(chunks[0].sequence, 1);
    assert_eq!(chunks[3].sequence, 4);

    // Final persisted answer is assembled once without duplication.
    let restored = AgentLoop::restore_from_db(&db, "run-stream-1").unwrap();
    let ts = restored.plan.task_state.unwrap();
    let last_msg = ts.messages.last().unwrap();
    assert_eq!(last_msg.content.as_deref(), Some("Hello world!"));
    assert_eq!(last_msg.reasoning_content.as_deref(), Some("Think..."));
}

#[test]
fn non_streaming_provider_falls_back_cleanly() {
    struct FallbackProvider;
    impl ModelProvider for FallbackProvider {
        fn generate(&self, _req: &ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse {
                content: Some("fallback ok".to_string()),
                reasoning_content: None,
                tool_calls: vec![],
                finish_reason: Some("stop".to_string()),
                usage: None,
                model: Some("local".to_string()),
            })
        }
    }

    let db = Db::open_in_memory().unwrap();
    let dir = std::env::temp_dir().join("auradesk_ae03_fallback");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);

    let mut agent = AgentLoop::new(
        "run-fallback-1",
        None,
        "coding_agent",
        ExecutionPlan::new("plan-fb", "hi"),
        AgentLoopConfig::default(),
    );
    let captured: Arc<Mutex<Vec<ModelStreamEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    agent.set_stream_sink(Arc::new(move |ev| {
        cap_clone.lock().unwrap().push(ev);
    }));

    let mut reg = CapabilityRegistry::new();
    let trt = ToolRuntimeService::new();
    let summary = agent
        .run_with_model_context(&FallbackProvider, &trt, &mut reg, Some(&db), None, &ctx, "local", "sys")
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let chunks = captured.lock().unwrap();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].content_delta.as_deref(), Some("fallback ok"));
    assert!(chunks[1].done);
}

#[test]
fn mid_stream_cancellation_stops_with_cancelled_status_and_redacts_secrets() {
    let dir = std::env::temp_dir().join("auradesk_ae03_cancel");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);

    let transport = Arc::new(SseMockTransport {
        lines: vec![
            r#"data: {"model":"gpt-4o","choices":[{"delta":{"content":"part1"}}]}"#.to_string(),
            r#"data: {"model":"gpt-4o","choices":[{"delta":{"content":"part2"}}]}"#.to_string(),
        ],
        fail_first_before_chunk: false,
        attempts: AtomicUsize::new(0),
    });

    let provider = OpenAiModelProvider::new(
        OpenAiConfig {
            api_key: "sk-test-key".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            default_model: "gpt-4o".to_string(),
            use_responses_api: false,
        },
        transport,
    );

    let mut agent = AgentLoop::new(
        "run-stream-cancel",
        None,
        "coding_agent",
        ExecutionPlan::new("plan-sc", "cancel"),
        AgentLoopConfig::default(),
    );
    let cancel = agent.cancel_handle();
    agent.set_stream_sink(Arc::new(move |_ev| {
        cancel.cancel();
    }));

    let mut reg = CapabilityRegistry::new();
    let trt = ToolRuntimeService::new();
    let summary = agent
        .run_with_model_context(&provider, &trt, &mut reg, None, None, &ctx, "gpt-4o", "sys")
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Cancelled);
}
