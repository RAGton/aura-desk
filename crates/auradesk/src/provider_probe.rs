//! Probe a provider with a minimal request.
//!
//! The probe answers one question for the interface: *does this credential
//! work with this provider right now?* The failure is classified with the
//! same rules the request path uses, so the interface can tell a rejected
//! key from a spent quota.

use serde::Serialize;

use auradesk_core::application::providers::ProviderErrorKind;

/// The outcome of a probe.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProbeResult {
    /// Whether the provider answered.
    pub ok: bool,
    /// The failure category, when the probe failed.
    pub kind: Option<String>,
    /// A short message for the interface.
    pub message: String,
    /// The model that answered.
    pub model: Option<String>,
}

/// Ask the provider for a single word.
pub fn probe(
    kind: &str,
    base_url: Option<&str>,
    model: Option<&str>,
    secret: Option<&str>,
) -> Result<ProviderProbeResult, String> {
    let base = base_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api.openai.com/v1")
        .trim_end_matches('/');
    let url = format!("{base}/chat/completions");
    let model_name = model
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("gpt-4.1-mini");

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| format!("probe_client: {e}"))?;

    let mut req = client.post(&url).json(&serde_json::json!({
        "model": model_name,
        "messages": [{"role": "user", "content": "ping"}],
        "max_tokens": 1,
    }));
    if let Some(key) = secret.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(key);
    }

    let response = match req.send() {
        Ok(resp) => resp,
        Err(err) => {
            let classified = ProviderErrorKind::classify(None, &err.to_string());
            return Ok(ProviderProbeResult {
                ok: false,
                kind: Some(classified.as_str().to_string()),
                message: format!("{kind}: {err}"),
                model: None,
            });
        }
    };

    let status = response.status();
    let body = response.text().unwrap_or_default();
    if !status.is_success() {
        let classified = ProviderErrorKind::classify(Some(status.as_u16()), &body);
        let preview: String = body.chars().take(200).collect();
        return Ok(ProviderProbeResult {
            ok: false,
            kind: Some(classified.as_str().to_string()),
            message: format!("HTTP {status}: {preview}"),
            model: None,
        });
    }

    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
    let answered = parsed
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !answered {
        return Ok(ProviderProbeResult {
            ok: false,
            kind: Some(ProviderErrorKind::Unknown.as_str().to_string()),
            message: "the provider answered with an empty message".to_string(),
            model: Some(model_name.to_string()),
        });
    }

    Ok(ProviderProbeResult {
        ok: true,
        kind: None,
        message: "the provider answered".to_string(),
        model: Some(model_name.to_string()),
    })
}
