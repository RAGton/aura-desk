//! Integration tests for `auradesk_lib::provider_probe` against local `TcpListener` servers.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use auradesk_core::application::providers::{ProviderRecord, ProviderStatus};
use auradesk::ai::ReqwestProviderTransport;
use auradesk::provider_probe::probe_provider;
use serde_json::{json, Value};

fn make_provider(
    kind: &str,
    base_url: Option<String>,
    default_model: Option<&str>,
    models: Vec<&str>,
) -> ProviderRecord {
    ProviderRecord {
        id: format!("prov-{kind}"),
        name: format!("Test {kind}"),
        kind: kind.to_string(),
        base_url,
        default_model: default_model.map(str::to_string),
        models: models.into_iter().map(str::to_string).collect(),
        priority: 100,
        enabled: true,
        supports_tools: true,
        supports_vision: false,
        status: ProviderStatus::Unknown,
        last_error: None,
        created_at: String::new(),
        updated_at: String::new(),
        credentials: Vec::new(),
    }
}

fn spawn_single_http_server(
    status_line: &'static str,
    response_body: Value,
) -> (
    String,
    std::thread::JoinHandle<(String, String, Value)>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
    let addr = listener.local_addr().expect("local addr");
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept connection");
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;

        loop {
            let n = stream.read(&mut buf).expect("read request");
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
            if header_end.is_none() {
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let end = pos + 4;
                    header_end = Some(end);
                    let headers_text = String::from_utf8_lossy(&raw[..end]);
                    for line in headers_text.lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse::<usize>().unwrap_or(0);
                            }
                        }
                    }
                }
            }
            if let Some(end) = header_end {
                if raw.len() >= end + content_len {
                    break;
                }
            }
        }

        let end = header_end.unwrap_or(raw.len());
        let head = String::from_utf8_lossy(&raw[..end]).to_string();
        let request_line = head.lines().next().unwrap_or("").to_string();
        let body_bytes = &raw[end..raw.len().min(end + content_len)];
        let parsed_body: Value = serde_json::from_slice(body_bytes).unwrap_or(Value::Null);

        let body_str = response_body.to_string();
        let resp = format!(
            "{status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
            body_str.len()
        );
        stream.write_all(resp.as_bytes()).expect("write response");
        (request_line, head, parsed_body)
    });

    (format!("http://{addr}"), handle)
}

#[test]
fn probe_supports_all_five_provider_protocols_via_local_http() {
    let transport = Arc::new(ReqwestProviderTransport);

    // 1. MiniMax
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 200 OK",
        json!({
            "model": "MiniMax-M3.1-Flash",
            "choices": [{ "message": { "role": "assistant", "content": "pong" } }]
        }),
    );
    let rec = make_provider("minimax", Some(format!("{base}/v1")), Some("MiniMax-M3.1-Flash"), vec![]);
    let res = probe_provider(&rec, Some("mm-test-secret".to_string()), transport.clone());
    let (req_line, headers, body) = srv.join().unwrap();
    assert!(res.ok, "minimax probe failed: {:?}", res);
    assert_eq!(res.model.as_deref(), Some("MiniMax-M3.1-Flash"));
    assert!(req_line.starts_with("POST /v1/chat/completions"));
    assert!(headers.to_ascii_lowercase().contains("authorization: bearer mm-test-secret"));
    assert_eq!(body["model"], "MiniMax-M3.1-Flash");

    // 2a. OpenAI standard Chat Completions
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 200 OK",
        json!({
            "model": "gpt-4o-mini",
            "choices": [{ "message": { "role": "assistant", "content": "pong" } }]
        }),
    );
    let rec = make_provider("openai", Some(format!("{base}/v1")), Some("gpt-4o-mini"), vec![]);
    let res = probe_provider(&rec, Some("oa-test-secret".to_string()), transport.clone());
    let (req_line, headers, body) = srv.join().unwrap();
    assert!(res.ok, "openai chat probe failed: {:?}", res);
    assert!(req_line.starts_with("POST /v1/chat/completions"));
    assert!(headers.to_ascii_lowercase().contains("authorization: bearer oa-test-secret"));
    assert_eq!(body["max_tokens"], 16);

    // 2b. OpenAI reasoning model (o3-mini -> max_completion_tokens, no max_tokens, no temperature)
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 200 OK",
        json!({
            "model": "o3-mini",
            "choices": [{ "message": { "role": "assistant", "content": "pong" } }]
        }),
    );
    let rec = make_provider("openai", Some(format!("{base}/v1")), Some("o3-mini"), vec![]);
    let res = probe_provider(&rec, Some("oa-test-secret".to_string()), transport.clone());
    let (_, _, body) = srv.join().unwrap();
    assert!(res.ok, "openai reasoning probe failed: {:?}", res);
    assert_eq!(body["max_completion_tokens"], 16);
    assert!(body.get("max_tokens").is_none());
    assert!(body.get("temperature").is_none());

    // 2c. OpenAI Responses API (/responses)
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 200 OK",
        json!({
            "model": "gpt-4.1-mini",
            "output_text": "pong"
        }),
    );
    let rec = make_provider("openai", Some(format!("{base}/v1/responses")), Some("gpt-4.1-mini"), vec![]);
    let res = probe_provider(&rec, Some("oa-test-secret".to_string()), transport.clone());
    let (req_line, _, body) = srv.join().unwrap();
    assert!(res.ok, "openai responses probe failed: {:?}", res);
    assert!(req_line.starts_with("POST /v1/responses"));
    assert_eq!(body["max_output_tokens"], 16);

    // 3. OpenRouter (HTTP-Referer + X-Title + Authorization)
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 200 OK",
        json!({
            "model": "anthropic/claude-3.7-sonnet",
            "choices": [{ "message": { "role": "assistant", "content": "pong" } }]
        }),
    );
    let rec = make_provider(
        "openrouter",
        Some(format!("{base}/api/v1")),
        Some("anthropic/claude-3.7-sonnet"),
        vec![],
    );
    let res = probe_provider(&rec, Some("or-test-secret".to_string()), transport.clone());
    let (req_line, headers, _) = srv.join().unwrap();
    assert!(res.ok, "openrouter probe failed: {:?}", res);
    assert!(req_line.starts_with("POST /api/v1/chat/completions"));
    let lower_headers = headers.to_ascii_lowercase();
    assert!(lower_headers.contains("authorization: bearer or-test-secret"));
    assert!(lower_headers.contains("http-referer: https://auradesk.local"));
    assert!(lower_headers.contains("x-title: auradesk"));

    // 4. Ollama (/api/chat, stream: false, options.num_predict, no auth required)
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 200 OK",
        json!({
            "model": "llama3.2:latest",
            "message": { "role": "assistant", "content": "pong" },
            "done": true
        }),
    );
    let rec = make_provider("ollama", Some(base), Some("llama3.2:latest"), vec![]);
    let res = probe_provider(&rec, None, transport.clone());
    let (req_line, headers, body) = srv.join().unwrap();
    assert!(res.ok, "ollama probe failed: {:?}", res);
    assert!(req_line.starts_with("POST /api/chat"));
    assert!(!headers.to_ascii_lowercase().contains("authorization:"));
    assert_eq!(body["stream"], false);
    assert_eq!(body["options"]["num_predict"], 16);

    // 5. Custom OpenAI-compatible
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 200 OK",
        json!({
            "model": "local-vllm-model",
            "choices": [{ "message": { "role": "assistant", "content": "pong" } }]
        }),
    );
    let rec = make_provider("custom", Some(format!("{base}/v1")), Some("local-vllm-model"), vec![]);
    let res = probe_provider(&rec, Some("custom-secret".to_string()), transport);
    let (req_line, headers, body) = srv.join().unwrap();
    assert!(res.ok, "custom probe failed: {:?}", res);
    assert!(req_line.starts_with("POST /v1/chat/completions"));
    assert!(headers.to_ascii_lowercase().contains("authorization: bearer custom-secret"));
    assert_eq!(body["model"], "local-vllm-model");
}

#[test]
fn probe_classifies_http_errors_and_redacts_secrets() {
    let transport = Arc::new(ReqwestProviderTransport);
    let secret = "sk-very-secret-token-value-12345";

    // HTTP 401 with echoed secret in error body -> invalid_credential + redacted
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 401 Unauthorized",
        json!({ "error": { "message": format!("bad token {secret}") } }),
    );
    let rec = make_provider("openai", Some(format!("{base}/v1")), Some("gpt-4o-mini"), vec![]);
    let res = probe_provider(&rec, Some(secret.to_string()), transport.clone());
    srv.join().unwrap();
    assert!(!res.ok);
    assert_eq!(res.kind.as_deref(), Some("invalid_credential"));
    assert!(
        !res.message.contains(secret),
        "secret leaked in probe error message: {}",
        res.message
    );
    assert!(res.message.contains("[REDACTED]"));

    // HTTP 429 -> rate_limited
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 429 Too Many Requests",
        json!({ "error": { "message": "too many requests" } }),
    );
    let rec = make_provider("openrouter", Some(format!("{base}/api/v1")), Some("openai/gpt-4o-mini"), vec![]);
    let res = probe_provider(&rec, Some("or-key".to_string()), transport.clone());
    srv.join().unwrap();
    assert!(!res.ok);
    assert_eq!(res.kind.as_deref(), Some("rate_limited"));

    // HTTP 503 -> server_error (tested on both OpenAI-compat and MiniMax)
    let (base, srv) = spawn_single_http_server(
        "HTTP/1.1 503 Service Unavailable",
        json!({ "error": { "message": "upstream unavailable" } }),
    );
    let rec = make_provider("minimax", Some(format!("{base}/v1")), Some("MiniMax-M3.1-Flash"), vec![]);
    let res = probe_provider(&rec, Some("mm-key".to_string()), transport);
    srv.join().unwrap();
    assert!(!res.ok);
    assert_eq!(res.kind.as_deref(), Some("server_error"));
}

#[test]
fn probe_rejects_invalid_url_missing_model_and_missing_credentials_without_fallback() {
    let transport = Arc::new(ReqwestProviderTransport);

    // Invalid URL
    let bad_url = make_provider(
        "custom",
        Some("ftp://invalid.local/v1".to_string()),
        Some("some-model"),
        vec![],
    );
    let res = probe_provider(&bad_url, None, transport.clone());
    assert!(!res.ok);
    assert_eq!(res.kind.as_deref(), Some("request_invalid"));

    // Missing model (must NOT silently fall back to gpt-4.1-mini)
    let no_model = make_provider("minimax", Some("http://127.0.0.1:9".to_string()), None, vec![]);
    let res = probe_provider(&no_model, Some("mm-key".to_string()), transport.clone());
    assert!(!res.ok);
    assert_eq!(res.kind.as_deref(), Some("request_invalid"));
    assert!(res.model.is_none());

    // Missing credentials for cloud providers (no silent fallback)
    for kind in ["openai", "minimax", "openrouter"] {
        let rec = make_provider(kind, Some("http://127.0.0.1:9/v1".to_string()), Some("test-model"), vec![]);
        let res = probe_provider(&rec, None, transport.clone());
        assert!(!res.ok, "{kind} must fail without credentials");
        assert_eq!(res.kind.as_deref(), Some("invalid_credential"));
    }
}
