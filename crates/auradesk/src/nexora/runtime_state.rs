//! Shared NEXORA operational runtime managed inside Tauri's `AppState`.
//!
//! Owns the singleton `NexoraClient` and `NexoraOutboxWorker`, enforces a single
//! background worker instance per process, builds request-scoped `NexoraMemoryAdapter`
//! instances, and performs controlled shutdown on application exit.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use auradesk_core::application::settings::SettingsService;
use auradesk_core::domain::settings_key::SettingsKey;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::secret_store::SecretStore;
use auradesk_core::CoreError;
use tauri::async_runtime::{RuntimeHandle, Sender};

use crate::nexora::adapter::NexoraMemoryAdapter;
use crate::nexora::bank_policy::BankAccessScope;
use crate::nexora::client::{NexoraClient, NexoraClientConfig};
use crate::nexora::error::NexoraError;
use crate::nexora::outbox_worker::{NexoraOutboxWorker, OutboxWorkerConfig, OutboxWorkerHandle};

const DEFAULT_NEXORA_BASE_URL: &str = "http://127.0.0.1:8919";
const NEXORA_API_KEY_SECRET: &str = "nexora.api_key";

/// Process-wide NEXORA runtime coordinator held in `AppState`.
pub struct NexoraRuntime {
    client: Arc<NexoraClient>,
    worker: Arc<NexoraOutboxWorker>,
    worker_handle: Mutex<Option<OutboxWorkerHandle>>,
    wake_tx: Mutex<Option<Sender<()>>>,
}

impl NexoraRuntime {
    /// Construct a new [`NexoraRuntime`] from explicit client and outbox worker configs.
    pub fn new(
        db: Arc<Db>,
        client_cfg: NexoraClientConfig,
        worker_cfg: OutboxWorkerConfig,
    ) -> Result<Self, NexoraError> {
        let client = Arc::new(NexoraClient::new(client_cfg)?);
        let worker = Arc::new(NexoraOutboxWorker::new(db, Arc::clone(&client), worker_cfg));
        Ok(Self {
            client,
            worker,
            worker_handle: Mutex::new(None),
            wake_tx: Mutex::new(None),
        })
    }

    /// Initialize from persisted settings (`SettingsKey::HindsightBaseUrl`) and
    /// `SecretStore` (`nexora.api_key`, never `MINIMAX_API_KEY`).
    ///
    /// Falls back cleanly to default loopback `http://127.0.0.1:8919` if a stored
    /// setting violates transport policy so app startup never panics.
    pub fn from_db_settings(db: Arc<Db>) -> Self {
        let configured_url = SettingsService::new(&db)
            .get(SettingsKey::HindsightBaseUrl)
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(str::to_string))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_NEXORA_BASE_URL.to_string());

        let api_key = SecretStore::default()
            .get_secret(NEXORA_API_KEY_SECRET)
            .ok()
            .flatten()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let cfg = NexoraClientConfig {
            base_url: configured_url,
            api_key,
            ..Default::default()
        };

        match Self::new(Arc::clone(&db), cfg, OutboxWorkerConfig::default()) {
            Ok(rt) => rt,
            Err(err) => {
                crate::logging::log_error(format!(
                    "invalid nexora runtime config, falling back to loopback default: {err}"
                ));
                Self::new(
                    db,
                    NexoraClientConfig::default(),
                    OutboxWorkerConfig::default(),
                )
                .expect("default loopback NexoraClientConfig must always be valid")
            }
        }
    }

    /// Start the singleton outbox worker once on `handle`.
    ///
    /// Returns [`CoreError::Conflict`] if called more than once while running.
    pub fn start_once(&self, handle: &RuntimeHandle) -> Result<(), CoreError> {
        let mut h_guard = self
            .worker_handle
            .lock()
            .expect("nexora worker_handle mutex poisoned");
        if h_guard.is_some() {
            return Err(CoreError::conflict(
                "nexora_runtime",
                "nexora outbox worker is already started",
            ));
        }

        let worker_handle = Arc::clone(&self.worker).try_start(handle)?;
        let wake = worker_handle.wake_sender();
        *self.wake_tx.lock().expect("nexora wake_tx poisoned") = Some(wake);
        *h_guard = Some(worker_handle);
        Ok(())
    }

    /// Construct a run-scoped [`NexoraMemoryAdapter`] sharing the singleton client and worker wake channel.
    pub fn build_adapter(
        &self,
        db: Arc<Db>,
        scope: BankAccessScope,
        run_id: Option<String>,
    ) -> NexoraMemoryAdapter {
        let mut adapter = NexoraMemoryAdapter::new(db, Arc::clone(&self.client), scope);
        if let Some(rid) = run_id {
            adapter = adapter.with_run_id(rid);
        }
        if let Some(wake) = self.wake_tx.lock().expect("nexora wake_tx poisoned").clone() {
            adapter = adapter.with_outbox_wake(wake);
        }
        adapter
    }

    /// Borrow the shared [`NexoraClient`].
    pub fn client(&self) -> &Arc<NexoraClient> {
        &self.client
    }

    /// Borrow the shared [`NexoraOutboxWorker`].
    pub fn worker(&self) -> &Arc<NexoraOutboxWorker> {
        &self.worker
    }

    /// Gracefully stop the outbox worker from async context (idempotent).
    pub async fn shutdown_async(&self) {
        *self.wake_tx.lock().expect("nexora wake_tx poisoned") = None;
        let handle = self
            .worker_handle
            .lock()
            .expect("nexora worker_handle mutex poisoned")
            .take();
        if let Some(h) = handle {
            h.shutdown().await;
        }
    }

    /// Gracefully stop the outbox worker from synchronous Tauri `RunEvent::Exit` (idempotent).
    pub fn shutdown_blocking(&self) {
        *self.wake_tx.lock().expect("nexora wake_tx poisoned") = None;
        let handle = self
            .worker_handle
            .lock()
            .expect("nexora worker_handle mutex poisoned")
            .take();
        if let Some(h) = handle {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                tauri::async_runtime::block_on(h.shutdown());
            }));
        }
    }
}
