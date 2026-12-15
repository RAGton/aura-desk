//! Exact HTTP DTO contracts aligned with live NEXORA OpenAPI `1.3.0`.
//!
//! No invented fields (e.g. `RecallRequestDto` intentionally omits `limit`,
//! and no unverified Working Memory HTTP endpoint is defined here).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Feature flags returned by `GET /version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeaturesInfo {
    pub observations: bool,
    pub mcp: bool,
    pub worker: bool,
    pub bank_config_api: bool,
    pub bank_llm_health: bool,
    pub file_upload_api: bool,
    pub document_export_api: bool,
    pub document_import_api: bool,
    #[serde(default)]
    pub knowledge_banks: bool,
    pub audit_log: bool,
    pub llm_trace: bool,
    pub store_document_text: bool,
}

/// Response from `GET /version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionResponse {
    pub api_version: String,
    pub features: FeaturesInfo,
}

/// Response from `GET /health`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    #[serde(default)]
    pub database: Option<String>,
    #[serde(default)]
    pub db_acquire_ms: Option<f64>,
    #[serde(default)]
    pub db_pool_waiting: Option<u64>,
    #[serde(default)]
    pub db_pool_in_use: Option<u64>,
    #[serde(default)]
    pub db_pool_max: Option<u64>,
    #[serde(default)]
    pub db_pool_idle: Option<u64>,
}

/// OpenAPI `Budget` enum (`low | mid | high`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Budget {
    Low,
    #[default]
    Mid,
    High,
}

/// OpenAPI `TokenUsage`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsageDto {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub cached_tokens: u64,
    #[serde(default)]
    pub thoughts_tokens: u64,
}

/// OpenAPI `MemoryItem` element inside [`RetainRequestDto`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetainMemoryItemDto {
    pub content: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation_scopes: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_mode: Option<String>,
}

/// OpenAPI `RetainRequest` for `POST /v1/default/banks/{bank_id}/memories`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetainRequestDto {
    pub items: Vec<RetainMemoryItemDto>,
    #[serde(rename = "async")]
    pub is_async: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub document_tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation_id: Option<String>,
}

/// OpenAPI `RetainResponse`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetainResponseDto {
    pub success: bool,
    pub bank_id: String,
    pub items_count: usize,
    #[serde(rename = "async")]
    pub is_async: bool,
    #[serde(default)]
    pub operation_id: Option<String>,
    #[serde(default)]
    pub operation_ids: Option<Vec<String>>,
    #[serde(default)]
    pub usage: Option<TokenUsageDto>,
}

/// OpenAPI `OperationProgress`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationProgressDto {
    pub stage: String,
    pub at: String,
    #[serde(default)]
    pub processed: Option<u64>,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub detail: Option<BTreeMap<String, i64>>,
}

/// OpenAPI `OperationStatusResponse` for `GET /v1/default/banks/{bank_id}/operations/{operation_id}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OperationStatusResponseDto {
    pub operation_id: String,
    pub status: String,
    #[serde(default)]
    pub operation_type: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub task_type: Option<String>,
    #[serde(default)]
    pub mental_model_id: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub completed_at: Option<String>,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub retry_count: Option<u32>,
    #[serde(default)]
    pub next_retry_at: Option<String>,
    #[serde(default)]
    pub progress: Option<OperationProgressDto>,
    #[serde(default)]
    pub result_metadata: Option<Value>,
}

/// OpenAPI `RecallScores`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallScoresDto {
    #[serde(rename = "final")]
    pub final_score: f64,
    #[serde(default)]
    pub reranker: Option<f64>,
    #[serde(default)]
    pub semantic: Option<f64>,
    #[serde(default)]
    pub keyword: Option<f64>,
}

/// OpenAPI `RecallRequest` for `POST /v1/default/banks/{bank_id}/memories/recall`.
///
/// Intentionally has no `limit` field, matching NEXORA OpenAPI 1.3.0.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecallRequestDto {
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefer_observations: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<Budget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query_timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags_match: Option<String>,
}

/// OpenAPI `RecallResult`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallResultDto {
    pub id: String,
    pub text: String,
    #[serde(rename = "type", default)]
    pub fact_type: Option<String>,
    #[serde(default)]
    pub entities: Option<Vec<String>>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub occurred_start: Option<String>,
    #[serde(default)]
    pub occurred_end: Option<String>,
    #[serde(default)]
    pub mentioned_at: Option<String>,
    #[serde(default)]
    pub document_id: Option<String>,
    #[serde(default)]
    pub metadata: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub chunk_id: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub source_fact_ids: Option<Vec<String>>,
    #[serde(default)]
    pub proof_count: Option<u64>,
    #[serde(default)]
    pub scores: Option<RecallScoresDto>,
}

/// OpenAPI `RecallResponse`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecallResponseDto {
    pub results: Vec<RecallResultDto>,
    #[serde(default)]
    pub trace: Option<Value>,
    #[serde(default)]
    pub entities: Option<Value>,
    #[serde(default)]
    pub chunks: Option<Value>,
    #[serde(default)]
    pub source_facts: Option<BTreeMap<String, RecallResultDto>>,
    #[serde(default)]
    pub source_facts_truncated: Option<bool>,
}

/// OpenAPI `AuraEpisodeRecallRequest` for `POST /v1/default/banks/{bank_id}/aura/recall/episodes`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuraEpisodeRecallRequestDto {
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_events_per_episode: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query_timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags_match: Option<String>,
}

/// OpenAPI `AuraEpisodeEventResponse`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuraEpisodeEventResponseDto {
    pub memory_id: String,
    pub text: String,
    #[serde(rename = "type", default)]
    pub fact_type: Option<String>,
    #[serde(default)]
    pub occurred_start: Option<String>,
    #[serde(default)]
    pub occurred_end: Option<String>,
    #[serde(default)]
    pub mentioned_at: Option<String>,
    #[serde(default)]
    pub event_date: Option<String>,
    #[serde(default)]
    pub document_id: Option<String>,
    #[serde(default)]
    pub chunk_id: Option<String>,
    #[serde(default)]
    pub entities: Option<Vec<String>>,
    #[serde(default)]
    pub provenance: Option<Value>,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub memory_kind: Option<String>,
}

/// OpenAPI `AuraEpisodeResponse`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuraEpisodeResponseDto {
    pub episode_id: String,
    pub bank_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub entities: Option<Vec<String>>,
    #[serde(default)]
    pub events: Vec<AuraEpisodeEventResponseDto>,
    #[serde(default)]
    pub decisions: Vec<AuraEpisodeEventResponseDto>,
    #[serde(default)]
    pub outcomes: Vec<AuraEpisodeEventResponseDto>,
    #[serde(default)]
    pub provenance: Option<Value>,
    #[serde(default)]
    pub confidence: Option<f64>,
    pub retrieval_score: f64,
    #[serde(default)]
    pub score_breakdown: Option<BTreeMap<String, f64>>,
    #[serde(default)]
    pub matched_memory_ids: Option<Vec<String>>,
    pub event_count: usize,
    #[serde(default)]
    pub events_truncated: Option<bool>,
}

/// OpenAPI `AuraEpisodeRecallResponse`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuraEpisodeRecallResponseDto {
    pub query: String,
    pub bank_id: String,
    #[serde(default)]
    pub episodes: Vec<AuraEpisodeResponseDto>,
    pub candidate_count: usize,
    pub total_events: usize,
    #[serde(default)]
    pub trace: Option<Value>,
}

/// OpenAPI `ReflectIncludeOptions`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReflectIncludeOptionsDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facts: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Value>,
}

/// OpenAPI `ReflectRequest` for `POST /v1/default/banks/{bank_id}/reflect`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReflectRequestDto {
    pub query: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<Budget>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include: Option<ReflectIncludeOptionsDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_schema: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags_match: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fact_types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply_all_directives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_mental_models: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_mental_model_ids: Option<Vec<String>>,
}

/// OpenAPI `ReflectFact`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectFactDto {
    #[serde(default)]
    pub id: Option<String>,
    pub text: String,
    #[serde(rename = "type", default)]
    pub fact_type: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub occurred_start: Option<String>,
    #[serde(default)]
    pub occurred_end: Option<String>,
    #[serde(default)]
    pub mentioned_at: Option<String>,
    #[serde(default)]
    pub document_id: Option<String>,
    #[serde(default)]
    pub chunk_id: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub metadata: Option<BTreeMap<String, String>>,
}

/// OpenAPI `ReflectMentalModel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectMentalModelDto {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub context: Option<String>,
}

/// OpenAPI `ReflectDirective`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectDirectiveDto {
    pub id: String,
    pub name: String,
    pub content: String,
}

/// OpenAPI `ReflectBasedOn`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReflectBasedOnDto {
    #[serde(default)]
    pub memories: Vec<ReflectFactDto>,
    #[serde(default)]
    pub mental_models: Vec<ReflectMentalModelDto>,
    #[serde(default)]
    pub directives: Vec<ReflectDirectiveDto>,
}

/// OpenAPI `ReflectResponse`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReflectResponseDto {
    pub text: String,
    #[serde(default)]
    pub based_on: Option<ReflectBasedOnDto>,
    #[serde(default)]
    pub structured_output: Option<Value>,
    #[serde(default)]
    pub structured_output_error: Option<String>,
    #[serde(default)]
    pub usage: Option<TokenUsageDto>,
    #[serde(default)]
    pub trace: Option<Value>,
}
