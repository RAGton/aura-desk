//! AE-08: Desktop Agent Runtime tests.

use auradesk_core::application::capability_registry::CapabilityRegistry;
use auradesk_core::domain::agent_runtime::CancellationHandle;
use auradesk_core::domain::capability_registry::{CapabilityPermission, ToolExecutionDecision};
use auradesk_core::infrastructure::desktop_runtime::{
    register_desktop_tools, DesktopActionKind, DesktopActionOutcome, DesktopActionRequest,
    DesktopBackend, DesktopCapabilityStatus, DesktopRuntimeService,
};
use auradesk_core::CoreError;
use serde_json::json;

struct MockDesktopBackend;
impl DesktopBackend for MockDesktopBackend {
    fn probe(&self) -> DesktopCapabilityStatus {
        DesktopCapabilityStatus {
            session_type: "wayland".into(),
            portal_available: true,
            x11_input_available: false,
        }
    }
    fn execute(&self, request: &DesktopActionRequest) -> Result<DesktopActionOutcome, CoreError> {
        Ok(DesktopActionOutcome {
            success: true,
            data: json!({ "executed": format!("{:?}", request.kind) }),
        })
    }
}

#[test]
fn desktop_runtime_enforces_hitl_approval_and_cancellation() {
    let svc = DesktopRuntimeService::new(MockDesktopBackend);
    assert_eq!(svc.probe_capabilities().session_type, "wayland");

    // Observation (Low risk) is allowed automatically.
    let obs = DesktopActionRequest {
        kind: DesktopActionKind::ObserveScreen,
        payload: json!({}),
    };
    assert!(svc
        .execute_authorized(&obs, ToolExecutionDecision::Allow, false, None)
        .unwrap()
        .success);

    // InputClick (High risk) MUST require approval even if policy is Allow without approved=true.
    let click = DesktopActionRequest {
        kind: DesktopActionKind::InputClick,
        payload: json!({ "x": 100, "y": 200 }),
    };
    assert!(svc
        .execute_authorized(&click, ToolExecutionDecision::Allow, false, None)
        .is_err());

    // With explicit approval it succeeds.
    assert!(svc
        .execute_authorized(&click, ToolExecutionDecision::Allow, true, None)
        .unwrap()
        .success);

    // Deny always blocks even if approved=true.
    assert!(svc
        .execute_authorized(&click, ToolExecutionDecision::Deny, true, None)
        .is_err());

    // Cancellation stops before execution.
    let cancel = CancellationHandle::new();
    cancel.cancel();
    assert!(svc
        .execute_authorized(&obs, ToolExecutionDecision::Allow, false, Some(&cancel))
        .is_err());
}

#[test]
fn desktop_tools_register_with_hitl_for_input() {
    let mut reg = CapabilityRegistry::new();
    register_desktop_tools(&mut reg);
    assert_eq!(
        reg.find("desktop_observe").unwrap().permission,
        CapabilityPermission::Auto
    );
    assert_eq!(
        reg.find("desktop_input").unwrap().permission,
        CapabilityPermission::RequireApproval
    );
}
