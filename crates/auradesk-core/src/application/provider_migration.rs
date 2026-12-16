//! Idempotent migration of legacy `settings.ai.*` and `ai.minimax.api_key`
//! into the canonical `ProviderRegistry` (`ai_providers`) and `SecretStore`.
//!
//! Never overwrites existing registered providers or credentials, never logs
//! secrets, and only clears plain-text `settings.ai.api_key` after verifying
//! the secret is safely stored in `SecretStore`.

use serde::{Deserialize, Serialize};

use crate::application::providers::{CredentialInput, ProviderInput, ProviderRegistry};
use crate::application::settings::SettingsService;
use crate::domain::ai::AiProviderKind;
use crate::domain::settings_key::SettingsKey;
use crate::infrastructure::db::Db;
use crate::infrastructure::secret_store::SecretStore;
use crate::CoreError;

const LEGACY_MINIMAX_SECRET_KEY: &str = "ai.minimax.api_key";

/// Outcome of running [`migrate_legacy_provider_settings`].
///
/// Never contains any credential or API key material.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyProviderMigrationReport {
    /// Whether a legacy provider configuration was migrated in this run.
    pub migrated: bool,
    /// Reason migration was skipped when `migrated` is `false`.
    pub skipped_reason: Option<String>,
    /// Canonical `ProviderRegistry` ID created by the migration.
    pub provider_id: Option<String>,
    /// Canonical provider kind (`openai`, `minimax`, `ollama`, etc.).
    pub provider_kind: Option<String>,
    /// Whether a credential was persisted and verified in `SecretStore`.
    pub credential_migrated: bool,
    /// Whether plain-text `settings.ai.api_key` was cleared after verification.
    pub legacy_api_key_cleared: bool,
}

/// Migrate legacy `settings.ai.*` (and `ai.minimax.api_key` when applicable) into
/// `ProviderRegistry` if no providers are registered yet.
pub fn migrate_legacy_provider_settings(
    db: &Db,
    secret_store: &SecretStore,
) -> Result<LegacyProviderMigrationReport, CoreError> {
    let registry = ProviderRegistry::new(db, secret_store);
    let existing = registry.list()?;
    if !existing.is_empty() {
        return Ok(LegacyProviderMigrationReport {
            migrated: false,
            skipped_reason: Some("providers_already_registered".to_string()),
            provider_id: None,
            provider_kind: None,
            credential_migrated: false,
            legacy_api_key_cleared: false,
        });
    }

    let settings = SettingsService::new(db);
    let raw_provider = read_non_empty_setting(&settings, SettingsKey::AiProvider);
    let raw_base_url = read_non_empty_setting(&settings, SettingsKey::AiBaseUrl);
    let raw_model = read_non_empty_setting(&settings, SettingsKey::AiModel);
    let raw_api_key = read_non_empty_setting(&settings, SettingsKey::AiApiKey);
    let legacy_minimax_key = secret_store
        .get_secret(LEGACY_MINIMAX_SECRET_KEY)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let configured_kind = raw_provider
        .as_deref()
        .map(AiProviderKind::from_str)
        .unwrap_or(AiProviderKind::Auto);

    let resolved_kind = match configured_kind {
        AiProviderKind::Auto => {
            if raw_api_key.is_some() && raw_base_url.is_some() {
                AiProviderKind::Custom
            } else if legacy_minimax_key.is_some() {
                AiProviderKind::MiniMax
            } else if raw_api_key.is_some() {
                AiProviderKind::OpenAi
            } else {
                return Ok(LegacyProviderMigrationReport {
                    migrated: false,
                    skipped_reason: Some("no_legacy_provider_configured".to_string()),
                    provider_id: None,
                    provider_kind: None,
                    credential_migrated: false,
                    legacy_api_key_cleared: false,
                });
            }
        }
        AiProviderKind::Offline | AiProviderKind::HermesCli | AiProviderKind::CodexCli => {
            return Ok(LegacyProviderMigrationReport {
                migrated: false,
                skipped_reason: Some("non_http_legacy_provider".to_string()),
                provider_id: None,
                provider_kind: None,
                credential_migrated: false,
                legacy_api_key_cleared: false,
            });
        }
        other => other,
    };

    let kind_str = resolved_kind.as_str().to_string();
    let default_model = raw_model
        .or_else(|| resolved_kind.default_model().map(str::to_string));
    let base_url = raw_base_url
        .or_else(|| resolved_kind.default_base_url().map(str::to_string));
    let models = default_model.iter().cloned().collect();

    let (secret_to_store, from_sqlite_ai_api_key) = match raw_api_key {
        Some(key) => (Some(key), true),
        None if resolved_kind == AiProviderKind::MiniMax => (legacy_minimax_key, false),
        None => (None, false),
    };

    let provider = registry.upsert_provider(ProviderInput {
        id: None,
        name: format!("{} (migrated)", display_name(&resolved_kind)),
        kind: kind_str.clone(),
        base_url,
        default_model,
        models,
        priority: Some(100),
        enabled: Some(true),
        supports_tools: Some(true),
        supports_vision: Some(false),
    })?;

    let mut credential_migrated = false;
    let mut legacy_api_key_cleared = false;

    if let Some(secret) = secret_to_store {
        let cred = match registry.add_credential(CredentialInput {
            id: None,
            provider_id: provider.id.clone(),
            label: "migrated-legacy".to_string(),
            secret: secret.clone(),
            priority: Some(100),
            enabled: Some(true),
        }) {
            Ok(c) => c,
            Err(err) => {
                let _ = registry.delete_provider(&provider.id);
                return Err(err);
            }
        };

        let stored = secret_store
            .get_secret(&format!("ai:credential:{}", cred.id))
            .ok()
            .flatten()
            .filter(|v| v == &secret);
        if stored.is_none() {
            let _ = secret_store.delete_secret(&format!("ai:credential:{}", cred.id));
            let _ = registry.delete_provider(&provider.id);
            return Err(CoreError::internal(
                "legacy provider migration aborted: SecretStore verification failed",
            ));
        }
        credential_migrated = true;

        if let Err(err) = registry.set_active_provider(Some(&provider.id)) {
            let _ = secret_store.delete_secret(&format!("ai:credential:{}", cred.id));
            let _ = registry.delete_provider(&provider.id);
            return Err(err);
        }

        if from_sqlite_ai_api_key
            && settings
                .set(SettingsKey::AiApiKey, serde_json::json!(""))
                .is_ok()
        {
            legacy_api_key_cleared = true;
        }
    } else if let Err(err) = registry.set_active_provider(Some(&provider.id)) {
        let _ = registry.delete_provider(&provider.id);
        return Err(err);
    }

    Ok(LegacyProviderMigrationReport {
        migrated: true,
        skipped_reason: None,
        provider_id: Some(provider.id),
        provider_kind: Some(kind_str),
        credential_migrated,
        legacy_api_key_cleared,
    })
}

fn read_non_empty_setting(settings: &SettingsService<'_>, key: SettingsKey) -> Option<String> {
    settings
        .get(key)
        .ok()
        .flatten()
        .and_then(|v| v.as_str().map(str::to_string))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn display_name(kind: &AiProviderKind) -> &'static str {
    match kind {
        AiProviderKind::OpenAi => "OpenAI",
        AiProviderKind::Anthropic => "Anthropic",
        AiProviderKind::Gemini => "Gemini",
        AiProviderKind::MiniMax => "MiniMax",
        AiProviderKind::Ollama => "Ollama",
        AiProviderKind::OpenRouter => "OpenRouter",
        AiProviderKind::Groq => "Groq",
        AiProviderKind::Custom => "Custom",
        _ => "AI Provider",
    }
}
