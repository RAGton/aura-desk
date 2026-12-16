//! Integration tests for ADR-0019 idempotent legacy provider migration.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use auradesk_core::application::provider_migration::migrate_legacy_provider_settings;
use auradesk_core::application::providers::{CredentialInput, ProviderInput, ProviderRegistry};
use auradesk_core::application::settings::SettingsService;
use auradesk_core::domain::settings_key::SettingsKey;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::secret_store::SecretStore;
use serde_json::json;
use uuid::Uuid;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("auradesk-mig-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct ScopedEnv {
    _guard: MutexGuard<'static, ()>,
    old_xdg: Option<String>,
    old_path: Option<String>,
}

impl ScopedEnv {
    fn isolated(xdg_data_home: &std::path::Path, path_override: Option<&str>) -> Self {
        let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old_xdg = std::env::var("XDG_DATA_HOME").ok();
        let old_path = std::env::var("PATH").ok();
        unsafe {
            std::env::set_var("XDG_DATA_HOME", xdg_data_home);
            if let Some(p) = path_override {
                std::env::set_var("PATH", p);
            }
        }
        Self {
            _guard: guard,
            old_xdg,
            old_path,
        }
    }
}

impl Drop for ScopedEnv {
    fn drop(&mut self) {
        unsafe {
            match &self.old_xdg {
                Some(v) => std::env::set_var("XDG_DATA_HOME", v),
                None => std::env::remove_var("XDG_DATA_HOME"),
            }
            match &self.old_path {
                Some(v) => std::env::set_var("PATH", v),
                None => std::env::remove_var("PATH"),
            }
        }
    }
}

#[test]
fn migrates_complete_legacy_config_clears_plaintext_key_and_is_idempotent() {
    let dir = TempDir::new().unwrap();
    let _env = ScopedEnv::isolated(dir.path(), Some(""));
    let db = Db::open(dir.path()).unwrap();
    let secret_store = SecretStore::new("com.ragton.auradesk.test.mig1");
    let secret_val = "sk-legacy-secret-99999";

    let settings = SettingsService::new(&db);
    settings.set(SettingsKey::AiProvider, json!("openai")).unwrap();
    settings
        .set(SettingsKey::AiBaseUrl, json!("https://custom-oa.local/v1"))
        .unwrap();
    settings.set(SettingsKey::AiModel, json!("gpt-4o-mini")).unwrap();
    settings.set(SettingsKey::AiApiKey, json!(secret_val)).unwrap();

    let report = migrate_legacy_provider_settings(&db, &secret_store).unwrap();
    assert!(report.migrated);
    assert_eq!(report.provider_kind.as_deref(), Some("openai"));
    assert!(report.credential_migrated);
    assert!(report.legacy_api_key_cleared);

    // Report must never contain the secret.
    let report_json = serde_json::to_string(&report).unwrap();
    assert!(!report_json.contains(secret_val));

    // Plain-text SQLite ai.api_key was cleared after SecretStore verification.
    assert_eq!(
        settings.get(SettingsKey::AiApiKey).unwrap(),
        Some(json!(""))
    );

    // Idempotent repeat does nothing and does not duplicate providers.
    let second = migrate_legacy_provider_settings(&db, &secret_store).unwrap();
    assert!(!second.migrated);
    assert_eq!(
        second.skipped_reason.as_deref(),
        Some("providers_already_registered")
    );
    drop(db);

    // Reopen DB (simulating restart) and verify persistence.
    let db_reopened = Db::open(dir.path()).unwrap();
    let reg = ProviderRegistry::new(&db_reopened, &secret_store);
    let providers = reg.list().unwrap();
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].kind, "openai");
    assert_eq!(providers[0].default_model.as_deref(), Some("gpt-4o-mini"));
    assert_eq!(
        providers[0].base_url.as_deref(),
        Some("https://custom-oa.local/v1")
    );
    assert_eq!(reg.active_provider_id(), Some(providers[0].id.clone()));
    assert_eq!(providers[0].credentials.len(), 1);
    let stored_secret = secret_store
        .get_secret(&format!("ai:credential:{}", providers[0].credentials[0].id))
        .unwrap();
    assert_eq!(stored_secret.as_deref(), Some(secret_val));
}

#[test]
fn migrates_partial_ollama_and_legacy_minimax_secret_without_losing_compat() {
    // Case A: partial Ollama without API key
    let dir_a = TempDir::new().unwrap();
    let _env_a = ScopedEnv::isolated(dir_a.path(), Some(""));
    let db_a = Db::open(dir_a.path()).unwrap();
    let ss_a = SecretStore::new("com.ragton.auradesk.test.mig_ollama");
    SettingsService::new(&db_a)
        .set(SettingsKey::AiProvider, json!("ollama"))
        .unwrap();

    let rep_a = migrate_legacy_provider_settings(&db_a, &ss_a).unwrap();
    assert!(rep_a.migrated);
    assert_eq!(rep_a.provider_kind.as_deref(), Some("ollama"));
    assert!(!rep_a.credential_migrated);
    assert!(!rep_a.legacy_api_key_cleared);
    drop(_env_a);

    // Case B: legacy ai.minimax.api_key in SecretStore with ai.provider = "auto"
    let dir_b = TempDir::new().unwrap();
    let _env_b = ScopedEnv::isolated(dir_b.path(), Some(""));
    let db_b = Db::open(dir_b.path()).unwrap();
    let ss_b = SecretStore::new("com.ragton.auradesk.test.mig_mm");
    ss_b.set_secret("ai.minimax.api_key", "mm-legacy-secret")
        .unwrap();

    let rep_b = migrate_legacy_provider_settings(&db_b, &ss_b).unwrap();
    assert!(rep_b.migrated);
    assert_eq!(rep_b.provider_kind.as_deref(), Some("minimax"));
    assert!(rep_b.credential_migrated);
    // Compatibility key ai.minimax.api_key remains preserved.
    assert_eq!(
        ss_b.get_secret("ai.minimax.api_key").unwrap().as_deref(),
        Some("mm-legacy-secret")
    );
}

#[test]
fn does_not_overwrite_existing_provider_or_credential() {
    let dir = TempDir::new().unwrap();
    let _env = ScopedEnv::isolated(dir.path(), Some(""));
    let db = Db::open(dir.path()).unwrap();
    let ss = SecretStore::new("com.ragton.auradesk.test.mig_existing");

    let reg = ProviderRegistry::new(&db, &ss);
    let existing = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "My OpenRouter".to_string(),
            kind: "openrouter".to_string(),
            base_url: None,
            default_model: Some("openai/gpt-4o-mini".to_string()),
            models: vec!["openai/gpt-4o-mini".to_string()],
            priority: Some(10),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    reg.add_credential(CredentialInput {
        id: None,
        provider_id: existing.id.clone(),
        label: "primary".to_string(),
        secret: "or-existing-secret".to_string(),
        priority: Some(10),
        enabled: Some(true),
    })
    .unwrap();

    let settings = SettingsService::new(&db);
    settings.set(SettingsKey::AiProvider, json!("openai")).unwrap();
    settings.set(SettingsKey::AiApiKey, json!("sk-should-not-overwrite")).unwrap();

    let report = migrate_legacy_provider_settings(&db, &ss).unwrap();
    assert!(!report.migrated);
    assert_eq!(
        report.skipped_reason.as_deref(),
        Some("providers_already_registered")
    );
    assert_eq!(reg.list().unwrap().len(), 1);
    assert_eq!(reg.list().unwrap()[0].kind, "openrouter");
}

#[test]
fn rolls_back_and_preserves_legacy_key_when_secret_store_fails() {
    let dir = TempDir::new().unwrap();
    let db = Db::open(dir.path()).unwrap();
    let settings = SettingsService::new(&db);
    settings.set(SettingsKey::AiProvider, json!("openai")).unwrap();
    settings.set(SettingsKey::AiModel, json!("gpt-4o-mini")).unwrap();
    settings.set(SettingsKey::AiApiKey, json!("sk-must-not-be-lost")).unwrap();

    // Force SecretStore fallback to fail by pointing XDG_DATA_HOME to a regular file and clearing PATH.
    let blocking_file = dir.path().join("not-a-directory");
    std::fs::write(&blocking_file, b"file").unwrap();
    let _env = ScopedEnv::isolated(&blocking_file, Some(""));
    let ss = SecretStore::new("com.ragton.auradesk.test.mig_fail");

    let err = migrate_legacy_provider_settings(&db, &ss).unwrap_err();
    assert!(!err.to_string().contains("sk-must-not-be-lost"));

    // Provider creation rolled back and legacy key preserved untouched.
    assert!(ProviderRegistry::new(&db, &ss).list().unwrap().is_empty());
    assert_eq!(
        settings.get(SettingsKey::AiApiKey).unwrap(),
        Some(json!("sk-must-not-be-lost"))
    );
}

#[test]
fn skips_without_overwriting_when_existing_provider_differs_from_legacy_target() {
    let dir = TempDir::new().unwrap();
    let _env = ScopedEnv::isolated(dir.path(), Some(""));
    let db = Db::open(dir.path()).unwrap();
    let ss = SecretStore::new("com.ragton.auradesk.test.mig_diff");

    let reg = ProviderRegistry::new(&db, &ss);
    let existing = reg
        .upsert_provider(ProviderInput {
            id: None,
            name: "Existing Ollama".to_string(),
            kind: "ollama".to_string(),
            base_url: None,
            default_model: Some("llama3.2".to_string()),
            models: vec!["llama3.2".to_string()],
            priority: Some(10),
            enabled: Some(true),
            supports_tools: Some(true),
            supports_vision: Some(false),
        })
        .unwrap();
    reg.set_active_provider(Some(&existing.id)).unwrap();

    // Legacy points to a completely different provider (openai + key)
    let settings = SettingsService::new(&db);
    settings.set(SettingsKey::AiProvider, json!("openai")).unwrap();
    settings.set(SettingsKey::AiModel, json!("gpt-4o-mini")).unwrap();
    settings
        .set(SettingsKey::AiApiKey, json!("sk-legacy-other-provider"))
        .unwrap();

    let report = migrate_legacy_provider_settings(&db, &ss).unwrap();
    assert!(!report.migrated);
    assert_eq!(
        report.skipped_reason.as_deref(),
        Some("providers_already_registered")
    );
    assert_eq!(reg.list().unwrap().len(), 1);
    assert_eq!(reg.active_provider_id(), Some(existing.id));
    // Legacy key is NOT silently erased when migration is skipped.
    assert_eq!(
        settings.get(SettingsKey::AiApiKey).unwrap(),
        Some(json!("sk-legacy-other-provider"))
    );
}

#[test]
fn recovers_and_completes_cleanly_after_prior_secret_store_failure() {
    let dir = TempDir::new().unwrap();
    let db = Db::open(dir.path()).unwrap();
    let settings = SettingsService::new(&db);
    settings.set(SettingsKey::AiProvider, json!("openai")).unwrap();
    settings.set(SettingsKey::AiModel, json!("gpt-4o-mini")).unwrap();
    settings
        .set(SettingsKey::AiApiKey, json!("sk-resume-after-failure"))
        .unwrap();

    // Step 1: fail due to unusable XDG_DATA_HOME
    let blocking_file = dir.path().join("blocking-file");
    std::fs::write(&blocking_file, b"file").unwrap();
    {
        let _bad_env = ScopedEnv::isolated(&blocking_file, Some(""));
        let ss = SecretStore::new("com.ragton.auradesk.test.mig_resume");
        assert!(migrate_legacy_provider_settings(&db, &ss).is_err());
        assert!(ProviderRegistry::new(&db, &ss).list().unwrap().is_empty());
        assert_eq!(
            settings.get(SettingsKey::AiApiKey).unwrap(),
            Some(json!("sk-resume-after-failure"))
        );
    }

    // Step 2: retry with valid XDG_DATA_HOME -> succeeds cleanly without duplicates
    let valid_xdg = dir.path().join("xdg-ok");
    std::fs::create_dir_all(&valid_xdg).unwrap();
    let _good_env = ScopedEnv::isolated(&valid_xdg, Some(""));
    let ss = SecretStore::new("com.ragton.auradesk.test.mig_resume");

    let second = migrate_legacy_provider_settings(&db, &ss).unwrap();
    assert!(second.migrated);
    assert!(second.credential_migrated);
    assert!(second.legacy_api_key_cleared);
    assert_eq!(
        settings.get(SettingsKey::AiApiKey).unwrap(),
        Some(json!(""))
    );

    let providers = ProviderRegistry::new(&db, &ss).list().unwrap();
    assert_eq!(providers.len(), 1);
    assert_eq!(providers[0].credentials.len(), 1);

    // Step 3: third run is idempotent
    let third = migrate_legacy_provider_settings(&db, &ss).unwrap();
    assert!(!third.migrated);
    assert_eq!(
        third.skipped_reason.as_deref(),
        Some("providers_already_registered")
    );
}
