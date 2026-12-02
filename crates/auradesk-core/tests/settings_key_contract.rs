//! The settings keys are the contract between the interface and the
//! backend. A key that `as_str` announces but `from_str` cannot parse back
//! is a setting that the interface writes and the backend rejects — a
//! silent death.

use auradesk_core::domain::settings_key::SettingsKey;

/// Every key the interface may write has to survive the round trip.
#[test]
fn every_key_survives_the_round_trip() {
    // The known keys of the contract — one entry per `as_str`.
    for raw in KNOWN_KEYS {
        let parsed = SettingsKey::from_str(raw)
            .unwrap_or_else(|| panic!("the backend does not accept the key {raw}"));
        assert_eq!(parsed.as_str(), *raw, "the key {raw} does not round trip");
    }
}

/// The keys the interface writes. Every one of them has to be accepted by
/// the backend, otherwise the setting is saved nowhere.
const KNOWN_KEYS: &[&str] = &[
    "app.version",
    "app.theme",
    "app.locale",
    "app.autostart",
    "desktop.compact_mode",
    "dashboard.refresh_sec",
    "monitor.preferred",
    "monitor.fallback_strategy",
    "reminders.sound",
    "reminders.block_screen",
    "reminders.paused_until",
    "pomodoro.focus_min",
    "pomodoro.short_min",
    "pomodoro.long_min",
    "pomodoro.cycles_to_long",
    "routine.daily_planning_time",
    "routine.water_interval_min",
    "routine.break_interval_min",
    "alerts.max_queue_size",
    "proposals.ttl_hours",
    "github.repo",
    "github.project_id",
    "github.filter_labels",
    "github.auto_sync",
    "updates.auto_update",
    "desktop.idle_threshold_min",
    "desktop.idle_auto_pause_pomodoro",
    "desktop.idle_suppress_routines",
    "ai.provider",
    "ai.base_url",
    "ai.model",
    "ai.api_key",
    "ai.active_provider_id",
    "ai.system_prompt",
    "ai.temperature",
    "ai.max_tokens",
    "ai.reasoning_effort",
    "ai.thinking",
    "raglight.enabled",
    "raglight.mode",
    "raglight.base_url",
    "raglight.api_key",
    "raglight.provider",
    "raglight.embedding_model",
    "raglight.llm_model",
    "raglight.vector_store",
    "raglight.folders",
    "hindsight.enabled",
    "hindsight.base_url",
    "hindsight.default_bank",
    "hindsight.auto_create_banks",
    "hindsight.daily_maintenance",
    "hindsight.last_maintenance_date",
    "hindsight.graph_node_limit",
    "hindsight.recall_top_k",
];
