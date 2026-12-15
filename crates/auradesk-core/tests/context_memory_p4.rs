//! Integration tests for Phase 4: ContextEngine + Evidence Ledger + MemoryPort.
//!
//! Run with: cargo test -p auradesk-core --test context_memory_p4 --locked

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use auradesk_core::application::agent_runtime::{AgentLoop, AgentRunService};
use auradesk_core::application::capability_registry::CapabilityRegistryService;
use auradesk_core::application::tool_runtime::ToolRuntimeService;
use auradesk_core::domain::agent_runtime::{AgentExecutionStatus, AgentLoopConfig, ExecutionPlan};
use auradesk_core::domain::memory_port::{MemoryItem, MemoryOrigin, MemoryPort, MemoryQuery};
use auradesk_core::domain::model_provider::{
    ModelError, ModelErrorKind, ModelProvider, ModelRequest, ModelResponse, ModelToolCall,
};
use auradesk_core::domain::tool_runtime::ToolExecutionContext;
use auradesk_core::infrastructure::db::Db;
use auradesk_core::CoreError;
use serde_json::{json, Value};
use uuid::Uuid;

struct TempWs {
    root: PathBuf,
}

impl TempWs {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("auradesk-p4-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn write(&self, rel: &str, content: &str) {
        let p = self.root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }
}

impl Drop for TempWs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct MockMemoryPort {
    items: Vec<MemoryItem>,
    retained: Mutex<Vec<(String, String, Vec<String>)>>,
}

impl MemoryPort for MockMemoryPort {
    fn recall(&self, _query: &MemoryQuery) -> Result<Vec<MemoryItem>, CoreError> {
        Ok(self.items.clone())
    }

    fn retain(&self, title: &str, content: &str, tags: &[String]) -> Result<(), CoreError> {
        self.retained
            .lock()
            .unwrap()
            .push((title.to_string(), content.to_string(), tags.to_vec()));
        Ok(())
    }
}

struct MockProvider {
    turns: Mutex<VecDeque<Result<ModelResponse, ModelError>>>,
    seen_requests: Arc<Mutex<Vec<ModelRequest>>>,
}

impl MockProvider {
    fn new(turns: Vec<Result<ModelResponse, ModelError>>) -> Self {
        Self {
            turns: Mutex::new(VecDeque::from(turns)),
            seen_requests: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn requests(&self) -> Vec<ModelRequest> {
        self.seen_requests.lock().unwrap().clone()
    }
}

impl ModelProvider for MockProvider {
    fn generate(&self, request: &ModelRequest) -> Result<ModelResponse, ModelError> {
        self.seen_requests.lock().unwrap().push(request.clone());
        self.turns.lock().unwrap().pop_front().unwrap_or_else(|| {
            Err(ModelError::new(
                ModelErrorKind::Internal,
                "MockProvider exhausted",
                false,
            ))
        })
    }
}

fn call_resp(id: &str, name: &str, args: Value) -> Result<ModelResponse, ModelError> {
    Ok(ModelResponse {
        content: None,
        reasoning_content: None,
        tool_calls: vec![ModelToolCall {
            id: id.to_string(),
            name: name.to_string(),
            arguments: args,
        }],
        finish_reason: Some("tool_calls".to_string()),
        usage: None,
        model: Some("MiniMax-M3.1-Flash".to_string()),
    })
}

#[test]
fn context_engine_memory_port_and_evidence_ledger_end_to_end() {
    let ws = TempWs::new();
    ws.write("src/lib.rs", "pub fn add(a: i32, b: i32) -> i32 { a + b }\n");

    let db = Arc::new(Db::open_in_memory().unwrap());
    let mut reg_svc = CapabilityRegistryService::load_unified(&db).unwrap();
    let tool_runtime = ToolRuntimeService::new();
    let ctx = ToolExecutionContext::new(&ws.root);

    let memory = MockMemoryPort {
        items: vec![MemoryItem {
            id: "mem-1".to_string(),
            title: "Past math bug".to_string(),
            content: "Check src/lib.rs add()".to_string(),
            origin: MemoryOrigin::Hindsight,
            score: 0.91,
            created_at: None,
        }],
        retained: Mutex::new(Vec::new()),
    };

    let provider = MockProvider::new(vec![
        call_resp("c1", "read_file", json!({ "path": "src/lib.rs" })),
        call_resp(
            "c2",
            "write_file",
            json!({ "path": "src/note.txt", "content": "verified" }),
        ),
        call_resp(
            "c3",
            "inspect_result",
            json!({ "exit_code": 0, "stdout": "ok", "stderr": "" }),
        ),
        Ok(ModelResponse {
            content: Some("Completed with full evidence ledger.".to_string()),
            reasoning_content: None,
            tool_calls: Vec::new(),
            finish_reason: Some("stop".to_string()),
            usage: None,
            model: Some("MiniMax-M3.1-Flash".to_string()),
        }),
    ]);

    let mut agent = AgentLoop::new(
        "run-p4",
        None,
        "coding_agent",
        ExecutionPlan::new("plan-p4", "Verificar src/lib.rs e registrar nota"),
        AgentLoopConfig::default(),
    );

    let summary = agent
        .run_with_model_context(
            &provider,
            &tool_runtime,
            reg_svc.registry_mut(),
            Some(&db),
            Some(&memory),
            &ctx,
            "MiniMax-M3.1-Flash",
            "System",
        )
        .unwrap();

    assert_eq!(summary.status, AgentExecutionStatus::Completed);

    // Verify historical memory was clearly labeled as unverified in the prompt.
    let first_user = provider.requests()[0].messages[1]
        .content
        .as_deref()
        .unwrap()
        .to_string();
    assert!(first_user.contains("[HISTORICAL_MEMORY"));
    assert!(first_user.contains("Past math bug"));

    // Verify Evidence Ledger buckets.
    let ts = agent.plan.task_state.as_ref().unwrap();
    assert_eq!(ts.observations.len(), 1);
    assert_eq!(ts.actions.len(), 1);
    assert_eq!(ts.verifications.len(), 1);
    assert_eq!(ts.unverified.len(), 1);

    let ledger = ts.format_evidence_ledger();
    assert!(ledger.contains("OBSERVATIONS:"));
    assert!(ledger.contains("ACTIONS:"));
    assert!(ledger.contains("VERIFICATION:"));
    assert!(ledger.contains("UNVERIFIED:"));

    // 7. Persistir uma memória selecionada via MemoryPort::retain.
    memory
        .retain(
            "Verified math fix",
            "src/lib.rs add() verified and note recorded",
            &["p4".to_string(), "verified".to_string()],
        )
        .unwrap();
    assert_eq!(memory.retained.lock().unwrap().len(), 1);

    // 9 & 10. Persistir estado e restaurar evidências após reinício simulado.
    let restored = AgentLoop::restore_from_db(&db, "run-p4").unwrap();
    assert_eq!(restored.status, AgentExecutionStatus::Completed);
    let restored_ts = restored.plan.task_state.as_ref().unwrap();
    assert_eq!(restored_ts.evidence.len(), 3);
    assert_eq!(restored_ts.observations.len(), 1);
    assert_eq!(restored_ts.actions.len(), 1);
    assert_eq!(restored_ts.verifications.len(), 1);
    let events = AgentRunService::new(Arc::clone(&db))
        .list_events(Some("run-p4"), 50)
        .unwrap();
    assert!(events.iter().any(|e| e.event_type == "run_completed"));
}
