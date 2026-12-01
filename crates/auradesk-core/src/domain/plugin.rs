//! Domain types for private plugins.

use serde::{Deserialize, Serialize};

/// Supported contract version.
pub const SUPPORTED_CONTRACT_VERSION: &str = "1.0";

/// Known permissions for plugins.
pub const PERM_READ_TICKETS: &str = "read_tickets";
/// Permission to add comments to tickets.
pub const PERM_WRITE_TICKET_COMMENT: &str = "write_ticket_comment";
/// Permission to read messages.
pub const PERM_READ_MESSAGES: &str = "read_messages";
/// Permission to send messages.
pub const PERM_SEND_MESSAGE: &str = "send_message";
/// Permission to read mail.
pub const PERM_READ_MAIL: &str = "read_mail";
/// Permission to send mail.
pub const PERM_SEND_MAIL: &str = "send_mail";

/// Manifest parsed from `plugin.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    /// Stable plugin identifier.
    pub id: String,
    /// Human-readable plugin name.
    pub name: String,
    /// Plugin release version.
    pub version: String,
    #[serde(default = "default_contract_version")]
    /// Plugin contract version.
    pub contract_version: String,
    #[serde(default)]
    /// Short plugin summary.
    pub description: String,
    #[serde(default)]
    /// Plugin author or publisher.
    pub author: String,
    #[serde(default)]
    /// Optional project homepage.
    pub homepage: String,
    #[serde(default)]
    /// Permissions requested by the plugin.
    pub permissions: Vec<String>,
    #[serde(default)]
    /// Actions exposed by the plugin.
    pub capabilities: Vec<PluginCapabilityDesc>,
    #[serde(default)]
    /// Optional plugin settings schema.
    pub settings_schema: Option<serde_json::Value>,
}

fn default_contract_version() -> String {
    SUPPORTED_CONTRACT_VERSION.to_string()
}

/// Description of a plugin capability/action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCapabilityDesc {
    /// Stable action name.
    pub name: String,
    /// Description of the action.
    pub description: String,
    #[serde(default)]
    /// Permission required to run the action.
    pub required_permission: Option<String>,
    #[serde(default)]
    /// Whether action execution requires user confirmation.
    pub human_confirmation_required: bool,
}

/// Stored record of an installed plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRecord {
    /// Stable plugin identifier.
    pub id: String,
    /// Human-readable plugin name.
    pub name: String,
    /// Plugin release version.
    pub version: String,
    /// Plugin contract version.
    pub contract_version: String,
    /// Short plugin summary.
    pub description: String,
    /// Plugin author or publisher.
    pub author: String,
    /// Optional project homepage.
    pub homepage: String,
    /// Local plugin installation directory.
    pub install_path: String,
    /// Plugin entrypoint path.
    pub entrypoint: String,
    /// Whether the plugin is enabled.
    pub enabled: bool,
    /// Timestamp when the plugin was installed.
    pub installed_at: String,
    /// Timestamp when the plugin was last updated.
    pub updated_at: String,
    /// Current permission grants.
    pub permissions: Vec<PluginPermissionRecord>,
}

/// Permission state for a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginPermissionRecord {
    /// Permission identifier.
    pub permission: String,
    /// Whether the permission is granted.
    pub granted: bool,
    /// Timestamp when the permission was granted.
    pub granted_at: Option<String>,
}

/// Audit log entry for plugin actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginAuditEntry {
    /// Audit entry identifier.
    pub id: String,
    /// Plugin that performed the action.
    pub plugin_id: String,
    /// Action that was performed.
    pub action: String,
    /// Resource affected by the action.
    pub resource: String,
    /// Outcome status.
    pub status: String,
    /// Whether the user confirmed the action.
    pub user_confirmed: bool,
    /// Serialized action details.
    pub details_json: String,
    /// Audit entry creation timestamp.
    pub created_at: String,
}

/// Normalized event payload published to EventBus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedPluginEvent {
    /// Stable event identifier.
    pub event_id: String,
    /// Plugin that emitted the event.
    pub plugin_id: String,
    /// Event category.
    pub event_type: String,
    /// External resource identifier.
    pub resource_id: String,
    /// Event title.
    pub title: String,
    /// Event summary.
    pub summary: String,
    /// Event severity.
    pub severity: String,
    /// Event timestamp.
    pub timestamp: String,
    /// Original event payload.
    pub raw_data: serde_json::Value,
}
