//! AE-06: Dynamic Context Engine, Token-Budgeted Compaction & NEXORA Isolation tests.

use std::sync::{Arc, Mutex};

use auradesk_core::application::agent_runtime::{compact_model_history_with_budget, AgentLoop};
use auradesk_core::application::capability_registry::CapabilityRegistry;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{
    AgentExecutionStatus, AgentLoopConfig, ExecutionPlan, PendingToolApproval,
};
use auradesk_core::domain::memory_port::{MemoryItem, MemoryPort, MemoryQuery};
use auradesk_core::domain::model_provider::{
    ModelError, ModelMessage, ModelProvider, ModelRequest, ModelResponse, ModelRole,
};
use auradesk_core::domain::tool_runtime::{ToolExecutionContext, ToolRisk};
use auradesk_core::infrastructure::db::Db;
use auradesk_core::CoreError;
use serde_json::json;

#[test]
fn compaction_preserves_system_objective_and_pending_approvals() {
    let mut msgs = vec![
        ModelMessage::system("SYSTEM_PROMPT"),
        ModelMessage::user("OBJECTIVE"),
        ModelMessage::assistant(Some("old step 1".repeat(80)), None, vec![]),
        ModelMessage::assistant(Some("old step 2".repeat(80)), None, vec![]),
        ModelMessage::tool_result("tc-pending", "write_file", "pending"),
    ];
    let pending = vec![PendingToolApproval {
        tool_call_id: "tc-pending".into(),
        tool_name: "write_file".into(),
        args: json!({}),
        args_hash: "h".into(),
        risk: ToolRisk::Medium,
        reason: "approval".into(),
        approved: false,
    }];

    compact_model_history_with_budget(&mut msgs, 40, 120, &pending);

    assert_eq!(msgs[0].role, ModelRole::System);
    assert_eq!(msgs[0].content.as_deref(), Some("SYSTEM_PROMPT"));
    assert_eq!(msgs[1].content.as_deref(), Some("OBJECTIVE"));
    assert!(msgs.iter().any(|m| {
        m.content
            .as_deref()
            .is_some_and(|c| c.contains("COMPACTED_HISTORY_SUMMARY"))
    }));
    assert!(msgs
        .iter()
        .any(|m| m.tool_call_id.as_deref() == Some("tc-pending")));
}

#[test]
fn agent_loop_degrades_safely_when_nexora_is_unavailable_and_never_writes_local_memories() {
    struct OfflineNexora;
    impl MemoryPort for OfflineNexora {
        fn recall(&self, _query: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError> {
            Err(CoreError::internal("NEXORA offline"))
        }
        fn retain(&self, _title: &str, _content: &str, _tags: &[String]) -> Result<(), CoreError> {
            Err(CoreError::internal("NEXORA offline"))
        }
    }

    struct OkProvider(Arc<Mutex<usize>>);
    impl ModelProvider for OkProvider {
        fn generate(&self, _req: &ModelRequest) -> Result<ModelResponse, ModelError> {
            *self.0.lock().unwrap() += 1;
            Ok(ModelResponse {
                content: Some("done without nexora".into()),
                reasoning_content: None,
                tool_calls: vec![],
                finish_reason: Some("stop".into()),
                usage: None,
                model: Some("gpt-4o".into()),
            })
        }
    }

    let db = Db::open_in_memory().unwrap();
    let before_local_count: i64 = db
        .reader()
        .query_row("SELECT COUNT(*) FROM local_memories", [], |r| r.get(0))
        .unwrap();

    let dir = std::env::temp_dir().join("auradesk_ae06_nexora");
    let _ = std::fs::create_dir_all(&dir);
    let ctx = ToolExecutionContext::new(&dir);
    let mut agent = AgentLoop::new(
        "run-ae06-1",
        None,
        "coding_agent",
        ExecutionPlan::new("plan-ae06", "explain architecture"),
        AgentLoopConfig::default(),
    );
    let mut reg = CapabilityRegistry::new();
    let trt = ToolRuntimeService::new();
    let calls = Arc::new(Mutex::new(0));

    let summary = agent
        .run_with_model_context(
            &OkProvider(calls),
            &trt,
            &mut reg,
            Some(&db),
            Some(&OfflineNexora),
            &ctx,
            "gpt-4o",
            "sys",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);
    let after_local_count: i64 = db
        .reader()
        .query_row("SELECT COUNT(*) FROM local_memories", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        before_local_count, after_local_count,
        "AgentLoop must never write permanent rows into local_memories"
    );
}
