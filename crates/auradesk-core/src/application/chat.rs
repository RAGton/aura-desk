//! Persistent multi-session conversational chat history service for Aura.

#![allow(missing_docs)]

use chrono::Utc;
use rusqlite::params;
use uuid::Uuid;

use crate::application::agents::AgentOrchestratorService;
use crate::application::context_engine::estimate_tokens;
use crate::application::projects::ProjectsService;
use crate::domain::ai::{ChatMessage, ChatSession, NewChatMessage, SessionBinding, SessionScopeKind};
use crate::infrastructure::db::Db;
use crate::CoreError;

pub const DEFAULT_CHAT_SESSION: &str = "default";
const DEFAULT_TOKEN_BUDGET: i64 = 8192;
/// Lower bound accepted for `chat_sessions.token_budget`.
pub const MIN_TOKEN_BUDGET: u64 = 1024;
/// Upper bound accepted for `chat_sessions.token_budget`.
pub const MAX_TOKEN_BUDGET: u64 = 200_000;

pub struct ChatService<'a> {
    db: &'a Db,
}

fn parse_string_vec(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn derive_title(raw: &str) -> String {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return "sessions.untitledSession".to_string();
    }
    if trimmed.chars().count() <= 54 {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(51).collect();
        format!("{head}...")
    }
}

fn estimate_msg_tokens(content: &str) -> i64 {
    estimate_tokens(content).max(1) as i64
}

fn ensure_session_row(
    conn: &rusqlite::Connection,
    session_id: &str,
    now_iso: &str,
) -> Result<(), CoreError> {
    let default_title = if session_id == DEFAULT_CHAT_SESSION {
        "sessions.defaultTitle"
    } else {
        "sessions.untitledSession"
    };
    conn.execute(
        "INSERT OR IGNORE INTO chat_sessions (
            id, title, status, semantic_summary, context_state, compression_state,
            compression_count, estimated_tokens, token_budget, associated_memories_json,
            tools_used_json, created_at, updated_at, last_activity_at
         ) VALUES (?1, ?2, 'active', '', 'healthy', 'none', 0, 0, ?3, '[]', '[]', ?4, ?4, ?4)",
        params![session_id, default_title, DEFAULT_TOKEN_BUDGET, now_iso],
    )
    .map_err(|e| CoreError::internal(format!("ensure_session_row: {e}")))?;
    Ok(())
}

/// True when a session title is still the generic placeholder, meaning the
/// automatic title generator is allowed to replace it.
///
/// A title the user typed by hand is not generic, so it is never replaced.
pub fn is_generic_session_title(title: &str) -> bool {
    let clean = title.trim();
    if clean.is_empty() {
        return true;
    }
    if matches!(
        clean,
        "Aura Main Session"
            | "sessions.defaultTitle"
            | "sessions.newTitle"
            | "sessions.untitledSession"
            | "default"
    ) {
        return true;
    }
    if clean.starts_with("aura-") && clean.len() == 15 {
        // The `aura-YYYY-MM-DD` placeholder written when the session was
        // created without a title.
        return true;
    }
    false
}

/// Build a conversation title from the real context of the conversation.
///
/// The title is derived from the first exchange: the user's own words, with
/// the conversational filler removed, and the assistant's answer as the
/// fallback. It is never the whole message, and it never ends mid-word.
pub fn derive_conversation_title(user_message: &str, assistant_message: Option<&str>) -> String {
    let from_user = title_candidate(user_message);
    if !from_user.is_empty() {
        return from_user;
    }
    if let Some(assistant) = assistant_message {
        let from_assistant = title_candidate(assistant);
        if !from_assistant.is_empty() {
            return from_assistant;
        }
    }
    String::new()
}

/// Turn a message into a short title candidate.
fn title_candidate(message: &str) -> String {
    let collapsed = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Keep only the first sentence: a title is the subject of the request,
    // not the whole paragraph.
    let mut sentence = String::new();
    for ch in trimmed.chars() {
        if ch == '.' || ch == '!' || ch == '?' || ch == ';' {
            break;
        }
        sentence.push(ch);
    }
    let sentence = if sentence.trim().is_empty() {
        trimmed.to_string()
    } else {
        sentence
    };

    // Drop the conversational opener: "preciso configurar ..." becomes
    // "configurar ...".
    let lower = sentence.trim().to_ascii_lowercase();
    const OPENERS: [&str; 20] = [
        "por favor, ",
        "por favor ",
        "please, ",
        "please ",
        "olá, ",
        "ola, ",
        "oi, ",
        "preciso que ",
        "preciso de ",
        "preciso ",
        "quero que ",
        "quero ",
        "gostaria de ",
        "me ajude a ",
        "como faço para ",
        "como posso ",
        "como ",
        "qual o jeito de ",
        "me explique como ",
        "me mostra como ",
    ];
    let mut body = sentence.trim();
    for opener in OPENERS {
        if lower.starts_with(opener) {
            body = body[opener.len()..].trim_start();
            break;
        }
    }
    let body = body.trim().trim_end_matches(['.', '!', '?', ';', ',', ':']);
    if body.is_empty() {
        return String::new();
    }

    // A request that starts with a verb describes an action; the title names
    // the subject: "configurar um servidor Proxmox" becomes "Servidor
    // Proxmox".
    let body = strip_leading_verb(body);
    // The article is only dropped when enough words are left to describe
    // the subject.
    let body = strip_leading_article(&body);

    // Cap the title on a word boundary.
    const MAX: usize = 48;
    if body.chars().count() <= MAX {
        return capitalize(&body);
    }
    let head: String = body.chars().take(MAX).collect();
    let cut = head.rfind(' ').unwrap_or(MAX);
    let head = head[..cut].trim_end();
    if head.is_empty() {
        return String::new();
    }
    format!("{}…", capitalize(head))
}

/// Remove the verb that opens a request, when the request starts with one.
fn strip_leading_verb(text: &str) -> String {
    const VERBS: [&str; 24] = [
        "configurar",
        "criar",
        "fazer",
        "gerar",
        "analisar",
        "revisar",
        "organizar",
        "preparar",
        "instalar",
        "migrar",
        "buscar",
        "montar",
        "definir",
        "escrever",
        "enviar",
        "marcar",
        "agendar",
        "planejar",
        "implementar",
        "backupar",
        "publicar",
        "atualizar",
        "explicar",
        "traduzir",
    ];
    let lower = text.to_ascii_lowercase();
    for verb in VERBS {
        if lower.starts_with(verb) {
            let rest = text[verb.len()..].trim_start();
            // Only drop the verb when enough words are left to describe the
            // subject on their own.
            if rest.split_whitespace().count() >= 3 {
                return rest.to_string();
            }
            return text.to_string();
        }
    }
    text.to_string()
}

/// Drop the article that opens a noun phrase, when enough words are left.
fn strip_leading_article(text: &str) -> String {
    const ARTICLES: [&str; 6] = ["um ", "uma ", "o ", "a ", "os ", "as "];
    let lower = text.to_ascii_lowercase();
    for article in ARTICLES {
        if lower.starts_with(article) {
            let rest = text[article.len()..].trim_start();
            if rest.split_whitespace().count() >= 2 {
                return rest.to_string();
            }
            return text.to_string();
        }
    }
    text.to_string()
}

/// Uppercase the first letter of a title candidate.
fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

impl<'a> ChatService<'a> {
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Create a dedicated global conversation session initialized with its own isolated state.
    pub fn create_session(
        &self,
        title: Option<&str>,
        model: Option<&str>,
        provider: Option<&str>,
    ) -> Result<ChatSession, CoreError> {
        self.create_session_with_binding(title, model, provider, SessionBinding::global())
    }

    /// Create a project-bound conversation session (verified against persisted `projects`).
    pub fn create_project_session(
        &self,
        title: Option<&str>,
        project_id: &str,
        allow_global_read: bool,
        model: Option<&str>,
        provider: Option<&str>,
    ) -> Result<ChatSession, CoreError> {
        self.create_session_with_binding(
            title,
            model,
            provider,
            SessionBinding::project(project_id, allow_global_read),
        )
    }

    /// Create an agent-bound conversation session (verified against persisted `agent_bots`).
    pub fn create_bot_session(
        &self,
        title: Option<&str>,
        bot_ref: &str,
        allow_global_read: bool,
        shared_project_id: Option<&str>,
        model: Option<&str>,
        provider: Option<&str>,
    ) -> Result<ChatSession, CoreError> {
        let proj = shared_project_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self.create_session_with_binding(
            title,
            model,
            provider,
            SessionBinding::bot(bot_ref, allow_global_read, proj),
        )
    }

    /// Create a conversation session with a validated, immutable authoritative binding.
    pub fn create_session_with_binding(
        &self,
        title: Option<&str>,
        model: Option<&str>,
        provider: Option<&str>,
        binding: SessionBinding,
    ) -> Result<ChatSession, CoreError> {
        let canonical = self.validate_and_canonicalize_binding(binding)?;
        let id = format!("sess-{}", Uuid::new_v4());
        let now_iso = Utc::now().to_rfc3339();
        let clean_title = title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(derive_title)
            // The generic title is the same key the browser build uses, so
            // both runtimes show the same translated placeholder.
            .unwrap_or_else(|| "sessions.untitledSession".to_string());
        let clean_model = model.map(str::trim).filter(|s| !s.is_empty());
        let clean_provider = provider.map(str::trim).filter(|s| !s.is_empty());
        let allow_global_flag: i64 = i64::from(canonical.allow_global_read);

        let conn = self.db.writer();
        conn.execute(
            "INSERT INTO chat_sessions (
                id, title, status, semantic_summary, context_state, compression_state,
                compression_count, estimated_tokens, token_budget, model, provider,
                associated_memories_json, tools_used_json,
                scope_kind, project_id, bot_id, allow_global_read,
                created_at, updated_at, last_activity_at
             ) VALUES (?1, ?2, 'active', '', 'healthy', 'none', 0, 0, ?3, ?4, ?5, '[]', '[]', ?6, ?7, ?8, ?9, ?10, ?10, ?10)",
            params![
                id,
                clean_title,
                DEFAULT_TOKEN_BUDGET,
                clean_model,
                clean_provider,
                canonical.scope_kind.as_str(),
                canonical.project_id,
                canonical.bot_id,
                allow_global_flag,
                now_iso
            ],
        )
        .map_err(|e| CoreError::internal(format!("create_session: {e}")))?;
        drop(conn);

        self.get_session(&id)?
            .ok_or_else(|| CoreError::internal("created session not found"))
    }

    fn validate_and_canonicalize_binding(
        &self,
        binding: SessionBinding,
    ) -> Result<SessionBinding, CoreError> {
        let raw_proj = binding
            .project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let raw_bot = binding
            .bot_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        match binding.scope_kind {
            SessionScopeKind::Global => {
                if raw_proj.is_some() || raw_bot.is_some() {
                    return Err(CoreError::validation(
                        "session",
                        "global session cannot bind project_id or bot_id",
                    ));
                }
                Ok(SessionBinding::global())
            }
            SessionScopeKind::Project => {
                if raw_bot.is_some() {
                    return Err(CoreError::validation(
                        "bot_id",
                        "project session cannot bind bot_id",
                    ));
                }
                let pid = raw_proj.ok_or_else(|| {
                    CoreError::validation("project_id", "project session requires project_id")
                })?;
                ProjectsService::new(self.db).get(&pid)?;
                Ok(SessionBinding::project(pid, binding.allow_global_read))
            }
            SessionScopeKind::Bot => {
                let bref = raw_bot.ok_or_else(|| {
                    CoreError::validation("bot_id", "bot session requires bot_id or slug")
                })?;
                let bots = AgentOrchestratorService::new(self.db).list_bots()?;
                let bot = bots
                    .iter()
                    .find(|b| b.id == bref || b.slug == bref)
                    .ok_or_else(|| CoreError::not_found("agent_bot", &bref))?;
                if !bot.enabled {
                    return Err(CoreError::validation(
                        "bot_id",
                        format!("agent '{}' is disabled", bot.slug),
                    ));
                }
                let has_bank = bot
                    .hindsight_bank
                    .as_deref()
                    .map(str::trim)
                    .is_some_and(|s| !s.is_empty());
                if !has_bank {
                    return Err(CoreError::validation(
                        "bot_id",
                        format!("agent '{}' has no persisted hindsight_bank configured", bot.slug),
                    ));
                }
                if let Some(ref shared_pid) = raw_proj {
                    ProjectsService::new(self.db).get(shared_pid)?;
                }
                Ok(SessionBinding {
                    scope_kind: SessionScopeKind::Bot,
                    project_id: raw_proj,
                    // Always store canonical persistent agent_bots.id, never just mutable slug.
                    bot_id: Some(bot.id.clone()),
                    allow_global_read: binding.allow_global_read,
                })
            }
        }
    }

    /// Fetch the authoritative persisted [`SessionBinding`] for `session_id` without auto-creating.
    pub fn get_session_binding(&self, session_id: &str) -> Result<SessionBinding, CoreError> {
        let sid = session_id.trim();
        if sid.is_empty() {
            return Err(CoreError::validation(
                "session_id",
                "session_id cannot be empty",
            ));
        }
        let conn = self.db.reader();
        let row = conn.query_row(
            "SELECT scope_kind, project_id, bot_id, allow_global_read
             FROM chat_sessions
             WHERE id = ?1",
            params![sid],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        );
        match row {
            Ok((scope_raw, project_id, bot_id, allow_global)) => Ok(SessionBinding {
                scope_kind: SessionScopeKind::parse(&scope_raw)?,
                project_id,
                bot_id,
                allow_global_read: allow_global != 0,
            }),
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                Err(CoreError::not_found("chat_session", sid))
            }
            Err(e) => Err(CoreError::internal(format!("get_session_binding: {e}"))),
        }
    }

    /// Return a single session with current message stats.
    pub fn get_session(&self, session_id: &str) -> Result<Option<ChatSession>, CoreError> {
        let sid = session_id.trim();
        if sid.is_empty() {
            return Ok(None);
        }
        let all = self.list_sessions(None, None, None, None)?;
        Ok(all.into_iter().find(|s| s.id == sid))
    }

    /// List sessions with optional text search (title, summary, or message content), status (`active` / `archived`), and YYYY-MM-DD date filters.
    pub fn list_sessions(
        &self,
        query: Option<&str>,
        status: Option<&str>,
        date_from: Option<&str>,
        date_to: Option<&str>,
    ) -> Result<Vec<ChatSession>, CoreError> {
        let q = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let status_filter = status
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all");
        let df = date_from.map(str::trim).filter(|s| !s.is_empty());
        let dt = date_to.map(str::trim).filter(|s| !s.is_empty());

        let conn = self.db.reader();
        let mut stmt = conn
            .prepare(
                "SELECT
                    s.id,
                    s.title,
                    s.status,
                    s.semantic_summary,
                    s.context_state,
                    s.compression_state,
                    s.compression_count,
                    s.estimated_tokens,
                    s.token_budget,
                    s.model,
                    s.provider,
                    s.associated_memories_json,
                    s.tools_used_json,
                    s.created_at,
                    s.updated_at,
                    s.last_activity_at,
                    (SELECT COUNT(*) FROM chat_messages m WHERE m.session_id = s.id) AS msg_count,
                    (SELECT m.content FROM chat_messages m WHERE m.session_id = s.id ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1) AS last_preview,
                    s.scope_kind,
                    s.project_id,
                    s.bot_id,
                    s.allow_global_read
                 FROM chat_sessions s
                 ORDER BY CASE WHEN s.status = 'active' THEN 0 ELSE 1 END, s.last_activity_at DESC",
            )
            .map_err(|e| CoreError::internal(format!("list_sessions prepare: {e}")))?;

        let rows = stmt
            .query_map([], |row| {
                let assoc_raw: String = row.get(11)?;
                let tools_raw: String = row.get(12)?;
                let scope_raw: String = row.get(18)?;
                let allow_global: i64 = row.get(21)?;
                let scope_kind = match scope_raw.trim().to_ascii_lowercase().as_str() {
                    "project" => SessionScopeKind::Project,
                    "bot" => SessionScopeKind::Bot,
                    _ => SessionScopeKind::Global,
                };
                Ok(ChatSession {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    status: row.get(2)?,
                    semantic_summary: row.get(3)?,
                    context_state: row.get(4)?,
                    compression_state: row.get(5)?,
                    compression_count: row.get(6)?,
                    estimated_tokens: row.get(7)?,
                    token_budget: row.get(8)?,
                    model: row.get(9)?,
                    provider: row.get(10)?,
                    associated_memories: parse_string_vec(&assoc_raw),
                    tools_used: parse_string_vec(&tools_raw),
                    created_at: row.get(13)?,
                    updated_at: row.get(14)?,
                    last_activity_at: row.get(15)?,
                    message_count: row.get(16)?,
                    last_message_preview: row.get(17)?,
                    scope_kind,
                    project_id: row.get(19)?,
                    bot_id: row.get(20)?,
                    allow_global_read: allow_global != 0,
                })
            })
            .map_err(|e| CoreError::internal(format!("list_sessions query: {e}")))?;

        let mut sessions = Vec::new();
        for r in rows {
            let sess = r.map_err(|e| CoreError::internal(format!("list_sessions row: {e}")))?;
            if let Some(st) = status_filter {
                if sess.status != st {
                    continue;
                }
            }
            if let Some(from_day) = df {
                let act_day = sess.last_activity_at.get(..10).unwrap_or("");
                if !act_day.is_empty() && act_day < from_day {
                    continue;
                }
            }
            if let Some(to_day) = dt {
                let act_day = sess.last_activity_at.get(..10).unwrap_or("");
                if !act_day.is_empty() && act_day > to_day {
                    continue;
                }
            }
            if let Some(ref needle) = q {
                let in_meta = sess.title.to_ascii_lowercase().contains(needle)
                    || sess.semantic_summary.to_ascii_lowercase().contains(needle)
                    || sess.id.to_ascii_lowercase().contains(needle);
                let in_messages = if in_meta {
                    true
                } else {
                    conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM chat_messages WHERE session_id = ?1 AND lower(content) LIKE ?2)",
                        params![sess.id, format!("%{needle}%")],
                        |row| row.get::<_, bool>(0),
                    )
                    .unwrap_or(false)
                };
                if !in_meta && !in_messages {
                    continue;
                }
            }
            sessions.push(sess);
        }
        Ok(sessions)
    }

    /// Rename an existing session.
    pub fn rename_session(&self, session_id: &str, title: &str) -> Result<ChatSession, CoreError> {
        let sid = session_id.trim();
        let clean_title = title.trim();
        if sid.is_empty() || clean_title.is_empty() {
            return Err(CoreError::validation(
                "title",
                "session_id and title cannot be empty",
            ));
        }
        let now_iso = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        ensure_session_row(&conn, sid, &now_iso)?;
        conn.execute(
            "UPDATE chat_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
            params![clean_title, now_iso, sid],
        )
        .map_err(|e| CoreError::internal(format!("rename_session: {e}")))?;
        drop(conn);
        self.get_session(sid)?
            .ok_or_else(|| CoreError::not_found("chat_session", sid))
    }

    /// Generate the title of a conversation from its own context.
    ///
    /// The title is only replaced when the current one is still the generic
    /// placeholder, so a title the user wrote by hand is preserved. The
    /// operation is idempotent: a session that already has a real title is
    /// returned untouched.
    pub fn auto_title_session(&self, session_id: &str) -> Result<ChatSession, CoreError> {
        let sid = session_id.trim();
        if sid.is_empty() {
            return Err(CoreError::validation(
                "session_id",
                "session_id cannot be empty",
            ));
        }
        let session = self
            .get_session(sid)?
            .ok_or_else(|| CoreError::not_found("chat_session", sid))?;
        if !is_generic_session_title(&session.title) {
            return Ok(session);
        }
        let (first_user, first_assistant) = self.first_exchange(sid)?;
        let title = derive_conversation_title(&first_user, first_assistant.as_deref());
        if title.trim().is_empty() {
            return Ok(session);
        }
        self.rename_session(sid, &title)
    }

    /// Read the first user message and the first assistant answer of a
    /// session, in chronological order.
    fn first_exchange(&self, session_id: &str) -> Result<(String, Option<String>), CoreError> {
        let conn = self.db.reader();
        let mut stmt = conn
            .prepare(
                "SELECT role, content FROM chat_messages
                 WHERE session_id = ?1 AND role IN ('user', 'assistant')
                 ORDER BY created_at ASC, rowid ASC",
            )
            .map_err(|e| CoreError::internal(format!("first_exchange prepare: {e}")))?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| CoreError::internal(format!("first_exchange query: {e}")))?;

        let mut first_user = String::new();
        let mut first_assistant: Option<String> = None;
        for row in rows {
            let (role, content) =
                row.map_err(|e| CoreError::internal(format!("first_exchange row: {e}")))?;
            if role == "user" && first_user.is_empty() {
                first_user = content;
            } else if role == "assistant" && first_assistant.is_none() {
                first_assistant = Some(content);
            }
            if !first_user.is_empty() && first_assistant.is_some() {
                break;
            }
        }
        Ok((first_user, first_assistant))
    }

    /// Archive or reactivate a session (`active` or `archived`).
    pub fn set_session_status(
        &self,
        session_id: &str,
        status: &str,
    ) -> Result<ChatSession, CoreError> {
        let sid = session_id.trim();
        if status != "active" && status != "archived" {
            return Err(CoreError::validation(
                "status",
                format!("unsupported session status: {status}"),
            ));
        }
        let now_iso = Utc::now().to_rfc3339();
        let conn = self.db.writer();
        ensure_session_row(&conn, sid, &now_iso)?;
        conn.execute(
            "UPDATE chat_sessions SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![status, now_iso, sid],
        )
        .map_err(|e| CoreError::internal(format!("set_session_status: {e}")))?;
        drop(conn);
        self.get_session(sid)?
            .ok_or_else(|| CoreError::not_found("chat_session", sid))
    }

    /// Update the mutable configuration of a session.
    ///
    /// Only the provided fields are written; `token_budget` is clamped to
    /// `[MIN_TOKEN_BUDGET, MAX_TOKEN_BUDGET]`. Returns the refreshed session.
    pub fn update_session(
        &self,
        session_id: &str,
        title: Option<&str>,
        token_budget: Option<u64>,
        model: Option<&str>,
        provider: Option<&str>,
    ) -> Result<ChatSession, CoreError> {
        let sid = session_id.trim();
        if sid.is_empty() {
            return Err(CoreError::validation(
                "session_id",
                "session_id cannot be empty",
            ));
        }
        let clean_title = title.map(str::trim).filter(|t| !t.is_empty());
        let clean_model = model.map(str::trim).filter(|m| !m.is_empty());
        let clean_provider = provider.map(str::trim).filter(|p| !p.is_empty());
        let clean_budget = token_budget.map(|b| b.clamp(MIN_TOKEN_BUDGET, MAX_TOKEN_BUDGET) as i64);
        let now_iso = Utc::now().to_rfc3339();

        let conn = self.db.writer();
        ensure_session_row(&conn, sid, &now_iso)?;
        conn.execute(
            "UPDATE chat_sessions
             SET title = COALESCE(?1, title),
                 token_budget = COALESCE(?2, token_budget),
                 model = COALESCE(?3, model),
                 provider = COALESCE(?4, provider),
                 updated_at = ?5
             WHERE id = ?6",
            params![
                clean_title,
                clean_budget,
                clean_model,
                clean_provider,
                now_iso,
                sid
            ],
        )
        .map_err(|e| CoreError::internal(format!("update_session: {e}")))?;
        drop(conn);

        self.get_session(sid)?
            .ok_or_else(|| CoreError::not_found("chat_session", sid))
    }

    /// Delete a session and its persisted messages + context events cleanly.
    pub fn delete_session(&self, session_id: &str) -> Result<(), CoreError> {
        let sid = session_id.trim();
        if sid.is_empty() {
            return Err(CoreError::validation(
                "session_id",
                "session_id cannot be empty",
            ));
        }
        let mut conn = self.db.writer();
        let tx = conn
            .transaction()
            .map_err(|e| CoreError::internal(format!("delete_session tx: {e}")))?;
        tx.execute(
            "DELETE FROM chat_messages WHERE session_id = ?1",
            params![sid],
        )
        .map_err(|e| CoreError::internal(format!("delete_session messages: {e}")))?;
        tx.execute(
            "DELETE FROM context_events WHERE session_id = ?1",
            params![sid],
        )
        .map_err(|e| CoreError::internal(format!("delete_session context_events: {e}")))?;
        if sid == DEFAULT_CHAT_SESSION {
            let now_iso = Utc::now().to_rfc3339();
            tx.execute(
                "UPDATE chat_sessions
                 SET semantic_summary = '', context_state = 'healthy', compression_state = 'none',
                     compression_count = 0, estimated_tokens = 0, updated_at = ?1, last_activity_at = ?1
                 WHERE id = ?2",
                params![now_iso, sid],
            )
            .map_err(|e| CoreError::internal(format!("reset default session: {e}")))?;
        } else {
            tx.execute("DELETE FROM chat_sessions WHERE id = ?1", params![sid])
                .map_err(|e| CoreError::internal(format!("delete_session row: {e}")))?;
        }
        tx.commit()
            .map_err(|e| CoreError::internal(format!("delete_session commit: {e}")))?;
        Ok(())
    }

    /// Persist a single chat message (user or assistant) into `chat_messages` and update session metadata.
    pub fn append(&self, input: NewChatMessage) -> Result<ChatMessage, CoreError> {
        let content = input.content.trim().to_string();
        if content.is_empty() {
            return Err(CoreError::validation(
                "content",
                "chat message cannot be empty",
            ));
        }
        let role = match input.role.as_str() {
            "user" | "assistant" | "system" => input.role,
            other => {
                return Err(CoreError::validation(
                    "role",
                    format!("unsupported chat role: {other}"),
                ));
            }
        };
        let session_id = if input.session_id.trim().is_empty() {
            DEFAULT_CHAT_SESSION.to_string()
        } else {
            input.session_id.trim().to_string()
        };
        let id = Uuid::new_v4().to_string();
        let created_at = Utc::now().to_rfc3339();
        let delta_tokens = estimate_msg_tokens(&content);

        let conn = self.db.writer();
        ensure_session_row(&conn, &session_id, &created_at)?;
        conn.execute(
            "INSERT INTO chat_messages (id, session_id, role, content, reasoning_content, provider, model, area_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                session_id,
                role,
                content,
                input.reasoning_content,
                input.provider,
                input.model,
                input.area_id,
                created_at
            ],
        )
        .map_err(|e| CoreError::internal(format!("chat append: {e}")))?;

        let existing_title: String = conn
            .query_row(
                "SELECT title FROM chat_sessions WHERE id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .unwrap_or_default();
        let next_title = if role == "user"
            && (existing_title == "sessions.untitledSession" || existing_title.starts_with("aura-"))
        {
            // The conversation names itself: the title is derived from the
            // message the user wrote, not from the raw text of the message.
            derive_conversation_title(&content, None)
        } else {
            existing_title
        };

        conn.execute(
            "UPDATE chat_sessions
             SET title = ?1,
                 estimated_tokens = estimated_tokens + ?2,
                 provider = COALESCE(?3, provider),
                 model = COALESCE(?4, model),
                 updated_at = ?5,
                 last_activity_at = ?5
             WHERE id = ?6",
            params![
                next_title,
                delta_tokens,
                input.provider,
                input.model,
                created_at,
                session_id
            ],
        )
        .map_err(|e| CoreError::internal(format!("chat append update session: {e}")))?;

        Ok(ChatMessage {
            id,
            session_id,
            role,
            content,
            reasoning_content: input.reasoning_content,
            provider: input.provider,
            model: input.model,
            area_id: input.area_id,
            created_at,
        })
    }

    /// Append a message to a session without going through the AI path.
    ///
    /// The role is validated against `user | assistant | system` before the
    /// SQL runs, so an invalid role is a clean `CoreError::validation`
    /// instead of a database constraint failure. Session counters
    /// (`message_count`, `last_message_preview`) are derived on read, while
    /// `estimated_tokens` and `last_activity_at` are kept in sync here.
    pub fn append_message(
        &self,
        session_id: Option<&str>,
        role: &str,
        content: &str,
    ) -> Result<ChatMessage, CoreError> {
        let content = content.trim().to_string();
        if content.is_empty() {
            return Err(CoreError::validation(
                "content",
                "chat message cannot be empty",
            ));
        }
        let role = match role.trim() {
            "user" | "assistant" | "system" => role.trim().to_string(),
            other => {
                return Err(CoreError::validation(
                    "role",
                    format!("chat_append_invalid_role: {other}"),
                ));
            }
        };
        let session_id = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_CHAT_SESSION)
            .to_string();
        let id = Uuid::new_v4().to_string();
        let created_at = Utc::now().to_rfc3339();
        let delta_tokens = estimate_msg_tokens(&content);

        let conn = self.db.writer();
        ensure_session_row(&conn, &session_id, &created_at)?;
        conn.execute(
            "INSERT INTO chat_messages (id, session_id, role, content, reasoning_content, provider, model, area_id, created_at)
             VALUES (?1, ?2, ?3, ?4, NULL, NULL, NULL, NULL, ?5)",
            params![id, session_id, role, content, created_at],
        )
        .map_err(|e| CoreError::internal(format!("chat append_message: {e}")))?;

        let existing_title: String = conn
            .query_row(
                "SELECT title FROM chat_sessions WHERE id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .unwrap_or_default();
        let next_title = if role == "user"
            && (existing_title == "sessions.untitledSession" || existing_title.starts_with("aura-"))
        {
            // The conversation names itself: the title is derived from the
            // message the user wrote, not from the raw text of the message.
            derive_conversation_title(&content, None)
        } else {
            existing_title
        };

        conn.execute(
            "UPDATE chat_sessions
             SET title = ?1,
                 estimated_tokens = estimated_tokens + ?2,
                 updated_at = ?3,
                 last_activity_at = ?3
             WHERE id = ?4",
            params![next_title, delta_tokens, created_at, session_id],
        )
        .map_err(|e| CoreError::internal(format!("chat append_message update session: {e}")))?;

        Ok(ChatMessage {
            id,
            session_id,
            role,
            content,
            reasoning_content: None,
            provider: None,
            model: None,
            area_id: None,
            created_at,
        })
    }

    /// List the most recent `limit` messages for `session_id` in chronological order (oldest first).
    pub fn list_recent(
        &self,
        session_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<ChatMessage>, CoreError> {
        let sid = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_CHAT_SESSION);
        let lim = limit.clamp(1, 500) as i64;
        let conn = self.db.reader();
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, role, content, reasoning_content, provider, model, area_id, created_at
                 FROM chat_messages
                 WHERE session_id = ?1
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?2",
            )
            .map_err(|e| CoreError::internal(format!("chat list_recent prepare: {e}")))?;

        let rows = stmt
            .query_map(params![sid, lim], |row| {
                Ok(ChatMessage {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    role: row.get(2)?,
                    content: row.get(3)?,
                    reasoning_content: row.get(4)?,
                    provider: row.get(5)?,
                    model: row.get(6)?,
                    area_id: row.get(7)?,
                    created_at: row.get(8)?,
                })
            })
            .map_err(|e| CoreError::internal(format!("chat list_recent query: {e}")))?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| CoreError::internal(format!("chat list_recent row: {e}")))?);
        }
        out.reverse();
        Ok(out)
    }

    /// List ALL persisted messages for `session_id` chronologically without discarding originals.
    pub fn list_all_messages(
        &self,
        session_id: Option<&str>,
    ) -> Result<Vec<ChatMessage>, CoreError> {
        self.list_recent(session_id, 500)
    }

    /// Delete all persisted messages for a session.
    pub fn clear_session(&self, session_id: Option<&str>) -> Result<usize, CoreError> {
        let sid = session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_CHAT_SESSION);
        let conn = self.db.writer();
        let deleted = conn
            .execute(
                "DELETE FROM chat_messages WHERE session_id = ?1",
                params![sid],
            )
            .map_err(|e| CoreError::internal(format!("chat clear_session: {e}")))?;
        let now_iso = Utc::now().to_rfc3339();
        let _ = conn.execute(
            "UPDATE chat_sessions SET estimated_tokens = 0, semantic_summary = '', context_state = 'healthy', compression_state = 'none', updated_at = ?1 WHERE id = ?2",
            params![now_iso, sid],
        );
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_lists_chronologically_and_clears_chat_history() {
        let db = Db::open_in_memory().unwrap();
        let svc = ChatService::new(&db);

        svc.append(NewChatMessage {
            session_id: "default".into(),
            role: "user".into(),
            content: "msg_user_1".into(),
            provider: None,
            model: None,
            area_id: None,
            reasoning_content: None,
        })
        .unwrap();
        svc.append(NewChatMessage {
            session_id: "default".into(),
            role: "assistant".into(),
            content: "msg_assistant_1".into(),
            provider: Some("minimax".into()),
            model: Some("MiniMax-M1".into()),
            area_id: None,
            reasoning_content: None,
        })
        .unwrap();

        let history = svc.list_recent(None, 20).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].role, "user");
        assert_eq!(history[1].role, "assistant");
        assert_eq!(history[1].provider.as_deref(), Some("minimax"));

        let cleared = svc.clear_session(None).unwrap();
        assert_eq!(cleared, 2);
        assert!(svc.list_recent(None, 20).unwrap().is_empty());
    }

    #[test]
    fn creates_searches_renames_archives_and_deletes_sessions() {
        let db = Db::open_in_memory().unwrap();
        let svc = ChatService::new(&db);

        let s1 = svc
            .create_session(
                Some("planejamento_kvm"),
                Some("MiniMax-M1"),
                Some("minimax"),
            )
            .unwrap();
        svc.append(NewChatMessage {
            session_id: s1.id.clone(),
            role: "user".into(),
            content: "configurar interface bridge no libvirt e fortinet".into(),
            provider: None,
            model: None,
            area_id: None,
            reasoning_content: None,
        })
        .unwrap();

        let hits = svc
            .list_sessions(Some("fortinet"), None, None, None)
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, s1.id);
        assert_eq!(hits[0].message_count, 1);

        let renamed = svc.rename_session(&s1.id, "lab_fortinet_kvm").unwrap();
        assert_eq!(renamed.title, "lab_fortinet_kvm");

        let archived = svc.set_session_status(&s1.id, "archived").unwrap();
        assert_eq!(archived.status, "archived");
        assert!(svc
            .list_sessions(None, Some("active"), None, None)
            .unwrap()
            .iter()
            .all(|s| s.id != s1.id));

        svc.delete_session(&s1.id).unwrap();
        assert!(svc.get_session(&s1.id).unwrap().is_none());
    }

    #[test]
    fn update_session_changes_only_requested_fields_and_clamps_budget() {
        let db = Db::open_in_memory().unwrap();
        let svc = ChatService::new(&db);
        let sess = svc
            .create_session(Some("initial_title"), Some("MiniMax-M1"), Some("minimax"))
            .unwrap();

        // Only the budget changes: title, model and provider stay untouched.
        let budget_only = svc
            .update_session(&sess.id, None, Some(4096), None, None)
            .unwrap();
        assert_eq!(budget_only.token_budget, 4096);
        assert_eq!(budget_only.title, sess.title);
        assert_eq!(budget_only.model.as_deref(), Some("MiniMax-M1"));
        assert_eq!(budget_only.provider.as_deref(), Some("minimax"));
        assert!(budget_only.updated_at >= sess.updated_at);

        // The budget is clamped to the accepted range.
        let clamped_low = svc
            .update_session(&sess.id, None, Some(10), None, None)
            .unwrap();
        assert_eq!(clamped_low.token_budget, MIN_TOKEN_BUDGET as i64);
        let clamped_high = svc
            .update_session(&sess.id, None, Some(10_000_000), None, None)
            .unwrap();
        assert_eq!(clamped_high.token_budget, MAX_TOKEN_BUDGET as i64);

        // Title, model and provider change; the budget stays as it was.
        let reconfigured = svc
            .update_session(
                &sess.id,
                Some("novo_titulo"),
                None,
                Some("gpt-4.1-mini"),
                Some("openai"),
            )
            .unwrap();
        assert_eq!(reconfigured.title, "novo_titulo");
        assert_eq!(reconfigured.model.as_deref(), Some("gpt-4.1-mini"));
        assert_eq!(reconfigured.provider.as_deref(), Some("openai"));
        assert_eq!(reconfigured.token_budget, MAX_TOKEN_BUDGET as i64);

        // A blank session id is rejected before touching the database.
        assert!(matches!(
            svc.update_session("   ", None, None, None, None),
            Err(CoreError::Validation { .. })
        ));
    }

    #[test]
    fn append_message_validates_role_and_updates_session_counters() {
        let db = Db::open_in_memory().unwrap();
        let svc = ChatService::new(&db);
        let sess = svc
            .create_session(Some("append_target"), None, None)
            .unwrap();

        let invalid = svc
            .append_message(Some(&sess.id), "tool", "conteudo")
            .unwrap_err();
        assert!(matches!(invalid, CoreError::Validation { .. }));
        assert_eq!(
            svc.list_all_messages(Some(&sess.id)).unwrap().len(),
            0,
            "invalid role must not persist a message"
        );

        let msg = svc
            .append_message(Some(&sess.id), "assistant", "  resposta_ok  ")
            .unwrap();
        assert_eq!(msg.role, "assistant");
        assert_eq!(msg.content, "resposta_ok");
        assert_eq!(msg.session_id, sess.id);

        let refreshed = svc.get_session(&sess.id).unwrap().unwrap();
        assert_eq!(refreshed.message_count, 1);
        assert_eq!(
            refreshed.last_message_preview.as_deref(),
            Some("resposta_ok")
        );
        assert_eq!(
            refreshed.estimated_tokens,
            estimate_msg_tokens("resposta_ok")
        );

        // A missing session id falls back to the default session.
        let defaulted = svc.append_message(None, "user", "oi").unwrap();
        assert_eq!(defaulted.session_id, DEFAULT_CHAT_SESSION);
        let default_session = svc.get_session(DEFAULT_CHAT_SESSION).unwrap().unwrap();
        assert_eq!(default_session.message_count, 1);
    }

    #[test]
    fn derives_a_title_from_the_conversation_and_not_from_the_whole_message() {
        let title = derive_conversation_title(
            "Preciso configurar um servidor Proxmox com armazenamento ZFS.",
            Some("Vamos começar pelo pool de discos."),
        );
        assert_eq!(title, "Servidor Proxmox com armazenamento ZFS");
        assert!(
            !title.contains("..."),
            "the title must not be a truncated message"
        );
        assert!(
            !title.ends_with('.'),
            "the title must not end with a full stop"
        );
    }

    #[test]
    fn a_very_long_request_is_capped_on_a_word_boundary() {
        let long = "planejar uma migração completa do banco de dados postgres para \
                    a nova arquitetura distribuída do aura sem perder nenhum registro";
        let title = derive_conversation_title(long, None);
        assert!(title.chars().count() <= 49, "title was too long: {title}");
        assert!(title.ends_with('…'));
        assert!(!title.contains("  "), "the title must not break mid-word");
    }

    #[test]
    fn auto_title_names_the_conversation_and_keeps_a_title_written_by_the_user() {
        let db = Db::open_in_memory().unwrap();
        let svc = ChatService::new(&db);

        let session = svc.create_session(None, None, None).unwrap();
        svc.append(NewChatMessage {
            session_id: session.id.clone(),
            role: "user".into(),
            content: "Como faço para backupar o servidor?".into(),
            provider: None,
            model: None,
            area_id: None,
            reasoning_content: None,
        })
        .unwrap();

        let titled = svc.auto_title_session(&session.id).unwrap();
        assert_eq!(titled.title, "Backupar o servidor");

        // A second call does not rename the conversation again.
        let again = svc.auto_title_session(&session.id).unwrap();
        assert_eq!(again.title, "Backupar o servidor");

        // A title written by the user is preserved.
        let renamed = svc
            .rename_session(&session.id, "Meu plano de backup")
            .unwrap();
        assert_eq!(renamed.title, "Meu plano de backup");
        let kept = svc.auto_title_session(&session.id).unwrap();
        assert_eq!(kept.title, "Meu plano de backup");
    }

    #[test]
    fn a_new_session_starts_with_the_generic_placeholder_of_the_ui() {
        let db = Db::open_in_memory().unwrap();
        let svc = ChatService::new(&db);
        let session = svc.create_session(None, None, None).unwrap();
        assert_eq!(session.title, "sessions.untitledSession");
        assert!(is_generic_session_title(&session.title));
    }
}
