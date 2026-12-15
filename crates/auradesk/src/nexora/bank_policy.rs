//! Backend resolution and authorization for NEXORA memory banks.
//!
//! Implements `docs/architecture/NEXORA_BANK_POLICY.md` across three official categories:
//! - `aura-main` (global user memory)
//! - `project:<id>` (persisted `projects.id` scoped to session)
//! - `bot:<slug>` / persisted `agent_bots.hindsight_bank` (resolved exclusively from `agent_bots`)
//!
//! Explicitly differentiates `RequesterIdentity`, `ExecutionIdentity`, and `BankOwner`.
//! Aura Principal does NOT receive unrestricted access to specialized bot banks.

use auradesk_core::application::agents::AgentOrchestratorService;
use auradesk_core::application::chat::ChatService;
use auradesk_core::application::projects::ProjectsService;
use auradesk_core::domain::ai::SessionScopeKind;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::CoreError;

/// Canonical global bank identifier.
pub const GLOBAL_BANK_ID: &str = "aura-main";

/// Prefix for project-scoped banks.
pub const PROJECT_BANK_PREFIX: &str = "project:";

/// Prefix for dynamic agent-scoped banks.
pub const BOT_BANK_PREFIX: &str = "bot:";

/// Requested access operation against a memory bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankAccessMode {
    Read,
    Write,
}

/// Who initiated the memory operation request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequesterIdentity {
    User,
    AuraPrincipal,
    Bot { slug: String },
    System,
}

/// Which runtime identity is executing the operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionIdentity {
    AuraPrincipal,
    Bot { bot_ref: String },
}

/// Persisted owner of a resolved bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BankOwner {
    Global,
    Project(String),
    Bot { bot_id: String, slug: String },
}

/// Authorized category of a resolved bank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BankCategory {
    Global,
    Project(String),
    Bot {
        bot_id: String,
        slug: String,
        bank_id: String,
    },
}

/// Verified and authorized bank ready for use by [`crate::nexora::adapter::NexoraMemoryAdapter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBank {
    pub bank_id: String,
    pub owner: BankOwner,
    pub category: BankCategory,
}

/// Explicit session/run authorization scope controlling which banks may be read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankAccessScope {
    /// Identity that initiated the request.
    pub requester: RequesterIdentity,
    /// Identity executing the run (`AuraPrincipal` vs specific `Bot`).
    pub executor: ExecutionIdentity,
    /// Optional correlating session ID.
    pub session_id: Option<String>,
    /// Active bot ID or slug bound to the session/run (`None` when running without a bot).
    pub active_bot_ref: Option<String>,
    /// Active project ID bound to the session/run (`None` when no project is bound).
    pub active_project_id: Option<String>,
    /// Explicit permission to read from `aura-main`.
    pub allow_global_read: bool,
    /// Explicit permission to write to `aura-main`.
    pub allow_global_write: bool,
    /// Explicit permission to read from `project:<active_project_id>`.
    pub allow_project_read: bool,
    /// Explicit permission to write to `project:<active_project_id>`.
    pub allow_project_write: bool,
    /// Explicit read-only grants for `AuraPrincipal` reading specific bot banks (empty by default).
    pub authorized_shared_bot_reads: Vec<String>,
    /// When `true`, `BankAuthorizer::resolve_and_authorize` enforces that this scope matches
    /// the persisted `chat_sessions` binding in SQLite before authorizing any bank access.
    pub enforce_session_binding: bool,
}

impl BankAccessScope {
    /// Scope for Aura Principal accessing only `aura-main` (no unrestricted bot access).
    pub fn global_only() -> Self {
        Self {
            requester: RequesterIdentity::User,
            executor: ExecutionIdentity::AuraPrincipal,
            session_id: None,
            active_bot_ref: None,
            active_project_id: None,
            allow_global_read: true,
            allow_global_write: true,
            allow_project_read: false,
            allow_project_write: false,
            authorized_shared_bot_reads: Vec::new(),
            enforce_session_binding: false,
        }
    }

    /// Scope bound to a specific project, with optional explicit read access to `aura-main`.
    pub fn for_project(project_id: impl Into<String>, allow_global_read: bool) -> Self {
        Self {
            requester: RequesterIdentity::User,
            executor: ExecutionIdentity::AuraPrincipal,
            session_id: None,
            active_bot_ref: None,
            active_project_id: Some(project_id.into()),
            allow_global_read,
            allow_global_write: false,
            allow_project_read: true,
            allow_project_write: true,
            authorized_shared_bot_reads: Vec::new(),
            enforce_session_binding: false,
        }
    }

    /// Scope bound to a specific persisted agent (`bot_ref` = id or slug), with optional
    /// explicit read sharing to `aura-main` or a specific `project_id`.
    pub fn for_bot(
        bot_ref: impl Into<String>,
        allow_global_read: bool,
        shared_project_id: Option<String>,
    ) -> Self {
        let bot = bot_ref.into();
        let has_proj = shared_project_id.is_some();
        Self {
            requester: RequesterIdentity::User,
            executor: ExecutionIdentity::Bot {
                bot_ref: bot.clone(),
            },
            session_id: None,
            active_bot_ref: Some(bot),
            active_project_id: shared_project_id,
            allow_global_read,
            allow_global_write: false,
            allow_project_read: has_proj,
            allow_project_write: false,
            authorized_shared_bot_reads: Vec::new(),
            enforce_session_binding: false,
        }
    }

    /// Set the requester identity explicitly.
    pub fn with_requester(mut self, requester: RequesterIdentity) -> Self {
        self.requester = requester;
        self
    }

    /// Attach a correlating session ID.
    pub fn with_session_id(mut self, session_id: impl Into<String>) -> Self {
        let trimmed = session_id.into().trim().to_string();
        self.session_id = (!trimmed.is_empty()).then_some(trimmed);
        self
    }

    /// Enable authoritative SQLite session-binding verification during bank authorization.
    pub fn with_session_binding_enforced(mut self) -> Self {
        self.enforce_session_binding = true;
        self
    }

    /// Grant explicit read-only access for `AuraPrincipal` to a specific bot bank.
    /// Does NOT allow cross-agent reads when `executor` is `ExecutionIdentity::Bot`.
    pub fn with_shared_bot_read(mut self, bot_bank_id: impl Into<String>) -> Self {
        let trimmed = bot_bank_id.into().trim().to_string();
        if !trimmed.is_empty() && !self.authorized_shared_bot_reads.contains(&trimmed) {
            self.authorized_shared_bot_reads.push(trimmed);
        }
        self
    }
}

/// Authorizes bank access against persisted `projects` and `agent_bots` records.
pub struct BankAuthorizer<'a> {
    db: &'a Db,
}

impl<'a> BankAuthorizer<'a> {
    pub fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// Resolve an authoritative [`BankAccessScope`] from a persisted `chat_session` row,
    /// validating any caller-supplied `project_id` / `bot_ref` hints against persisted state.
    pub fn scope_for_session(
        &self,
        session_id: &str,
        requested_project_id: Option<&str>,
        requested_bot_ref: Option<&str>,
    ) -> Result<BankAccessScope, CoreError> {
        let sid = session_id.trim();
        if sid.is_empty() {
            return Err(CoreError::validation(
                "session_id",
                "session_id is required to resolve memory authorization scope",
            ));
        }

        let binding = ChatService::new(self.db).get_session_binding(sid)?;
        let req_proj = requested_project_id
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let req_bot = requested_bot_ref
            .map(str::trim)
            .filter(|s| !s.is_empty());

        match binding.scope_kind {
            SessionScopeKind::Global => {
                if binding.project_id.is_some() || binding.bot_id.is_some() {
                    return Err(CoreError::validation(
                        "session",
                        "inconsistent global session binding in database",
                    ));
                }
                if req_proj.is_some() {
                    return Err(CoreError::validation(
                        "project_id",
                        "cannot bind project context to a global session",
                    ));
                }
                if req_bot.is_some() {
                    return Err(CoreError::validation(
                        "bot_ref",
                        "cannot bind specialized agent context to a global session",
                    ));
                }
                Ok(BankAccessScope::global_only()
                    .with_requester(RequesterIdentity::User)
                    .with_session_id(sid)
                    .with_session_binding_enforced())
            }
            SessionScopeKind::Project => {
                let bound_proj = binding
                    .project_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::validation(
                            "session",
                            "project session binding is missing or orphaned",
                        )
                    })?;
                if binding.bot_id.is_some() {
                    return Err(CoreError::validation(
                        "session",
                        "inconsistent project session has unexpected bot_id",
                    ));
                }
                ProjectsService::new(self.db).get(bound_proj)?;

                if req_bot.is_some() {
                    return Err(CoreError::validation(
                        "bot_ref",
                        "cannot switch a project session to a specialized agent context",
                    ));
                }
                if let Some(rp) = req_proj {
                    if rp != bound_proj {
                        return Err(CoreError::validation(
                            "project_id",
                            "requested project_id does not match persisted session binding",
                        ));
                    }
                }
                Ok(BankAccessScope::for_project(bound_proj, binding.allow_global_read)
                    .with_requester(RequesterIdentity::User)
                    .with_session_id(sid)
                    .with_session_binding_enforced())
            }
            SessionScopeKind::Bot => {
                let bound_bot_id = binding
                    .bot_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::validation(
                            "session",
                            "bot session binding is missing or bound agent was removed",
                        )
                    })?;
                let bots = AgentOrchestratorService::new(self.db).list_bots()?;
                let bot = bots
                    .iter()
                    .find(|b| b.id == bound_bot_id)
                    .ok_or_else(|| CoreError::not_found("agent_bot", bound_bot_id))?;

                if !bot.enabled {
                    return Err(CoreError::validation(
                        "bot_id",
                        format!("agent '{}' is disabled", bot.slug),
                    ));
                }
                let persisted_bank = bot
                    .hindsight_bank
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::validation(
                            "bank",
                            format!("agent '{}' has no persisted hindsight_bank configured", bot.slug),
                        )
                    })?;
                validate_bot_bank_binding(bot, persisted_bank, &bots)?;

                if let Some(rb) = req_bot {
                    if rb != bot.id && rb != bot.slug {
                        return Err(CoreError::validation(
                            "bot_ref",
                            "requested agent does not match persisted session binding",
                        ));
                    }
                }
                if let Some(rp) = req_proj {
                    if binding.project_id.as_deref().map(str::trim) != Some(rp) {
                        return Err(CoreError::validation(
                            "project_id",
                            "requested project_id does not match persisted bot session binding",
                        ));
                    }
                }
                if let Some(shared_proj) = binding.project_id.as_deref().map(str::trim) {
                    if !shared_proj.is_empty() {
                        ProjectsService::new(self.db).get(shared_proj)?;
                    }
                }

                Ok(BankAccessScope::for_bot(
                    bot.id.clone(),
                    binding.allow_global_read,
                    binding.project_id,
                )
                .with_requester(RequesterIdentity::User)
                .with_session_id(sid)
                .with_session_binding_enforced())
            }
        }
    }

    /// Verify that an enforced [`BankAccessScope`] still matches the authoritative SQLite session row.
    pub fn verify_session_binding(&self, scope: &BankAccessScope) -> Result<(), CoreError> {
        let sid = scope
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                CoreError::validation(
                    "session_id",
                    "session_id is required when session binding enforcement is enabled",
                )
            })?;
        let binding = ChatService::new(self.db).get_session_binding(sid)?;

        match binding.scope_kind {
            SessionScopeKind::Global => {
                if binding.project_id.is_some() || binding.bot_id.is_some() {
                    return Err(CoreError::validation(
                        "session",
                        "inconsistent persisted global session binding",
                    ));
                }
                if !matches!(scope.executor, ExecutionIdentity::AuraPrincipal)
                    || scope.active_project_id.is_some()
                    || scope.active_bot_ref.is_some()
                    || !scope.authorized_shared_bot_reads.is_empty()
                {
                    return Err(CoreError::validation(
                        "session",
                        "scope does not match persisted global session binding",
                    ));
                }
            }
            SessionScopeKind::Project => {
                let bound_proj = binding
                    .project_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::validation(
                            "session",
                            "project session binding is missing or orphaned",
                        )
                    })?;
                if binding.bot_id.is_some()
                    || !matches!(scope.executor, ExecutionIdentity::AuraPrincipal)
                    || scope.active_bot_ref.is_some()
                    || scope.active_project_id.as_deref().map(str::trim) != Some(bound_proj)
                    || !scope.authorized_shared_bot_reads.is_empty()
                    || scope.allow_global_write
                    || (!binding.allow_global_read && scope.allow_global_read)
                {
                    return Err(CoreError::validation(
                        "session",
                        "scope does not match persisted project session binding",
                    ));
                }
            }
            SessionScopeKind::Bot => {
                let bound_bot_id = binding
                    .bot_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::validation(
                            "session",
                            "bot session binding is missing or orphaned",
                        )
                    })?;
                let exec_matches = matches!(
                    &scope.executor,
                    ExecutionIdentity::Bot { bot_ref } if bot_ref.trim() == bound_bot_id
                );
                if !exec_matches
                    || scope.active_bot_ref.as_deref().map(str::trim) != Some(bound_bot_id)
                    || scope.active_project_id.as_deref().map(str::trim)
                        != binding.project_id.as_deref().map(str::trim)
                    || !scope.authorized_shared_bot_reads.is_empty()
                    || scope.allow_global_write
                    || scope.allow_project_write
                    || (!binding.allow_global_read && scope.allow_global_read)
                {
                    return Err(CoreError::validation(
                        "session",
                        "scope does not match persisted bot session binding",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Resolve and authorize an explicit `requested_bank` against `scope` and `mode`.
    pub fn resolve_and_authorize(
        &self,
        requested_bank: &str,
        scope: &BankAccessScope,
        mode: BankAccessMode,
    ) -> Result<ResolvedBank, CoreError> {
        if scope.enforce_session_binding {
            self.verify_session_binding(scope)?;
        }
        let bank = validate_bank_identifier(requested_bank)?;

        if bank == GLOBAL_BANK_ID {
            let permitted = match mode {
                BankAccessMode::Read => scope.allow_global_read,
                BankAccessMode::Write => scope.allow_global_write,
            };
            if !permitted {
                return Err(CoreError::validation(
                    "bank",
                    "access to global bank 'aura-main' is not authorized by session scope",
                ));
            }
            return Ok(ResolvedBank {
                bank_id: GLOBAL_BANK_ID.to_string(),
                owner: BankOwner::Global,
                category: BankCategory::Global,
            });
        }

        if let Some(proj_id) = bank.strip_prefix(PROJECT_BANK_PREFIX) {
            let clean_id = proj_id.trim().to_string();
            if clean_id.is_empty() {
                return Err(CoreError::validation(
                    "bank",
                    "project bank identifier must specify a project id",
                ));
            }
            // Verify project actually exists in SQLite
            ProjectsService::new(self.db).get(&clean_id)?;

            let same_project = scope.active_project_id.as_deref().map(str::trim)
                == Some(clean_id.as_str());
            let mode_allowed = match mode {
                BankAccessMode::Read => scope.allow_project_read,
                BankAccessMode::Write => scope.allow_project_write,
            };
            if !same_project || !mode_allowed {
                return Err(CoreError::validation(
                    "bank",
                    format!(
                        "access to project bank '{bank}' is not authorized for this session"
                    ),
                ));
            }
            return Ok(ResolvedBank {
                bank_id: bank,
                owner: BankOwner::Project(clean_id.clone()),
                category: BankCategory::Project(clean_id),
            });
        }

        // Specialized agent bank (`bot:<slug>` or persisted `agent_bots.hindsight_bank`)
        let bots = AgentOrchestratorService::new(self.db).list_bots()?;

        match &scope.executor {
            ExecutionIdentity::Bot { bot_ref } => {
                let clean_ref = bot_ref.trim();
                let active_bot = bots
                    .iter()
                    .find(|b| b.id == clean_ref || b.slug == clean_ref)
                    .ok_or_else(|| CoreError::not_found("agent_bot", clean_ref))?;

                if !active_bot.enabled {
                    return Err(CoreError::validation(
                        "bank",
                        format!("agent '{}' is disabled", active_bot.slug),
                    ));
                }

                let persisted_bank = active_bot
                    .hindsight_bank
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::validation(
                            "bank",
                            format!(
                                "agent '{}' has no persisted hindsight_bank configured",
                                active_bot.slug
                            ),
                        )
                    })?;

                validate_bot_bank_binding(active_bot, persisted_bank, &bots)?;

                if bank != persisted_bank {
                    return Err(CoreError::validation(
                        "bank",
                        format!(
                            "cross-agent or unauthorized bank access denied for agent '{}'",
                            active_bot.slug
                        ),
                    ));
                }

                Ok(ResolvedBank {
                    bank_id: persisted_bank.to_string(),
                    owner: BankOwner::Bot {
                        bot_id: active_bot.id.clone(),
                        slug: active_bot.slug.clone(),
                    },
                    category: BankCategory::Bot {
                        bot_id: active_bot.id.clone(),
                        slug: active_bot.slug.clone(),
                        bank_id: persisted_bank.to_string(),
                    },
                })
            }
            ExecutionIdentity::AuraPrincipal => {
                // Aura Principal NEVER gets unrestricted access or write access to specialized bot banks.
                if mode == BankAccessMode::Write {
                    return Err(CoreError::validation(
                        "bank",
                        format!("AuraPrincipal cannot write to specialized bank '{bank}'"),
                    ));
                }
                let explicitly_shared = scope
                    .authorized_shared_bot_reads
                    .iter()
                    .any(|allowed| allowed.trim() == bank);
                if !explicitly_shared {
                    return Err(CoreError::validation(
                        "bank",
                        format!(
                            "AuraPrincipal read access to specialized bank '{bank}' requires explicit sharing grant"
                        ),
                    ));
                }

                let owner_bot = bots
                    .iter()
                    .find(|b| {
                        b.enabled
                            && b.hindsight_bank.as_deref().map(str::trim) == Some(bank.as_str())
                    })
                    .ok_or_else(|| CoreError::not_found("agent_bot", &bank))?;

                validate_bot_bank_binding(owner_bot, &bank, &bots)?;

                Ok(ResolvedBank {
                    bank_id: bank.clone(),
                    owner: BankOwner::Bot {
                        bot_id: owner_bot.id.clone(),
                        slug: owner_bot.slug.clone(),
                    },
                    category: BankCategory::Bot {
                        bot_id: owner_bot.id.clone(),
                        slug: owner_bot.slug.clone(),
                        bank_id: bank,
                    },
                })
            }
        }
    }

    /// Resolve the primary bank implied by `scope` when a caller omits an explicit bank.
    pub fn default_bank_for_scope(
        &self,
        scope: &BankAccessScope,
        mode: BankAccessMode,
    ) -> Result<ResolvedBank, CoreError> {
        if let ExecutionIdentity::Bot { bot_ref } = &scope.executor {
            let clean_ref = bot_ref.trim();
            if !clean_ref.is_empty() {
                let bots = AgentOrchestratorService::new(self.db).list_bots()?;
                let bot = bots
                    .iter()
                    .find(|b| b.id == clean_ref || b.slug == clean_ref)
                    .ok_or_else(|| CoreError::not_found("agent_bot", clean_ref))?;
                let persisted = bot
                    .hindsight_bank
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        CoreError::validation(
                            "bank",
                            format!("agent '{}' has no hindsight_bank", bot.slug),
                        )
                    })?;
                return self.resolve_and_authorize(persisted, scope, mode);
            }
        }

        if let Some(proj_id) = scope
            .active_project_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return self.resolve_and_authorize(
                &format!("{PROJECT_BANK_PREFIX}{proj_id}"),
                scope,
                mode,
            );
        }

        self.resolve_and_authorize(GLOBAL_BANK_ID, scope, mode)
    }
}

fn validate_bot_bank_binding(
    active_bot: &auradesk_core::application::agents::AgentBotRecord,
    persisted_bank: &str,
    all_bots: &[auradesk_core::application::agents::AgentBotRecord],
) -> Result<(), CoreError> {
    validate_bank_identifier(persisted_bank)?;

    if persisted_bank == GLOBAL_BANK_ID || persisted_bank.starts_with(PROJECT_BANK_PREFIX) {
        return Err(CoreError::validation(
            "bank",
            format!(
                "agent '{}' has invalid reserved hindsight_bank association",
                active_bot.slug
            ),
        ));
    }

    if let Some(bot_suffix) = persisted_bank.strip_prefix(BOT_BANK_PREFIX) {
        if bot_suffix != active_bot.slug {
            return Err(CoreError::validation(
                "bank",
                format!(
                    "agent '{}' bank binding mismatch with another bot slug",
                    active_bot.slug
                ),
            ));
        }
    }

    let collision = all_bots.iter().any(|other| {
        other.id != active_bot.id
            && other.enabled
            && other.hindsight_bank.as_deref().map(str::trim) == Some(persisted_bank)
    });
    if collision {
        return Err(CoreError::conflict(
            "agent_bot",
            format!(
                "hindsight_bank for agent '{}' collides with another enabled agent",
                active_bot.slug
            ),
        ));
    }

    Ok(())
}

fn validate_bank_identifier(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::validation("bank", "bank identifier must not be empty"));
    }
    if trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(CoreError::validation(
            "bank",
            "bank identifier contains disallowed characters",
        ));
    }
    Ok(trimmed.to_string())
}
