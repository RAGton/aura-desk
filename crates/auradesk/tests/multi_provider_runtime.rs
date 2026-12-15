//! ADR-0017: Real local HTTP server integration tests for Multi-Provider Runtime.
//!
//! Verifies URL path, headers (Authorization, HTTP-Referer, X-Title), JSON body
//! serialization (messages, tools, reasoning_effort / reasoning.effort / thinking),
//! response parsing (content, reasoning_content, tool_calls, usage, finish_reason),
//! error mapping (401, 429, 503, invalid URL, unknown kind, missing key without silent
//! fallback), session provider precedence, and end-to-end `AgentLoop` execution.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use auradesk::ai::ReqwestProviderTransport;
use auradesk_core::application::agent_runtime::AgentLoop;
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::providers::{ProviderInput, ProviderRegistry};
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, ExecutionPlan,
};
use auradesk_core::domain::ai::ReasoningEffort;
use auradesk_core::domain::model_provider::{
    ModelErrorKind, ModelMessage, ModelProvider, ModelRequest, ModelToolSpec,
};
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::provider_runtime::{
    build_provider_adapter, CustomOpenAiConfig, CustomOpenAiModelProvider, OllamaConfig,
    OllamaModelProvider, OpenAiConfig, OpenAiModelProvider, OpenRouterConfig,
    OpenRouterModelProvider, ProviderHttpTransport, ProviderRuntimeResolver,
};
use auradesk_core::infrastructure::secret_store::SecretStore;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
struct CapturedHttpRequest {
    path: String,
    headers: BTreeMap<String, String>,
    body: Value,
}

struct LocalHttpServer {
    base_url: String,
    captured: Arc<Mutex<Vec<CapturedHttpRequest>>>,
}

impl LocalHttpServer {
    fn start(responses: Vec<(u16, Value)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let captured = Arc::new(Mutex::new(Vec::new()));

        let q = Arc::clone(&queue);
        let cap = Arc::clone(&captured);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let (status, resp_body, empty) = {
                    let mut guard = q.lock().unwrap();
                    let next = guard.pop_front();
                    let is_empty = guard.is_empty();
                    match next {
                        Some((s, b)) => (s, b, is_empty),
                        None => break,
                    }
                };

                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let Ok(n) = stream.read(&mut buf) else { break };
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let head_str = String::from_utf8_lossy(&raw[..pos]);
                            for line in head_str.lines().skip(1) {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(he) = header_end {
                        if raw.len() >= he + content_len {
                            break;
                        }
                    }
                }

                let he = header_end.unwrap_or(raw.len());
                let head_str = String::from_utf8_lossy(&raw[..he]);
                let mut lines = head_str.lines();
                let first = lines.next().unwrap_or("");
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                let mut headers = BTreeMap::new();
                for line in lines {
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                let body_bytes = &raw[he..raw.len().min(he + content_len)];
                let body: Value = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);
                cap.lock().unwrap().push(CapturedHttpRequest {
                    path,
                    headers,
                    body,
                });

                let payload = resp_body.to_string();
                let resp = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                if empty {
                    break;
                }
            }
        });

        Self {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            captured,
        }
    }
}

fn sample_request(model: &str, effort: Option<ReasoningEffort>) -> ModelRequest {
    ModelRequest {
        model: model.to_string(),
        messages: vec![
            ModelMessage::system("You are Aura."),
            ModelMessage::user("Inspect status"),
        ],
        tools: vec![ModelToolSpec {
            name: "read_file".to_string(),
            description: "Read a file".to_string(),
            parameters: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
        }],
        max_tokens: Some(512),
        temperature: Some(0.3),
        reasoning_effort: effort,
        thinking: None,
    }
}

#[test]
fn openai_chat_completions_and_responses_send_exact_endpoints_headers_and_reasoning() {
    let srv = LocalHttpServer::start(vec![
        (
            200,
            json!({
                "model": "o3-mini",
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_1",
                            "type": "function",
                            "function": { "name": "read_file", "arguments": "{\"path\":\"README.md\"}" }
                        }]
                    }
                }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30 }
            }),
        ),
        (
            200,
            json!({
                "model": "gpt-4o",
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "Done." }
                }]
            }),
        ),
        (
            200,
            json!({
                "model": "o3-mini",
                "status": "completed",
                "output": [{
                    "type": "message",
                    "content": [{ "type": "output_text", "text": "Responses reply" }]
                }],
                "usage": { "input_tokens": 12, "output_tokens": 8, "total_tokens": 20 }
            }),
        ),
    ]);

    let transport: Arc<dyn ProviderHttpTransport> = Arc::new(ReqwestProviderTransport);
    let mut cfg = OpenAiConfig::new("sk-openai-test", "o3-mini");
    cfg.base_url = format!("{}/v1", srv.base_url);
    let provider = OpenAiModelProvider::new(cfg.clone(), Arc::clone(&transport));

    // 1. Reasoning model on Chat Completions
    let resp1 = provider
        .generate(&sample_request("o3-mini", Some(ReasoningEffort::XHigh)))
        .expect("openai o3-mini ok");
    assert_eq!(resp1.tool_calls.len(), 1);
    assert_eq!(resp1.tool_calls[0].name, "read_file");
    assert_eq!(resp1.usage.unwrap().total_tokens, 30);

    // 2. Non-reasoning model on Chat Completions
    let resp2 = provider
        .generate(&sample_request("gpt-4o", Some(ReasoningEffort::High)))
        .expect("openai gpt-4o ok");
    assert_eq!(resp2.content.as_deref(), Some("Done."));

    // 3. Responses API endpoint
    let mut resp_cfg = cfg;
    resp_cfg.use_responses_api = true;
    let resp_provider = OpenAiModelProvider::new(resp_cfg, transport);
    let resp3 = resp_provider
        .generate(&sample_request("o3-mini", Some(ReasoningEffort::Medium)))
        .expect("openai responses ok");
    assert_eq!(resp3.content.as_deref(), Some("Responses reply"));

    let reqs = srv.captured.lock().unwrap();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[0].path, "/v1/chat/completions");
    assert_eq!(
        reqs[0].headers.get("authorization").map(String::as_str),
        Some("Bearer sk-openai-test")
    );
    assert_eq!(reqs[0].body["reasoning_effort"], json!("high"));
    assert_eq!(reqs[0].body["max_completion_tokens"], json!(512));
    assert!(reqs[0].body.get("temperature").is_none());

    assert_eq!(reqs[1].path, "/v1/chat/completions");
    assert!(reqs[1].body.get("reasoning_effort").is_none());
    assert_eq!(reqs[1].body["max_tokens"], json!(512));

    assert_eq!(reqs[2].path, "/v1/responses");
    assert_eq!(reqs[2].body["reasoning"]["effort"], json!("medium"));
    assert_eq!(reqs[2].body["max_output_tokens"], json!(512));
}

#[test]
fn openrouter_sends_official_headers_and_reasoning_object_only_when_supported() {
    let srv = LocalHttpServer::start(vec![
        (
            200,
            json!({
                "model": "deepseek/deepseek-r1",
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "R1 answer", "reasoning": "step by step" }
                }]
            }),
        ),
        (
            200,
            json!({
                "model": "meta-llama/llama-3.3-70b-instruct",
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "Llama answer" }
                }]
            }),
        ),
    ]);

    let mut cfg = OpenRouterConfig::new("sk-or-test", "deepseek/deepseek-r1");
    cfg.base_url = format!("{}/api/v1", srv.base_url);
    let provider = OpenRouterModelProvider::new(cfg, Arc::new(ReqwestProviderTransport));

    let r1 = provider
        .generate(&sample_request("deepseek/deepseek-r1", Some(ReasoningEffort::High)))
        .expect("openrouter r1 ok");
    assert_eq!(r1.content.as_deref(), Some("R1 answer"));
    assert_eq!(r1.reasoning_content.as_deref(), Some("step by step"));

    let r2 = provider
        .generate(&sample_request(
            "meta-llama/llama-3.3-70b-instruct",
            Some(ReasoningEffort::High),
        ))
        .expect("openrouter llama ok");
    assert_eq!(r2.content.as_deref(), Some("Llama answer"));

    let reqs = srv.captured.lock().unwrap();
    assert_eq!(reqs[0].path, "/api/v1/chat/completions");
    assert_eq!(
        reqs[0].headers.get("authorization").map(String::as_str),
        Some("Bearer sk-or-test")
    );
    assert_eq!(
        reqs[0].headers.get("http-referer").map(String::as_str),
        Some("https://auradesk.local")
    );
    assert_eq!(
        reqs[0].headers.get("x-title").map(String::as_str),
        Some("AuraDesk")
    );
    assert_eq!(reqs[0].body["reasoning"]["effort"], json!("high"));
    assert!(reqs[1].body.get("reasoning").is_none());
}

#[test]
fn ollama_uses_native_api_chat_without_auth_and_respects_supports_tools() {
    let srv = LocalHttpServer::start(vec![
        (
            200,
            json!({
                "model": "qwen3:8b",
                "done_reason": "stop",
                "message": {
                    "role": "assistant",
                    "content": "Local answer",
                    "tool_calls": [{ "function": { "name": "read_file", "arguments": { "path": "a.txt" } } }]
                },
                "prompt_eval_count": 15,
                "eval_count": 25
            }),
        ),
        (
            200,
            json!({
                "model": "llama3.2",
                "done_reason": "stop",
                "message": { "role": "assistant", "content": "No tools model" }
            }),
        ),
    ]);

    let mut cfg = OllamaConfig::new("qwen3:8b");
    cfg.base_url = format!("{}/v1", srv.base_url);
    let provider = OllamaModelProvider::new(cfg.clone(), Arc::new(ReqwestProviderTransport));
    let r1 = provider
        .generate(&sample_request("qwen3:8b", Some(ReasoningEffort::High)))
        .expect("ollama ok");
    assert_eq!(r1.content.as_deref(), Some("Local answer"));
    assert_eq!(r1.tool_calls.len(), 1);
    assert_eq!(r1.usage.unwrap().total_tokens, 40);

    cfg.supports_tools = false;
    let provider_no_tools = OllamaModelProvider::new(cfg, Arc::new(ReqwestProviderTransport));
    let r2 = provider_no_tools
        .generate(&sample_request("llama3.2", None))
        .expect("ollama no-tools ok");
    assert_eq!(r2.content.as_deref(), Some("No tools model"));

    let reqs = srv.captured.lock().unwrap();
    assert_eq!(reqs[0].path, "/api/chat");
    assert!(!reqs[0].headers.contains_key("authorization"));
    assert_eq!(reqs[0].body["stream"], json!(false));
    assert!(reqs[0].body.get("reasoning_effort").is_none());
    assert!(reqs[0].body.get("tools").is_some());
    assert!(reqs[1].body.get("tools").is_none());
}

#[test]
fn custom_adapter_error_mapping_and_resolver_session_precedence_without_silent_fallback() {
    let srv = LocalHttpServer::start(vec![
        (401, json!({"error": {"message": "invalid api key"}})),
        (429, json!({"error": {"message": "rate limit exceeded"}})),
        (503, json!({"error": {"message": "service unavailable"}})),
        (
            200,
            json!({
                "model": "qwen3:8b",
                "done_reason": "stop",
                "message": { "role": "assistant", "content": "AgentLoop via Ollama!" }
            }),
        ),
    ]);

    let transport: Arc<dyn ProviderHttpTransport> = Arc::new(ReqwestProviderTransport);
    let custom = CustomOpenAiModelProvider::new(
        CustomOpenAiConfig {
            base_url: format!("{}/v1", srv.base_url),
            api_key: Some("custom-key".into()),
            default_model: "local-llm".into(),
            supports_tools: true,
        },
        Arc::clone(&transport),
    );
    assert_eq!(
        custom.generate(&sample_request("local-llm", None)).unwrap_err().kind,
        ModelErrorKind::AuthFailed
    );
    assert_eq!(
        custom.generate(&sample_request("local-llm", None)).unwrap_err().kind,
        ModelErrorKind::RateLimited
    );
    assert_eq!(
        custom.generate(&sample_request("local-llm", None)).unwrap_err().kind,
        ModelErrorKind::Unavailable
    );

    // Invalid base_url rejected explicitly
    let bad_custom = CustomOpenAiModelProvider::new(
        CustomOpenAiConfig {
            base_url: "ftp://invalid".into(),
            api_key: None,
            default_model: "m".into(),
            supports_tools: false,
        },
        Arc::clone(&transport),
    );
    assert_eq!(
        bad_custom.generate(&sample_request("m", None)).unwrap_err().kind,
        ModelErrorKind::InvalidRequest
    );

    // Resolver: missing key for active OpenAI must FAIL with AuthFailed (NO silent fallback to Ollama!)
    let db = Db::open_in_memory().unwrap();
    let secret_store = SecretStore::default();
    let reg = ProviderRegistry::new(&db, &secret_store);
    let p_openai = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "OpenAI NoKey".into(),
            kind: "openai".into(),
            base_url: Some(format!("{}/v1", srv.base_url)),
            default_model: Some("gpt-4o".into()),
            models: vec!["gpt-4o".into()],
            priority: Some(10),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    let _p_ollama = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "Ollama Local".into(),
            kind: "ollama".into(),
            base_url: Some(srv.base_url.clone()),
            default_model: Some("qwen3:8b".into()),
            models: vec!["qwen3:8b".into()],
            priority: Some(20),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    reg.set_active_provider(Some(&p_openai.id)).unwrap();

    let err = ProviderRuntimeResolver::resolve(
        &db,
        &secret_store,
        Arc::clone(&transport),
        None,
        None,
    )
    .err()
    .expect("missing OpenAI key must fail instead of falling back to Ollama");
    assert_eq!(err.kind, ModelErrorKind::AuthFailed);

    // Unknown provider kind rejected explicitly
    let unknown_rec = auradesk_core::application::providers::ProviderRecord {
        id: "p-unk".into(),
        name: "Unknown".into(),
        kind: "quantum-ai".into(),
        base_url: None,
        default_model: Some("q1".into()),
        models: vec!["q1".into()],
        priority: 10,
        enabled: true,
        supports_tools: false,
        supports_vision: false,
        status: auradesk_core::application::providers::ProviderStatus::Unknown,
        last_error: None,
        created_at: "".into(),
        updated_at: "".into(),
        credentials: vec![],
    };
    assert_eq!(
        build_provider_adapter(&unknown_rec, None, "q1".into(), Arc::clone(&transport))
            .err()
            .unwrap()
            .kind,
        ModelErrorKind::InvalidRequest
    );

    // Session-specific provider ("ollama") overrides global active ("openai") and executes via AgentLoop!
    let chat = ChatService::new(&db);
    let sess = chat
        .create_session(Some("Ollama Session"), Some("qwen3:8b"), Some("ollama"))
        .unwrap();
    let resolved = ProviderRuntimeResolver::resolve(
        &db,
        &secret_store,
        Arc::clone(&transport),
        Some(&sess.id),
        None,
    )
    .expect("session provider ollama resolves cleanly");
    assert_eq!(resolved.kind, "ollama");
    assert_eq!(resolved.model, "qwen3:8b");

    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ws = std::env::temp_dir();
    let ctx = ToolExecutionContext::new(&ws);
    let mut agent = AgentLoop::new(
        "run-adr0017-ollama",
        Some(sess.id),
        "coding_agent",
        ExecutionPlan::new("plan-adr0017", "Say hello from Ollama"),
        AgentLoopConfig::default(),
    );
    let summary = agent
        .run_with_model_context(
            resolved.provider.as_ref(),
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            None,
            &ctx,
            &resolved.model,
            "System",
        )
        .unwrap();
    assert_eq!(summary.status, AgentExecutionStatus::Completed);
}
