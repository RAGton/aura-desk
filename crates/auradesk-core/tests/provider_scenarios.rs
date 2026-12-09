//! The mandatory scenarios of the multi-provider engine, end to end on the
//! real registry, with a real database and a real secret store.
//!
//! No key of a real provider is used here: the secrets are written by the
//! test itself and never leave the machine.

use std::path::PathBuf;

use auradesk_core::application::providers::{
    CredentialInput, ProviderErrorKind, ProviderInput, ProviderRegistry, ProviderRequest,
};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::secret_store::{SecretBackend, SecretStore};

/// The secrets of the test live in a directory of their own, so the vault of
/// the application is never touched. The file backend is forced on, so the
/// credential store of the machine that runs the suite is never touched
/// either.
fn test_store() -> SecretStore {
    SecretStore::with_data_dir(
        "com.ragton.auradesk-test-scenarios",
        SecretBackend::File,
        std::env::temp_dir().join(format!("auradesk-scenarios-{}", std::process::id())),
    )
}

/// A directory that only this test uses.
fn temp_dir(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("auradesk-scenarios-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("the test directory is created");
    base
}

/// Scenario 5 — two providers live at the same time.
#[test]
fn scenario_05_two_providers_are_registered_at_the_same_time() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let openai = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            default_model: Some("gpt-4.1".into()),
            priority: Some(10),
            ..Default::default()
        })
        .unwrap();
    let anthropic = reg
        .upsert_provider(ProviderInput {
            name: "Anthropic".into(),
            kind: "anthropic".into(),
            default_model: Some("claude-sonnet-4".into()),
            priority: Some(20),
            ..Default::default()
        })
        .unwrap();

    let listed = reg.list().unwrap();
    assert_eq!(listed.len(), 2, "both providers have to be kept");
    assert!(listed.iter().any(|p| p.id == openai.id));
    assert!(listed.iter().any(|p| p.id == anthropic.id));

    for provider in [&openai, &anthropic] {
        reg.add_credential(CredentialInput {
            provider_id: provider.id.clone(),
            label: "key 1".into(),
            secret: format!("sk-test-{}", provider.kind),
            ..Default::default()
        })
        .unwrap();
    }

    // The priority decides the order of use.
    let candidates = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert_eq!(candidates[0].provider_id, openai.id);
    assert_eq!(candidates[1].provider_id, anthropic.id);
}

/// Scenario 6 — several keys for the same provider.
#[test]
fn scenario_06_several_keys_for_the_same_provider() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let provider = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            ..Default::default()
        })
        .unwrap();

    for (label, priority) in [("key 1", 10), ("key 2", 20), ("key 3", 30)] {
        reg.add_credential(CredentialInput {
            provider_id: provider.id.clone(),
            label: label.into(),
            secret: format!("sk-test-{label}"),
            priority: Some(priority),
            ..Default::default()
        })
        .unwrap();
    }

    let credentials = reg.list_credentials(&provider.id).unwrap();
    assert_eq!(credentials.len(), 3, "the keys are kept side by side");
    // The key itself never leaves the vault.
    for credential in &credentials {
        assert!(!format!("{:?}", credential).contains("sk-test-key"));
        assert!(!credential.secret_hint.contains("sk-test-key"));
    }

    // The order of the keys is the order of use.
    let candidates = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    let labels: Vec<_> = candidates
        .iter()
        .filter_map(|c| c.credential_label.clone())
        .collect();
    assert_eq!(labels, vec!["key 1", "key 2", "key 3"]);
}

/// Scenario 7 — the credentials survive a restart of the application.
#[test]
fn scenario_07_the_credentials_survive_a_restart() {
    let dir = temp_dir("restart");
    let provider_id = {
        let db = Db::open(&dir).unwrap();
        let store = test_store();
        let reg = ProviderRegistry::new(&db, &store);

        let provider = reg
            .upsert_provider(ProviderInput {
                name: "OpenAI".into(),
                kind: "openai".into(),
                ..Default::default()
            })
            .unwrap();
        reg.add_credential(CredentialInput {
            provider_id: provider.id.clone(),
            label: "key 1".into(),
            secret: "sk-restart-value".into(),
            ..Default::default()
        })
        .unwrap();
        provider.id
    };

    // The application is closed and opened again: a new database, a new
    // registry, a new secret store.
    let db = Db::open(&dir).unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let listed = reg.list().unwrap();
    assert_eq!(listed.len(), 1, "the provider survived the restart");
    let credentials = reg.list_credentials(&provider_id).unwrap();
    assert_eq!(credentials.len(), 1, "the key survived the restart");
    assert_eq!(credentials[0].label, "key 1");

    // And the secret is still usable by the request path.
    let candidates = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(
        candidates[0].secret.as_deref(),
        Some("sk-restart-value"),
        "the key of the vault is still there after the restart"
    );
}

/// Scenario 8 — the quota of a key is exhausted.
#[test]
fn scenario_08_the_quota_of_a_key_is_exhausted() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let provider = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            ..Default::default()
        })
        .unwrap();
    reg.add_credential(CredentialInput {
        provider_id: provider.id.clone(),
        label: "key 1".into(),
        secret: "sk-quota".into(),
        ..Default::default()
    })
    .unwrap();

    let candidate = reg.resolve_candidates(&ProviderRequest::default()).unwrap()[0].clone();
    reg.record_outcome(&candidate, Err(ProviderErrorKind::QuotaExhausted))
        .unwrap();

    let credentials = reg.list_credentials(&provider.id).unwrap();
    assert_eq!(credentials[0].status.as_str(), "exhausted");
    assert!(credentials[0].unavailable_until.is_some());
    assert!(credentials[0].last_error.is_some());
}

/// Scenario 9 — the system changes the key by itself.
#[test]
fn scenario_09_the_system_changes_the_key_by_itself() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let provider = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            ..Default::default()
        })
        .unwrap();
    for (label, priority) in [("key 1", 10), ("key 2", 20)] {
        reg.add_credential(CredentialInput {
            provider_id: provider.id.clone(),
            label: label.into(),
            secret: format!("sk-test-{label}"),
            priority: Some(priority),
            ..Default::default()
        })
        .unwrap();
    }

    // The first key is refused by the provider.
    let first = reg.resolve_candidates(&ProviderRequest::default()).unwrap()[0].clone();
    assert_eq!(first.credential_label.as_deref(), Some("key 1"));
    reg.record_outcome(&first, Err(ProviderErrorKind::RateLimited))
        .unwrap();

    // The next request goes to the other key, without the user doing
    // anything.
    let next = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].credential_label.as_deref(), Some("key 2"));
    assert_eq!(next[0].secret.as_deref(), Some("sk-test-key 2"));
}

/// Scenario 10 — every key of the provider fails.
#[test]
fn scenario_10_every_key_of_the_provider_fails() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let provider = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            ..Default::default()
        })
        .unwrap();
    for (label, priority) in [("key 1", 10), ("key 2", 20)] {
        reg.add_credential(CredentialInput {
            provider_id: provider.id.clone(),
            label: label.into(),
            secret: format!("sk-test-{label}"),
            priority: Some(priority),
            ..Default::default()
        })
        .unwrap();
    }

    for _ in 0..2 {
        let candidate = reg
            .resolve_candidates(&ProviderRequest::default())
            .unwrap()
            .into_iter()
            .next()
            .expect("there is a candidate to fail");
        reg.record_outcome(&candidate, Err(ProviderErrorKind::InvalidCredential))
            .unwrap();
    }

    // No key of this provider is offered any more — the request path is
    // told that there is nothing to use, instead of retrying forever.
    let candidates = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert!(
        candidates.iter().all(|c| c.provider_id != provider.id),
        "a provider without a usable key is not offered"
    );
}

/// Scenario 11 — the request falls back to another provider.
#[test]
fn scenario_11_the_request_falls_back_to_another_provider() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let openai = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            priority: Some(10),
            ..Default::default()
        })
        .unwrap();
    let anthropic = reg
        .upsert_provider(ProviderInput {
            name: "Anthropic".into(),
            kind: "anthropic".into(),
            priority: Some(20),
            ..Default::default()
        })
        .unwrap();
    reg.add_credential(CredentialInput {
        provider_id: openai.id.clone(),
        label: "key 1".into(),
        secret: "sk-openai".into(),
        ..Default::default()
    })
    .unwrap();
    reg.add_credential(CredentialInput {
        provider_id: anthropic.id.clone(),
        label: "key 1".into(),
        secret: "sk-anthropic".into(),
        ..Default::default()
    })
    .unwrap();

    // The key of the first provider is refused.
    let first = reg.resolve_candidates(&ProviderRequest::default()).unwrap()[0].clone();
    assert_eq!(first.provider_id, openai.id);
    reg.record_outcome(&first, Err(ProviderErrorKind::QuotaExhausted))
        .unwrap();

    // The second provider answers, with its own model.
    let next = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].provider_id, anthropic.id);
    assert_eq!(next[0].kind, "anthropic");
    assert_eq!(next[0].secret.as_deref(), Some("sk-anthropic"));
}

/// The refusal of a malformed request never changes the key: the request
/// itself is wrong, not the key.
#[test]
fn a_malformed_request_never_changes_the_key() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = ProviderRegistry::new(&db, &store);

    let provider = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            ..Default::default()
        })
        .unwrap();
    for (label, priority) in [("key 1", 10), ("key 2", 20)] {
        reg.add_credential(CredentialInput {
            provider_id: provider.id.clone(),
            label: label.into(),
            secret: format!("sk-test-{label}"),
            priority: Some(priority),
            ..Default::default()
        })
        .unwrap();
    }

    let first = reg.resolve_candidates(&ProviderRequest::default()).unwrap()[0].clone();
    reg.record_outcome(&first, Err(ProviderErrorKind::RequestInvalid))
        .unwrap();

    let next = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert_eq!(next.len(), 2, "the keys stay in place");
    assert_eq!(next[0].credential_label.as_deref(), Some("key 1"));
}
