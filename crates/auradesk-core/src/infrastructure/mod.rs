//! Infrastructure layer: persistence (SQLite + refinery), scheduler (tokio),
//! clock trait, audio, and the capability registry.

pub mod audio;
pub mod clock;
pub mod db;
pub mod desktop_runtime;
pub mod event_bus;
pub mod mcp_client;
pub mod migrate;
pub mod minimax_provider;
pub mod model_discovery;
pub mod nexora_outbox;
pub mod provider_runtime;
pub mod sandbox;
pub mod scheduler;
pub mod secret_store;
pub mod tool_runtime;
