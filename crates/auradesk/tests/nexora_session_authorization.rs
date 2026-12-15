//! Backend authorization & NEXORA isolation tests for Increment 4E-D:
//! Authoritative session binding across `ChatService`, `BankAuthorizer`,
//! `ipc::agents::build_agent_memory_scope`, and `NexoraMemoryAdapter`.

use std::sync::Arc;
use std::time::Duration;

use auradesk::ipc::agents::build_agent_memory_scope;
use auradesk::nexora::{
    BankAccessMode, BankAccessScope, BankAuthorizer, BankCategory, CircuitBreakerConfig,
    ExecutionIdentity, NexoraClient, NexoraClientConfig, NexoraMemoryAdapter, NexoraTimeouts,
};
use auradesk_core::application::agents::{AgentOrchestratorService, UpsertBotInput};
use auradesk_core::application::chat::{ChatService, DEFAULT_CHAT_SESSION};
use auradesk_core::application::projects::ProjectsService;
use auradesk_core::domain::memory_port::{MemoryPort, MemoryQuery};
use auradesk_core::domain::project::NewProject;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::CoreError;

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

fn create_bot(db: &Db, name: &str, bank: &str) -> (String, String) {
    let b = AgentOrchestratorService::new(db)
        .upsert_bot(UpsertBotInput {
            id: None,
            name: name.into(),
            role_kind: Some("custom_bot".into()),
            icon: None,
            description: None,
            system_prompt: Some("Specialized agent".into()),
            preferred_provider: None,
            preferred_model: None,
            hindsight_bank: Some(bank.into()),
            skill_ids: None,
            enabled: Some(true),
            pinned_in_chat: Some(false),
        })
        .unwrap();
    (b.id, b.slug)
}

fn dummy_client() -> Arc<NexoraClient> {
    Arc::new(
        NexoraClient::new(NexoraClientConfig {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            timeouts: NexoraTimeouts::default(),
            max_idempotent_retries: 0,
            retry_backoff: Duration::from_millis(5),
            circuit_breaker: CircuitBreakerConfig::default(),
        })
        .unwrap(),
    )
}

#[test]
fn global_project_and_bot_sessions_authorize_strictly_against_persisted_bindings() {
    let db = Db::open_in_memory().unwrap();
    let proj_a = create_project(&db, "Project A");
    let proj_b = create_project(&db, "Project B");
    let (bot_a_id, bot_a_slug) = create_bot(&db, "Financeiro", "bot:financeiro");
    let (bot_b_id, bot_b_slug) = create_bot(&db, "Juridico", "bot:juridico");

    let chat = ChatService::new(&db);
    let sess_global = chat.create_session(Some("Global"), None, None).unwrap();
    let sess_proj_a = chat
        .create_project_session(Some("Proj A"), &proj_a, false, None, None)
        .unwrap();
    let sess_proj_shared = chat
        .create_project_session(Some("Proj Shared"), &proj_a, true, None, None)
        .unwrap();
    let sess_bot_a = chat
        .create_bot_session(Some("Bot A"), &bot_a_slug, false, None, None, None)
        .unwrap();
    let sess_bot_shared = chat
        .create_bot_session(
            Some("Bot Shared"),
            &bot_a_id,
            true,
            Some(&proj_a),
            None,
            None,
        )
        .unwrap();

    let auth = BankAuthorizer::new(&db);

    // 1. Global session + legacy default session -> aura-main only
    for sid in [sess_global.id.as_str(), DEFAULT_CHAT_SESSION] {
        let sc = build_agent_memory_scope(&db, Some(sid), None, None).unwrap();
        assert!(sc.enforce_session_binding);
        assert_eq!(
            auth.resolve_and_authorize("aura-main", &sc, BankAccessMode::Write)
                .unwrap()
                .bank_id,
            "aura-main"
        );
        assert!(matches!(
            auth.resolve_and_authorize(&format!("project:{proj_a}"), &sc, BankAccessMode::Read),
            Err(CoreError::Validation { .. })
        ));
        assert!(matches!(
            auth.resolve_and_authorize("bot:financeiro", &sc, BankAccessMode::Read),
            Err(CoreError::Validation { .. })
        ));
    }

    // 2. Project session (strict) -> project:A only; aura-main denied unless allow_global_read=true
    let sc_pa = build_agent_memory_scope(&db, Some(&sess_proj_a.id), Some(&proj_a), None).unwrap();
    assert_eq!(
        auth.resolve_and_authorize(&format!("project:{proj_a}"), &sc_pa, BankAccessMode::Write)
            .unwrap()
            .category,
        BankCategory::Project(proj_a.clone())
    );
    assert!(matches!(
        auth.resolve_and_authorize("aura-main", &sc_pa, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        auth.resolve_and_authorize(&format!("project:{proj_b}"), &sc_pa, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));

    // Explicit allow_global_read=true allows reading aura-main ONLY (never write)
    let sc_pshared = build_agent_memory_scope(&db, Some(&sess_proj_shared.id), None, None).unwrap();
    assert_eq!(
        auth.resolve_and_authorize("aura-main", &sc_pshared, BankAccessMode::Read)
            .unwrap()
            .bank_id,
        "aura-main"
    );
    assert!(matches!(
        auth.resolve_and_authorize("aura-main", &sc_pshared, BankAccessMode::Write),
        Err(CoreError::Validation { .. })
    ));

    // 3. Bot session -> own bank only; cross-agent and AuraPrincipal unrestricted access blocked
    let sc_ba =
        build_agent_memory_scope(&db, Some(&sess_bot_a.id), None, Some(&bot_a_slug)).unwrap();
    assert_eq!(
        sc_ba.executor,
        ExecutionIdentity::Bot {
            bot_ref: bot_a_id.clone()
        }
    );
    assert_eq!(
        auth.resolve_and_authorize("bot:financeiro", &sc_ba, BankAccessMode::Write)
            .unwrap()
            .bank_id,
        "bot:financeiro"
    );
    assert!(matches!(
        auth.resolve_and_authorize("bot:juridico", &sc_ba, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        auth.resolve_and_authorize("aura-main", &sc_ba, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        auth.resolve_and_authorize(&format!("project:{proj_a}"), &sc_ba, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));

    // Bot session with explicit sharing can read aura-main + proj_a, never write or cross-read bot B
    let sc_bs =
        build_agent_memory_scope(&db, Some(&sess_bot_shared.id), Some(&proj_a), Some(&bot_a_id))
            .unwrap();
    assert_eq!(
        auth.resolve_and_authorize("aura-main", &sc_bs, BankAccessMode::Read)
            .unwrap()
            .bank_id,
        "aura-main"
    );
    assert_eq!(
        auth.resolve_and_authorize(&format!("project:{proj_a}"), &sc_bs, BankAccessMode::Read)
            .unwrap()
            .bank_id,
        format!("project:{proj_a}")
    );
    assert!(matches!(
        auth.resolve_and_authorize(&format!("project:{proj_a}"), &sc_bs, BankAccessMode::Write),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        auth.resolve_and_authorize(&format!("bot:{bot_b_slug}"), &sc_bs, BankAccessMode::Read),
        Err(CoreError::Validation { .. })
    ));
    let _ = bot_b_id;
}

#[test]
fn rejects_context_switching_missing_session_and_tampered_scopes() {
    let db = Arc::new(Db::open_in_memory().unwrap());
    let proj_a = create_project(&db, "Proj Alpha");
    let proj_b = create_project(&db, "Proj Beta");
    let (_, bot_a_slug) = create_bot(&db, "Bot One", "bot:bot-one");
    let (_, bot_b_slug) = create_bot(&db, "Bot Two", "bot:bot-two");

    let chat = ChatService::new(&db);
    let sess_global = chat.create_session(Some("G"), None, None).unwrap();
    let sess_proj_a = chat
        .create_project_session(Some("PA"), &proj_a, false, None, None)
        .unwrap();
    let sess_bot_a = chat
        .create_bot_session(Some("BA"), &bot_a_slug, false, None, None, None)
        .unwrap();

    // Missing / blank session_id
    assert!(matches!(
        build_agent_memory_scope(&db, None, None, None),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        build_agent_memory_scope(&db, Some("  "), Some(&proj_a), None),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        build_agent_memory_scope(&db, Some("sess-unknown"), None, None),
        Err(CoreError::NotFound { .. })
    ));

    // Trying to switch context of an existing global session -> Validation error
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_global.id), Some(&proj_a), None),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_global.id), None, Some(&bot_a_slug)),
        Err(CoreError::Validation { .. })
    ));

    // Trying to switch project of an existing project session -> Validation error
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_proj_a.id), Some(&proj_b), None),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_proj_a.id), None, Some(&bot_a_slug)),
        Err(CoreError::Validation { .. })
    ));

    // Trying to switch agent or add unshared project on a bot session -> Validation error
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_bot_a.id), None, Some(&bot_b_slug)),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_bot_a.id), Some(&proj_a), Some(&bot_a_slug)),
        Err(CoreError::Validation { .. })
    ));

    // Tampered BankAccessScope with enforce_session_binding=true MUST be rejected by BankAuthorizer & Adapter
    let mut forged = BankAccessScope::for_project(&proj_b, true)
        .with_session_id(&sess_proj_a.id)
        .with_session_binding_enforced();
    let err = BankAuthorizer::new(&db)
        .resolve_and_authorize(&format!("project:{proj_b}"), &forged, BankAccessMode::Read)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }));

    // Tampered AuraPrincipal trying unrestricted bot read on global session MUST fail
    forged = BankAccessScope::global_only()
        .with_session_id(&sess_global.id)
        .with_shared_bot_read("bot:bot-one")
        .with_session_binding_enforced();
    let adapter = NexoraMemoryAdapter::new(Arc::clone(&db), dummy_client(), forged);
    let adapter_err = adapter
        .recall(&MemoryQuery {
            query: "secret".into(),
            limit: 5,
            bank: Some("bot:bot-one".into()),
        })
        .unwrap_err();
    assert!(matches!(adapter_err, CoreError::Validation { .. }));
}

#[test]
fn deleted_bound_project_or_bot_fails_closed_never_escalating_to_global() {
    let db = Db::open_in_memory().unwrap();
    let proj = create_project(&db, "Temporary");
    let (bot_id, _) = create_bot(&db, "Ephemeral", "bot:ephemeral");
    let chat = ChatService::new(&db);

    let sess_p = chat
        .create_project_session(Some("OrphanProj"), &proj, false, None, None)
        .unwrap();
    let sess_b = chat
        .create_bot_session(Some("OrphanBot"), &bot_id, false, None, None, None)
        .unwrap();

    // Deleting project or bot sets FK column to NULL via ON DELETE SET NULL while scope_kind stays 'project'/'bot'
    {
        let conn = db.writer();
        conn.execute(&format!("DELETE FROM projects WHERE id = '{proj}'"), ())
            .unwrap();
    }
    AgentOrchestratorService::new(&db).delete_bot(&bot_id).unwrap();

    // Both orphaned sessions MUST fail closed (never silently fall back to global)
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_p.id), None, None),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        build_agent_memory_scope(&db, Some(&sess_b.id), None, None),
        Err(CoreError::Validation { .. })
    ));
}

#[test]
fn legacy_hermes_chat_guard_allows_global_and_blocks_bound_sessions() {
    let db = Db::open_in_memory().unwrap();
    let proj = create_project(&db, "Guarded Proj");
    let (_, bot_slug) = create_bot(&db, "Guarded Bot", "bot:guarded-bot");
    let chat = ChatService::new(&db);

    let g_sess = chat.create_session(Some("Global"), None, None).unwrap();
    let p_sess = chat
        .create_project_session(Some("Project"), &proj, false, None, None)
        .unwrap();
    let b_sess = chat
        .create_bot_session(Some("Bot"), &bot_slug, false, None, None, None)
        .unwrap();

    // Default & global sessions remain allowed for legacy flow
    assert!(auradesk::ai::ensure_legacy_chat_session_allowed(&db, DEFAULT_CHAT_SESSION).is_ok());
    assert!(auradesk::ai::ensure_legacy_chat_session_allowed(&db, &g_sess.id).is_ok());

    // Project and bot sessions CANNOT bypass NEXORA authorization through legacy hermes_chat_send
    assert!(matches!(
        auradesk::ai::ensure_legacy_chat_session_allowed(&db, &p_sess.id),
        Err(CoreError::Validation { .. })
    ));
    assert!(matches!(
        auradesk::ai::ensure_legacy_chat_session_allowed(&db, &b_sess.id),
        Err(CoreError::Validation { .. })
    ));
}
