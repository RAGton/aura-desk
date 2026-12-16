//! Centralized secret inspection for AuraDesk core.
//!
//! Detects recognizable credentials (API keys, JWTs, Bearer tokens, PEM private
//! keys, provider tokens, connection URIs, and high-entropy credential
//! assignments) while minimizing false positives on normal technical prose and
//! placeholder config examples. Never echoes or logs raw matched secrets.

use std::sync::OnceLock;

use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::CoreError;

const DEFAULT_MAX_SCAN_BYTES: usize = 1_048_576;
const DEFAULT_MIN_BEARER_ENTROPY: f64 = 3.2;
const DEFAULT_MIN_ASSIGNMENT_ENTROPY: f64 = 3.0;

/// Classification of a detected sensitive credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    /// Generic provider API key (e.g. `sk-...`).
    ApiKey,
    /// Valid JSON Web Token with decodable JSON header.
    Jwt,
    /// HTTP `Bearer <token>` credential with non-placeholder entropy.
    BearerToken,
    /// PEM private key header block.
    PrivateKey,
    /// Provider-specific credential (`AKIA...`, `ghp_...`, `AIza...`, `xox...`, `sk_live_...`).
    ProviderCredential,
    /// Embedded password in a database or service connection URI.
    ConnectionCredential,
    /// Credential assigned to a secret-like key (`api_key=...`, `password=...`).
    CredentialAssignment,
}

impl SecretKind {
    /// Stable lowercase identifier for diagnostics and telemetry.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ApiKey => "api_key",
            Self::Jwt => "jwt",
            Self::BearerToken => "bearer_token",
            Self::PrivateKey => "private_key",
            Self::ProviderCredential => "provider_credential",
            Self::ConnectionCredential => "connection_credential",
            Self::CredentialAssignment => "credential_assignment",
        }
    }
}

/// Metadata describing a single secret finding without exposing the raw secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretFinding {
    /// Classification of the detected credential.
    pub kind: SecretKind,
    /// Identifier of the rule that matched.
    pub rule_id: String,
    /// Byte offset of the match start in the scanned string.
    pub start: usize,
    /// Byte offset of the match end in the scanned string.
    pub end: usize,
    /// Complementary Shannon entropy (bits per byte) when evaluated.
    pub entropy_bits_per_char: Option<f64>,
}

/// Structured result of [`SecretScanner::scan`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum SecretScanResult {
    /// No recognizable secrets detected.
    Safe,
    /// One or more sensitive credentials detected (raw values omitted).
    SensitiveDetected {
        /// Ordered list of redaction-safe findings.
        findings: Vec<SecretFinding>,
    },
    /// Scanning could not complete safely (e.g. payload exceeded max scan limit).
    ScanError {
        /// Safe description of why scanning failed.
        reason: String,
    },
}

/// Configurable, zero-I/O scanner for credentials and secrets.
#[derive(Debug, Clone)]
pub struct SecretScanner {
    /// Maximum input size in bytes accepted for scanning.
    pub max_scan_bytes: usize,
    /// Minimum Shannon entropy required for Bearer token matches.
    pub min_bearer_entropy: f64,
    /// Minimum Shannon entropy required for key/value credential assignments.
    pub min_assignment_entropy: f64,
}

impl Default for SecretScanner {
    fn default() -> Self {
        Self {
            max_scan_bytes: DEFAULT_MAX_SCAN_BYTES,
            min_bearer_entropy: DEFAULT_MIN_BEARER_ENTROPY,
            min_assignment_entropy: DEFAULT_MIN_ASSIGNMENT_ENTROPY,
        }
    }
}

impl SecretScanner {
    /// Construct a [`SecretScanner`] with default thresholds.
    pub fn new() -> Self {
        Self::default()
    }

    /// Construct a [`SecretScanner`] with a custom `max_scan_bytes` ceiling.
    pub fn with_max_bytes(max_scan_bytes: usize) -> Self {
        Self {
            max_scan_bytes,
            ..Self::default()
        }
    }

    /// Compute base-2 Shannon entropy (bits per byte) of `s`.
    pub fn shannon_entropy(s: &str) -> f64 {
        let bytes = s.as_bytes();
        if bytes.is_empty() {
            return 0.0;
        }
        let mut counts = [0usize; 256];
        for &b in bytes {
            counts[b as usize] += 1;
        }
        let len = bytes.len() as f64;
        let mut entropy = 0.0;
        for &c in &counts {
            if c > 0 {
                let p = (c as f64) / len;
                entropy -= p * p.log2();
            }
        }
        entropy
    }

    /// Inspect `input` for secrets without mutating or echoing matched secrets.
    pub fn scan(&self, input: &str) -> SecretScanResult {
        if input.len() > self.max_scan_bytes {
            return SecretScanResult::ScanError {
                reason: format!(
                    "input length {} bytes exceeds max_scan_bytes ({})",
                    input.len(),
                    self.max_scan_bytes
                ),
            };
        }

        let mut findings = Vec::new();
        let rules = compiled_rules();

        for m in rules.private_key.find_iter(input) {
            findings.push(SecretFinding {
                kind: SecretKind::PrivateKey,
                rule_id: "pem_private_key".to_string(),
                start: m.start(),
                end: m.end(),
                entropy_bits_per_char: None,
            });
        }

        for (rule_id, kind, re) in [
            ("sk_api_key", SecretKind::ApiKey, &rules.sk_key),
            ("aws_access_key", SecretKind::ProviderCredential, &rules.aws_key),
            ("github_pat", SecretKind::ProviderCredential, &rules.github_pat),
            ("google_api_key", SecretKind::ProviderCredential, &rules.google_key),
            ("slack_token", SecretKind::ProviderCredential, &rules.slack_token),
            ("stripe_key", SecretKind::ProviderCredential, &rules.stripe_key),
        ] {
            for m in re.find_iter(input) {
                let val = m.as_str();
                if is_placeholder(val) {
                    continue;
                }
                findings.push(SecretFinding {
                    kind,
                    rule_id: rule_id.to_string(),
                    start: m.start(),
                    end: m.end(),
                    entropy_bits_per_char: Some(Self::shannon_entropy(val)),
                });
            }
        }

        for caps in rules.jwt.captures_iter(input) {
            if let Some(full) = caps.get(0) {
                if let Some(header_b64) = caps.get(1).map(|m| m.as_str()) {
                    if is_valid_jwt_header(header_b64) {
                        findings.push(SecretFinding {
                            kind: SecretKind::Jwt,
                            rule_id: "jwt_token".to_string(),
                            start: full.start(),
                            end: full.end(),
                            entropy_bits_per_char: Some(Self::shannon_entropy(full.as_str())),
                        });
                    }
                }
            }
        }

        for caps in rules.bearer.captures_iter(input) {
            if let (Some(full), Some(tok)) = (caps.get(0), caps.get(1)) {
                let val = tok.as_str();
                if is_placeholder(val) {
                    continue;
                }
                let entropy = Self::shannon_entropy(val);
                if entropy >= self.min_bearer_entropy {
                    findings.push(SecretFinding {
                        kind: SecretKind::BearerToken,
                        rule_id: "bearer_token".to_string(),
                        start: full.start(),
                        end: full.end(),
                        entropy_bits_per_char: Some(entropy),
                    });
                }
            }
        }

        for caps in rules.connection_uri.captures_iter(input) {
            if let (Some(full), Some(pass)) = (caps.get(0), caps.get(1)) {
                let val = pass.as_str();
                if val.starts_with('$') || is_placeholder(val) {
                    continue;
                }
                findings.push(SecretFinding {
                    kind: SecretKind::ConnectionCredential,
                    rule_id: "connection_uri_password".to_string(),
                    start: full.start(),
                    end: full.end(),
                    entropy_bits_per_char: Some(Self::shannon_entropy(val)),
                });
            }
        }

        for caps in rules.assignment.captures_iter(input) {
            if let (Some(full), Some(val_m)) = (caps.get(0), caps.get(1)) {
                let val = val_m.as_str();
                if val.starts_with('$') || is_placeholder(val) || is_lowercase_kebab_or_snake(val) {
                    continue;
                }
                let entropy = Self::shannon_entropy(val);
                if entropy >= self.min_assignment_entropy {
                    findings.push(SecretFinding {
                        kind: SecretKind::CredentialAssignment,
                        rule_id: "credential_assignment".to_string(),
                        start: full.start(),
                        end: full.end(),
                        entropy_bits_per_char: Some(entropy),
                    });
                }
            }
        }

        if findings.is_empty() {
            SecretScanResult::Safe
        } else {
            findings.sort_by_key(|f| (f.start, f.end));
            SecretScanResult::SensitiveDetected { findings }
        }
    }

    /// Return `Ok(())` when `input` is safe, or a sanitized `CoreError` on detection/error.
    pub fn ensure_safe(&self, input: &str) -> Result<(), CoreError> {
        match self.scan(input) {
            SecretScanResult::Safe => Ok(()),
            SecretScanResult::SensitiveDetected { findings } => {
                let mut kinds: Vec<&'static str> =
                    findings.iter().map(|f| f.kind.as_str()).collect();
                kinds.sort_unstable();
                kinds.dedup();
                Err(CoreError::validation(
                    "content",
                    format!(
                        "sensitive data detected ({} finding(s): {})",
                        findings.len(),
                        kinds.join(", ")
                    ),
                ))
            }
            SecretScanResult::ScanError { reason } => Err(CoreError::internal(format!(
                "secret scan failed: {reason}"
            ))),
        }
    }

    /// Replace all detected secret spans in `input` with `[REDACTED:<kind>]`.
    pub fn redact(&self, input: &str) -> String {
        let SecretScanResult::SensitiveDetected { mut findings } = self.scan(input) else {
            return input.to_string();
        };
        findings.sort_by_key(|f| f.start);
        let mut out = String::with_capacity(input.len());
        let mut cursor = 0usize;
        for f in findings {
            if f.start < cursor || f.end > input.len() || f.start > f.end {
                continue;
            }
            if !input.is_char_boundary(f.start) || !input.is_char_boundary(f.end) {
                continue;
            }
            out.push_str(&input[cursor..f.start]);
            out.push_str("[REDACTED:");
            out.push_str(f.kind.as_str());
            out.push(']');
            cursor = f.end;
        }
        out.push_str(&input[cursor..]);
        out
    }
}

struct CompiledRules {
    private_key: Regex,
    sk_key: Regex,
    aws_key: Regex,
    github_pat: Regex,
    google_key: Regex,
    slack_token: Regex,
    stripe_key: Regex,
    jwt: Regex,
    bearer: Regex,
    connection_uri: Regex,
    assignment: Regex,
}

fn compiled_rules() -> &'static CompiledRules {
    static RULES: OnceLock<CompiledRules> = OnceLock::new();
    RULES.get_or_init(|| CompiledRules {
        private_key: Regex::new(
            r"-----BEGIN (?:RSA |EC |DSA |OPENSSH |PGP |ENCRYPTED )?PRIVATE KEY-----",
        )
        .expect("private_key regex"),
        sk_key: Regex::new(r"\bsk-(?:proj-|ant-api\d*-)?[A-Za-z0-9_-]{20,}\b")
            .expect("sk_key regex"),
        aws_key: Regex::new(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").expect("aws_key regex"),
        github_pat: Regex::new(
            r"\b(?:(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,})\b",
        )
        .expect("github_pat regex"),
        google_key: Regex::new(r"\bAIza[0-9A-Za-z_-]{35}\b").expect("google_key regex"),
        slack_token: Regex::new(r"\bxox[baprs]-[0-9A-Za-z-]{10,}\b").expect("slack_token regex"),
        stripe_key: Regex::new(r"\b[rs]k_(?:live|test)_[0-9A-Za-z]{24,}\b")
            .expect("stripe_key regex"),
        jwt: Regex::new(r"\b(eyJ[A-Za-z0-9_-]{6,})\.eyJ[A-Za-z0-9_-]{6,}\.[A-Za-z0-9_-]{10,}\b")
            .expect("jwt regex"),
        bearer: Regex::new(r"(?i)\bBearer\s+([A-Za-z0-9._~+/=-]{16,})").expect("bearer regex"),
        connection_uri: Regex::new(
            r"\b(?:postgres|postgresql|mysql|mongodb(?:\+srv)?|redis|amqp|https?)://[^:\s/@]+:([^@\s/]{6,})@[^\s/]+",
        )
        .expect("connection_uri regex"),
        assignment: Regex::new(
            r#"(?i)\b(?:api[_-]?key|access[_-]?token|auth[_-]?token|secret[_-]?key|client[_-]?secret|private[_-]?key|password|passwd|db_password)\b\s*[:=]\s*["']?([^\s"';,]{8,})["']?"#,
        )
        .expect("assignment regex"),
    })
}

fn is_valid_jwt_header(header_b64: &str) -> bool {
    let decoded = URL_SAFE_NO_PAD
        .decode(header_b64)
        .or_else(|_| URL_SAFE.decode(header_b64));
    let Ok(bytes) = decoded else {
        return false;
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    val.is_object()
}

fn is_placeholder(val: &str) -> bool {
    let lower = val.to_ascii_lowercase();
    const MARKERS: [&str; 17] = [
        "example",
        "changeme",
        "placeholder",
        "your_",
        "your-",
        "dummy",
        "replace_me",
        "replace-me",
        "redacted",
        "<token",
        "<secret",
        "<pass",
        "xxxx",
        "000000",
        "12345678",
        "test_key",
        "fake_",
    ];
    MARKERS.iter().any(|m| lower.contains(m))
}

fn is_lowercase_kebab_or_snake(val: &str) -> bool {
    !val.is_empty()
        && val
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'-' || b == b'_')
}
