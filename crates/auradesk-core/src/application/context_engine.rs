//! Autonomous 7-layer Context Engine for Aura conversations.
//!
//! Monitors context window token budget across 7 structured layers:
//! System, User, Session, Recent, Retrieved, Working, and Tool Context.
//! When active token consumption approaches the budget threshold, older turns are
//! summarized into persistent `semantic_summary` preserving key decisions and
//! original message IDs without deleting raw message history from SQLite.
//!
//! Token accounting rule: every layer counts [`estimate_tokens`] over the real
//! content that would be sent to the model. `build_context` and
//! `inspect_session` share the same [`ActiveContext`] assembly, so the
//! inspection panel always reports the same totals as a real context build.
//! No layer is estimated with a fixed constant or a per-item multiplier.

#![allow(missing_docs)]

use std::collections::HashSet;

use chrono::Utc;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::application::chat::{ChatService, DEFAULT_CHAT_SESSION, MIN_TOKEN_BUDGET};
use crate::application::memories::{LocalMemory, LocalMemoryService};
use crate::application::settings::SettingsService;
use crate::domain::ai::{build_aura_system_prompt, ChatMessage, ChatSession};
use crate::domain::memory_port::MemoryPort;
use crate::domain::settings_key::SettingsKey;
use crate::infrastructure::db::Db;
use crate::CoreError;

const RECENT_TAIL_KEEP: usize = 6;
const COMPRESS_USAGE_RATIO: f64 = 0.72;
const APPROACHING_USAGE_RATIO: f64 = 0.55;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextLayerSnapshot {
    pub kind: String,
    pub label: String,
    pub token_count: usize,
    pub item_count: usize,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextEventRecord {
    pub id: String,
    pub session_id: String,
    pub kind: String,
    pub reason: String,
    pub tokens_before: i64,
    pub tokens_after: i64,
    pub messages_compressed: i64,
    pub preserved_message_ids: Vec<String>,
    pub retrieved_memory_ids: Vec<String>,
    pub layers: Vec<ContextLayerSnapshot>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextPackage {
    pub session: ChatSession,
    pub layers: Vec<ContextLayerSnapshot>,
    pub recent_messages: Vec<ChatMessage>,
    pub retrieved_memories: Vec<String>,
    pub compressed_now: bool,
    pub total_tokens: usize,
    pub token_budget: usize,
    pub usage_pct: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextInspection {
    pub session: ChatSession,
    pub layers: Vec<ContextLayerSnapshot>,
    pub total_tokens: usize,
    pub token_budget: usize,
    pub usage_pct: u8,
    pub total_history_messages: usize,
    pub events: Vec<ContextEventRecord>,
}

pub struct ContextEngineService<'a> {
    db: &'a Db,
}

/// Deterministic token estimator: four characters per token, at least one
/// token for any non-blank text. This is the single source of truth for every
/// layer count in the engine.
pub fn estimate_tokens(text: &str) -> usize {
    let chars = text.trim().chars().count();
    if chars == 0 {
        0
    } else {
        chars.div_ceil(4).max(1)
    }
}

fn compact_preview(text: &str, max_chars: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let head: String = flat.chars().take(max_chars.saturating_sub(3)).collect();
        format!("{head}...")
    }
}

fn build_semantic_summary(
    previous_summary: &str,
    older_messages: &[ChatMessage],
) -> (String, Vec<String>, Vec<String>) {
    let mut lines: Vec<String> = Vec::new();
    let mut preserved_ids: Vec<String> = Vec::new();
    let mut extracted_facts: Vec<String> = Vec::new();

    if !previous_summary.trim().is_empty() {
        lines.push(previous_summary.trim().to_string());
    }

    for msg in older_messages {
        preserved_ids.push(msg.id.clone());
        let snippet = compact_preview(&msg.content, 180);
        if snippet.is_empty() {
            continue;
        }
        let lower = snippet.to_ascii_lowercase();
        let important = lower.contains("decid")
            || lower.contains("prefer")
            || lower.contains("sempre")
            || lower.contains("nunca")
            || lower.contains("must")
            || lower.contains("always")
            || lower.contains("todo")
            || lower.contains("lembr")
            || lower.contains("propost")
            || msg.role == "user";

        if important {
            lines.push(format!("[{}] {}", msg.role, snippet));
        }
        if msg.role == "user"
            && (lower.contains("prefer")
                || lower.contains("nao quero")
                || lower.contains("não quero")
                || lower.contains("sempre")
                || lower.contains("meu ")
                || lower.contains("minha "))
        {
            extracted_facts.push(snippet);
        }
    }

    let joined = lines
        .into_iter()
        .rev()
        .take(18)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");

    (
        compact_preview(&joined, 1600),
        preserved_ids,
        extracted_facts,
    )
}

/// Fully resolved context turn: the exact content that would be sent to the
/// model, split into the 7 engine layers.
///
/// `build_context` and `inspect_session` both derive their layer snapshots
/// from this struct, so both report the same token totals for the same
/// session state.
struct ActiveContext {
    system_prompt: String,
    user_facts: Vec<LocalMemory>,
    summary: String,
    recent_messages: Vec<ChatMessage>,
    retrieved: Vec<(String, String, String)>,
    workspace_context: String,
    user_prompt: String,
    tool_outputs: Vec<String>,
}

impl ActiveContext {
    fn messages_tokens(messages: &[ChatMessage]) -> usize {
        messages.iter().map(|m| estimate_tokens(&m.content)).sum()
    }

    fn system_tokens(&self) -> usize {
        estimate_tokens(&self.system_prompt)
    }

    fn user_tokens(&self) -> usize {
        self.user_facts
            .iter()
            .map(|m| estimate_tokens(&m.content))
            .sum()
    }

    fn session_tokens(&self) -> usize {
        estimate_tokens(&self.summary)
    }

    fn recent_tokens(&self) -> usize {
        Self::messages_tokens(&self.recent_messages)
    }

    fn retrieved_tokens(&self) -> usize {
        self.retrieved
            .iter()
            .map(|(_, _, content)| estimate_tokens(content))
            .sum()
    }

    fn working_tokens(&self) -> usize {
        estimate_tokens(&self.workspace_context) + estimate_tokens(&self.user_prompt)
    }

    fn tool_tokens(&self) -> usize {
        self.tool_outputs.iter().map(|t| estimate_tokens(t)).sum()
    }

    /// Total tokens of the assembled context.
    fn total_tokens(&self) -> usize {
        self.total_tokens_with(&self.recent_messages)
    }

    /// Total tokens when `recent` replaces the sliding window. Used to report
    /// the full raw history size measured before a compression.
    fn total_tokens_with(&self, recent: &[ChatMessage]) -> usize {
        self.system_tokens()
            + self.user_tokens()
            + self.session_tokens()
            + Self::messages_tokens(recent)
            + self.retrieved_tokens()
            + self.working_tokens()
            + self.tool_tokens()
    }

    fn layers(&self) -> Vec<ContextLayerSnapshot> {
        vec![
            ContextLayerSnapshot {
                kind: "system".to_string(),
                label: "system".to_string(),
                token_count: self.system_tokens(),
                item_count: 1,
                preview: if self.system_prompt.trim().is_empty() {
                    "system_prompt_empty".to_string()
                } else {
                    compact_preview(&self.system_prompt, 110)
                },
            },
            ContextLayerSnapshot {
                kind: "user".to_string(),
                label: "user".to_string(),
                token_count: self.user_tokens(),
                item_count: self.user_facts.len(),
                preview: if self.user_facts.is_empty() {
                    "user_facts_empty".to_string()
                } else {
                    format!("{} persistent_user_memories", self.user_facts.len())
                },
            },
            ContextLayerSnapshot {
                kind: "session".to_string(),
                label: "session".to_string(),
                token_count: self.session_tokens(),
                item_count: usize::from(!self.summary.trim().is_empty()),
                preview: if self.summary.trim().is_empty() {
                    "semantic_summary_empty".to_string()
                } else {
                    compact_preview(&self.summary, 110)
                },
            },
            ContextLayerSnapshot {
                kind: "recent".to_string(),
                label: "recent".to_string(),
                token_count: self.recent_tokens(),
                item_count: self.recent_messages.len(),
                preview: format!("{} active_recent_turns", self.recent_messages.len()),
            },
            ContextLayerSnapshot {
                kind: "retrieved".to_string(),
                label: "retrieved".to_string(),
                token_count: self.retrieved_tokens(),
                item_count: self.retrieved.len(),
                preview: format!("{} retrieved_memory_items", self.retrieved.len()),
            },
            ContextLayerSnapshot {
                kind: "working".to_string(),
                label: "working".to_string(),
                token_count: self.working_tokens(),
                item_count: 1,
                preview: if self.workspace_context.trim().is_empty() {
                    "workspace_context_empty".to_string()
                } else {
                    compact_preview(&self.workspace_context, 110)
                },
            },
            ContextLayerSnapshot {
                kind: "tool".to_string(),
                label: "tool".to_string(),
                token_count: self.tool_tokens(),
                item_count: self.tool_outputs.len(),
                preview: format!("{} recent_tool_observations", self.tool_outputs.len()),
            },
        ]
    }
}

/// Sliding window of raw turns kept active in the context.
fn tail_messages(all_messages: &[ChatMessage]) -> Vec<ChatMessage> {
    if all_messages.len() > RECENT_TAIL_KEEP {
        all_messages[all_messages.len() - RECENT_TAIL_KEEP..].to_vec()
    } else {
        all_messages.to_vec()
    }
}

/// Deduplicate retrieved memories by normalized content.
fn dedup_retrieved(retrieved: &[(String, String, String)]) -> Vec<(String, String, String)> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<(String, String, String)> = Vec::new();
    for (id, bank, content) in retrieved {
        let norm = content.trim().to_ascii_lowercase();
        if norm.is_empty() || !seen.insert(norm) {
            continue;
        }
        out.push((id.clone(), bank.clone(), content.clone()));
    }
    out
}

/// Map the current usage to the persisted `context_state`.
///
/// The state follows the live usage ratio only, so a session that was
/// compressed once can go back to `healthy` once its usage drops.
fn context_state_for(total_tokens: usize, token_budget: usize) -> &'static str {
    let ratio = (total_tokens as f64) / (token_budget.max(1) as f64);
    if ratio >= COMPRESS_USAGE_RATIO {
        "compressed"
    } else if ratio >= APPROACHING_USAGE_RATIO {
        "approaching_limit"
    } else {
        "healthy"
    }
}

fn read_setting_str(settings: &SettingsService, key: SettingsKey) -> Option<String> {
    settings
        .get(key)
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_string))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl<'a> ContextEngineService<'a> {
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Canonical Aura system prompt used by the Context Engine.
    ///
    /// `build_context` callers may pass any system prompt; the inspection
    /// path resolves this canonical one so both paths stay comparable.
    pub fn resolve_system_prompt(&self) -> String {
        let settings = SettingsService::new(self.db);
        let custom = read_setting_str(&settings, SettingsKey::AiSystemPrompt);
        let locale = read_setting_str(&settings, SettingsKey::AppLocale)
            .unwrap_or_else(|| "pt-BR".to_string());
        build_aura_system_prompt(&locale, "", custom.as_deref())
    }

    /// Persistent user facts kept in the `user` layer.
    fn local_user_facts(&self) -> Vec<LocalMemory> {
        LocalMemoryService::new(self.db)
            .recall(None, "", 6)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.topic_key.as_deref() != Some("bank_registry"))
            .collect()
    }

    /// Idle turn context: what the next turn would carry with no new prompt,
    /// no workspace snapshot, no retrieval and no tool output.
    fn idle_context(&self, summary: &str, all_messages: &[ChatMessage]) -> ActiveContext {
        ActiveContext {
            system_prompt: self.resolve_system_prompt(),
            user_facts: self.local_user_facts(),
            summary: summary.to_string(),
            recent_messages: tail_messages(all_messages),
            retrieved: Vec::new(),
            workspace_context: String::new(),
            user_prompt: String::new(),
            tool_outputs: Vec::new(),
        }
    }

    /// Assemble the 7-layer active context for a turn, performing autonomous compression
    /// when approaching token budget while leaving raw history intact in SQLite.
    #[allow(clippy::too_many_arguments)]
    pub fn build_context(
        &self,
        session_id: Option<&str>,
        user_prompt: &str,
        system_prompt: &str,
        workspace_context: &str,
        retrieved_memories: &[(String, String, String)],
        tool_outputs: &[String],
    ) -> Result<ContextPackage, CoreError> {
        self.build_context_with_memory(
            session_id,
            user_prompt,
            system_prompt,
            workspace_context,
            retrieved_memories,
            tool_outputs,
            None,
        )
    }

    /// Assemble the 7-layer active context and route extracted cognitive facts
    /// through `memory` (`MemoryPort`) when provided, avoiding new writes to `local_memories`.
    #[allow(clippy::too_many_arguments)]
    pub fn build_context_with_memory(
        &self,
        session_id: Option<&str>,
        user_prompt: &str,
        system_prompt: &str,
        workspace_context: &str,
        retrieved_memories: &[(String, String, String)],
        tool_outputs: &[String],
        memory: Option<&dyn MemoryPort>,
    ) -> Result<ContextPackage, CoreError> {
        let sid = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_CHAT_SESSION);

        let chat = ChatService::new(self.db);
        let mut session = match chat.get_session(sid)? {
            Some(s) => s,
            None => {
                // Ensure session row exists if triggered before first append.
                let now_iso = Utc::now().to_rfc3339();
                let conn = self.db.writer();
                conn.execute(
                    "INSERT OR IGNORE INTO chat_sessions (
                        id, title, status, semantic_summary, context_state, compression_state,
                        compression_count, estimated_tokens, token_budget, associated_memories_json,
                        tools_used_json, created_at, updated_at, last_activity_at
                     ) VALUES (?1, ?2, 'active', '', 'healthy', 'none', 0, 0, 8192, '[]', '[]', ?3, ?3, ?3)",
                    params![sid, if sid == DEFAULT_CHAT_SESSION { "sessions.defaultTitle" } else { "sessions.untitledSession" }, now_iso],
                )
                .map_err(|e| CoreError::internal(format!("context build ensure session: {e}")))?;
                drop(conn);
                chat.get_session(sid)?
                    .ok_or_else(|| CoreError::internal("missing created session"))?
            }
        };

        let all_messages = chat.list_all_messages(Some(sid))?;
        let token_budget = (session.token_budget.max(MIN_TOKEN_BUDGET as i64)) as usize;

        let dedup_memories = dedup_retrieved(retrieved_memories);

        let mut active = ActiveContext {
            system_prompt: system_prompt.to_string(),
            user_facts: self.local_user_facts(),
            summary: session.semantic_summary.clone(),
            recent_messages: tail_messages(&all_messages),
            retrieved: dedup_memories.clone(),
            workspace_context: workspace_context.to_string(),
            user_prompt: user_prompt.to_string(),
            tool_outputs: tool_outputs.to_vec(),
        };

        // The budget guard measures the whole raw history, not only the
        // active sliding window.
        let total_before = active.total_tokens_with(&all_messages);
        let ratio_before = (total_before as f64) / (token_budget as f64);
        let mut compressed_now = false;

        if all_messages.len() > RECENT_TAIL_KEEP && ratio_before >= COMPRESS_USAGE_RATIO {
            let split_at = all_messages.len().saturating_sub(RECENT_TAIL_KEEP);
            let older = &all_messages[..split_at];

            let (new_summary, preserved_ids, extracted_facts) =
                build_semantic_summary(&session.semantic_summary, older);
            for fact in extracted_facts {
                if let Some(port) = memory {
                    let _ = port.retain(
                        "context_compression",
                        &fact,
                        &["context_compression".to_string()],
                    );
                } else {
                    let _ = LocalMemoryService::new(self.db).retain("aura-main", &fact, None);
                }
            }

            active.summary = new_summary.clone();
            active.recent_messages = all_messages[split_at..].to_vec();
            session.semantic_summary = new_summary;
            session.compression_state = "compressed".to_string();
            session.compression_count += 1;
            compressed_now = true;

            let tokens_after = active.total_tokens();
            let layers_after = active.layers();

            self.insert_context_event(
                sid,
                "compression",
                &format!(
                    "autonomous_budget_guard ({}% >= {}%)",
                    (ratio_before * 100.0).round(),
                    (COMPRESS_USAGE_RATIO * 100.0).round()
                ),
                total_before as i64,
                tokens_after as i64,
                older.len() as i64,
                &preserved_ids,
                &[],
                &layers_after,
            )?;
        }

        let total_tokens = active.total_tokens();
        let layers = active.layers();
        let usage_ratio_after = (total_tokens as f64) / (token_budget as f64);

        session.context_state = context_state_for(total_tokens, token_budget).to_string();
        session.estimated_tokens = total_tokens as i64;

        let mut assoc: Vec<String> = session.associated_memories.clone();
        let retrieved_ids: Vec<String> = dedup_memories
            .iter()
            .map(|(id, bank, _)| format!("{bank}:{id}"))
            .collect();
        for rid in &retrieved_ids {
            if !assoc.contains(rid) {
                assoc.push(rid.clone());
            }
        }
        if assoc.len() > 24 {
            assoc = assoc.split_off(assoc.len() - 24);
        }
        session.associated_memories = assoc;

        let now_iso = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        conn.execute(
            "UPDATE chat_sessions
             SET semantic_summary = ?1,
                 context_state = ?2,
                 compression_state = ?3,
                 compression_count = ?4,
                 estimated_tokens = ?5,
                 associated_memories_json = ?6,
                 updated_at = ?7
             WHERE id = ?8",
            params![
                session.semantic_summary,
                session.context_state,
                session.compression_state,
                session.compression_count,
                session.estimated_tokens,
                serde_json::to_string(&session.associated_memories).unwrap_or_else(|_| "[]".into()),
                now_iso,
                sid
            ],
        )
        .map_err(|e| CoreError::internal(format!("update session context: {e}")))?;
        drop(conn);

        if !dedup_memories.is_empty() {
            self.insert_context_event(
                sid,
                "memory_retrieval",
                &format!("prompt_recall: {}", compact_preview(user_prompt, 80)),
                total_tokens as i64,
                total_tokens as i64,
                0,
                &[],
                &retrieved_ids,
                &layers,
            )?;
        }

        let usage_pct = ((usage_ratio_after * 100.0).round() as i64).clamp(0, 100) as u8;
        let retrieved_strings = dedup_memories
            .into_iter()
            .map(|(_, bank, content)| format!("[{bank}] {content}"))
            .collect();

        Ok(ContextPackage {
            session,
            layers,
            recent_messages: active.recent_messages,
            retrieved_memories: retrieved_strings,
            compressed_now,
            total_tokens,
            token_budget,
            usage_pct,
        })
    }

    /// Manually compress older session turns now and preserve all raw history rows.
    pub fn compress_session_now(
        &self,
        session_id: Option<&str>,
        reason: Option<&str>,
    ) -> Result<ContextInspection, CoreError> {
        let sid = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_CHAT_SESSION);
        let chat = ChatService::new(self.db);
        let mut session = chat
            .get_session(sid)?
            .ok_or_else(|| CoreError::not_found("chat_session", sid))?;
        let all_messages = chat.list_all_messages(Some(sid))?;
        let token_budget = (session.token_budget.max(MIN_TOKEN_BUDGET as i64)) as usize;

        if !all_messages.is_empty() {
            let split_at = if all_messages.len() > 2 {
                all_messages.len().saturating_sub(2)
            } else {
                all_messages.len()
            };
            let older = &all_messages[..split_at];
            let (new_summary, preserved_ids, _) =
                build_semantic_summary(&session.semantic_summary, older);

            // Honest totals: the raw history measured before the operation and
            // the active context (summary + sliding window) after it.
            let before_ctx = self.idle_context(&session.semantic_summary, &all_messages);
            let tokens_before = before_ctx.total_tokens_with(&all_messages);
            let after_ctx = self.idle_context(&new_summary, &all_messages);
            let tokens_after = after_ctx.total_tokens();

            session.semantic_summary = new_summary;
            session.compression_state = "compressed".to_string();
            session.context_state = context_state_for(tokens_after, token_budget).to_string();
            session.compression_count += 1;
            session.estimated_tokens = tokens_after as i64;

            let now_iso = Utc::now().to_rfc3339();
            let conn = self.db.writer();
            conn.execute(
                "UPDATE chat_sessions
                 SET semantic_summary = ?1,
                     context_state = ?2,
                     compression_state = ?3,
                     compression_count = ?4,
                     estimated_tokens = ?5,
                     updated_at = ?6
                 WHERE id = ?7",
                params![
                    session.semantic_summary,
                    session.context_state,
                    session.compression_state,
                    session.compression_count,
                    session.estimated_tokens,
                    now_iso,
                    sid
                ],
            )
            .map_err(|e| CoreError::internal(format!("compress_session_now update: {e}")))?;
            drop(conn);

            let layers = after_ctx.layers();
            self.insert_context_event(
                sid,
                "compression",
                reason.unwrap_or("manual_compression"),
                tokens_before as i64,
                tokens_after as i64,
                older.len() as i64,
                &preserved_ids,
                &[],
                &layers,
            )?;
        }

        self.inspect_session(Some(sid))
    }

    /// Return current 7-layer token snapshot and recent compression/retrieval audit events.
    pub fn inspect_session(
        &self,
        session_id: Option<&str>,
    ) -> Result<ContextInspection, CoreError> {
        let sid = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_CHAT_SESSION);
        let chat = ChatService::new(self.db);
        let session = match chat.get_session(sid)? {
            Some(s) => s,
            None => chat
                .get_session(DEFAULT_CHAT_SESSION)?
                .ok_or_else(|| CoreError::not_found("chat_session", sid))?,
        };
        let all_messages = chat.list_all_messages(Some(&session.id))?;

        // Same assembly as `build_context`, with an idle turn: no new prompt,
        // no workspace snapshot, no retrieval and no tool output.
        let active = self.idle_context(&session.semantic_summary, &all_messages);
        let layers = active.layers();
        let total_tokens = active.total_tokens();
        let token_budget = (session.token_budget.max(MIN_TOKEN_BUDGET as i64)) as usize;
        let usage_pct = (((total_tokens as f64) / (token_budget as f64) * 100.0).round() as i64)
            .clamp(0, 100) as u8;
        let events = self.list_events(&session.id, 30)?;

        Ok(ContextInspection {
            session,
            layers,
            total_tokens,
            token_budget,
            usage_pct,
            total_history_messages: all_messages.len(),
            events,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_context_event(
        &self,
        session_id: &str,
        kind: &str,
        reason: &str,
        tokens_before: i64,
        tokens_after: i64,
        messages_compressed: i64,
        preserved_ids: &[String],
        retrieved_memory_ids: &[String],
        layers: &[ContextLayerSnapshot],
    ) -> Result<(), CoreError> {
        let id = Uuid::new_v4().to_string();
        let now_iso = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        conn.execute(
            "INSERT INTO context_events (
                id, session_id, kind, reason, tokens_before, tokens_after,
                messages_compressed, preserved_message_ids_json, retrieved_memory_ids_json,
                layers_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                session_id,
                kind,
                reason,
                tokens_before,
                tokens_after,
                messages_compressed,
                serde_json::to_string(preserved_ids).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(retrieved_memory_ids).unwrap_or_else(|_| "[]".into()),
                serde_json::to_string(layers).unwrap_or_else(|_| "[]".into()),
                now_iso
            ],
        )
        .map_err(|e| CoreError::internal(format!("insert_context_event: {e}")))?;
        Ok(())
    }

    fn list_events(
        &self,
        session_id: &str,
        limit: usize,
    ) -> Result<Vec<ContextEventRecord>, CoreError> {
        let conn = self.db.reader();
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, kind, reason, tokens_before, tokens_after,
                        messages_compressed, preserved_message_ids_json,
                        retrieved_memory_ids_json, layers_json, created_at
                 FROM context_events
                 WHERE session_id = ?1
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?2",
            )
            .map_err(|e| CoreError::internal(format!("list_events prepare: {e}")))?;

        let rows = stmt
            .query_map(params![session_id, limit as i64], |row| {
                let preserved_raw: String = row.get(7)?;
                let retrieved_raw: String = row.get(8)?;
                let layers_raw: String = row.get(9)?;
                Ok(ContextEventRecord {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    kind: row.get(2)?,
                    reason: row.get(3)?,
                    tokens_before: row.get(4)?,
                    tokens_after: row.get(5)?,
                    messages_compressed: row.get(6)?,
                    preserved_message_ids: serde_json::from_str(&preserved_raw).unwrap_or_default(),
                    retrieved_memory_ids: serde_json::from_str(&retrieved_raw).unwrap_or_default(),
                    layers: serde_json::from_str(&layers_raw).unwrap_or_default(),
                    created_at: row.get(10)?,
                })
            })
            .map_err(|e| CoreError::internal(format!("list_events query: {e}")))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| CoreError::internal(format!("list_events row: {e}")))?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::chat::MAX_TOKEN_BUDGET;
    use crate::domain::ai::NewChatMessage;

    fn append_turn(chat: &ChatService, session_id: &str, idx: usize, content: &str) {
        chat.append(NewChatMessage {
            session_id: session_id.to_string(),
            role: if idx.is_multiple_of(2) {
                "user"
            } else {
                "assistant"
            }
            .into(),
            content: content.to_string(),
            provider: None,
            model: None,
            area_id: None,
            reasoning_content: None,
        })
        .unwrap();
    }

    #[test]
    fn compresses_autonomously_when_budget_nears_limit_while_preserving_original_history() {
        let db = Db::open_in_memory().unwrap();
        let chat = ChatService::new(&db);
        let sess = chat
            .create_session(Some("long_engineering_session"), None, None)
            .unwrap();

        // Lower budget on this session to deterministically trigger autonomous compression.
        {
            let conn = db.writer();
            conn.execute(
                "UPDATE chat_sessions SET token_budget = 1024 WHERE id = ?1",
                params![sess.id],
            )
            .unwrap();
        }

        let long_chunk =
            "decisao critica: usar arquitetura hexagonal com sqlite_wal no projeto ".repeat(12);
        for idx in 0..10usize {
            chat.append(NewChatMessage {
                session_id: sess.id.clone(),
                role: if idx.is_multiple_of(2) {
                    "user"
                } else {
                    "assistant"
                }
                .into(),
                content: format!("turno_{idx}: {long_chunk}"),
                provider: Some("minimax".into()),
                model: Some("MiniMax-M1".into()),
                area_id: None,
                reasoning_content: None,
            })
            .unwrap();
        }

        let engine = ContextEngineService::new(&db);
        let pkg = engine
            .build_context(
                Some(&sess.id),
                "resuma os pontos principais",
                "system_prompt_aura",
                "workspace_snapshot",
                &[
                    ("m1".into(), "engenharia".into(), "fato_a_sobre_rust".into()),
                    ("m2".into(), "engenharia".into(), "fato_a_sobre_rust".into()),
                ],
                &["tool output".into()],
            )
            .unwrap();

        assert!(pkg.compressed_now);
        assert_eq!(pkg.session.compression_state, "compressed");
        assert!(pkg.session.compression_count >= 1);
        assert!(pkg.session.semantic_summary.contains("hexagonal"));
        assert_eq!(pkg.recent_messages.len(), RECENT_TAIL_KEEP);
        assert_eq!(pkg.retrieved_memories.len(), 1); // deduplicated

        let inspected = engine.inspect_session(Some(&sess.id)).unwrap();
        assert_eq!(inspected.total_history_messages, 10); // raw history untouched
        assert_eq!(inspected.layers.len(), 7);
        assert!(inspected.events.iter().any(|e| e.kind == "compression"));
        assert!(inspected
            .events
            .iter()
            .any(|e| e.kind == "memory_retrieval"));
    }

    #[test]
    fn inspect_session_reports_the_same_tokens_as_build_context() {
        let db = Db::open_in_memory().unwrap();
        let chat = ChatService::new(&db);
        let sess = chat
            .create_session(Some("inspection_parity"), None, None)
            .unwrap();
        for idx in 0..8 {
            append_turn(
                &chat,
                &sess.id,
                idx,
                &format!("turno_{idx}: {}", "detalhe de contexto ".repeat(20)),
            );
        }

        let engine = ContextEngineService::new(&db);
        let system_prompt = engine.resolve_system_prompt();
        let pkg = engine
            .build_context(Some(&sess.id), "", &system_prompt, "", &[], &[])
            .unwrap();
        let inspected = engine.inspect_session(Some(&sess.id)).unwrap();

        // Honest accounting: the inspection reports exactly what a real
        // context build costs for the same session.
        assert_eq!(inspected.total_tokens, pkg.total_tokens);
        assert_eq!(inspected.usage_pct, pkg.usage_pct);
        assert_eq!(inspected.token_budget, pkg.token_budget);
        assert_eq!(inspected.total_history_messages, 8);
        assert_eq!(inspected.layers.len(), 7);
        for (inspected_layer, built_layer) in inspected.layers.iter().zip(pkg.layers.iter()) {
            assert_eq!(inspected_layer.kind, built_layer.kind);
            assert_eq!(inspected_layer.token_count, built_layer.token_count);
            assert_eq!(inspected_layer.item_count, built_layer.item_count);
        }
        // Every layer counts real content, never a fixed constant.
        let system_layer = inspected
            .layers
            .iter()
            .find(|l| l.kind == "system")
            .expect("system layer");
        assert_eq!(
            system_layer.token_count,
            estimate_tokens(&engine.resolve_system_prompt())
        );

        // Parity must hold after a compression too: the session layer then
        // carries the persisted semantic summary.
        chat.update_session(&sess.id, None, Some(1024), None, None)
            .unwrap();
        let compressed_pkg = engine
            .build_context(Some(&sess.id), "", &system_prompt, "", &[], &[])
            .unwrap();
        assert!(compressed_pkg.compressed_now);
        let compressed_inspection = engine.inspect_session(Some(&sess.id)).unwrap();
        assert_eq!(
            compressed_inspection.total_tokens,
            compressed_pkg.total_tokens
        );
        assert_eq!(compressed_inspection.total_history_messages, 8);
    }

    #[test]
    fn context_state_returns_to_healthy_when_usage_falls_back() {
        let db = Db::open_in_memory().unwrap();
        let chat = ChatService::new(&db);
        let sess = chat
            .create_session(Some("state_probe"), None, None)
            .unwrap();
        append_turn(&chat, &sess.id, 0, &"carga de contexto ".repeat(400));

        let engine = ContextEngineService::new(&db);
        let system_prompt = engine.resolve_system_prompt();

        // Usage above the hard cap.
        chat.update_session(&sess.id, None, Some(1024), None, None)
            .unwrap();
        let hot = engine
            .build_context(Some(&sess.id), "", &system_prompt, "", &[], &[])
            .unwrap();
        assert_eq!(hot.session.context_state, "compressed");

        // Usage inside the warning band.
        let warning_budget = ((hot.total_tokens as f64) / 0.60).round() as u64;
        chat.update_session(&sess.id, None, Some(warning_budget), None, None)
            .unwrap();
        let warm = engine
            .build_context(Some(&sess.id), "", &system_prompt, "", &[], &[])
            .unwrap();
        assert_eq!(warm.session.context_state, "approaching_limit");

        // Usage far below the warning band: the session is healthy again.
        chat.update_session(&sess.id, None, Some(MAX_TOKEN_BUDGET), None, None)
            .unwrap();
        let cool = engine
            .build_context(Some(&sess.id), "", &system_prompt, "", &[], &[])
            .unwrap();
        assert_eq!(cool.session.context_state, "healthy");
        assert_eq!(cool.session.compression_state, "none");
    }

    #[test]
    fn manual_compression_writes_event_and_preserves_raw_history() {
        let db = Db::open_in_memory().unwrap();
        let chat = ChatService::new(&db);
        let sess = chat
            .create_session(Some("manual_compress"), None, None)
            .unwrap();
        for idx in 0..9 {
            append_turn(
                &chat,
                &sess.id,
                idx,
                &format!("turno_{idx}: {}", "conteudo relevante ".repeat(30)),
            );
        }

        let engine = ContextEngineService::new(&db);
        let before = chat.list_all_messages(Some(&sess.id)).unwrap().len();
        let inspection = engine
            .compress_session_now(Some(&sess.id), Some("manual_probe"))
            .unwrap();

        // Raw history is never deleted.
        assert_eq!(inspection.total_history_messages, before);
        assert_eq!(
            chat.list_all_messages(Some(&sess.id)).unwrap().len(),
            before
        );

        // The manual path writes a compression audit row.
        let event = inspection
            .events
            .iter()
            .find(|e| e.kind == "compression")
            .expect("compression event");
        assert_eq!(event.reason, "manual_probe");
        assert_eq!(event.messages_compressed, 7);
        assert_eq!(event.preserved_message_ids.len(), 7);
        assert!(!inspection.session.semantic_summary.is_empty());
        assert_eq!(inspection.session.compression_count, 1);
        assert_eq!(inspection.session.compression_state, "compressed");
    }
}
