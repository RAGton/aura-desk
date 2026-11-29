//! Tauri IPC commands for the provider and credential registry.
//!
//! The interface talks to this module to register providers, to manage the
//! credentials of each one, and to know which provider would serve a
//! request. The secret of a credential only travels in one direction: from
//! the interface to the secret store. It is never returned.

use auradesk_core::application::providers::{
    CredentialRecord, ProviderCandidate, ProviderRecord, ProviderRegistry,
};
use auradesk_core::infrastructure::secret_store::SecretStore;
use tauri::State;

use crate::runtime::{db_from, AppState};

/// Every registered provider, with its credentials.
#[tauri::command]
pub fn providers_list(state: State<'_, AppState>) -> Result<Vec<ProviderRecord>, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    ProviderRegistry::new(&db, &secret_store)
        .list()
        .map_err(|e| format!("providers_list: {e}"))
}

/// Create or update a provider.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn provider_upsert(
    state: State<'_, AppState>,
    id: Option<String>,
    name: String,
    kind: String,
    base_url: Option<String>,
    default_model: Option<String>,
    models: Option<Vec<String>>,
    priority: Option<i64>,
    enabled: Option<bool>,
    supports_tools: Option<bool>,
    supports_vision: Option<bool>,
) -> Result<ProviderRecord, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    let input = auradesk_core::application::providers::ProviderInput {
        id,
        name,
        kind,
        base_url,
        default_model,
        models: models.unwrap_or_default(),
        priority,
        enabled,
        supports_tools,
        supports_vision,
    };
    ProviderRegistry::new(&db, &secret_store)
        .upsert_provider(input)
        .map_err(|e| format!("provider_upsert: {e}"))
}

/// Remove a provider and its credentials.
#[tauri::command]
pub fn provider_delete(state: State<'_, AppState>, provider_id: String) -> Result<(), String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    ProviderRegistry::new(&db, &secret_store)
        .delete_provider(&provider_id)
        .map_err(|e| format!("provider_delete: {e}"))
}

/// Select the provider that serves the requests.
#[tauri::command]
pub fn provider_set_active(
    state: State<'_, AppState>,
    provider_id: Option<String>,
) -> Result<(), String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    ProviderRegistry::new(&db, &secret_store)
        .set_active_provider(provider_id.as_deref())
        .map_err(|e| format!("provider_set_active: {e}"))
}

/// The provider that serves the requests, when one is selected.
#[tauri::command]
pub fn provider_active(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    let registry = ProviderRegistry::new(&db, &secret_store);
    Ok(registry.active_provider_id())
}

/// Register a credential. The secret is stored in the secret store and is
/// never written in the database.
#[tauri::command]
pub fn provider_credential_add(
    state: State<'_, AppState>,
    provider_id: String,
    label: String,
    secret: String,
    priority: Option<i64>,
    enabled: Option<bool>,
) -> Result<CredentialRecord, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    let input = auradesk_core::application::providers::CredentialInput {
        id: None,
        provider_id,
        label,
        secret,
        priority,
        enabled,
    };
    ProviderRegistry::new(&db, &secret_store)
        .add_credential(input)
        .map_err(|e| format!("provider_credential_add: {e}"))
}

/// Update the metadata of a credential.
#[tauri::command]
pub fn provider_credential_update(
    state: State<'_, AppState>,
    credential_id: String,
    label: Option<String>,
    enabled: Option<bool>,
    priority: Option<i64>,
) -> Result<CredentialRecord, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    ProviderRegistry::new(&db, &secret_store)
        .update_credential(&credential_id, label.as_deref(), enabled, priority)
        .map_err(|e| format!("provider_credential_update: {e}"))
}

/// Replace the secret of a credential.
#[tauri::command]
pub fn provider_credential_rotate(
    state: State<'_, AppState>,
    credential_id: String,
    secret: String,
) -> Result<CredentialRecord, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    ProviderRegistry::new(&db, &secret_store)
        .rotate_credential_secret(&credential_id, &secret)
        .map_err(|e| format!("provider_credential_rotate: {e}"))
}

/// Remove a credential and its secret.
#[tauri::command]
pub fn provider_credential_delete(
    state: State<'_, AppState>,
    credential_id: String,
) -> Result<(), String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    ProviderRegistry::new(&db, &secret_store)
        .delete_credential(&credential_id)
        .map_err(|e| format!("provider_credential_delete: {e}"))
}

/// The order the providers and credentials would be tried in.
#[tauri::command]
pub fn providers_resolve(state: State<'_, AppState>) -> Result<Vec<ProviderCandidate>, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    let registry = ProviderRegistry::new(&db, &secret_store);
    let request = auradesk_core::application::providers::ProviderRequest {
        preferred_model: None,
        needs_tools: false,
        preferred_provider_id: registry.active_provider_id(),
    };
    let mut candidates = registry
        .resolve_candidates(&request)
        .map_err(|e| format!("providers_resolve: {e}"))?;
    // The secret never leaves the backend.
    for candidate in candidates.iter_mut() {
        candidate.secret = None;
    }
    Ok(candidates)
}

/// Test a credential against its provider with a minimal request.
#[tauri::command]
pub fn provider_test(
    state: State<'_, AppState>,
    provider_id: String,
    credential_id: Option<String>,
) -> Result<crate::provider_probe::ProviderProbeResult, String> {
    let db = db_from(&state);
    let secret_store = SecretStore::default();
    let registry = ProviderRegistry::new(&db, &secret_store);
    let providers = registry
        .list()
        .map_err(|e| format!("provider_test: {e}"))?;
    let provider = providers
        .into_iter()
        .find(|p| p.id == provider_id)
        .ok_or_else(|| format!("provider_test: provider not found: {provider_id}"))?;

    let secret = match credential_id.as_deref() {
        Some(id) => provider
            .credentials
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| {
                secret_store
                    .get_secret(&format!("ai:credential:{}", c.id))
                    .ok()
                    .flatten()
            }),
        None => None,
    };

    crate::provider_probe::probe(
        &provider.kind,
        provider.base_url.as_deref(),
        provider.default_model.as_deref(),
        secret.as_deref(),
    )
    .map_err(|e| format!("provider_test: {e}"))
}
