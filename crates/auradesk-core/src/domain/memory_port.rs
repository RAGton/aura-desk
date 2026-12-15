//! Decoupled memory port for the AuraDesk Agent Engine (`auradesk-core`).
//!
//! Keeps `auradesk-core` independent of NEXORA/Hindsight HTTP, PostgreSQL, or
//! LightRAG adapters living in `crates/auradesk`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Origin of a recalled memory item, kept explicit so historical memory is
/// never confused with verified current source code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryOrigin {
    /// Legacy Hindsight semantic memory bank (preserved for historical records).
    Hindsight,
    /// LightRAG knowledge graph.
    Lightrag,
    /// Local SQLite memory store.
    Local,
    /// Official NEXORA cognitive memory engine.
    Nexora,
}

/// Explicit provenance and confidence metadata returned by a memory backend.
///
/// Unknown provenance MUST use [`MemoryProvenance::unknown`] (`known = false`)
/// rather than synthesizing confidence or origin values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProvenance {
    /// Source identifier reported by the backend, if known.
    #[serde(default)]
    pub source: Option<String>,
    /// Backend-reported confidence score when available; never fabricated.
    #[serde(default)]
    pub confidence: Option<f32>,
    /// Backend-classified memory kind (e.g. `preference`, `technical`, `experience`).
    #[serde(default)]
    pub memory_kind: Option<String>,
    /// Whether provenance was actually provided by the backend.
    #[serde(default)]
    pub known: bool,
}

impl MemoryProvenance {
    /// Construct an explicitly unknown provenance marker.
    pub fn unknown() -> Self {
        Self {
            source: None,
            confidence: None,
            memory_kind: None,
            known: false,
        }
    }
}

impl Default for MemoryProvenance {
    fn default() -> Self {
        Self::unknown()
    }
}

/// Single recalled memory item returned by `MemoryPort::recall`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryItem {
    /// Unique identifier in the source memory engine.
    pub id: String,
    /// Short title or topic.
    pub title: String,
    /// Recalled content snippet.
    pub content: String,
    /// Source engine that produced this item.
    pub origin: MemoryOrigin,
    /// Relevance score in `[0.0, 1.0]` (or engine-native positive score).
    pub score: f32,
    /// Optional creation timestamp.
    pub created_at: Option<String>,
}

/// Enriched recalled memory carrying explicit provenance without breaking [`MemoryItem`] callers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecalledMemory {
    /// Core recalled memory fields.
    pub item: MemoryItem,
    /// Explicit provenance (defaults to unknown when omitted).
    #[serde(default)]
    pub provenance: MemoryProvenance,
    /// Backend fact type (e.g. `world`, `experience`, `observation`).
    #[serde(default)]
    pub fact_type: Option<String>,
    /// Originating bank identifier preserved structurally (e.g. `aura-main`, `project:<id>`, `bot:<slug>`).
    #[serde(default)]
    pub bank_id: Option<String>,
}

/// Retrieval depth budget for recall and reflect queries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecallBudget {
    /// Low retrieval budget.
    Low,
    /// Balanced default retrieval budget.
    #[default]
    Mid,
    /// High retrieval budget.
    High,
}

/// Query parameters for `MemoryPort::recall`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryQuery {
    /// Natural-language search query.
    pub query: String,
    /// Maximum number of items to return.
    pub limit: usize,
    /// Optional bank/namespace filter.
    pub bank: Option<String>,
}

/// Delivery state of an asynchronous retain request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RetainOperationState {
    /// Queued locally prior to or awaiting retry.
    Pending,
    /// Accepted asynchronously by backend (not yet confirmed persisted).
    Submitted,
    /// Confirmed persisted server-side.
    Completed,
    /// Terminal failure.
    Failed,
}

/// Structured durable retain request with explicit bank and idempotency `operation_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetainItemRequest {
    /// Target isolated bank (e.g. `aura-main` or `project:<id>`).
    pub bank: String,
    /// Sanitized memory content to retain.
    pub content: String,
    /// Optional contextual note for extraction/classification.
    #[serde(default)]
    pub context: Option<String>,
    /// Optional classification/scope tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional key-value metadata.
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
    /// Client-generated UUID reused across retries of the same logical operation.
    pub operation_id: String,
    /// Optional RFC 3339 occurrence timestamp.
    #[serde(default)]
    pub timestamp: Option<String>,
}

/// Acknowledgement returned by `MemoryPort::retain_item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetainAck {
    /// Bank confirmed by the backend response.
    pub bank_id: String,
    /// Server-acknowledged operation UUID, if async.
    #[serde(default)]
    pub operation_id: Option<String>,
    /// `true` when accepted asynchronously (`Submitted` != persisted).
    pub accepted_async: bool,
    /// Current lifecycle state of this retain acknowledgement.
    pub state: RetainOperationState,
}

/// Status of an asynchronous backend retain operation (`GET /operations/{id}`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationStatus {
    /// Operation UUID.
    pub operation_id: String,
    /// Raw status string reported by the backend (`pending`, `completed`, `failed`, ...).
    pub status: String,
    /// Completion timestamp when finished.
    #[serde(default)]
    pub completed_at: Option<String>,
    /// Failure description when failed.
    #[serde(default)]
    pub error_message: Option<String>,
    /// Server-side retry count, if reported.
    #[serde(default)]
    pub retry_count: Option<u32>,
}

/// Query parameters for chronological episode recall.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeQuery {
    /// Natural-language query.
    pub query: String,
    /// Target isolated bank identifier.
    pub bank: String,
    /// Maximum episodes to return.
    pub limit: usize,
    /// Maximum chronological events included per episode.
    pub max_events_per_episode: usize,
}

/// Single event within a recalled [`Episode`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeEvent {
    /// Backing memory unit identifier.
    pub memory_id: String,
    /// Event text.
    pub text: String,
    /// Fact type (`world`, `experience`, `observation`, ...).
    #[serde(default)]
    pub fact_type: Option<String>,
    /// Start timestamp in chronological order, if available.
    #[serde(default)]
    pub occurred_start: Option<String>,
    /// Explicit provenance metadata (defaults to unknown).
    #[serde(default)]
    pub provenance: MemoryProvenance,
}

/// Chronologically reconstructed experience episode.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    /// Unique episode identifier.
    pub episode_id: String,
    /// Bank containing this episode.
    pub bank_id: String,
    /// Optional episode title.
    #[serde(default)]
    pub title: Option<String>,
    /// Mechanical summary of episode facts.
    #[serde(default)]
    pub summary: Option<String>,
    /// Episode goal, if recorded.
    #[serde(default)]
    pub goal: Option<String>,
    /// Episode outcome, if recorded.
    #[serde(default)]
    pub outcome: Option<String>,
    /// ISO start timestamp.
    #[serde(default)]
    pub started_at: Option<String>,
    /// ISO end timestamp.
    #[serde(default)]
    pub ended_at: Option<String>,
    /// Events ordered chronologically.
    #[serde(default)]
    pub events: Vec<EpisodeEvent>,
    /// Episode-level provenance (defaults to unknown).
    #[serde(default)]
    pub provenance: MemoryProvenance,
    /// Retrieval relevance score.
    pub retrieval_score: f32,
}

/// Policy-gated query for deep reflection over consolidated knowledge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReflectQuery {
    /// Synthesis question.
    pub query: String,
    /// Target isolated bank identifier.
    pub bank: String,
    /// Optional framing context.
    #[serde(default)]
    pub context: Option<String>,
    /// Maximum tokens allowed in synthesized response.
    #[serde(default)]
    pub max_tokens: Option<usize>,
    /// Retrieval budget for reflection.
    #[serde(default)]
    pub budget: RecallBudget,
}

/// Underlying fact cited by a [`ReflectResult`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReflectEvidence {
    /// Backing fact ID when provided by backend.
    #[serde(default)]
    pub id: Option<String>,
    /// Supporting fact text.
    pub text: String,
    /// Fact type (`world`, `experience`, `observation`, ...).
    #[serde(default)]
    pub fact_type: Option<String>,
    /// Occurrence start timestamp when available.
    #[serde(default)]
    pub occurred_start: Option<String>,
}

/// Result of a deep reflection query, including supporting memory citations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReflectResult {
    /// Synthesized answer text (must still be treated as historical/unverified against live code).
    pub text: String,
    /// Cited backing memory facts (`based_on.memories`).
    #[serde(default)]
    pub memories: Vec<ReflectEvidence>,
    /// Number of mental models consulted.
    #[serde(default)]
    pub mental_model_count: usize,
    /// Number of directives consulted.
    #[serde(default)]
    pub directive_count: usize,
}

/// Port implemented by host memory adapters (e.g. NEXORA in `crates/auradesk`).
///
/// Unsupported write or extended operations MUST fail explicitly rather than
/// silently discarding writes or fabricating results.
pub trait MemoryPort {
    /// Recall task-relevant memories without mutating state.
    fn recall(&self, query: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError>;

    /// Legacy retain entrypoint; implementations MUST fail explicitly if unsupported
    /// rather than silently dropping memories.
    fn retain(&self, _title: &str, _content: &str, _tags: &[String]) -> Result<(), CoreError> {
        Err(CoreError::validation(
            "memory_port",
            "retain is not supported by this MemoryPort",
        ))
    }

    /// Submit a durable, bank-scoped retain item with idempotency `operation_id`.
    fn retain_item(&self, _req: &RetainItemRequest) -> Result<RetainAck, CoreError> {
        Err(CoreError::validation(
            "memory_port",
            "retain_item is not supported by this MemoryPort",
        ))
    }

    /// Query asynchronous operation completion status (`GET /operations/{id}`).
    fn get_operation_status(
        &self,
        _bank: &str,
        _operation_id: &str,
    ) -> Result<OperationStatus, CoreError> {
        Err(CoreError::validation(
            "memory_port",
            "get_operation_status is not supported by this MemoryPort",
        ))
    }

    /// Reconstruct chronological experience episodes matching `query`.
    fn recall_episodes(&self, _query: &EpisodeQuery) -> Result<Vec<Episode>, CoreError> {
        Err(CoreError::validation(
            "memory_port",
            "recall_episodes is not supported by this MemoryPort",
        ))
    }

    /// Run a policy-gated deep reflection query over consolidated knowledge.
    fn reflect(&self, _query: &ReflectQuery) -> Result<ReflectResult, CoreError> {
        Err(CoreError::validation(
            "memory_port",
            "reflect is not supported by this MemoryPort",
        ))
    }
}

/// No-op `MemoryPort` used when no external memory backend is configured.
///
/// `recall` safely returns empty results; mutating/extended operations fail
/// explicitly rather than pretending persistence succeeded.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopMemoryPort;

impl MemoryPort for NoopMemoryPort {
    fn recall(&self, _query: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError> {
        Ok(Vec::new())
    }
}
