//! Controlled sync-to-async bridge between synchronous `MemoryPort` callers
//! (e.g. `AgentLoop` inside `spawn_blocking`) and async [`crate::nexora::NexoraClient`].
//!
//! Reuses Tauri's singleton `RuntimeHandle` rather than creating a new Tokio
//! runtime or spawning unbounded threads per request. Never blocks a Tokio
//! async worker thread: if called directly from an async Tokio context,
//! returns an explicit `CoreError::Internal` cleanly instead of panicking.

use std::future::Future;
use std::panic::{catch_unwind, AssertUnwindSafe};

use auradesk_core::CoreError;
use tauri::async_runtime::RuntimeHandle;

/// Bridge executing [`crate::nexora::NexoraClient`] futures from blocking contexts.
#[derive(Clone)]
pub struct NexoraAsyncBridge {
    handle: RuntimeHandle,
}

impl Default for NexoraAsyncBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl NexoraAsyncBridge {
    /// Bind to Tauri's singleton async runtime handle.
    pub fn new() -> Self {
        Self {
            handle: tauri::async_runtime::handle(),
        }
    }

    /// Construct from an explicit `RuntimeHandle`.
    pub fn from_handle(handle: RuntimeHandle) -> Self {
        Self { handle }
    }

    /// Borrow the underlying `RuntimeHandle` for spawning background workers.
    pub fn handle(&self) -> &RuntimeHandle {
        &self.handle
    }

    /// Run `fut` to completion from a blocking thread (`spawn_blocking` or OS thread).
    ///
    /// Fails safely with [`CoreError::Internal`] if mistakenly invoked directly inside
    /// an async Tokio runtime worker thread.
    pub fn block_on<F, T>(&self, fut: F) -> Result<T, CoreError>
    where
        F: Future<Output = Result<T, CoreError>>,
    {
        match catch_unwind(AssertUnwindSafe(|| self.handle.block_on(fut))) {
            Ok(res) => res,
            Err(_) => Err(CoreError::internal(
                "sync MemoryPort bridge cannot run directly inside an async Tokio worker thread; invoke via spawn_blocking",
            )),
        }
    }
}
