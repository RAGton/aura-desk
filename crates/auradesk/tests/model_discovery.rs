//! ADR-0018: Controlled local HTTP server tests for Model Discovery & Capabilities.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use auradesk::ai::ReqwestProviderTransport;
use auradesk_core::application::providers::{ProviderRecord, ProviderStatus};
use auradesk_core::domain::model_provider::ModelErrorKind;
use auradesk_core::infrastructure::model_discovery::{
    discover_provider_models, CapabilitiesConfidence, CapabilitiesSource,
};
use serde_json::json;

#[derive(Debug, Clone)]
struct CapturedGet {
    path: String,
    headers: BTreeMap<String, String>,
}

struct LocalGetServer {
    base_url: String,
    captured: Arc<Mutex<Vec<CapturedGet>>>,
}

impl LocalGetServer {
    fn start(responses: Vec<(u16, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local discovery server");
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let captured = Arc::new(Mutex::new(Vec::new()));

        let q = Arc::clone(&queue);
        let cap = Arc::clone(&captured);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let (status, payload, empty) = {
                    let mut guard = q.lock().unwrap();
                    let next = guard.pop_front();
                    let is_empty = guard.is_empty();
                    match next {
                        Some((s, b)) => (s, b, is_empty),
                        None => break,
                    }
                };

                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let mut lines = head.lines();
                let first = lines.next().unwrap_or("");
                let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
                let mut headers = BTreeMap::new();
                for line in lines {
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some((k, v)) = line.split_once(':') {
                        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                    }
                }
                cap.lock().unwrap().push(CapturedGet { path, headers });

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

fn provider_rec(kind: &str, base_url: Option<String>, models: Vec<&str>) -> ProviderRecord {
    ProviderRecord {
        id: format!("prov-{kind}"),
        name: format!("Provider {kind}"),
        kind: kind.to_string(),
        base_url,
        default_model: models.first().map(|s| s.to_string()),
        models: models.into_iter().map(str::to_string).collect(),
        priority: 10,
        enabled: true,
        supports_tools: true,
        supports_vision: false,
        status: ProviderStatus::Ok,
        last_error: None,
        created_at: "2026-12-15T00:00:00Z".into(),
        updated_at: "2026-12-15T00:00:00Z".into(),
        credentials: vec![],
    }
}

#[test]
fn discovers_models_across_openai_openrouter_ollama_minimax_and_custom_with_real_http() {
    let srv = LocalGetServer::start(vec![
        // 1. OpenAI (with duplicate model id)
        (
            200,
            json!({
                "data": [
                    { "id": "gpt-4.1-mini" },
                    { "id": "o3-mini" },
                    { "id": "gpt-4.1-mini" }
                ]
            })
            .to_string(),
        ),
        // 2. OpenRouter (with real API capability declarations)
        (
            200,
            json!({
                "data": [
                    {
                        "id": "deepseek/deepseek-r1",
                        "name": "DeepSeek R1",
                        "context_length": 163840,
                        "supported_parameters": ["tools", "reasoning"],
                        "architecture": { "input_modalities": ["text", "image"] }
                    }
                ]
            })
            .to_string(),
        ),
        // 3. Ollama /api/tags
        (
            200,
            json!({
                "models": [
                    { "name": "qwen3:8b" },
                    { "name": "llama3.2:latest" },
                    { "name": "qwen3:8b" }
                ]
            })
            .to_string(),
        ),
        // 4. MiniMax 404 fallback -> manual_only = true, preserves manual models
        (404, json!({ "error": { "message": "not found" } }).to_string()),
        // 5. Custom OpenAI-compatible
        (
            200,
            json!({ "data": [{ "id": "vllm-qwen-32b" }] }).to_string(),
        ),
    ]);

    let transport = ReqwestProviderTransport;

    // 1. OpenAI
    let rec_openai = provider_rec("openai", Some(format!("{}/v1", srv.base_url)), vec![]);
    let res_openai =
        discover_provider_models(&rec_openai, Some("sk-openai-123"), &transport).unwrap();
    assert!(!res_openai.manual_only);
    assert_eq!(res_openai.models.len(), 2);
    assert_eq!(res_openai.models[0].model_id, "gpt-4.1-mini");
    // Capabilities must remain unknown (None) — never inferred from name alone!
    assert_eq!(res_openai.models[1].supports_reasoning, None);
    assert_eq!(
        res_openai.models[1].capabilities_confidence,
        CapabilitiesConfidence::Unknown
    );

    // 2. OpenRouter
    let rec_or = provider_rec("openrouter", Some(format!("{}/api/v1", srv.base_url)), vec![]);
    let res_or = discover_provider_models(&rec_or, Some("sk-or-123"), &transport).unwrap();
    assert_eq!(res_or.models.len(), 1);
    let r1 = &res_or.models[0];
    assert_eq!(r1.display_name, "DeepSeek R1");
    assert_eq!(r1.context_window, Some(163840));
    assert_eq!(r1.supports_tools, Some(true));
    assert_eq!(r1.supports_reasoning, Some(true));
    assert_eq!(r1.supports_vision, Some(true));
    assert_eq!(r1.capabilities_source, CapabilitiesSource::ProviderApi);
    assert_eq!(r1.capabilities_confidence, CapabilitiesConfidence::High);

    // 3. Ollama (normalizes trailing /v1 -> /api/tags)
    let rec_ollama = provider_rec("ollama", Some(format!("{}/v1", srv.base_url)), vec![]);
    let res_ollama = discover_provider_models(&rec_ollama, None, &transport).unwrap();
    assert_eq!(res_ollama.models.len(), 2);
    assert_eq!(res_ollama.models[0].model_id, "qwen3:8b");

    // 4. MiniMax 404 -> manual_only preserves configured models
    let rec_mm = provider_rec(
        "minimax",
        Some(format!("{}/v1", srv.base_url)),
        vec!["MiniMax-M3.1-Flash", "MiniMax-M3.1"],
    );
    let res_mm = discover_provider_models(&rec_mm, Some("sk-mm-123"), &transport).unwrap();
    assert!(res_mm.manual_only);
    assert_eq!(res_mm.models.len(), 2);

    // 5. Custom
    let rec_custom = provider_rec("custom", Some(format!("{}/v1", srv.base_url)), vec![]);
    let res_custom = discover_provider_models(&rec_custom, None, &transport).unwrap();
    assert_eq!(res_custom.models.len(), 1);
    assert_eq!(res_custom.models[0].model_id, "vllm-qwen-32b");

    let reqs = srv.captured.lock().unwrap();
    assert_eq!(reqs[0].path, "/v1/models");
    assert_eq!(
        reqs[0].headers.get("authorization").map(String::as_str),
        Some("Bearer sk-openai-123")
    );
    assert_eq!(reqs[1].path, "/api/v1/models");
    assert_eq!(
        reqs[1].headers.get("x-title").map(String::as_str),
        Some("AuraDesk")
    );
    assert_eq!(reqs[2].path, "/api/tags");
    assert!(!reqs[2].headers.contains_key("authorization"));
    assert_eq!(reqs[3].path, "/v1/models");
    assert_eq!(reqs[4].path, "/v1/models");
}

#[test]
fn discovery_maps_401_403_429_and_invalid_json_cleanly() {
    let srv = LocalGetServer::start(vec![
        (401, json!({ "error": { "message": "unauthorized" } }).to_string()),
        (403, json!({ "error": { "message": "forbidden" } }).to_string()),
        (429, json!({ "error": { "message": "rate limited" } }).to_string()),
        (200, "not-valid-json{{{".to_string()),
    ]);

    let transport = ReqwestProviderTransport;
    let rec = provider_rec("openai", Some(format!("{}/v1", srv.base_url)), vec![]);

    assert_eq!(
        discover_provider_models(&rec, None, &transport)
            .unwrap_err()
            .kind,
        ModelErrorKind::AuthFailed
    );
    assert_eq!(
        discover_provider_models(&rec, Some("k"), &transport)
            .unwrap_err()
            .kind,
        ModelErrorKind::AuthFailed
    );
    assert_eq!(
        discover_provider_models(&rec, Some("k"), &transport)
            .unwrap_err()
            .kind,
        ModelErrorKind::AuthFailed
    );
    assert_eq!(
        discover_provider_models(&rec, Some("k"), &transport)
            .unwrap_err()
            .kind,
        ModelErrorKind::RateLimited
    );
    assert_eq!(
        discover_provider_models(&rec, Some("k"), &transport)
            .unwrap_err()
            .kind,
        ModelErrorKind::MalformedResponse
    );
}
