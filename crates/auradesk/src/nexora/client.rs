//! Centralized asynchronous HTTP client for the managed NEXORA cognitive memory daemon.

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auradesk_core::domain::nexora_outbox::validate_operation_id;
use auradesk_core::domain::secret_scanner::SecretScanner;
use chrono::Utc;
use reqwest::{Client, RequestBuilder};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::nexora::dto::{
    AuraEpisodeRecallRequestDto, AuraEpisodeRecallResponseDto, HealthResponse,
    OperationStatusResponseDto, RecallRequestDto, RecallResponseDto, ReflectRequestDto,
    ReflectResponseDto, RetainRequestDto, RetainResponseDto, VersionResponse,
};
use crate::nexora::error::{redact_detail, NexoraError};

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

/// Per-operation total deadlines matching NEXORA execution profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NexoraTimeouts {
    pub health_and_version: Duration,
    pub recall: Duration,
    pub retain: Duration,
    pub operation_status: Duration,
    pub episode_recall: Duration,
    pub reflect: Duration,
}

impl Default for NexoraTimeouts {
    fn default() -> Self {
        Self {
            health_and_version: Duration::from_secs(3),
            recall: Duration::from_secs(5),
            retain: Duration::from_secs(10),
            operation_status: Duration::from_secs(5),
            episode_recall: Duration::from_secs(10),
            reflect: Duration::from_secs(45),
        }
    }
}

/// Circuit breaker thresholds protecting AuraDesk from repeated stalls when NEXORA is down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircuitBreakerConfig {
    pub failure_threshold: u32,
    pub open_duration: Duration,
    pub half_open_max_probes: u32,
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        Self {
            failure_threshold: 3,
            open_duration: Duration::from_secs(30),
            half_open_max_probes: 1,
        }
    }
}

/// Observable circuit breaker state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitBreakerState {
    Closed,
    Open,
    HalfOpen,
}

/// Effective authentication mode determined from config and endpoint locality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NexoraAuthMode {
    /// Bearer credential configured and transmitted over header.
    Authenticated,
    /// Unauthenticated mode explicitly restricted to loopback (`127.0.0.1` / `localhost` / `::1`).
    UnauthenticatedLoopback,
}

/// Configuration for [`NexoraClient`]. `Debug` redacts `api_key`.
#[derive(Clone)]
pub struct NexoraClientConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub timeouts: NexoraTimeouts,
    pub max_idempotent_retries: u32,
    pub retry_backoff: Duration,
    pub circuit_breaker: CircuitBreakerConfig,
}

impl Default for NexoraClientConfig {
    fn default() -> Self {
        Self {
            base_url: "http://127.0.0.1:8919".to_string(),
            api_key: None,
            timeouts: NexoraTimeouts::default(),
            max_idempotent_retries: 1,
            retry_backoff: Duration::from_millis(150),
            circuit_breaker: CircuitBreakerConfig::default(),
        }
    }
}

impl fmt::Debug for NexoraClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NexoraClientConfig")
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("timeouts", &self.timeouts)
            .field("max_idempotent_retries", &self.max_idempotent_retries)
            .field("retry_backoff", &self.retry_backoff)
            .field("circuit_breaker", &self.circuit_breaker)
            .finish()
    }
}

#[derive(Debug)]
struct BreakerInner {
    state: CircuitBreakerState,
    consecutive_failures: u32,
    open_until: Option<Instant>,
    half_open_in_flight: u32,
}

impl Default for BreakerInner {
    fn default() -> Self {
        Self {
            state: CircuitBreakerState::Closed,
            consecutive_failures: 0,
            open_until: None,
            half_open_in_flight: 0,
        }
    }
}

struct BreakerPermit<'a> {
    client: &'a NexoraClient,
    probed_half_open: bool,
    resolved: bool,
}

impl<'a> BreakerPermit<'a> {
    fn record_success(mut self) {
        let mut guard = self.client.breaker.lock().expect("nexora breaker poisoned");
        guard.state = CircuitBreakerState::Closed;
        guard.consecutive_failures = 0;
        guard.open_until = None;
        if self.probed_half_open {
            guard.half_open_in_flight = guard.half_open_in_flight.saturating_sub(1);
        }
        self.resolved = true;
    }

    fn record_transient_failure(mut self) -> bool {
        let threshold = self.client.breaker_cfg.failure_threshold.max(1);
        let mut guard = self.client.breaker.lock().expect("nexora breaker poisoned");
        if self.probed_half_open {
            guard.half_open_in_flight = guard.half_open_in_flight.saturating_sub(1);
            guard.state = CircuitBreakerState::Open;
            guard.open_until = Some(Instant::now() + self.client.breaker_cfg.open_duration);
            self.resolved = true;
            return true;
        }
        guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
        let opened = guard.consecutive_failures >= threshold;
        if opened {
            guard.state = CircuitBreakerState::Open;
            guard.open_until = Some(Instant::now() + self.client.breaker_cfg.open_duration);
        }
        self.resolved = true;
        opened
    }

    fn record_non_transient(mut self) {
        if self.probed_half_open {
            let mut guard = self.client.breaker.lock().expect("nexora breaker poisoned");
            guard.half_open_in_flight = guard.half_open_in_flight.saturating_sub(1);
        }
        self.resolved = true;
    }
}

impl Drop for BreakerPermit<'_> {
    fn drop(&mut self) {
        if !self.resolved && self.probed_half_open {
            if let Ok(mut guard) = self.client.breaker.lock() {
                guard.half_open_in_flight = guard.half_open_in_flight.saturating_sub(1);
            }
        }
    }
}

/// Centralized, reusable async HTTP client for NEXORA OpenAPI `1.3.0`.
pub struct NexoraClient {
    base_url: String,
    api_key: Option<String>,
    is_loopback: bool,
    timeouts: NexoraTimeouts,
    max_idempotent_retries: u32,
    retry_backoff: Duration,
    breaker_cfg: CircuitBreakerConfig,
    breaker: Mutex<BreakerInner>,
    http: Client,
}

impl fmt::Debug for NexoraClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NexoraClient")
            .field("base_url", &self.base_url)
            .field("is_loopback", &self.is_loopback)
            .field("auth_mode", &self.auth_mode())
            .field("circuit_state", &self.circuit_state())
            .finish()
    }
}

impl NexoraClient {
    /// Construct and validate a new async [`NexoraClient`].
    ///
    /// Enforces transport policy:
    /// - Redirects are disabled (`Policy::none`) so `Authorization` headers are never forwarded.
    /// - `http://` is permitted ONLY for loopback hosts (`127.0.0.1`, `localhost`, `::1`).
    /// - Non-loopback hosts MUST use `https://` AND provide a non-empty `api_key`.
    pub fn new(mut config: NexoraClientConfig) -> Result<Self, NexoraError> {
        let normalized_url = config.base_url.trim().trim_end_matches('/').to_string();
        let (is_https, host) = parse_and_validate_base_url(&normalized_url)?;
        let is_loopback = is_loopback_host(&host);

        let cleaned_key = config
            .api_key
            .take()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());

        if !is_loopback {
            if !is_https {
                return Err(NexoraError::InvalidConfig(
                    "non-loopback NEXORA base_url requires https:// transport".to_string(),
                ));
            }
            if cleaned_key.is_none() {
                return Err(NexoraError::InvalidConfig(
                    "non-loopback NEXORA base_url requires an explicit api_key".to_string(),
                ));
            }
        }

        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|err| {
                NexoraError::InvalidConfig(format!("failed to build http client: {err}"))
            })?;

        Ok(Self {
            base_url: normalized_url,
            api_key: cleaned_key,
            is_loopback,
            timeouts: config.timeouts,
            max_idempotent_retries: config.max_idempotent_retries,
            retry_backoff: config.retry_backoff,
            breaker_cfg: config.circuit_breaker,
            breaker: Mutex::new(BreakerInner::default()),
            http,
        })
    }

    /// Configured base URL without trailing slash.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Whether the target host is loopback.
    pub fn is_loopback(&self) -> bool {
        self.is_loopback
    }

    /// Authentication posture resolved from configuration.
    pub fn auth_mode(&self) -> NexoraAuthMode {
        if self.api_key.is_some() {
            NexoraAuthMode::Authenticated
        } else {
            NexoraAuthMode::UnauthenticatedLoopback
        }
    }

    /// Current effective circuit breaker state evaluated against the monotonic clock.
    pub fn circuit_state(&self) -> CircuitBreakerState {
        let guard = self.breaker.lock().expect("nexora breaker poisoned");
        match guard.state {
            CircuitBreakerState::Open => {
                if let Some(until) = guard.open_until {
                    if Instant::now() >= until {
                        return CircuitBreakerState::HalfOpen;
                    }
                }
                CircuitBreakerState::Open
            }
            other => other,
        }
    }

    /// Handshake against `GET /version`.
    pub async fn version(&self) -> Result<VersionResponse, NexoraError> {
        self.execute_json::<(), VersionResponse>(
            reqwest::Method::GET,
            "/version",
            None,
            self.timeouts.health_and_version,
            "version",
            true,
        )
        .await
    }

    /// Probe readiness/health via `GET /health`.
    pub async fn health(&self) -> Result<HealthResponse, NexoraError> {
        self.execute_json::<(), HealthResponse>(
            reqwest::Method::GET,
            "/health",
            None,
            self.timeouts.health_and_version,
            "health",
            true,
        )
        .await
    }

    /// Submit an idempotent asynchronous retain (`POST /v1/default/banks/{bank_id}/memories`).
    pub async fn retain_async(
        &self,
        bank_id: &str,
        request: &RetainRequestDto,
    ) -> Result<RetainResponseDto, NexoraError> {
        let bank = validate_bank_segment(bank_id)?;
        if request.items.is_empty() {
            return Err(NexoraError::InvalidRequest(
                "retain request items must not be empty".to_string(),
            ));
        }
        if !request.is_async {
            return Err(NexoraError::InvalidRequest(
                "durable retain requires async=true so operation_id is honored".to_string(),
            ));
        }
        let raw_op_id = request.operation_id.as_deref().ok_or_else(|| {
            NexoraError::InvalidRequest(
                "durable retain requires a pre-allocated operation_id UUID".to_string(),
            )
        })?;
        let normalized_op_id = validate_operation_id(raw_op_id)
            .map_err(|e| NexoraError::InvalidRequest(e.to_string()))?;

        let scanner = SecretScanner::new();
        for item in &request.items {
            scan_value(&scanner, &item.content)?;
            if let Some(ctx) = &item.context {
                scanner
                    .ensure_safe(ctx)
                    .map_err(|e| NexoraError::InvalidRequest(e.to_string()))?;
            }
            if let Some(meta) = &item.metadata {
                for v in meta.values() {
                    scanner
                        .ensure_safe(v)
                        .map_err(|e| NexoraError::InvalidRequest(e.to_string()))?;
                }
            }
        }

        // Freeze normalized UUID into an owned payload once so retries NEVER regenerate it.
        let mut frozen = request.clone();
        frozen.operation_id = Some(normalized_op_id);
        let path = format!("/v1/default/banks/{}/memories", encode_path_segment(&bank));

        self.execute_json(
            reqwest::Method::POST,
            &path,
            Some(&frozen),
            self.timeouts.retain,
            "retain_async",
            true,
        )
        .await
    }

    /// Query asynchronous operation state (`GET /v1/default/banks/{bank_id}/operations/{operation_id}`).
    pub async fn get_operation_status(
        &self,
        bank_id: &str,
        operation_id: &str,
    ) -> Result<OperationStatusResponseDto, NexoraError> {
        let bank = validate_bank_segment(bank_id)?;
        let op_id = validate_operation_id(operation_id)
            .map_err(|e| NexoraError::InvalidRequest(e.to_string()))?;
        let path = format!(
            "/v1/default/banks/{}/operations/{}",
            encode_path_segment(&bank),
            encode_path_segment(&op_id)
        );
        self.execute_json::<(), OperationStatusResponseDto>(
            reqwest::Method::GET,
            &path,
            None,
            self.timeouts.operation_status,
            "get_operation_status",
            true,
        )
        .await
    }

    /// Standard fact recall (`POST /v1/default/banks/{bank_id}/memories/recall`).
    pub async fn recall(
        &self,
        bank_id: &str,
        request: &RecallRequestDto,
    ) -> Result<RecallResponseDto, NexoraError> {
        let bank = validate_bank_segment(bank_id)?;
        if request.query.trim().is_empty() {
            return Err(NexoraError::InvalidRequest(
                "recall query must not be empty".to_string(),
            ));
        }
        let path = format!(
            "/v1/default/banks/{}/memories/recall",
            encode_path_segment(&bank)
        );
        self.execute_json(
            reqwest::Method::POST,
            &path,
            Some(request),
            self.timeouts.recall,
            "recall",
            true,
        )
        .await
    }

    /// Chronological episode recall (`POST /v1/default/banks/{bank_id}/aura/recall/episodes`).
    pub async fn recall_episodes(
        &self,
        bank_id: &str,
        request: &AuraEpisodeRecallRequestDto,
    ) -> Result<AuraEpisodeRecallResponseDto, NexoraError> {
        let bank = validate_bank_segment(bank_id)?;
        if request.query.trim().is_empty() {
            return Err(NexoraError::InvalidRequest(
                "episode recall query must not be empty".to_string(),
            ));
        }
        let path = format!(
            "/v1/default/banks/{}/aura/recall/episodes",
            encode_path_segment(&bank)
        );
        self.execute_json(
            reqwest::Method::POST,
            &path,
            Some(request),
            self.timeouts.episode_recall,
            "recall_episodes",
            true,
        )
        .await
    }

    /// Deep knowledge reflection (`POST /v1/default/banks/{bank_id}/reflect`).
    pub async fn reflect(
        &self,
        bank_id: &str,
        request: &ReflectRequestDto,
    ) -> Result<ReflectResponseDto, NexoraError> {
        let bank = validate_bank_segment(bank_id)?;
        if request.query.trim().is_empty() {
            return Err(NexoraError::InvalidRequest(
                "reflect query must not be empty".to_string(),
            ));
        }
        let path = format!("/v1/default/banks/{}/reflect", encode_path_segment(&bank));
        self.execute_json(
            reqwest::Method::POST,
            &path,
            Some(request),
            self.timeouts.reflect,
            "reflect",
            true,
        )
        .await
    }

    async fn execute_json<Req: Serialize, Resp: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Req>,
        total_timeout: Duration,
        operation: &str,
        idempotent: bool,
    ) -> Result<Resp, NexoraError> {
        let body_bytes = match body {
            Some(b) => Some(serde_json::to_vec(b).map_err(|err| {
                NexoraError::InvalidRequest(format!("failed to serialize request: {err}"))
            })?),
            None => None,
        };

        let url = format!("{}{}", self.base_url, path);
        let max_attempts = if idempotent {
            self.max_idempotent_retries.saturating_add(1)
        } else {
            1
        };
        let deadline = Instant::now() + total_timeout;
        let mut last_err: Option<NexoraError> = None;

        for attempt in 0..max_attempts {
            let permit = self.acquire_breaker_permit()?;
            let now = Instant::now();
            if now >= deadline {
                permit.record_non_transient();
                return Err(last_err.unwrap_or_else(|| NexoraError::Timeout {
                    request_id: next_request_id(),
                    operation: operation.to_string(),
                }));
            }
            let remaining = deadline - now;
            let has_retries_left = !permit.probed_half_open && (attempt + 1 < max_attempts);
            let attempt_timeout = if has_retries_left {
                remaining.min((total_timeout / 2).max(Duration::from_millis(1)))
            } else {
                remaining
            };

            let request_id = next_request_id();
            let mut req: RequestBuilder = self
                .http
                .request(method.clone(), &url)
                .timeout(attempt_timeout)
                .header("X-Request-Id", &request_id)
                .header("Accept", "application/json");

            if let Some(key) = &self.api_key {
                req = req.header("Authorization", format!("Bearer {key}"));
            }
            if let Some(bytes) = &body_bytes {
                req = req
                    .header("Content-Type", "application/json")
                    .body(bytes.clone());
            }

            let err = match req.send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    let retry_after = resp
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok());
                    let raw_text = resp.text().await.unwrap_or_default();

                    if (200..300).contains(&status) {
                        match serde_json::from_str::<Resp>(&raw_text) {
                            Ok(parsed) => {
                                permit.record_success();
                                return Ok(parsed);
                            }
                            Err(parse_err) => {
                                permit.record_non_transient();
                                return Err(NexoraError::InvalidJson {
                                    request_id,
                                    detail: redact_detail(
                                        &parse_err.to_string(),
                                        self.api_key.as_deref(),
                                    ),
                                });
                            }
                        }
                    }

                    if (300..400).contains(&status) {
                        permit.record_non_transient();
                        return Err(NexoraError::RedirectBlocked { status, request_id });
                    }

                    let detail = redact_detail(&raw_text, self.api_key.as_deref());
                    match status {
                        401 => {
                            permit.record_non_transient();
                            return Err(NexoraError::Unauthorized { request_id, detail });
                        }
                        409 => {
                            permit.record_non_transient();
                            return Err(NexoraError::Conflict { request_id, detail });
                        }
                        429 => NexoraError::RateLimited {
                            request_id,
                            retry_after_secs: retry_after,
                            detail,
                        },
                        500..=599 => NexoraError::ServerError {
                            status,
                            request_id,
                            detail,
                        },
                        _ => {
                            permit.record_non_transient();
                            return Err(NexoraError::HttpStatus {
                                status,
                                request_id,
                                detail,
                            });
                        }
                    }
                }
                Err(req_err) => {
                    if req_err.is_timeout() {
                        NexoraError::Timeout {
                            request_id,
                            operation: operation.to_string(),
                        }
                    } else {
                        NexoraError::Network {
                            request_id,
                            detail: redact_detail(&req_err.to_string(), self.api_key.as_deref()),
                        }
                    }
                }
            };

            let opened_now = permit.record_transient_failure();
            let remaining_after = deadline.saturating_duration_since(Instant::now());
            let can_retry = idempotent
                && err.is_transient()
                && !opened_now
                && (attempt + 1 < max_attempts)
                && !remaining_after.is_zero();
            last_err = Some(err);

            if !can_retry {
                break;
            }

            let sleep_dur = (self.retry_backoff * (attempt + 1)).min(remaining_after);
            cancellable_sleep(sleep_dur).await;
        }

        Err(last_err.unwrap_or_else(|| NexoraError::Timeout {
            request_id: next_request_id(),
            operation: operation.to_string(),
        }))
    }

    fn acquire_breaker_permit(&self) -> Result<BreakerPermit<'_>, NexoraError> {
        let now = Instant::now();
        let mut guard = self.breaker.lock().expect("nexora breaker poisoned");
        match guard.state {
            CircuitBreakerState::Closed => Ok(BreakerPermit {
                client: self,
                probed_half_open: false,
                resolved: false,
            }),
            CircuitBreakerState::Open => {
                if let Some(until) = guard.open_until {
                    if now < until {
                        let remaining = until.saturating_duration_since(now).as_millis() as u64;
                        return Err(NexoraError::CircuitOpen {
                            retry_after_ms: remaining.max(1),
                        });
                    }
                }
                guard.state = CircuitBreakerState::HalfOpen;
                guard.open_until = None;
                guard.half_open_in_flight = 1;
                Ok(BreakerPermit {
                    client: self,
                    probed_half_open: true,
                    resolved: false,
                })
            }
            CircuitBreakerState::HalfOpen => {
                let max_probes = self.breaker_cfg.half_open_max_probes.max(1);
                if guard.half_open_in_flight >= max_probes {
                    return Err(NexoraError::CircuitOpen { retry_after_ms: 50 });
                }
                guard.half_open_in_flight = guard.half_open_in_flight.saturating_add(1);
                Ok(BreakerPermit {
                    client: self,
                    probed_half_open: true,
                    resolved: false,
                })
            }
        }
    }
}

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

async fn cancellable_sleep(duration: Duration) {
    if duration.is_zero() {
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let _guard = CancelOnDrop(Arc::clone(&cancel));
    let deadline = Instant::now() + duration;
    let _ = tauri::async_runtime::spawn_blocking(move || {
        while !cancel.load(Ordering::Acquire) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let step = (deadline - now).min(Duration::from_millis(10));
            std::thread::sleep(step);
        }
    })
    .await;
}

fn scan_value(scanner: &SecretScanner, value: &Value) -> Result<(), NexoraError> {
    match value {
        Value::String(s) => scanner
            .ensure_safe(s)
            .map_err(|e| NexoraError::InvalidRequest(e.to_string())),
        other => {
            let serialized = serde_json::to_string(other)
                .map_err(|e| NexoraError::InvalidRequest(format!("invalid item content: {e}")))?;
            scanner
                .ensure_safe(&serialized)
                .map_err(|e| NexoraError::InvalidRequest(e.to_string()))
        }
    }
}

fn validate_bank_segment(bank_id: &str) -> Result<String, NexoraError> {
    let trimmed = bank_id.trim();
    if trimmed.is_empty() {
        return Err(NexoraError::InvalidRequest(
            "bank_id must not be empty".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn next_request_id() -> String {
    let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    format!(
        "nx-{}-{}-{seq}",
        std::process::id(),
        Utc::now().timestamp_millis()
    )
}

fn parse_and_validate_base_url(url: &str) -> Result<(bool, String), NexoraError> {
    let (is_https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(NexoraError::InvalidConfig(
            "NEXORA base_url must start with http:// or https://".to_string(),
        ));
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(NexoraError::InvalidConfig(
            "NEXORA base_url has empty host or embedded userinfo credentials".to_string(),
        ));
    }

    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((ipv6, _)) = after_open.split_once(']') else {
            return Err(NexoraError::InvalidConfig(
                "NEXORA base_url has malformed IPv6 host".to_string(),
            ));
        };
        ipv6.to_string()
    } else {
        authority
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_string()
    };

    if host.is_empty() {
        return Err(NexoraError::InvalidConfig(
            "NEXORA base_url host must not be empty".to_string(),
        ));
    }

    Ok((is_https, host.to_ascii_lowercase()))
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

fn encode_path_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for byte in seg.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
