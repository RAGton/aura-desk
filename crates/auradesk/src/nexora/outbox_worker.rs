//! Controlled outbox delivery and reconciliation worker reusing
//! `auradesk_core::infrastructure::nexora_outbox::NexoraOutboxRepository`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auradesk_core::domain::nexora_outbox::{
    OutboxCleanupPolicy, OutboxCleanupReport, OutboxFailureKind, OutboxState,
};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::infrastructure::nexora_outbox::NexoraOutboxRepository;
use auradesk_core::CoreError;
use chrono::Utc;
use tauri::async_runtime::{channel, JoinHandle, RuntimeHandle, Sender};

use crate::nexora::client::NexoraClient;
use crate::nexora::dto::RetainRequestDto;
use crate::nexora::error::NexoraError;

/// Configuration for [`NexoraOutboxWorker`].
#[derive(Debug, Clone)]
pub struct OutboxWorkerConfig {
    pub max_attempts: u32,
    pub base_backoff_secs: i64,
    pub max_backoff_secs: i64,
    pub batch_limit: usize,
    pub poll_interval: Duration,
    pub cleanup_interval: Duration,
    pub cleanup_policy: OutboxCleanupPolicy,
}

impl Default for OutboxWorkerConfig {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_backoff_secs: 5,
            max_backoff_secs: 300,
            batch_limit: 32,
            poll_interval: Duration::from_secs(2),
            cleanup_interval: Duration::from_secs(3600),
            cleanup_policy: OutboxCleanupPolicy::default(),
        }
    }
}

/// Summary of one reconciliation and delivery cycle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OutboxTickReport {
    pub submitted: usize,
    pub completed: usize,
    pub retried: usize,
    pub failed_permanent: usize,
    pub failed_exhausted: usize,
    pub still_pending_remote: usize,
}

/// Observable runtime health and cleanup telemetry for [`NexoraOutboxWorker`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct OutboxWorkerHealth {
    pub running: bool,
    pub ticks_completed: u64,
    pub consecutive_errors: u32,
    pub last_error: Option<String>,
    pub last_cleanup_report: Option<OutboxCleanupReport>,
}

/// Drives durable retain delivery (`Pending -> Submitted -> Completed`) and crash recovery.
pub struct NexoraOutboxWorker {
    db: Arc<Db>,
    client: Arc<NexoraClient>,
    config: OutboxWorkerConfig,
    running: AtomicBool,
    health: Mutex<OutboxWorkerHealth>,
}

struct RunningGuard<'a>(&'a AtomicBool, &'a Mutex<OutboxWorkerHealth>);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
        if let Ok(mut h) = self.1.lock() {
            h.running = false;
        }
    }
}

impl NexoraOutboxWorker {
    pub fn new(db: Arc<Db>, client: Arc<NexoraClient>, config: OutboxWorkerConfig) -> Self {
        Self {
            db,
            client,
            config,
            running: AtomicBool::new(false),
            health: Mutex::new(OutboxWorkerHealth::default()),
        }
    }

    /// Snapshot current worker health, tick count, and last cleanup metrics.
    pub fn health(&self) -> OutboxWorkerHealth {
        self.health
            .lock()
            .expect("outbox worker health mutex poisoned")
            .clone()
    }

    /// Execute one bounded reconciliation & delivery pass. Safe to call after restart.
    pub async fn process_once(&self) -> Result<OutboxTickReport, CoreError> {
        let repo = NexoraOutboxRepository::new(&self.db);
        let plan = repo.load_recovery_plan(Utc::now(), self.config.batch_limit)?;
        let mut report = OutboxTickReport::default();

        // 1. Reconcile Submitted operations via GET /operations/{id}
        for entry in plan.submitted_in_flight {
            match self
                .client
                .get_operation_status(&entry.bank_id, &entry.operation_id)
                .await
            {
                Ok(st) => match st.status.trim().to_ascii_lowercase().as_str() {
                    "completed" => {
                        repo.mark_completed(&entry.operation_id)?;
                        report.completed += 1;
                    }
                    "failed" => {
                        let msg = st
                            .error_message
                            .as_deref()
                            .unwrap_or("nexora reported async retain failure");
                        repo.mark_failed_permanent(&entry.operation_id, msg)?;
                        report.failed_permanent += 1;
                    }
                    _ => {
                        report.still_pending_remote += 1;
                    }
                },
                Err(NexoraError::HttpStatus { status: 404, .. }) => {
                    let backoff = compute_backoff_secs(
                        entry.attempts,
                        self.config.base_backoff_secs,
                        self.config.max_backoff_secs,
                    );
                    let updated = repo.record_retryable_failure(
                        &entry.operation_id,
                        "server reported 404 for submitted operation",
                        self.config.max_attempts,
                        backoff,
                    )?;
                    if updated.state == OutboxState::Failed
                        && updated.failure_kind == Some(OutboxFailureKind::RetryExhausted)
                    {
                        report.failed_exhausted += 1;
                    } else {
                        report.retried += 1;
                    }
                }
                Err(err) if err.is_transient() || matches!(err, NexoraError::CircuitOpen { .. }) => {
                    report.still_pending_remote += 1;
                }
                Err(err) => {
                    repo.mark_failed_permanent(&entry.operation_id, &err.to_string())?;
                    report.failed_permanent += 1;
                }
            }
        }

        // 2. Submit Pending due operations with exact immutable operation_id
        for entry in plan.pending_due {
            let Some(raw_payload) = entry.payload_json.as_deref() else {
                repo.mark_failed_permanent(
                    &entry.operation_id,
                    "missing payload_json for pending outbox entry",
                )?;
                report.failed_permanent += 1;
                continue;
            };

            let mut dto: RetainRequestDto = match serde_json::from_str(raw_payload) {
                Ok(parsed) => parsed,
                Err(err) => {
                    repo.mark_failed_permanent(
                        &entry.operation_id,
                        &format!("corrupt outbox payload_json: {err}"),
                    )?;
                    report.failed_permanent += 1;
                    continue;
                }
            };

            dto.is_async = true;
            dto.operation_id = Some(entry.operation_id.clone());

            match self.client.retain_async(&entry.bank_id, &dto).await {
                Ok(_ack) => {
                    repo.mark_submitted(&entry.operation_id)?;
                    report.submitted += 1;
                }
                Err(err) if err.is_transient() || matches!(err, NexoraError::CircuitOpen { .. }) => {
                    let backoff = compute_backoff_secs(
                        entry.attempts,
                        self.config.base_backoff_secs,
                        self.config.max_backoff_secs,
                    );
                    let updated = repo.record_retryable_failure(
                        &entry.operation_id,
                        &err.to_string(),
                        self.config.max_attempts,
                        backoff,
                    )?;
                    if updated.state == OutboxState::Failed
                        && updated.failure_kind == Some(OutboxFailureKind::RetryExhausted)
                    {
                        report.failed_exhausted += 1;
                    } else {
                        report.retried += 1;
                    }
                }
                Err(err) => {
                    repo.mark_failed_permanent(&entry.operation_id, &err.to_string())?;
                    report.failed_permanent += 1;
                }
            }
        }

        Ok(report)
    }

    /// Run TTL cleanup (`completed` > 7d, `permanent` failed > 30d; never deletes `retry_exhausted`).
    pub fn run_cleanup(&self) -> Result<OutboxCleanupReport, CoreError> {
        NexoraOutboxRepository::new(&self.db).purge_expired(&self.config.cleanup_policy, Utc::now())
    }

    /// Spawn a lifecycle-controlled background worker loop, rejecting duplicate starts.
    pub fn try_start(
        self: Arc<Self>,
        handle: &RuntimeHandle,
    ) -> Result<OutboxWorkerHandle, CoreError> {
        if self
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(CoreError::conflict(
                "nexora_outbox_worker",
                "outbox worker is already running",
            ));
        }

        {
            let mut h = self
                .health
                .lock()
                .expect("outbox worker health mutex poisoned");
            h.running = true;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_loop = Arc::clone(&stop);
        let (wake_tx, mut wake_rx) = channel::<()>(8);
        let poll_interval = self.config.poll_interval.max(Duration::from_millis(20));
        let cleanup_interval = self.config.cleanup_interval;

        let join = handle.spawn(async move {
            let _running_guard = RunningGuard(&self.running, &self.health);
            let mut last_cleanup = Instant::now()
                .checked_sub(cleanup_interval)
                .unwrap_or_else(Instant::now);

            while !stop_loop.load(Ordering::Acquire) {
                match self.process_once().await {
                    Ok(_) => {
                        let mut h = self.health.lock().expect("outbox worker health poisoned");
                        h.ticks_completed = h.ticks_completed.saturating_add(1);
                        h.consecutive_errors = 0;
                        h.last_error = None;
                    }
                    Err(err) => {
                        let mut h = self.health.lock().expect("outbox worker health poisoned");
                        h.ticks_completed = h.ticks_completed.saturating_add(1);
                        h.consecutive_errors = h.consecutive_errors.saturating_add(1);
                        h.last_error = Some(err.to_string());
                    }
                }

                if last_cleanup.elapsed() >= cleanup_interval {
                    match self.run_cleanup() {
                        Ok(report) => {
                            let mut h = self.health.lock().expect("outbox worker health poisoned");
                            if h.last_cleanup_report.is_none()
                                || report.completed_deleted > 0
                                || report.permanent_failed_deleted > 0
                            {
                                h.last_cleanup_report = Some(report);
                            }
                        }
                        Err(err) => {
                            let mut h = self.health.lock().expect("outbox worker health poisoned");
                            h.last_error = Some(err.to_string());
                        }
                    }
                    last_cleanup = Instant::now();
                }

                if stop_loop.load(Ordering::Acquire) {
                    break;
                }

                let deadline = Instant::now() + poll_interval;
                while !stop_loop.load(Ordering::Acquire) {
                    if wake_rx.try_recv().is_ok() {
                        break;
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let step = (deadline - now).min(Duration::from_millis(15));
                    let stop_tick = Arc::clone(&stop_loop);
                    let _ = tauri::async_runtime::spawn_blocking(move || {
                        if !stop_tick.load(Ordering::Acquire) {
                            std::thread::sleep(step);
                        }
                    })
                    .await;
                }
            }
        });

        Ok(OutboxWorkerHandle {
            stop,
            wake_tx,
            join: Some(join),
        })
    }

    /// Spawn a lifecycle-controlled background worker loop on `handle`.
    ///
    /// Prefer [`Self::try_start`] when preventing duplicate startups explicitly.
    pub fn start(self: Arc<Self>, handle: &RuntimeHandle) -> OutboxWorkerHandle {
        self.try_start(handle)
            .expect("nexora outbox worker already running")
    }
}

/// Lifecycle handle allowing immediate wakeups and clean graceful shutdown of [`NexoraOutboxWorker`].
pub struct OutboxWorkerHandle {
    stop: Arc<AtomicBool>,
    wake_tx: Sender<()>,
    join: Option<JoinHandle<()>>,
}

impl OutboxWorkerHandle {
    /// Sender used by [`crate::nexora::adapter::NexoraMemoryAdapter`] to nudge immediate delivery.
    pub fn wake_sender(&self) -> Sender<()> {
        self.wake_tx.clone()
    }

    /// Request an immediate outbox sweep without blocking.
    pub fn trigger_now(&self) {
        let _ = self.wake_tx.try_send(());
    }

    /// Signal stop and await worker termination so no pending rows are corrupted and no detached tasks linger.
    pub async fn shutdown(mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.wake_tx.try_send(());
        if let Some(join) = self.join.take() {
            let _ = join.await;
        }
    }
}

fn compute_backoff_secs(attempts: u32, base: i64, max: i64) -> i64 {
    let shift = attempts.min(10);
    let factor = 1i64 << shift;
    base.max(0).saturating_mul(factor).min(max.max(0))
}
