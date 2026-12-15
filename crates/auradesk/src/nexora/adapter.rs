//! `NexoraMemoryAdapter` implementing `auradesk_core::domain::memory_port::MemoryPort`.
//!
//! Enforces backend bank authorization (`BankAuthorizer`), pre-flight `SecretScanner`
//! checks, durable Outbox persistence (`NexoraOutboxRepository`) for writes, and a
//! controlled sync-to-async bridge (`NexoraAsyncBridge`) to `NexoraClient`.
//! Never accesses NEXORA PostgreSQL directly and never writes to `local_memories`.

use std::collections::BTreeMap;
use std::sync::Arc;

use auradesk_core::domain::memory_port::{
    Episode, EpisodeEvent, EpisodeQuery, MemoryItem, MemoryOrigin, MemoryPort, MemoryProvenance,
    MemoryQuery, OperationStatus, RecallBudget, RecalledMemory, ReflectEvidence, ReflectQuery,
    ReflectResult, RetainAck, RetainItemRequest, RetainOperationState,
};
use auradesk_core::domain::nexora_outbox::{validate_operation_id, NewOutboxOperation};
use auradesk_core::domain::secret_scanner::SecretScanner;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::nexora_outbox::NexoraOutboxRepository;
use auradesk_core::CoreError;
use serde_json::{json, Value};
use tauri::async_runtime::Sender;

use crate::nexora::bank_policy::{BankAccessMode, BankAccessScope, BankAuthorizer, ResolvedBank};
use crate::nexora::bridge::NexoraAsyncBridge;
use crate::nexora::client::NexoraClient;
use crate::nexora::dto::{
    AuraEpisodeEventResponseDto, AuraEpisodeRecallRequestDto, Budget, RecallRequestDto,
    ReflectIncludeOptionsDto, ReflectRequestDto, RetainMemoryItemDto, RetainRequestDto,
};

/// First-class NEXORA adapter implementing `MemoryPort`.
pub struct NexoraMemoryAdapter {
    db: Arc<Db>,
    client: Arc<NexoraClient>,
    bridge: NexoraAsyncBridge,
    scope: BankAccessScope,
    run_id: Option<String>,
    outbox_wake: Option<Sender<()>>,
}

impl NexoraMemoryAdapter {
    /// Create a new [`NexoraMemoryAdapter`] bound to `scope`.
    pub fn new(db: Arc<Db>, client: Arc<NexoraClient>, scope: BankAccessScope) -> Self {
        Self {
            db,
            client,
            bridge: NexoraAsyncBridge::new(),
            scope,
            run_id: None,
            outbox_wake: None,
        }
    }

    /// Attach an explicit `agent_runs` identifier for outbox correlation.
    pub fn with_run_id(mut self, run_id: impl Into<String>) -> Self {
        let trimmed = run_id.into().trim().to_string();
        self.run_id = if trimmed.is_empty() { None } else { Some(trimmed) };
        self
    }

    /// Attach an outbox worker wake sender so enqueued retains trigger prompt delivery.
    pub fn with_outbox_wake(mut self, wake: Sender<()>) -> Self {
        self.outbox_wake = Some(wake);
        self
    }

    /// Override the sync/async runtime bridge (useful in tests).
    pub fn with_bridge(mut self, bridge: NexoraAsyncBridge) -> Self {
        self.bridge = bridge;
        self
    }

    /// Execute `recall` preserving `RecalledMemory` provenance and explicit bank labeling.
    pub fn recall_with_provenance(
        &self,
        query: &MemoryQuery,
        budget: RecallBudget,
    ) -> Result<Vec<RecalledMemory>, CoreError> {
        let clean_q = query.query.trim();
        if clean_q.is_empty() {
            return Err(CoreError::validation("query", "recall query must not be empty"));
        }

        let bank = self.authorize_bank(query.bank.as_deref(), BankAccessMode::Read)?;
        let req_dto = RecallRequestDto {
            query: clean_q.to_string(),
            budget: Some(map_budget(budget)),
            max_tokens: Some(4096),
            ..Default::default()
        };

        let client = Arc::clone(&self.client);
        let bank_id = bank.bank_id.clone();
        let resp = self.bridge.block_on(async move {
            client
                .recall(&bank_id, &req_dto)
                .await
                .map_err(|e| e.to_core_error())
        })?;

        let cap = query.limit.max(1);
        let mapped = resp
            .results
            .into_iter()
            .take(cap)
            .map(|r| {
                let title = r
                    .context
                    .clone()
                    .filter(|c| !c.trim().is_empty())
                    .map(|c| format!("[{}] {}", bank.bank_id, c))
                    .unwrap_or_else(|| format!("[{}]", bank.bank_id));
                let score = r.scores.as_ref().map(|s| s.final_score as f32).unwrap_or(0.0);
                let created_at = r.occurred_start.or(r.mentioned_at);
                let provenance = extract_recall_provenance(r.metadata.as_ref());
                RecalledMemory {
                    item: MemoryItem {
                        id: r.id,
                        title,
                        content: r.text,
                        origin: MemoryOrigin::Nexora,
                        score,
                        created_at,
                    },
                    provenance,
                    fact_type: r.fact_type,
                    bank_id: Some(bank.bank_id.clone()),
                }
            })
            .collect();

        Ok(mapped)
    }

    fn authorize_bank(
        &self,
        requested: Option<&str>,
        mode: BankAccessMode,
    ) -> Result<ResolvedBank, CoreError> {
        let authorizer = BankAuthorizer::new(&self.db);
        match requested.map(str::trim).filter(|s| !s.is_empty()) {
            Some(bank_id) => authorizer.resolve_and_authorize(bank_id, &self.scope, mode),
            None => authorizer.default_bank_for_scope(&self.scope, mode),
        }
    }

    fn enqueue_outbox_retain(
        &self,
        bank: &ResolvedBank,
        payload: RetainRequestDto,
        explicit_op_id: Option<String>,
    ) -> Result<RetainAck, CoreError> {
        let payload_json = serde_json::to_string(&payload)
            .map_err(|e| CoreError::internal(format!("serialize outbox retain payload: {e}")))?;

        let entry = NexoraOutboxRepository::new(&self.db).enqueue(NewOutboxOperation {
            bank_id: bank.bank_id.clone(),
            run_id: self.run_id.clone(),
            payload_json,
            operation_id: explicit_op_id,
        })?;

        if let Some(tx) = &self.outbox_wake {
            let _ = tx.try_send(());
        }

        Ok(RetainAck {
            bank_id: entry.bank_id,
            operation_id: Some(entry.operation_id),
            accepted_async: true,
            state: RetainOperationState::Pending,
        })
    }
}

impl MemoryPort for NexoraMemoryAdapter {
    fn recall(&self, query: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError> {
        let items = self.recall_with_provenance(query, RecallBudget::Mid)?;
        Ok(items.into_iter().map(|r| r.item).collect())
    }

    fn retain(&self, title: &str, content: &str, tags: &[String]) -> Result<(), CoreError> {
        let clean_title = title.trim();
        let clean_content = content.trim();
        if clean_content.is_empty() {
            return Err(CoreError::validation(
                "content",
                "retain content must not be empty",
            ));
        }

        let scanner = SecretScanner::new();
        if !clean_title.is_empty() {
            scanner.ensure_safe(clean_title)?;
        }
        scanner.ensure_safe(clean_content)?;

        let bank = self.authorize_bank(None, BankAccessMode::Write)?;
        let item = RetainMemoryItemDto {
            content: Value::String(clean_content.to_string()),
            timestamp: None,
            context: (!clean_title.is_empty()).then(|| clean_title.to_string()),
            metadata: None,
            document_id: None,
            tags: (!tags.is_empty()).then(|| tags.to_vec()),
            observation_scopes: None,
            strategy: None,
            update_mode: None,
        };
        let payload = RetainRequestDto {
            items: vec![item],
            is_async: true,
            document_tags: None,
            operation_id: None,
        };

        let _ = self.enqueue_outbox_retain(&bank, payload, None)?;
        Ok(())
    }

    fn retain_item(&self, req: &RetainItemRequest) -> Result<RetainAck, CoreError> {
        let clean_content = req.content.trim();
        if clean_content.is_empty() {
            return Err(CoreError::validation(
                "content",
                "retain_item content must not be empty",
            ));
        }

        let scanner = SecretScanner::new();
        scanner.ensure_safe(clean_content)?;
        if let Some(ctx) = &req.context {
            scanner.ensure_safe(ctx)?;
        }
        for v in req.metadata.values() {
            scanner.ensure_safe(v)?;
        }

        let bank = self.authorize_bank(Some(&req.bank), BankAccessMode::Write)?;
        let op_id = validate_operation_id(&req.operation_id)?;

        let metadata: Option<BTreeMap<String, String>> = (!req.metadata.is_empty())
            .then(|| req.metadata.clone());

        let item = RetainMemoryItemDto {
            content: Value::String(clean_content.to_string()),
            timestamp: req.timestamp.clone(),
            context: req.context.clone(),
            metadata,
            document_id: None,
            tags: (!req.tags.is_empty()).then(|| req.tags.clone()),
            observation_scopes: None,
            strategy: None,
            update_mode: None,
        };
        let payload = RetainRequestDto {
            items: vec![item],
            is_async: true,
            document_tags: None,
            operation_id: Some(op_id.clone()),
        };

        self.enqueue_outbox_retain(&bank, payload, Some(op_id))
    }

    fn get_operation_status(
        &self,
        bank: &str,
        operation_id: &str,
    ) -> Result<OperationStatus, CoreError> {
        let resolved = self.authorize_bank(Some(bank), BankAccessMode::Read)?;
        let op_id = validate_operation_id(operation_id)?;
        let client = Arc::clone(&self.client);
        let bank_id = resolved.bank_id;

        let dto = self.bridge.block_on(async move {
            client
                .get_operation_status(&bank_id, &op_id)
                .await
                .map_err(|e| e.to_core_error())
        })?;

        Ok(OperationStatus {
            operation_id: dto.operation_id,
            status: dto.status,
            completed_at: dto.completed_at,
            error_message: dto.error_message,
            retry_count: dto.retry_count,
        })
    }

    fn recall_episodes(&self, query: &EpisodeQuery) -> Result<Vec<Episode>, CoreError> {
        let clean_q = query.query.trim();
        if clean_q.is_empty() {
            return Err(CoreError::validation(
                "query",
                "episode recall query must not be empty",
            ));
        }

        let bank = self.authorize_bank(Some(&query.bank), BankAccessMode::Read)?;
        let req_dto = AuraEpisodeRecallRequestDto {
            query: clean_q.to_string(),
            limit: Some(query.limit.max(1)),
            max_events_per_episode: Some(query.max_events_per_episode.max(1)),
            ..Default::default()
        };

        let client = Arc::clone(&self.client);
        let bank_id = bank.bank_id.clone();
        let resp = self.bridge.block_on(async move {
            client
                .recall_episodes(&bank_id, &req_dto)
                .await
                .map_err(|e| e.to_core_error())
        })?;

        if resp.bank_id != bank.bank_id {
            return Err(CoreError::conflict(
                "nexora",
                format!(
                    "bank mismatch on episode recall: expected '{}', got '{}'",
                    bank.bank_id, resp.bank_id
                ),
            ));
        }

        let episodes = resp
            .episodes
            .into_iter()
            .map(|ep| {
                if ep.bank_id != bank.bank_id {
                    return Err(CoreError::conflict(
                        "nexora",
                        format!(
                            "cross-bank episode returned: expected '{}', got '{}'",
                            bank.bank_id, ep.bank_id
                        ),
                    ));
                }
                let provenance = map_provenance(&ep.provenance, ep.confidence, None);
                Ok(Episode {
                    episode_id: ep.episode_id,
                    bank_id: ep.bank_id,
                    title: ep.title,
                    summary: ep.summary,
                    goal: ep.goal,
                    outcome: ep.outcome,
                    started_at: ep.started_at,
                    ended_at: ep.ended_at,
                    events: ep.events.into_iter().map(map_episode_event).collect(),
                    provenance,
                    retrieval_score: ep.retrieval_score as f32,
                })
            })
            .collect::<Result<Vec<_>, CoreError>>()?;

        Ok(episodes)
    }

    fn reflect(&self, query: &ReflectQuery) -> Result<ReflectResult, CoreError> {
        let clean_q = query.query.trim();
        if clean_q.is_empty() {
            return Err(CoreError::validation(
                "query",
                "reflect query must not be empty",
            ));
        }

        let bank = self.authorize_bank(Some(&query.bank), BankAccessMode::Read)?;
        let req_dto = ReflectRequestDto {
            query: clean_q.to_string(),
            budget: Some(map_budget(query.budget)),
            context: query.context.clone(),
            max_tokens: query.max_tokens,
            include: Some(ReflectIncludeOptionsDto {
                facts: Some(json!({})),
                tool_calls: None,
            }),
            ..Default::default()
        };

        let client = Arc::clone(&self.client);
        let bank_id = bank.bank_id;
        let resp = self.bridge.block_on(async move {
            client
                .reflect(&bank_id, &req_dto)
                .await
                .map_err(|e| e.to_core_error())
        })?;

        let based_on = resp.based_on.unwrap_or_default();
        let memories = based_on
            .memories
            .into_iter()
            .map(|m| ReflectEvidence {
                id: m.id,
                text: m.text,
                fact_type: m.fact_type,
                occurred_start: m.occurred_start,
            })
            .collect();

        Ok(ReflectResult {
            text: resp.text,
            memories,
            mental_model_count: based_on.mental_models.len(),
            directive_count: based_on.directives.len(),
        })
    }
}

fn map_budget(b: RecallBudget) -> Budget {
    match b {
        RecallBudget::Low => Budget::Low,
        RecallBudget::Mid => Budget::Mid,
        RecallBudget::High => Budget::High,
    }
}

fn map_episode_event(ev: AuraEpisodeEventResponseDto) -> EpisodeEvent {
    let provenance = map_provenance(&ev.provenance, ev.confidence, ev.memory_kind);
    EpisodeEvent {
        memory_id: ev.memory_id,
        text: ev.text,
        fact_type: ev.fact_type,
        occurred_start: ev.occurred_start.or(ev.event_date).or(ev.mentioned_at),
        provenance,
    }
}

fn extract_recall_provenance(metadata: Option<&BTreeMap<String, String>>) -> MemoryProvenance {
    let Some(meta) = metadata else {
        return MemoryProvenance::unknown();
    };
    let source = meta
        .get("aura_provenance_kind")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let confidence = meta
        .get("aura_provenance_confidence")
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && (0.0..=1.0).contains(v));
    let memory_kind = meta
        .get("aura_memory_kind")
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if source.is_none() && confidence.is_none() && memory_kind.is_none() {
        return MemoryProvenance::unknown();
    }

    MemoryProvenance {
        source,
        confidence,
        memory_kind,
        known: true,
    }
}

fn map_provenance(
    raw_prov: &Option<Value>,
    confidence: Option<f64>,
    memory_kind: Option<String>,
) -> MemoryProvenance {
    let source = raw_prov.as_ref().and_then(|v| {
        v.get("source")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                let kinds: Vec<&str> = v
                    .get("kinds")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                (!kinds.is_empty()).then(|| kinds.join(","))
            })
            .or_else(|| {
                v.as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
    });

    let eff_confidence = confidence
        .or_else(|| {
            raw_prov
                .as_ref()
                .and_then(|v| v.get("confidence"))
                .and_then(Value::as_f64)
        })
        .filter(|c| c.is_finite() && (0.0..=1.0).contains(c))
        .map(|c| c as f32);

    let clean_kind = memory_kind
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty());

    if source.is_none() && eff_confidence.is_none() && clean_kind.is_none() {
        return MemoryProvenance::unknown();
    }

    MemoryProvenance {
        source,
        confidence: eff_confidence,
        memory_kind: clean_kind,
        known: true,
    }
}
