//! Dedicated HTTP client and OpenAPI 1.3.0 DTOs for the NEXORA cognitive memory service.

pub mod adapter;
pub mod bank_policy;
pub mod bridge;
pub mod client;
pub mod dto;
pub mod error;
pub mod outbox_worker;
pub mod runtime_state;

pub use adapter::NexoraMemoryAdapter;
pub use bank_policy::{
    BankAccessMode, BankAccessScope, BankAuthorizer, BankCategory, BankOwner, ExecutionIdentity,
    RequesterIdentity, ResolvedBank,
};
pub use bridge::NexoraAsyncBridge;
pub use client::{
    CircuitBreakerConfig, CircuitBreakerState, NexoraAuthMode, NexoraClient, NexoraClientConfig,
    NexoraTimeouts,
};
pub use error::NexoraError;
pub use outbox_worker::{
    NexoraOutboxWorker, OutboxTickReport, OutboxWorkerConfig, OutboxWorkerHandle,
    OutboxWorkerHealth,
};
pub use runtime_state::NexoraRuntime;
