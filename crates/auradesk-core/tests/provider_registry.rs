//! Provider registry: ordering, credential state and error classification.

use auradesk_core::application::providers::{
    backoff_delay_ms, retry_after_delay_ms, CredentialInput, ProviderErrorKind, ProviderInput,
    ProviderRegistry, ProviderRequest,
};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::secret_store::{SecretBackend, SecretStore};

/// The credentials of the test live in a directory of their own, with the
/// file backend forced on. The credential store of the machine that runs
/// the suite is never touched.
fn test_store() -> SecretStore {
    let base = std::env::temp_dir()
        .join(format!("auradesk-registry-test-{}", std::process::id()));
    std::fs::create_dir_all(&base).expect("the test directory is created");
    SecretStore::with_data_dir("com.ragton.auradesk.test", SecretBackend::File, base)
}

fn registry<'a>(db: &'a Db, store: &'a SecretStore) -> ProviderRegistry<'a> {
    ProviderRegistry::new(db, store)
}

#[test]
fn classifies_the_failure_categories_apart() {
    assert_eq!(
        ProviderErrorKind::classify(Some(401), ""),
        ProviderErrorKind::InvalidCredential
    );
    assert_eq!(
        ProviderErrorKind::classify(Some(403), ""),
        ProviderErrorKind::Forbidden
    );
    assert_eq!(
        ProviderErrorKind::classify(Some(429), "rate limit reached"),
        ProviderErrorKind::RateLimited
    );
    assert_eq!(
        ProviderErrorKind::classify(Some(429), "insufficient_quota"),
        ProviderErrorKind::QuotaExhausted
    );
    assert_eq!(
        ProviderErrorKind::classify(Some(400), "bad request"),
        ProviderErrorKind::RequestInvalid
    );
    assert_eq!(
        ProviderErrorKind::classify(Some(404), "model not found"),
        ProviderErrorKind::ModelUnavailable
    );
    assert_eq!(
        ProviderErrorKind::classify(Some(503), ""),
        ProviderErrorKind::ServerError
    );
    assert_eq!(
        ProviderErrorKind::classify(None, "connection refused"),
        ProviderErrorKind::Connection
    );
}

#[test]
fn only_the_failures_that_deserve_it_change_the_credential() {
    // A refused key must be replaced.
    assert!(ProviderErrorKind::InvalidCredential.rotates_credential());
    assert!(ProviderErrorKind::RateLimited.rotates_credential());
    assert!(ProviderErrorKind::QuotaExhausted.rotates_credential());

    // A malformed request must never be repeated with another key.
    assert!(ProviderErrorKind::RequestInvalid.is_terminal());
    assert!(ProviderErrorKind::ContentRefused.is_terminal());
    assert!(!ProviderErrorKind::RequestInvalid.rotates_credential());

    // A transient failure may be retried with the same credential.
    assert!(ProviderErrorKind::Timeout.retries_same_credential());
    assert!(ProviderErrorKind::Connection.retries_same_credential());
    assert!(ProviderErrorKind::ServerError.retries_same_credential());
}

#[test]
fn the_backoff_grows_and_stays_under_the_ceiling() {
    assert_eq!(backoff_delay_ms(0), 500);
    assert_eq!(backoff_delay_ms(1), 1_000);
    assert_eq!(backoff_delay_ms(10), 8_000);
    assert!(backoff_delay_ms(99) <= 8_000);
    assert_eq!(retry_after_delay_ms(Some("2")), Some(2_000));
    assert_eq!(retry_after_delay_ms(None), None);
}

#[test]
fn the_candidates_follow_the_priority_and_skip_the_cooling_credentials() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = registry(&db, &store);

    let first = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            priority: Some(10),
            ..Default::default()
        })
        .unwrap();
    let second = reg
        .upsert_provider(ProviderInput {
            name: "Anthropic".into(),
            kind: "anthropic".into(),
            priority: Some(20),
            ..Default::default()
        })
        .unwrap();

    reg.add_credential(CredentialInput {
        provider_id: first.id.clone(),
        label: "key 1".into(),
        secret: "sk-first".into(),
        priority: Some(10),
        ..Default::default()
    })
    .unwrap();
    reg.add_credential(CredentialInput {
        provider_id: first.id.clone(),
        label: "key 2".into(),
        secret: "sk-second".into(),
        priority: Some(20),
        ..Default::default()
    })
    .unwrap();
    reg.add_credential(CredentialInput {
        provider_id: second.id.clone(),
        label: "key 3".into(),
        secret: "sk-third".into(),
        ..Default::default()
    })
    .unwrap();

    let candidates = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert_eq!(candidates.len(), 3);
    // The provider with the smallest priority comes first, and inside a
    // provider the credential with the smallest priority comes first.
    assert_eq!(candidates[0].provider_id, first.id);
    assert_eq!(candidates[0].credential_label.as_deref(), Some("key 1"));
    assert_eq!(candidates[1].credential_label.as_deref(), Some("key 2"));
    assert_eq!(candidates[2].provider_id, second.id);

    // The secret reaches the request path and nowhere else.
    assert!(candidates[0].secret.is_some());

    // A refused credential is put aside and the next one is used.
    let refused = &candidates[0];
    reg.record_outcome(refused, Err(ProviderErrorKind::InvalidCredential))
        .unwrap();
    let after = reg.resolve_candidates(&ProviderRequest::default()).unwrap();
    assert_eq!(after.len(), 2);
    assert!(after
        .iter()
        .all(|c| c.credential_label.as_deref() != Some("key 1")));

    // The credential that answered is marked as working.
    let good = &after[0];
    reg.record_outcome(good, Ok(())).unwrap();
    let listed = reg.list_credentials(&first.id).unwrap();
    let used = listed
        .iter()
        .find(|c| c.label == good.credential_label.clone().unwrap_or_default())
        .unwrap();
    assert_eq!(used.status.as_str(), "ok");
    assert!(used.last_used_at.is_some());
}

#[test]
fn a_provider_that_cannot_run_tools_is_never_offered() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = registry(&db, &store);

    let without_tools = reg
        .upsert_provider(ProviderInput {
            name: "Limited".into(),
            kind: "custom".into(),
            supports_tools: Some(false),
            ..Default::default()
        })
        .unwrap();
    reg.add_credential(CredentialInput {
        provider_id: without_tools.id.clone(),
        label: "key".into(),
        secret: "sk-limited".into(),
        ..Default::default()
    })
    .unwrap();

    let candidates = reg
        .resolve_candidates(&ProviderRequest {
            needs_tools: true,
            ..Default::default()
        })
        .unwrap();
    assert!(
        candidates.is_empty(),
        "a provider without tools must be skipped"
    );
}

#[test]
fn the_secret_is_never_returned_by_the_registry() {
    let db = Db::open_in_memory().unwrap();
    let store = test_store();
    let reg = registry(&db, &store);
    let provider = reg
        .upsert_provider(ProviderInput {
            name: "OpenAI".into(),
            kind: "openai".into(),
            ..Default::default()
        })
        .unwrap();
    let credential = reg
        .add_credential(CredentialInput {
            provider_id: provider.id.clone(),
            label: "key 1".into(),
            secret: "sk-super-secret-value".into(),
            ..Default::default()
        })
        .unwrap();

    // The record shows only a hint of the secret.
    assert!(!credential.secret_hint.contains("super-secret"));
    assert!(credential.secret_hint.contains("sk-s"));
    assert!(!format!("{:?}", credential).contains("super-secret"));

    // And the provider listing does not leak it either.
    let listed = reg.list().unwrap();
    assert!(!format!("{:?}", listed).contains("super-secret"));
}
