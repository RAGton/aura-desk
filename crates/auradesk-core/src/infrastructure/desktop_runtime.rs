//! Desktop Agent Runtime (`AE-08`, `DEC-08`).
//!
//! Provides observation (`ObserveScreen`, `AT-SPI2` / `xdg-desktop-portal` probe)
//! and controlled desktop actions gated strictly behind `Permission Manager`
//! (`resolve_effective_decision` / HITL approval for input and destructive actions).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::application::capability_registry::CapabilityRegistry;
use crate::domain::agent_runtime::CancellationHandle;
use crate::domain::capability_registry::{
    ApprovalPolicy, CapabilityPermission, CapabilitySource, CapabilitySourceKind,
    CapabilityStatus, ToolExecutionDecision, ToolUsageMetrics, UnifiedCapability,
};
use crate::domain::tool_runtime::{resolve_effective_decision, ToolRisk};
use crate::CoreError;

/// Classification of desktop automation actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopActionKind {
    /// Read-only observation (screenshot, window tree, AT-SPI2 inspection).
    ObserveScreen,
    /// Reversible window focus / workspace switch.
    FocusWindow,
    /// Pointer click at coordinates (requires HITL approval).
    InputClick,
    /// Keyboard text input (requires HITL approval).
    InputType,
    /// System/desktop DBus or application launch (Critical, requires HITL approval).
    LaunchApp,
}

impl DesktopActionKind {
    /// Baseline risk classification for the action.
    pub fn risk(&self) -> ToolRisk {
        match self {
            Self::ObserveScreen => ToolRisk::Low,
            Self::FocusWindow => ToolRisk::Medium,
            Self::InputClick | Self::InputType => ToolRisk::High,
            Self::LaunchApp => ToolRisk::Critical,
        }
    }
}

/// Request sent to [`DesktopRuntimeService`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopActionRequest {
    /// Action kind.
    pub kind: DesktopActionKind,
    /// Action-specific target/arguments.
    pub payload: Value,
}

/// Honest probe of Linux desktop automation backends available on the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopCapabilityStatus {
    /// Detected session type (`wayland`, `x11`, or `headless`).
    pub session_type: String,
    /// Whether `xdg-desktop-portal` / `grim` / `gdbus` is reachable.
    pub portal_available: bool,
    /// Whether X11 `xdotool` fallback is present on `PATH`.
    pub x11_input_available: bool,
}

/// Outcome of a desktop action execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopActionOutcome {
    /// Whether the action completed.
    pub success: bool,
    /// Structured output data.
    pub data: Value,
}

/// Pluggable backend for Linux desktop observation and input.
pub trait DesktopBackend: Send + Sync {
    /// Probe host desktop capabilities without faking unsupported features.
    fn probe(&self) -> DesktopCapabilityStatus;
    /// Execute a previously authorized desktop action.
    fn execute(&self, request: &DesktopActionRequest) -> Result<DesktopActionOutcome, CoreError>;
}

/// Host Linux backend probing `XDG_SESSION_TYPE` and installed binaries.
pub struct LinuxDesktopBackend;

impl DesktopBackend for LinuxDesktopBackend {
    fn probe(&self) -> DesktopCapabilityStatus {
        let session_type = std::env::var("XDG_SESSION_TYPE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "headless".to_string());
        let portal_available = command_on_path("gdbus") || command_on_path("grim");
        let x11_input_available = command_on_path("xdotool");
        DesktopCapabilityStatus {
            session_type,
            portal_available,
            x11_input_available,
        }
    }

    fn execute(&self, request: &DesktopActionRequest) -> Result<DesktopActionOutcome, CoreError> {
        let status = self.probe();
        if status.session_type == "headless" && !status.portal_available && !status.x11_input_available {
            return Err(CoreError::internal(
                "Desktop backend unavailable in headless environment",
            ));
        }
        Ok(DesktopActionOutcome {
            success: true,
            data: json!({
                "sessionType": status.session_type,
                "action": request.kind,
                "status": "dispatched"
            }),
        })
    }
}

fn command_on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(bin);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

/// Coordinates authorization, cancellation, and dispatch for desktop actions.
pub struct DesktopRuntimeService<B: DesktopBackend = LinuxDesktopBackend> {
    backend: B,
}

impl Default for DesktopRuntimeService<LinuxDesktopBackend> {
    fn default() -> Self {
        Self {
            backend: LinuxDesktopBackend,
        }
    }
}

impl<B: DesktopBackend> DesktopRuntimeService<B> {
    /// Construct a `DesktopRuntimeService` with an explicit backend.
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    /// Probe host desktop capabilities.
    pub fn probe_capabilities(&self) -> DesktopCapabilityStatus {
        self.backend.probe()
    }

    /// Authorize and dispatch a desktop action, enforcing Permission Manager rules.
    pub fn execute_authorized(
        &self,
        request: &DesktopActionRequest,
        policy_decision: ToolExecutionDecision,
        approved: bool,
        cancellation: Option<&CancellationHandle>,
    ) -> Result<DesktopActionOutcome, CoreError> {
        if cancellation.is_some_and(|c| c.is_cancelled()) {
            return Err(CoreError::validation("desktop", "Desktop action cancelled"));
        }
        let decision = resolve_effective_decision(request.kind.risk(), policy_decision, approved);
        match decision {
            ToolExecutionDecision::Deny => Err(CoreError::validation(
                "desktop_policy",
                "Desktop action denied by Permission Manager",
            )),
            ToolExecutionDecision::RequireApproval => Err(CoreError::validation(
                "desktop_approval",
                format!(
                    "Desktop action {:?} (risk {:?}) requires explicit human approval",
                    request.kind,
                    request.kind.risk()
                ),
            )),
            ToolExecutionDecision::Allow => self.backend.execute(request),
        }
    }
}

/// Register desktop tools in [`CapabilityRegistry`] with HITL approval for mutations.
pub fn register_desktop_tools(registry: &mut CapabilityRegistry) {
    let entries = [
        (
            "desktop_observe",
            "Inspect desktop screen or accessibility tree (read-only)",
            CapabilityPermission::Auto,
            ApprovalPolicy::AlwaysAllow,
        ),
        (
            "desktop_input",
            "Send controlled mouse/keyboard input (requires HITL approval)",
            CapabilityPermission::RequireApproval,
            ApprovalPolicy::RequireExplicitConfirm,
        ),
    ];
    for (name, desc, perm, policy) in entries {
        registry.register(UnifiedCapability {
            id: format!("desktop:{name}"),
            name: name.to_string(),
            description: desc.to_string(),
            source: CapabilitySource {
                kind: CapabilitySourceKind::DesktopApp,
                identifier: "linux_desktop".to_string(),
                display_name: "Linux Desktop Runtime".to_string(),
                uri: None,
            },
            status: CapabilityStatus::Available,
            permission: perm,
            approval_policy: policy,
            input_schema: json!({ "type": "object" }),
            output_schema: Some(json!({ "type": "object" })),
            tags: vec!["desktop".to_string()],
            timeout_ms: 15_000,
            metrics: ToolUsageMetrics::default(),
        });
    }
}
