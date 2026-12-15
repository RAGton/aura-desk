//! Integration tests for Increment 4E-D persistent session bindings (`V022__chat_session_bindings.sql`).
//!
//! Covers global/project/bot session creation, canonical `agent_bots.id` binding,
//! SQLite immutability triggers, pre-V022 legacy session compatibility, and error handling.

use auradesk_core::application::agents::{AgentOrchestratorService, UpsertBotInput};
use auradesk_core::application::chat::{ChatService, DEFAULT_CHAT_SESSION};
use auradesk_core::application::projects::ProjectsService;
use auradesk_core::domain::ai::{SessionBinding, SessionScopeKind};
use auradesk_core::domain::project::NewProject;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::migrate;
use auradesk_core::CoreError;
use rusqlite::{params, Connection};

fn create_project(db: &Db, name: &str) -> String {
    ProjectsService::new(db)
        .create(NewProject {
            name: name.into(),
            description: None,
            color: None,
            parent_id: None,
            start_date: None,
            target_date: None,
        })
        .unwrap()
        .id
}

#[test]
fn creates_and_retrieves_global_project_and_bot_sessions_with_canonical_ids() {
    let db = Db::open_in_memory().unwrap();
    let proj = create_project(&db, "Core Project");
    let bot = AgentOrchestratorService::new(&db)
        .upsert_bot(UpsertBotInput {
            id: None,
            name: "Financeiro Pro".into(),
            role_kind: Some("custom_bot".into()),
            icon: None,
            description: None,
            system_prompt: Some("Financial analyst".into()),
            preferred_provider: None,
            preferred_model: None,
            hindsight_bank: Some("bot:financeiro-pro".into()),
            skill_ids: None,
            enabled: Some(true),
            pinned_in_chat: Some(false),
        })
        .unwrap();

    let chat = ChatService::new(&db);

    // 1. Global session
    let g_sess = chat.create_session(Some("Global"), None, None).unwrap();
    assert_eq!(g_sess.scope_kind, SessionScopeKind::Global);
    assert_eq!(g_sess.project_id, None);
    assert_eq!(g_sess.bot_id, None);
    assert!(!g_sess.allow_global_read);
    assert_eq!(
        chat.get_session_binding(&g_sess.id).unwrap(),
        SessionBinding::global()
    );

    // 2. Project session
    let p_sess = chat
        .create_project_session(Some("Proj"), &proj, false, None, None)
        .unwrap();
    assert_eq!(p_sess.scope_kind, SessionScopeKind::Project);
    assert_eq!(p_sess.project_id.as_deref(), Some(proj.as_str()));
    assert_eq!(p_sess.bot_id, None);
    assert!(!p_sess.allow_global_read);
    assert_eq!(
        chat.get_session_binding(&p_sess.id).unwrap(),
        SessionBinding::project(&proj, false)
    );

    // 3. Bot session opened by slug MUST persist canonical `agent_bots.id`
    let b_sess = chat
        .create_bot_session(Some("Bot"), &bot.slug, true, Some(&proj), None, None)
        .unwrap();
    assert_eq!(b_sess.scope_kind, SessionScopeKind::Bot);
    assert_eq!(b_sess.bot_id.as_deref(), Some(bot.id.as_str()));
    assert_eq!(b_sess.project_id.as_deref(), Some(proj.as_str()));
    assert!(b_sess.allow_global_read);

    // Verify list_sessions and get_session preserve bindings
    let listed = chat.list_sessions(None, None, None, None).unwrap();
    let found = listed.into_iter().find(|s| s.id == b_sess.id).unwrap();
    assert_eq!(found.bot_id.as_deref(), Some(bot.id.as_str()));
    assert_eq!(found.scope_kind, SessionScopeKind::Bot);

    // update_session preserves binding immutably
    let updated = chat
        .update_session(&p_sess.id, Some("Renamed Proj"), Some(4096), None, None)
        .unwrap();
    assert_eq!(updated.scope_kind, SessionScopeKind::Project);
    assert_eq!(updated.project_id.as_deref(), Some(proj.as_str()));
}

#[test]
fn rejects_missing_nonexistent_disabled_and_inconsistent_session_bindings() {
    let db = Db::open_in_memory().unwrap();
    let proj = create_project(&db, "Valid Proj");
    let chat = ChatService::new(&db);

    // Nonexistent session
    assert!(matches!(
        chat.get_session_binding("sess-does-not-exist"),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        chat.get_session_binding("   "),
        Err(CoreError::Validation { .. })
    ));

    // Nonexistent project
    assert!(matches!(
        chat.create_project_session(Some("Bad"), "proj-missing", false, None, None),
        Err(CoreError::NotFound { .. })
    ));

    // Nonexistent bot
    assert!(matches!(
        chat.create_bot_session(Some("Bad"), "bot-missing", false, None, None, None),
        Err(CoreError::NotFound { .. })
    ));

    // Disabled bot rejected
    let disabled = AgentOrchestratorService::new(&db)
        .upsert_bot(UpsertBotInput {
            id: None,
            name: "Disabled Bot".into(),
            role_kind: None,
            icon: None,
            description: None,
            system_prompt: None,
            preferred_provider: None,
            preferred_model: None,
            hindsight_bank: Some("bot:disabled-bot".into()),
            skill_ids: None,
            enabled: Some(false),
            pinned_in_chat: Some(false),
        })
        .unwrap();
    assert!(matches!(
        chat.create_bot_session(Some("Disabled"), &disabled.id, false, None, None, None),
        Err(CoreError::Validation { .. })
    ));

    // Global with project_id rejected
    assert!(matches!(
        chat.create_session_with_binding(
            Some("BadGlobal"),
            None,
            None,
            SessionBinding {
                scope_kind: SessionScopeKind::Global,
                project_id: Some(proj.clone()),
                bot_id: None,
                allow_global_read: false,
            },
        ),
        Err(CoreError::Validation { .. })
    ));

    // Project with bot_id rejected
    assert!(matches!(
        chat.create_session_with_binding(
            Some("BadProj"),
            None,
            None,
            SessionBinding {
                scope_kind: SessionScopeKind::Project,
                project_id: Some(proj),
                bot_id: Some("bot-aura-professora".into()),
                allow_global_read: false,
            },
        ),
        Err(CoreError::Validation { .. })
    ));
}

#[test]
fn sqlite_triggers_enforce_binding_immutability_and_consistency() {
    let db = Db::open_in_memory().unwrap();
    let proj_a = create_project(&db, "Alpha");
    let proj_b = create_project(&db, "Beta");
    let chat = ChatService::new(&db);

    let p_sess = chat
        .create_project_session(Some("Immutable"), &proj_a, false, None, None)
        .unwrap();
    let b_sess = chat
        .create_bot_session(Some("ImmutableBot"), "aura-professora", false, None, None, None)
        .unwrap();

    let conn = db.writer();
    // Changing project_id via SQL MUST fail
    assert!(conn
        .execute(
            "UPDATE chat_sessions SET project_id = ?1 WHERE id = ?2",
            params![proj_b, p_sess.id],
        )
        .is_err());

    // Changing scope_kind via SQL MUST fail
    assert!(conn
        .execute(
            "UPDATE chat_sessions SET scope_kind = 'global' WHERE id = ?1",
            params![p_sess.id],
        )
        .is_err());

    // Changing bot_id via SQL MUST fail
    assert!(conn
        .execute(
            "UPDATE chat_sessions SET bot_id = 'bot-rust-architect' WHERE id = ?1",
            params![b_sess.id],
        )
        .is_err());

    // Inserting inconsistent global + project_id MUST fail
    assert!(conn
        .execute(
            "INSERT INTO chat_sessions (
                id, title, status, semantic_summary, context_state, compression_state,
                compression_count, estimated_tokens, token_budget, associated_memories_json,
                tools_used_json, scope_kind, project_id, bot_id, allow_global_read,
                created_at, updated_at, last_activity_at
             ) VALUES ('bad-row', 'bad', 'active', '', 'healthy', 'none', 0, 0, 8192, '[]', '[]', 'global', ?1, NULL, 0, datetime('now'), datetime('now'), datetime('now'))",
            params![proj_a],
        )
        .is_err());
}

#[test]
fn legacy_pre_v022_sessions_migrate_intact_as_global_without_auto_inference() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();

    // Manually apply V001..V021 (before V022) using embedded SQL from existing schema files
    let v001 = include_str!("../migrations/V001__init.sql");
    let v010 = include_str!("../migrations/V010__ai_providers_and_chat.sql");
    let v013 = include_str!("../migrations/V013__sessions_context_agents.sql");
    let v014 = include_str!("../migrations/V014__agents_skills_mcp_bots.sql");
    let v020 = include_str!("../migrations/V020__chat_reasoning_content.sql");
    let v021 = include_str!("../migrations/V021__nexora_retain_outbox.sql");

    conn.execute_batch(
        "CREATE TABLE _migrations (name TEXT PRIMARY KEY, applied_at TEXT NOT NULL DEFAULT (datetime('now')));",
    )
    .unwrap();
    for (name, sql) in [
        ("V001__init", v001),
        ("V002__github_issues", include_str!("../migrations/V002__github_issues.sql")),
        ("V003__block_screen_setting", include_str!("../migrations/V003__block_screen_setting.sql")),
        ("V004__desktop_settings", include_str!("../migrations/V004__desktop_settings.sql")),
        ("V005__release_0_2_0", include_str!("../migrations/V005__release_0_2_0.sql")),
        ("V006__release_0_2_1", include_str!("../migrations/V006__release_0_2_1.sql")),
        ("V007__auto_update_settings", include_str!("../migrations/V007__auto_update_settings.sql")),
        ("V008__release_0_2_2", include_str!("../migrations/V008__release_0_2_2.sql")),
        ("V009__idle_detection_settings", include_str!("../migrations/V009__idle_detection_settings.sql")),
        ("V010__ai_providers_and_chat", v010),
        ("V011__raglight_settings", include_str!("../migrations/V011__raglight_settings.sql")),
        ("V012__hindsight_settings", include_str!("../migrations/V012__hindsight_settings.sql")),
        ("V013__sessions_context_agents", v013),
        ("V014__agents_skills_mcp_bots", v014),
        ("V015__hindsight_graph_settings", include_str!("../migrations/V015__hindsight_graph_settings.sql")),
        ("V016__private_plugins", include_str!("../migrations/V016__private_plugins.sql")),
        ("V017__agent_events", include_str!("../migrations/V017__agent_events.sql")),
        ("V018__agent_run_status", include_str!("../migrations/V018__agent_run_status.sql")),
        ("V019__ai_providers_and_credentials", include_str!("../migrations/V019__ai_providers_and_credentials.sql")),
        ("V020__chat_reasoning_content", v020),
        ("V021__nexora_retain_outbox", v021),
    ] {
        conn.execute_batch(sql).unwrap();
        conn.execute("INSERT INTO _migrations (name) VALUES (?1)", [name])
            .unwrap();
    }

    // Seed legacy project + legacy session mentioning project/bot in title (must NOT auto-bind)
    conn.execute(
        "INSERT INTO projects (id, name) VALUES ('proj-legacy', 'Legacy Project')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO chat_sessions (id, title, created_at, updated_at, last_activity_at)
         VALUES ('sess-legacy-1', 'Financeiro Legacy Project', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')",
        [],
    )
    .unwrap();

    // Run full migrate::run_all -> applies V022 idempotently
    migrate::run_all(&mut conn).unwrap();

    for sid in [DEFAULT_CHAT_SESSION, "sess-legacy-1"] {
        let (kind, pid, bid, allow_g): (String, Option<String>, Option<String>, i64) = conn
            .query_row(
                "SELECT scope_kind, project_id, bot_id, allow_global_read FROM chat_sessions WHERE id = ?1",
                [sid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(kind, "global");
        assert_eq!(pid, None);
        assert_eq!(bid, None);
        assert_eq!(allow_g, 0);
    }
}
