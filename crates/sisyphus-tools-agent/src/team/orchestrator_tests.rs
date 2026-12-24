use super::*;
use crate::agent_registry::AgentInfo;
use crate::team::DelegationPolicy;
use crate::team::TaskResult;
use serde_json::json;
use sisyphus_tools_core::feedback::FeedbackStore;
use sisyphus_tools_core::hook::HookRegistry;
use sisyphus_tools_executor::executor::BuiltinToolExecutor;
use sisyphus_tools_llm::circuit_breaker::CircuitBreaker;
use sisyphus_tools_llm::metis::DummyLlmClient;
use sisyphus_tools_llm::DynamicLlmClient;
use sisyphus_types::Config;
use sisyphus_types::ToolExecutor;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

fn make_registry() -> Arc<AgentRegistry> {
    let config = Arc::new(RwLock::new(Config::default()));
    let client = Arc::new(DynamicLlmClient::new(config));
    let reg = Arc::new(AgentRegistry::new(client));
    reg.register_builtin();
    reg
}

fn make_executor() -> Arc<dyn ToolExecutor> {
    let dummy: Arc<dyn LlmClient> = Arc::new(DummyLlmClient);
    let feedback = Arc::new(FeedbackStore::default_dir());
    Arc::new(BuiltinToolExecutor {
        registry: HookRegistry::new(),
        llm_client: dummy,
        feedback_store: feedback,
        file_mutation_sink: None,
        permission_checker: None,
    })
}

fn make_orchestrator() -> TeamOrchestrator {
    TeamOrchestrator::new(make_registry(), make_executor(), None)
}

#[tokio::test]
async fn test_execute_empty_plan() {
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "empty".into(),
        tasks: vec![],
    };
    let report = orch.execute_plan(plan).await.unwrap();
    assert!(report.success);
    assert!(report.task_results.is_empty());
}

#[tokio::test]
async fn test_execute_single_task() {
    let orch = make_orchestrator();
    let tasks = vec![TaskNode {
        id: "t1".into(),
        agent_id: "metis".into(),
        tool_id: "metis/analyse".into(),
        args: json!({"request": "test analysis"}),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    }];
    let report = orch
        .run(
            TeamGoal {
                id: "single".into(),
                objective: "Test single task".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(
        report.success,
        "single metis task should succeed with DummyLlmClient"
    );
    assert_eq!(report.task_results.len(), 1);
    assert!(report.task_results[0].success);
    assert!(report.synthesis.is_some());
}

#[tokio::test]
async fn test_execute_sequential_tasks() {
    let orch = make_orchestrator();
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "first analysis"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "second analysis"}),
            depends_on: vec!["t1".into()],
            read_keys: vec![],
            write_keys: vec![],
        },
    ];
    let report = orch
        .run(
            TeamGoal {
                id: "seq".into(),
                objective: "Sequential tasks".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(report.success);
    assert_eq!(report.task_results.len(), 2);
    assert!(report.task_results[0].success);
    assert!(report.task_results[1].success);
}

#[tokio::test]
async fn test_execute_parallel_tasks() {
    let orch = make_orchestrator();
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "parallel A"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "parallel B"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t3".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "parallel C"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
    ];
    let report = orch
        .run(
            TeamGoal {
                id: "par".into(),
                objective: "Parallel tasks".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(
        report.success,
        "three parallel metis tasks should all succeed"
    );
    assert_eq!(report.task_results.len(), 3);
    // M1.3 / S1 基线：无冲突并行任务的冲突统计应为零
    assert_eq!(report.conflict_stats.detected, 0);
    assert_eq!(report.conflict_stats.write_write, 0);
    assert_eq!(report.conflict_stats.read_write, 0);
    assert_eq!(report.conflict_stats.conflict_batches, 0);
    assert_eq!(report.conflict_stats.serialized_waves, 0);
}

#[tokio::test]
async fn test_execute_diamond_dependency() {
    let orch = make_orchestrator();
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "root"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "left"}),
            depends_on: vec!["t1".into()],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t3".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "right"}),
            depends_on: vec!["t1".into()],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t4".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "merge"}),
            depends_on: vec!["t2".into(), "t3".into()],
            read_keys: vec![],
            write_keys: vec![],
        },
    ];
    let report = orch
        .run(
            TeamGoal {
                id: "diamond".into(),
                objective: "Diamond dependency".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(report.success);
    assert_eq!(report.task_results.len(), 4);
}

#[tokio::test]
async fn test_deadlock_detection() {
    let orch = make_orchestrator();
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "a"}),
            depends_on: vec!["t2".into()],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "b"}),
            depends_on: vec!["t1".into()],
            read_keys: vec![],
            write_keys: vec![],
        },
    ];
    let report = orch
        .run(
            TeamGoal {
                id: "deadlock".into(),
                objective: "Test deadlock".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(!report.success, "deadlock should cause failure");
    assert_eq!(report.task_results.len(), 2);
    assert!(report.task_results.iter().all(|r| !r.success));
}

#[tokio::test]
async fn test_missing_dependency_deadlock() {
    let orch = make_orchestrator();
    let tasks = vec![TaskNode {
        id: "t1".into(),
        agent_id: "metis".into(),
        tool_id: "metis/analyse".into(),
        args: json!({"request": "a"}),
        depends_on: vec!["nonexistent".into()],
        read_keys: vec![],
        write_keys: vec![],
    }];
    let report = orch
        .run(
            TeamGoal {
                id: "missing-dep".into(),
                objective: "Test missing dep".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(!report.success);
    let err = &report.task_results[0].error;
    assert!(
        err.as_ref().unwrap().contains("deadlock"),
        "error should mention deadlock; got: {:?}",
        err
    );
}

#[tokio::test]
async fn test_synthesis_with_llm() {
    let dummy_llm: Arc<dyn LlmClient> = Arc::new(DummyLlmClient);
    let orch = TeamOrchestrator::new(make_registry(), make_executor(), Some(dummy_llm));

    let tasks = vec![TaskNode {
        id: "t1".into(),
        agent_id: "metis".into(),
        tool_id: "metis/analyse".into(),
        args: json!({"request": "test"}),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    }];
    let report = orch
        .run(
            TeamGoal {
                id: "synth".into(),
                objective: "Test synthesis".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(report.success);
    assert!(report.synthesis.is_some());
    let s = report.synthesis.unwrap();
    assert!(!s.is_empty(), "synthesis should not be empty");
}

#[test]
fn test_create_sequential_plan() {
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "a".into(),
            tool_id: "t".into(),
            args: json!({}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "b".into(),
            tool_id: "t".into(),
            args: json!({}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
    ];
    let plan = TeamOrchestrator::create_sequential_plan("g1", tasks);
    assert_eq!(plan.goal_id, "g1");
    assert_eq!(plan.tasks.len(), 2);
}

#[tokio::test]
async fn test_execute_unknown_tool_graceful() {
    let orch = make_orchestrator();
    let tasks = vec![TaskNode {
        id: "t1".into(),
        agent_id: "metis".into(),
        tool_id: "nonexistent/tool".into(),
        args: json!({}),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    }];
    let report = orch
        .run(
            TeamGoal {
                id: "unknown-tool".into(),
                objective: "Test unknown tool".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    assert!(!report.success, "unknown tool should fail");
    assert!(!report.task_results.is_empty());
}

#[tokio::test]
async fn test_report_metrics() {
    let orch = make_orchestrator();
    let tasks = vec![TaskNode {
        id: "t1".into(),
        agent_id: "metis".into(),
        tool_id: "metis/analyse".into(),
        args: json!({"request": "test"}),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    }];
    let report = orch
        .run(
            TeamGoal {
                id: "metrics".into(),
                objective: "Test metrics".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    let success_count = report.task_results.iter().filter(|r| r.success).count();
    assert_eq!(success_count, 1, "one task should succeed");
}

async fn run_single_failing_task(
    agent_id: &str,
    tool_id: &str,
    goal_id: &str,
    objective: &str,
    expected_error_substr: &str,
    failure_assert_msg: &str,
    error_assert_msg_prefix: &str,
) {
    let orch = make_orchestrator();
    let tasks = vec![TaskNode {
        id: "t1".into(),
        agent_id: agent_id.into(),
        tool_id: tool_id.into(),
        args: json!({}),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    }];
    let report = orch
        .run(
            TeamGoal {
                id: goal_id.into(),
                objective: objective.into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    let failed: Vec<&TaskResult> = report.task_results.iter().filter(|r| !r.success).collect();
    assert_eq!(failed.len(), 1, "{}", failure_assert_msg);
    let err = failed[0].error.as_ref().unwrap();
    assert!(
        err.contains(expected_error_substr),
        "{}; got: {}",
        error_assert_msg_prefix,
        err
    );
}

#[tokio::test]
async fn test_unknown_agent_fails() {
    run_single_failing_task(
        "nonexistent-agent",
        "metis/analyse",
        "bad-agent",
        "Test unknown agent",
        "not registered",
        "task with unknown agent should fail",
        "error should mention not registered",
    )
    .await;
}

#[tokio::test]
async fn test_tool_not_matching_agent_fails() {
    run_single_failing_task(
        "metis",
        "security/audit_code",
        "tool-mismatch",
        "Test tool mismatch",
        "does not support",
        "mismatched tool should fail",
        "error should mention 'does not support'",
    )
    .await;
}

#[tokio::test]
async fn test_decompose_no_llm() {
    let orch = make_orchestrator();
    let goal = TeamGoal {
        id: "test".into(),
        objective: "Test".into(),
        context: None,
    };
    let result = orch.decompose_goal(&goal).await;
    assert!(result.is_err());
    match result.unwrap_err() {
        TeamError::NoPlanner => {},
        other => panic!("expected NoPlanner error, got: {:?}", other),
    }
}

struct JsonLlmClient(String);

#[async_trait::async_trait]
impl LlmClient for JsonLlmClient {
    async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
        self.chat("", prompt, false).await
    }

    async fn chat(
        &self,
        _system: &str,
        _user: &str,
        _json_mode: bool,
    ) -> Result<String, sisyphus_types::TypesError> {
        Ok(self.0.clone())
    }

    fn get_params_for(&self, _agent_id: &str) -> (String, String, String) {
        (
            "default".to_string(),
            "default".to_string(),
            "default".to_string(),
        )
    }

    fn breaker(&self) -> CircuitBreaker {
        CircuitBreaker::default()
    }
}

struct ErrLlmClient;

#[async_trait::async_trait]
impl LlmClient for ErrLlmClient {
    async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
        self.chat("", prompt, false).await
    }

    async fn chat(
        &self,
        _system: &str,
        _user: &str,
        _json_mode: bool,
    ) -> Result<String, sisyphus_types::TypesError> {
        Err(sisyphus_types::TypesError::LlmError(
            "LLM API error".to_string(),
        ))
    }

    fn get_params_for(&self, _agent_id: &str) -> (String, String, String) {
        (
            "default".to_string(),
            "default".to_string(),
            "default".to_string(),
        )
    }

    fn breaker(&self) -> CircuitBreaker {
        CircuitBreaker::default()
    }
}

#[tokio::test]
async fn test_decompose_llm_error() {
    let orch = TeamOrchestrator::new(
        make_registry(),
        make_executor(),
        Some(Arc::new(ErrLlmClient)),
    );
    let goal = TeamGoal {
        id: "err".into(),
        objective: "Test".into(),
        context: None,
    };
    let result = orch.decompose_goal(&goal).await;
    assert!(result.is_err());
    match result.unwrap_err() {
        TeamError::LlmFailed(msg) => assert!(msg.contains("LLM API error")),
        other => panic!("expected LlmFailed, got: {:?}", other),
    }
}

#[tokio::test]
async fn test_decompose_success() {
    let json = r#"{
        "tasks": [
            {"id": "research", "agent": "librarian", "tool_id": "librarian/research", "args": {"query": "test"}, "depends_on": []}
        ]
    }"#;
    let orch = TeamOrchestrator::new(
        make_registry(),
        make_executor(),
        Some(Arc::new(JsonLlmClient(json.to_string()))),
    );
    let goal = TeamGoal {
        id: "decompose-test".into(),
        objective: "Research topic X".into(),
        context: Some("Focus on 2026 trends".into()),
    };
    let plan = orch.decompose_goal(&goal).await.unwrap();
    assert_eq!(plan.goal_id, "decompose-test");
    assert_eq!(plan.tasks.len(), 1);
    assert_eq!(plan.tasks[0].tool_id, "librarian/research");
}

#[tokio::test]
async fn test_run_goal_end_to_end() {
    let json = r#"{
        "tasks": [
            {"id": "analyse", "agent": "metis", "tool_id": "metis/analyse", "args": {"request": "test analysis"}, "depends_on": []}
        ]
    }"#;
    let orch = TeamOrchestrator::new(
        make_registry(),
        make_executor(),
        Some(Arc::new(JsonLlmClient(json.to_string()))),
    );
    let report = orch
        .run_goal(TeamGoal {
            id: "e2e".into(),
            objective: "End-to-end test".into(),
            context: None,
        })
        .await
        .unwrap();
    assert!(report.success);
    assert_eq!(report.task_results.len(), 1);
}

#[tokio::test]
async fn test_concurrency_limit_respected() {
    let config = Arc::new(RwLock::new(Config::default()));
    let client = Arc::new(DynamicLlmClient::new(config));
    let reg = Arc::new(AgentRegistry::new(client));

    // Register an agent with max_concurrency=1
    reg.register(
        "limited-agent",
        AgentInfo {
            display_name: "Limited".into(),
            description: "Single-task agent".into(),
            tool_prefixes: vec!["test/".into()],
            max_concurrency: 1,
        },
    );

    // Add a simple executor that handles test/*
    let executor: Arc<dyn ToolExecutor> = make_executor();
    let orch = TeamOrchestrator::new(reg, executor, None);

    // Three tasks with no deps — but only 1 should run at a time
    let tasks = vec![
        TaskNode {
            id: "a".into(),
            agent_id: "limited-agent".into(),
            tool_id: "test/tool".into(),
            args: json!({}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "b".into(),
            agent_id: "limited-agent".into(),
            tool_id: "test/tool".into(),
            args: json!({}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
        TaskNode {
            id: "c".into(),
            agent_id: "limited-agent".into(),
            tool_id: "test/tool".into(),
            args: json!({}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        },
    ];

    let report = orch
        .run(
            TeamGoal {
                id: "concurrency".into(),
                objective: "Test concurrency".into(),
                context: None,
            },
            tasks,
        )
        .await
        .unwrap();

    // All should complete (even if they fail due to unknown tool)
    assert_eq!(
        report.task_results.len(),
        3,
        "all 3 tasks should be accounted for"
    );
}

#[tokio::test]
async fn test_event_streaming() {
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "events".into(),
        tasks: vec![
            TaskNode {
                id: "e1".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "event test 1"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec![],
            },
            TaskNode {
                id: "e2".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "event test 2"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec![],
            },
        ],
    };
    let (tx, mut rx) = mpsc::channel(64);

    // Execute with event channel
    let report =
        orch.execute_plan_internal(plan, Some(tx), Arc::new(TeamContext::new())).await.unwrap();
    assert!(report.success, "all tasks should succeed");

    // Collect all events (with timeout)
    let mut started = 0u32;
    let mut completed = 0u32;
    let mut got_synthesizing = false;
    let mut got_complete = false;

    use tokio::time::{timeout, Duration};
    loop {
        match timeout(Duration::from_secs(2), rx.recv()).await {
            Ok(Some(event)) => match event {
                TeamEvent::TaskStarted { .. } => started += 1,
                TeamEvent::TaskCompleted(ref r) => {
                    if r.success {
                        completed += 1;
                    }
                },
                TeamEvent::Synthesizing { .. } => got_synthesizing = true,
                TeamEvent::Complete(_) => {
                    got_complete = true;
                    break;
                },
                _ => {},
            },
            Ok(None) => break,
            Err(_) => break,
        }
    }

    assert_eq!(started, 2, "should see 2 TaskStarted events");
    assert_eq!(completed, 2, "should see 2 successful TaskCompleted events");
    assert!(got_synthesizing, "should see Synthesizing event");
    assert!(got_complete, "should see Complete event");
}

#[tokio::test]
async fn test_event_streaming_deadlock() {
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "deadlock-events".into(),
        tasks: vec![
            TaskNode {
                id: "a".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "a"}),
                depends_on: vec!["b".into()],
                read_keys: vec![],
                write_keys: vec![],
            },
            TaskNode {
                id: "b".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "b"}),
                depends_on: vec!["a".into()],
                read_keys: vec![],
                write_keys: vec![],
            },
        ],
    };
    let (tx, mut rx) = mpsc::channel(64);

    let _report =
        orch.execute_plan_internal(plan, Some(tx), Arc::new(TeamContext::new())).await.unwrap();

    // Should see Error event + 2 TaskCompleted (failed)
    let mut errors = 0u32;
    let mut failed_completions = 0u32;
    let mut got_complete = false;

    use tokio::time::{timeout, Duration};
    loop {
        match timeout(Duration::from_secs(2), rx.recv()).await {
            Ok(Some(event)) => match event {
                TeamEvent::Error { .. } => errors += 1,
                TeamEvent::TaskCompleted(ref r) => {
                    if !r.success {
                        failed_completions += 1;
                    }
                },
                TeamEvent::Complete(_) => {
                    got_complete = true;
                    break;
                },
                _ => {},
            },
            Ok(None) => break,
            Err(_) => break,
        }
    }

    assert_eq!(errors, 1, "deadlock should emit Error event");
    assert_eq!(
        failed_completions, 2,
        "both tasks should emit failed TaskCompleted"
    );
    assert!(got_complete, "should still emit Complete event");
}

// ── Delegation protocol tests ─────────────────────────────────

/// Scripted executor that can fail, succeed on the Nth call, or sleep.
/// Behavior is keyed by tool_id so delegation tests can exercise
/// retry, timeout, and fallback semantics deterministically.
struct ScriptedExecutor {
    calls: Arc<RwLock<HashMap<String, usize>>>,
}

#[async_trait::async_trait]
impl ToolExecutor for ScriptedExecutor {
    async fn execute(
        &self,
        tool_id: &str,
        _args: Vec<u8>,
        _fuel_limit: u64,
    ) -> Result<Vec<u8>, sisyphus_types::TypesError> {
        let count = {
            let mut m = self.calls.write().unwrap();
            let e = m.entry(tool_id.to_string()).or_insert(0);
            *e += 1;
            *e
        };
        match tool_id {
            // Always fails.
            "mock/fail" => Err(sisyphus_types::TypesError::InternalError(
                "scripted failure".into(),
            )),
            // Always fails with a deterministic signal (not retryable by policy).
            "mock/permission_denied" => Err(sisyphus_types::TypesError::InternalError(
                "permission denied".into(),
            )),
            // Fails on the first call, succeeds on the second.
            "mock/succeed_on_second" => {
                if count == 2 {
                    Ok(json!({"result": "recovered"}).to_string().into_bytes())
                } else {
                    Err(sisyphus_types::TypesError::InternalError(
                        "scripted temp failure".into(),
                    ))
                }
            },
            // Sleeps longer than a short timeout would allow.
            "mock/slow" => {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                Ok(json!({"result": "slow done"}).to_string().into_bytes())
            },
            _ => Ok(json!({"result": "ok"}).to_string().into_bytes()),
        }
    }
}

fn make_mock_orchestrator() -> TeamOrchestrator {
    let reg = make_registry();
    reg.register(
        "mock",
        AgentInfo {
            display_name: "Mock".into(),
            description: "Scripted".into(),
            tool_prefixes: vec!["mock/".into()],
            max_concurrency: 4,
        },
    );
    reg.register(
        "mock-fallback",
        AgentInfo {
            display_name: "Mock Fallback".into(),
            description: "Scripted fallback".into(),
            tool_prefixes: vec!["mock/".into()],
            max_concurrency: 4,
        },
    );
    let executor: Arc<dyn ToolExecutor> = Arc::new(ScriptedExecutor {
        calls: Arc::new(RwLock::new(HashMap::new())),
    });
    TeamOrchestrator::new(reg, executor, None)
}

fn delegation_task(args: serde_json::Value) -> TaskNode {
    TaskNode {
        id: "t_deleg".into(),
        agent_id: "mock".into(),
        tool_id: "mock/succeed_on_second".into(),
        args,
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    }
}

#[tokio::test]
async fn test_delegation_retry_succeeds_on_second_attempt() {
    let orch = make_mock_orchestrator();
    let task = delegation_task(json!({
        "_delegation": {"retries": 1}
    }));
    let report = orch
        .execute_plan(TeamPlan {
            goal_id: "retry".into(),
            tasks: vec![task],
        })
        .await
        .unwrap();

    assert!(report.success, "retry should recover from first failure");
    let result = &report.task_results[0];
    assert!(result.success);
    let output = result.output.as_ref().unwrap();
    // Primary agent recovered via retry.
    assert_eq!(output["_delegated_agent"], json!("mock"));
    assert_eq!(output["result"], json!("recovered"));
}

#[tokio::test]
async fn test_delegation_fallback_agent_takes_over() {
    let orch = make_mock_orchestrator();
    // Primary fails once; with retries=0 the fallback runs next and succeeds.
    let task = delegation_task(json!({
        "_delegation": {"retries": 0, "fallback_agents": ["mock-fallback"]}
    }));
    let report = orch
        .execute_plan(TeamPlan {
            goal_id: "fallback".into(),
            tasks: vec![task],
        })
        .await
        .unwrap();

    assert!(
        report.success,
        "fallback should take over after primary failure"
    );
    let result = &report.task_results[0];
    assert!(result.success);
    let output = result.output.as_ref().unwrap();
    assert_eq!(output["_delegated_agent"], json!("mock-fallback"));
    assert_eq!(output["result"], json!("recovered"));
}

#[tokio::test]
async fn test_delegation_timeout_counts_as_failure() {
    let orch = make_mock_orchestrator();
    let task = TaskNode {
        id: "t_timeout".into(),
        agent_id: "mock".into(),
        tool_id: "mock/slow".into(),
        args: json!({
            "_delegation": {"retries": 0, "timeout_ms": 50}
        }),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    };
    let report = orch
        .execute_plan(TeamPlan {
            goal_id: "timeout".into(),
            tasks: vec![task],
        })
        .await
        .unwrap();

    assert!(!report.success, "timed-out task should fail");
    let result = &report.task_results[0];
    assert!(!result.success);
    assert!(
        result.error.as_deref().unwrap_or("").contains("timed out"),
        "error should mention timeout, got: {:?}",
        result.error
    );
}

#[tokio::test]
async fn test_delegation_exhausts_retries_without_fallback() {
    let orch = make_mock_orchestrator();
    let task = TaskNode {
        id: "t_exhaust".into(),
        agent_id: "mock".into(),
        tool_id: "mock/fail".into(),
        args: json!({
            "_delegation": {"retries": 1}
        }),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    };
    let report = orch
        .execute_plan(TeamPlan {
            goal_id: "exhaust".into(),
            tasks: vec![task],
        })
        .await
        .unwrap();

    assert!(!report.success);
    let result = &report.task_results[0];
    assert!(!result.success);
    assert!(
        result.error.as_deref().unwrap_or("").contains("scripted failure"),
        "error should bubble up from the tool, got: {:?}",
        result.error
    );
}

#[tokio::test]
async fn test_delegation_skips_unregistered_fallback() {
    let orch = make_mock_orchestrator();
    // "nonexistent" is not registered; it must be filtered out during
    // pre-validation and the task should fail with the primary's error.
    let task = TaskNode {
        id: "t_skip".into(),
        agent_id: "mock".into(),
        tool_id: "mock/fail".into(),
        args: json!({
            "_delegation": {"retries": 0, "fallback_agents": ["nonexistent"]}
        }),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    };
    let report = orch
        .execute_plan(TeamPlan {
            goal_id: "skip".into(),
            tasks: vec![task],
        })
        .await
        .unwrap();

    assert!(!report.success);
    let result = &report.task_results[0];
    assert!(!result.success);
    assert!(
        result.error.as_deref().unwrap_or("").contains("scripted failure"),
        "unregistered fallback must not hide the primary error: {:?}",
        result.error
    );
}

#[test]
fn test_delegation_policy_from_args() {
    // Well-formed policy parses correctly from the task args convention.
    let policy = DelegationPolicy::from_args(&json!({
        "_delegation": {
            "retries": 2,
            "timeout_ms": 500,
            "fallback_agents": ["momus", "librarian"]
        }
    }));
    assert_eq!(policy.retries, 2);
    assert_eq!(policy.timeout_ms, Some(500));
    assert_eq!(policy.fallback_agents, vec!["momus", "librarian"]);

    // Absent key yields the default (no retries / timeout / fallbacks).
    let default = DelegationPolicy::from_args(&json!({}));
    assert_eq!(default, DelegationPolicy::default());

    // Malformed value falls back to the default rather than failing the task.
    let malformed = DelegationPolicy::from_args(&json!({"_delegation": "not-an-object"}));
    assert_eq!(malformed, DelegationPolicy::default());
}

#[tokio::test]
async fn test_parallel_write_conflict_is_detected_and_serialized() {
    // T3.4 / M1.3：同批任务写同一资源 → 产生冲突告警事件、记录串行化统计，且两个任务仍都执行
    let orch = make_orchestrator();
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "first"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec!["src/lib.rs".into()],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "second"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec!["src/lib.rs".into()],
        },
    ];
    let plan = TeamPlan {
        goal_id: "conflict".into(),
        tasks,
    };

    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let ctx = Arc::new(TeamContext::new());
    let report = orch.execute_plan_internal(plan, Some(tx), ctx).await.expect("计划应执行完成");

    assert_eq!(report.task_results.len(), 2, "两个任务都应执行");
    assert!(
        report.task_results.iter().all(|r| r.success),
        "冲突串行化后任务仍应成功"
    );
    // M1.3：报告级冲突统计可观测（S2 冲突压力场景的最小确定性断言）
    assert_eq!(report.conflict_stats.detected, 1, "应记录 1 次冲突检测");
    assert_eq!(report.conflict_stats.write_write, 1);
    assert_eq!(report.conflict_stats.read_write, 0);
    assert_eq!(report.conflict_stats.conflict_batches, 1);
    assert_eq!(
        report.conflict_stats.serialized_waves, 2,
        "同键写冲突应拆分为 2 个串行波次"
    );

    let mut conflicts = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let TeamEvent::ConflictDetected {
            kind,
            key,
            task_ids,
        } = event
        {
            conflicts.push((kind, key, task_ids));
        }
    }
    assert_eq!(conflicts.len(), 1, "应产生 1 个冲突告警");
    assert_eq!(conflicts[0].0, "write_write");
    assert_eq!(conflicts[0].1, "src/lib.rs");
    assert_eq!(conflicts[0].2.len(), 2, "告警应指出两个冲突任务");
}

#[tokio::test]
async fn test_parallel_read_write_conflict_is_detected() {
    // M0.3/S3（确定性子场景）：同批次读写同一资源应被检测并可观测（read-write 统计/事件）
    let orch = make_orchestrator();
    let tasks = vec![
        TaskNode {
            id: "reader".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "read shared state"}),
            depends_on: vec![],
            read_keys: vec!["src/lib.rs".into()],
            write_keys: vec![],
        },
        TaskNode {
            id: "writer".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "write shared state"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec!["src/lib.rs".into()],
        },
    ];
    let plan = TeamPlan {
        goal_id: "rw-conflict".into(),
        tasks,
    };

    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let ctx = Arc::new(TeamContext::new());
    let report = orch.execute_plan_internal(plan, Some(tx), ctx).await.expect("计划应执行完成");

    assert_eq!(report.task_results.len(), 2, "两个任务都应执行");
    assert!(
        report.task_results.iter().all(|r| r.success),
        "任务应可执行完成（冲突检测不等同于失败）"
    );
    assert_eq!(report.conflict_stats.detected, 1, "应记录 1 次冲突检测");
    assert_eq!(report.conflict_stats.write_write, 0);
    assert_eq!(report.conflict_stats.read_write, 1);
    assert_eq!(report.conflict_stats.conflict_batches, 1);

    let mut conflicts = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let TeamEvent::ConflictDetected {
            kind,
            key,
            task_ids,
        } = event
        {
            conflicts.push((kind, key, task_ids));
        }
    }
    assert_eq!(conflicts.len(), 1, "应产生 1 个读写冲突告警");
    assert_eq!(conflicts[0].0, "read_write");
    assert_eq!(conflicts[0].1, "src/lib.rs");
}

#[tokio::test]
async fn test_workspace_impact_recorded_for_pending_task() {
    // M1.2 深化：批次内任务写入影响后续待执行任务时，应发出 WorkspaceImpact 并按策略记录标记
    let orch = make_orchestrator();
    // batch 0: t1(write shared), t2(no conflict, gates t3) 并行
    // batch 1: t3(depends on t2) becomes ready and reads shared -> impacted by t1's write in batch 0
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "produce shared"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec!["shared".into()],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "independent gate"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec!["gate".into()],
        },
        TaskNode {
            id: "t3".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "consume shared after gate"}),
            depends_on: vec!["t2".into()],
            read_keys: vec!["shared".into()],
            write_keys: vec![],
        },
    ];
    let plan = TeamPlan {
        goal_id: "impact".into(),
        tasks,
    };

    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let ctx = Arc::new(TeamContext::new());
    ctx.set_workspace_impact_policy(crate::team::WorkspaceImpactPolicy::RecordAffected);
    let report =
        orch.execute_plan_internal(plan, Some(tx), ctx.clone()).await.expect("计划应执行完成");

    assert!(report.success);
    assert_eq!(report.task_results.len(), 3);
    assert_eq!(ctx.impacted_task_ids(), vec!["t3".to_string()]);
    let records = ctx.workspace_impact_records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].batch_index, 0);
    assert!(records[0].changed_paths.iter().any(|p| p == "shared"));
    assert_eq!(records[0].affected_task_ids, vec!["t3".to_string()]);

    let mut impacts = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let TeamEvent::WorkspaceImpact {
            batch_index,
            changed_paths,
            affected_task_ids,
        } = event
        {
            impacts.push((batch_index, changed_paths, affected_task_ids));
        }
    }
    assert_eq!(impacts.len(), 1, "应产生 1 次 WorkspaceImpact 事件");
    assert_eq!(impacts[0].0, 0);
    assert_eq!(impacts[0].2, vec!["t3".to_string()]);
}

#[tokio::test]
async fn test_workspace_impact_fail_affected_pending_strategy() {
    // M1.2 深化：FailAffectedPending 策略应将受影响的待执行任务定向标记为失败（可审计、可复现）
    let orch = make_orchestrator();
    let tasks = vec![
        TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "produce shared"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec!["shared".into()],
        },
        TaskNode {
            id: "t2".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "independent gate"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec!["gate".into()],
        },
        TaskNode {
            id: "t3".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "consume shared after gate"}),
            depends_on: vec!["t2".into()],
            read_keys: vec!["shared".into()],
            write_keys: vec![],
        },
    ];
    let plan = TeamPlan {
        goal_id: "impact-fail".into(),
        tasks,
    };

    let ctx = Arc::new(TeamContext::new());
    ctx.set_workspace_impact_policy(crate::team::WorkspaceImpactPolicy::FailAffectedPending);
    let report = orch.execute_plan_internal(plan, None, ctx.clone()).await.expect("计划应执行完成");

    assert!(!report.success, "受影响任务被定向失败后计划应失败");
    assert_eq!(report.task_results.len(), 3);
    let t3 = report.task_results.iter().find(|r| r.task_id == "t3").expect("t3 result");
    assert!(!t3.success);
    assert!(
        t3.error.as_deref().unwrap_or("").contains("workspace impact"),
        "error={:?}",
        t3.error
    );
    assert_eq!(ctx.impacted_task_ids(), vec!["t3".to_string()]);
    assert_eq!(ctx.workspace_impact_records().len(), 1);
    assert_eq!(report.workspace_impact_records.len(), 1);
}

/// 构造 M1.2 自动定向重跑用例：t3 在首批影响评估中被标记失败。
fn impact_retry_plan(goal_id: &str) -> TeamPlan {
    TeamPlan {
        goal_id: goal_id.to_string(),
        tasks: vec![
            TaskNode {
                id: "t1".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "produce shared"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec!["shared".into()],
            },
            TaskNode {
                id: "t2".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "independent gate"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec!["gate".into()],
            },
            TaskNode {
                id: "t3".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "consume shared after gate"}),
                depends_on: vec!["t2".into()],
                read_keys: vec!["shared".into()],
                write_keys: vec![],
            },
        ],
    }
}

#[tokio::test]
async fn test_impact_retry_recovers_failed_pending_task() {
    // M1.2 自动定向重跑：FailAffectedPending 标记的失败任务在重试轮次中恢复，
    // 已完成任务不重复调度，且发出可观测的 ImpactRetry 事件。
    let orch = make_orchestrator();
    let ctx = Arc::new(TeamContext::new());
    ctx.set_workspace_impact_policy(crate::team::WorkspaceImpactPolicy::FailAffectedPending);
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);

    let report = orch
        .execute_plan_with_impact_retry(impact_retry_plan("impact-retry"), Some(tx), ctx.clone(), 2)
        .await
        .expect("计划应执行完成");

    assert!(
        report.success,
        "自动重试后应全部成功: {:?}",
        report.task_results
    );
    assert_eq!(report.iterations, 2, "一次初始执行 + 一轮重试");
    assert_eq!(report.task_results.len(), 3);
    assert!(report.task_results.iter().all(|r| r.success));
    assert_eq!(ctx.workspace_impact_records().len(), 1);
    assert!(
        report.synthesis.as_deref().unwrap_or("").contains("impact-retry"),
        "synthesis 应标注自动重跑: {:?}",
        report.synthesis
    );

    let mut saw_impact_retry = false;
    let mut t1_started = 0usize;
    while let Ok(event) = rx.try_recv() {
        match event {
            TeamEvent::ImpactRetry { round, task_ids } => {
                saw_impact_retry = true;
                assert_eq!(round, 1);
                assert_eq!(task_ids, vec!["t3".to_string()]);
            },
            TeamEvent::TaskStarted { task_id, .. } if task_id == "t1" => t1_started += 1,
            _ => {},
        }
    }
    assert!(saw_impact_retry, "应发出 ImpactRetry 事件");
    assert_eq!(t1_started, 1, "已完成任务不应在重试轮次重复调度");
}

#[tokio::test]
async fn test_impact_retry_disabled_with_zero_rounds() {
    // 轮次为 0 时保持原有 FailAffectedPending 行为（不自动重跑）。
    let orch = make_orchestrator();
    let ctx = Arc::new(TeamContext::new());
    ctx.set_workspace_impact_policy(crate::team::WorkspaceImpactPolicy::FailAffectedPending);

    let report = orch
        .execute_plan_with_impact_retry(impact_retry_plan("impact-retry-off"), None, ctx.clone(), 0)
        .await
        .expect("计划应执行完成");

    assert!(!report.success);
    assert_eq!(report.iterations, 1);
    let t3 = report.task_results.iter().find(|r| r.task_id == "t3").expect("t3 result");
    assert!(!t3.success);
    assert!(t3.is_workspace_impact_failure());
    assert_eq!(ctx.workspace_impact_records().len(), 1);
}

#[tokio::test]
async fn test_impact_retry_skips_non_impact_failures() {
    // 非工作区影响类失败（如未知 agent）不应触发定向重跑。
    let orch = make_orchestrator();
    let ctx = Arc::new(TeamContext::new());
    ctx.set_workspace_impact_policy(crate::team::WorkspaceImpactPolicy::FailAffectedPending);
    let plan = TeamPlan {
        goal_id: "impact-retry-skip".into(),
        tasks: vec![TaskNode {
            id: "bad".into(),
            agent_id: "unknown-agent".into(),
            tool_id: "unknown/tool".into(),
            args: json!({}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        }],
    };

    let report = orch
        .execute_plan_with_impact_retry(plan, None, ctx.clone(), 3)
        .await
        .expect("计划应执行完成");

    assert!(!report.success);
    assert_eq!(report.iterations, 1, "非影响类失败不应触发重试轮次");
    assert_eq!(report.task_results.len(), 1);
    assert!(!report.task_results[0].is_workspace_impact_failure());
    assert!(ctx.workspace_impact_records().is_empty());
}

#[tokio::test]
async fn test_resume_plan_from_checkpoint_continues_remaining_tasks() {
    // M0.3/S5（最小可测中断恢复切片）：从检查点恢复后继续执行剩余任务
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "resume".into(),
        tasks: vec![
            TaskNode {
                id: "t1".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "first"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec![],
            },
            TaskNode {
                id: "t2".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "second"}),
                depends_on: vec!["t1".into()],
                read_keys: vec![],
                write_keys: vec![],
            },
        ],
    };
    let ctx = Arc::new(TeamContext::new());
    let t1 = TaskResult {
        task_id: "t1".into(),
        agent_id: "metis".into(),
        success: true,
        output: Some(json!({"ok": true})),
        error: None,
        duration_ms: 1,
    };
    let ckpt = crate::team::checkpoint::TeamCheckpoint::from_state(
        "resume",
        plan,
        vec![t1],
        crate::team::ConflictStats::default(),
        &ctx,
        0,
    );

    let report =
        orch.execute_plan_from_checkpoint(ckpt).await.expect("checkpoint resume should succeed");

    assert!(report.success);
    assert_eq!(report.task_results.len(), 2, "应包含已完成与恢复执行任务");
    assert!(report.task_results.iter().any(|r| r.task_id == "t1" && r.success));
    assert!(report.task_results.iter().any(|r| r.task_id == "t2" && r.success));
}

#[tokio::test]
async fn test_interrupt_recovery_via_persisted_checkpoint_file() {
    // M0.3/S5：模拟“中断后从持久化检查点恢复”——将中断点状态落盘后加载并续跑剩余任务
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "resume-file".into(),
        tasks: vec![
            TaskNode {
                id: "t1".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "done-before-interrupt"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec!["shared".into()],
            },
            TaskNode {
                id: "t2".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "after-restart"}),
                depends_on: vec!["t1".into()],
                read_keys: vec!["shared".into()],
                write_keys: vec![],
            },
        ],
    };
    let ctx = Arc::new(TeamContext::new());
    ctx.write("shared".into(), json!({"v": 1}), "t1");
    let t1 = TaskResult {
        task_id: "t1".into(),
        agent_id: "metis".into(),
        success: true,
        output: Some(json!({"ok": true})),
        error: None,
        duration_ms: 1,
    };
    let ckpt = crate::team::checkpoint::TeamCheckpoint::from_state(
        "resume-file",
        plan,
        vec![t1],
        crate::team::ConflictStats::default(),
        &ctx,
        ctx.workspace_changes().len(),
    );
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("team-checkpoint.json");
    ckpt.save_to_file(&path).expect("save checkpoint");
    assert!(path.exists());

    let loaded =
        crate::team::checkpoint::TeamCheckpoint::load_from_file(&path).expect("load checkpoint");
    assert_eq!(loaded.remaining_task_ids(), vec!["t2".to_string()]);

    let report = orch
        .execute_plan_from_checkpoint(loaded)
        .await
        .expect("resume from persisted checkpoint should succeed");
    assert!(report.success);
    assert_eq!(report.task_results.len(), 2);
    assert!(report.task_results.iter().any(|r| r.task_id == "t2" && r.success));
}

#[tokio::test]
async fn test_periodic_checkpoint_saved_during_execution() {
    // S5：周期性检查点持久化触发（每批次保存）在执行过程中产出可恢复快照
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "periodic-ckpt".into(),
        tasks: vec![
            TaskNode {
                id: "t1".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "a"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec![],
            },
            TaskNode {
                id: "t2".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "b"}),
                depends_on: vec!["t1".into()],
                read_keys: vec![],
                write_keys: vec![],
            },
        ],
    };
    let ctx = Arc::new(TeamContext::new());
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("periodic.json");

    let report = orch
        .execute_plan_with_resume_and_checkpoint(plan, None, ctx, None, Some(&path), None)
        .await
        .expect("execution with periodic checkpoint should succeed");
    assert!(report.success);
    assert!(path.exists(), "周期性检查点文件应已生成");

    let loaded = crate::team::checkpoint::TeamCheckpoint::load_from_file(&path)
        .expect("load periodic checkpoint");
    assert_eq!(loaded.goal_id, "periodic-ckpt");
    assert_eq!(loaded.completed_results.len(), 2);
}

#[tokio::test]
async fn test_interrupt_after_batches_returns_partial_report_and_resumable_checkpoint() {
    // S5：确定性中断注入——在指定批次后停止并返回部分报告，结合检查点可恢复执行
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "interrupt-inject".into(),
        tasks: vec![
            TaskNode {
                id: "t1".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "batch-1"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec![],
            },
            TaskNode {
                id: "t2".into(),
                agent_id: "metis".into(),
                tool_id: "metis/analyse".into(),
                args: json!({"request": "batch-2"}),
                depends_on: vec!["t1".into()],
                read_keys: vec![],
                write_keys: vec![],
            },
        ],
    };
    let ctx = Arc::new(TeamContext::new());
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("interrupt.json");

    let partial = orch
        .execute_plan_with_resume_and_checkpoint(
            plan.clone(),
            None,
            ctx,
            None,
            Some(&path),
            Some(1),
        )
        .await
        .expect("interrupted execution should return partial report");

    assert!(!partial.success, "中断后的部分报告应标记为未成功完成");
    assert_eq!(partial.task_results.len(), 1, "应仅完成第一批任务");
    assert!(partial.task_results.iter().any(|r| r.task_id == "t1" && r.success));
    assert!(partial.synthesis.as_deref().unwrap_or("").contains("Interrupted"));
    assert!(path.exists(), "中断时应保存检查点");

    let ckpt = crate::team::checkpoint::TeamCheckpoint::load_from_file(&path)
        .expect("load interrupted checkpoint");
    assert_eq!(ckpt.remaining_task_ids(), vec!["t2".to_string()]);

    let resumed = orch
        .execute_plan_from_checkpoint(ckpt)
        .await
        .expect("resume after interrupt should succeed");
    assert!(resumed.success);
    assert_eq!(resumed.task_results.len(), 2);
    assert!(resumed.task_results.iter().any(|r| r.task_id == "t2" && r.success));
}

#[tokio::test]
async fn test_resume_is_idempotent_when_all_tasks_already_completed() {
    // S5 幂等性（调度层）：已完成任务在恢复时不应被重复调度，结果保持一致
    let orch = make_orchestrator();
    let plan = TeamPlan {
        goal_id: "idempotent".into(),
        tasks: vec![TaskNode {
            id: "t1".into(),
            agent_id: "metis".into(),
            tool_id: "metis/analyse".into(),
            args: json!({"request": "done"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        }],
    };
    let ctx = Arc::new(TeamContext::new());
    let t1 = TaskResult {
        task_id: "t1".into(),
        agent_id: "metis".into(),
        success: true,
        output: Some(json!({"ok": true})),
        error: None,
        duration_ms: 5,
    };
    let ckpt = crate::team::checkpoint::TeamCheckpoint::from_state(
        "idempotent",
        plan,
        vec![t1.clone()],
        crate::team::ConflictStats::default(),
        &ctx,
        0,
    );
    let report = orch
        .execute_plan_from_checkpoint(ckpt)
        .await
        .expect("resume with all tasks completed should succeed");
    assert!(report.success);
    assert_eq!(report.task_results.len(), 1);
    assert_eq!(report.task_results[0].task_id, "t1");
    assert_eq!(report.task_results[0].output, t1.output);
}

// ── M1.2 非 CLI 路径工作区变更注入（请求级作用域） ──────────────────

fn make_file_ops_registry() -> Arc<AgentRegistry> {
    let reg = make_registry();
    reg.register(
        "file-ops",
        AgentInfo {
            display_name: "File Ops".into(),
            description: "Builtin file tools".into(),
            tool_prefixes: vec!["file_".into()],
            max_concurrency: 4,
        },
    );
    reg
}

fn file_write_plan(goal_id: &str, task_id: &str, path: &str) -> TeamPlan {
    TeamPlan {
        goal_id: goal_id.to_string(),
        tasks: vec![TaskNode {
            id: task_id.to_string(),
            agent_id: "file-ops".into(),
            tool_id: "file_write".into(),
            args: json!({"path": path, "content": "hello"}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        }],
    }
}

fn sink_recorded_paths(context: &TeamContext) -> Vec<String> {
    context
        .workspace_changes()
        .into_iter()
        .filter(|c| c.source.as_deref() == Some("tool:file_mutation_sink"))
        .map(|c| c.path)
        .collect()
}

#[tokio::test]
async fn scoped_file_mutation_context_records_tool_writes_and_impact() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("scoped.txt").to_string_lossy().to_string();

    let context = Arc::new(TeamContext::new());
    context.set_workspace_impact_policy(crate::team::WorkspaceImpactPolicy::RecordAffected);
    let orchestrator = TeamOrchestrator::new(make_file_ops_registry(), make_executor(), None)
        .with_file_mutation_context(context.clone());
    let plan = TeamPlan {
        goal_id: "scoped-file-writes".into(),
        tasks: vec![
            TaskNode {
                id: "write".into(),
                agent_id: "file-ops".into(),
                tool_id: "file_write".into(),
                args: json!({"path": file_path, "content": "hello"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec![],
            },
            TaskNode {
                id: "read".into(),
                agent_id: "file-ops".into(),
                tool_id: "file_read".into(),
                args: json!({"path": file_path}),
                depends_on: vec!["write".into()],
                read_keys: vec![],
                write_keys: vec![],
            },
        ],
    };

    let report =
        orchestrator.execute_plan_with_context(plan, context.clone()).await.expect("execute plan");
    assert!(report.success, "report: {report:?}");
    assert_eq!(
        std::fs::read_to_string(&file_path).expect("read written file"),
        "hello"
    );
    assert_eq!(sink_recorded_paths(&context), vec![file_path.clone()]);
    assert!(
        report.workspace_impact_records.iter().any(|r| r.changed_paths.contains(&file_path)
            && r.affected_task_ids.iter().any(|id| id == "read")),
        "影响的待执行任务应进入审计记录: {:?}",
        report.workspace_impact_records
    );
}

#[tokio::test]
async fn file_mutation_context_scopes_are_isolated_across_concurrent_executions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path_a = dir.path().join("a.txt").to_string_lossy().to_string();
    let path_b = dir.path().join("b.txt").to_string_lossy().to_string();
    let path_plain = dir.path().join("plain.txt").to_string_lossy().to_string();

    let base = TeamOrchestrator::new(make_file_ops_registry(), make_executor(), None);
    let ctx_a = Arc::new(TeamContext::new());
    let ctx_b = Arc::new(TeamContext::new());
    let orch_a = base.with_file_mutation_context(ctx_a.clone());
    let orch_b = base.with_file_mutation_context(ctx_b.clone());

    let (res_a, res_b) = tokio::join!(
        orch_a.execute_plan_with_context(file_write_plan("ga", "ta", &path_a), ctx_a.clone()),
        orch_b.execute_plan_with_context(file_write_plan("gb", "tb", &path_b), ctx_b.clone()),
    );
    assert!(res_a.expect("scoped run a").success);
    assert!(res_b.expect("scoped run b").success);

    assert_eq!(sink_recorded_paths(&ctx_a), vec![path_a.clone()]);
    assert_eq!(sink_recorded_paths(&ctx_b), vec![path_b.clone()]);
    assert_eq!(std::fs::read_to_string(&path_a).expect("read a"), "hello");
    assert_eq!(std::fs::read_to_string(&path_b).expect("read b"), "hello");

    // 未装饰的共享编排器不受请求级包装影响。
    let ctx_plain = Arc::new(TeamContext::new());
    let plain =
        base.execute_plan_with_context(file_write_plan("gp", "tp", &path_plain), ctx_plain.clone());
    assert!(plain.await.expect("plain run").success);
    assert!(sink_recorded_paths(&ctx_plain).is_empty());
}

// ── M2.1 根因导向自动定向重跑（跨路径一致接线） ──────────────────

fn make_recovery_mock_orchestrator(calls: Arc<RwLock<HashMap<String, usize>>>) -> TeamOrchestrator {
    let reg = make_registry();
    reg.register(
        "mock",
        AgentInfo {
            display_name: "Mock".into(),
            description: "Scripted".into(),
            tool_prefixes: vec!["mock/".into()],
            max_concurrency: 4,
        },
    );
    let executor: Arc<dyn ToolExecutor> = Arc::new(ScriptedExecutor { calls });
    TeamOrchestrator::new(reg, executor, None)
}

fn recovery_task(id: &str, tool_id: &str) -> TaskNode {
    TaskNode {
        id: id.into(),
        agent_id: "mock".into(),
        tool_id: tool_id.into(),
        args: json!({}),
        depends_on: vec![],
        read_keys: vec![],
        write_keys: vec![],
    }
}

#[tokio::test]
async fn recovery_retry_retries_transient_but_not_deterministic_failures() {
    let calls = Arc::new(RwLock::new(HashMap::new()));
    let orch = make_recovery_mock_orchestrator(calls.clone());
    let plan = TeamPlan {
        goal_id: "recovery-retry".into(),
        tasks: vec![
            recovery_task("transient", "mock/succeed_on_second"),
            recovery_task("deterministic", "mock/permission_denied"),
        ],
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .execute_plan_with_recovery_retry(plan, Some(tx), Arc::new(TeamContext::new()), 2)
        .await
        .expect("计划应执行完成");

    assert_eq!(report.iterations, 2, "一次初始执行 + 一轮根因定向重试");
    assert!(!report.success, "确定性失败任务不应被放大为成功");
    let transient =
        report.task_results.iter().find(|r| r.task_id == "transient").expect("transient result");
    assert!(transient.success, "瞬时/未知类失败应在定向重试后恢复");
    let deterministic = report
        .task_results
        .iter()
        .find(|r| r.task_id == "deterministic")
        .expect("deterministic result");
    assert!(!deterministic.success, "确定性失败应保持失败");

    let counts = calls.read().unwrap();
    assert_eq!(counts.get("mock/succeed_on_second"), Some(&2));
    assert_eq!(
        counts.get("mock/permission_denied"),
        Some(&1),
        "确定性失败不得重跑"
    );
    drop(counts);

    let mut retries: Vec<(usize, Vec<String>)> = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let TeamEvent::RecoveryRetry { round, task_ids } = event {
            retries.push((round, task_ids));
        }
    }
    assert_eq!(retries, vec![(1usize, vec!["transient".to_string()])]);
    assert!(
        report.synthesis.as_deref().unwrap_or("").contains("[recovery-retry]"),
        "synthesis 应标注根因定向重跑: {:?}",
        report.synthesis
    );
}

#[tokio::test]
async fn recovery_retry_zero_rounds_keeps_single_attempt() {
    let calls = Arc::new(RwLock::new(HashMap::new()));
    let orch = make_recovery_mock_orchestrator(calls.clone());
    let plan = TeamPlan {
        goal_id: "recovery-retry-off".into(),
        tasks: vec![recovery_task("transient", "mock/succeed_on_second")],
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .execute_plan_with_recovery_retry(plan, Some(tx), Arc::new(TeamContext::new()), 0)
        .await
        .expect("计划应执行完成");

    assert!(!report.success);
    assert_eq!(report.iterations, 1, "0 轮时不应追加重试轮次");
    assert_eq!(
        calls.read().unwrap().get("mock/succeed_on_second"),
        Some(&1)
    );
    while let Ok(event) = rx.try_recv() {
        assert!(
            !matches!(event, TeamEvent::RecoveryRetry { .. }),
            "0 轮时不应发出 RecoveryRetry 事件"
        );
    }
}

#[tokio::test]
async fn recovery_retry_caps_at_max_rounds() {
    let calls = Arc::new(RwLock::new(HashMap::new()));
    let orch = make_recovery_mock_orchestrator(calls.clone());
    let plan = TeamPlan {
        goal_id: "recovery-retry-cap".into(),
        tasks: vec![recovery_task("always", "mock/fail")],
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .execute_plan_with_recovery_retry(plan, Some(tx), Arc::new(TeamContext::new()), 2)
        .await
        .expect("计划应执行完成");

    assert!(!report.success);
    assert_eq!(report.iterations, 3, "一次初始执行 + 上限 2 轮重试");
    assert_eq!(calls.read().unwrap().get("mock/fail"), Some(&3));

    let mut rounds: Vec<usize> = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let TeamEvent::RecoveryRetry { round, task_ids } = event {
            assert_eq!(task_ids, vec!["always".to_string()]);
            rounds.push(round);
        }
    }
    assert_eq!(rounds, vec![1, 2], "每轮重试前各发一次 RecoveryRetry 事件");
}

// ── M2.1 LLM 驱动诊断/修复闭环（LLM remediation） ──────────────────

struct RemediationExecutor {
    calls: Arc<RwLock<HashMap<String, usize>>>,
    fixed: Arc<std::sync::atomic::AtomicBool>,
}

#[async_trait::async_trait]
impl ToolExecutor for RemediationExecutor {
    async fn execute(
        &self,
        tool_id: &str,
        _args: Vec<u8>,
        _fuel_limit: u64,
    ) -> Result<Vec<u8>, sisyphus_types::TypesError> {
        {
            let mut m = self.calls.write().unwrap();
            *m.entry(tool_id.to_string()).or_insert(0) += 1;
        }
        match tool_id {
            "mock/flaky_until_fix" => {
                if self.fixed.load(std::sync::atomic::Ordering::SeqCst) {
                    Ok(json!({"result": "fixed"}).to_string().into_bytes())
                } else {
                    Err(sisyphus_types::TypesError::InternalError(
                        "scripted temp failure".into(),
                    ))
                }
            },
            "mock/apply_fix" => {
                self.fixed.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(json!({"result": "fix applied"}).to_string().into_bytes())
            },
            "mock/noop" => Ok(json!({"result": "noop"}).to_string().into_bytes()),
            _ => Ok(json!({"result": "ok"}).to_string().into_bytes()),
        }
    }
}

struct RemediationLlm {
    response: String,
    prompts: Arc<RwLock<Vec<String>>>,
}

#[async_trait::async_trait]
impl LlmClient for RemediationLlm {
    async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
        self.prompts.write().unwrap().push(prompt.to_string());
        Ok(self.response.clone())
    }

    async fn chat(
        &self,
        system: &str,
        user: &str,
        _json_mode: bool,
    ) -> Result<String, sisyphus_types::TypesError> {
        self.prompts.write().unwrap().push(format!("{system}\n{user}"));
        Ok(self.response.clone())
    }

    fn get_params_for(&self, _agent_id: &str) -> (String, String, String) {
        (
            "default".to_string(),
            "default".to_string(),
            "default".to_string(),
        )
    }

    fn breaker(&self) -> CircuitBreaker {
        CircuitBreaker::default()
    }
}

fn make_remediation_orchestrator(
    response: &str,
) -> (
    TeamOrchestrator,
    Arc<RwLock<HashMap<String, usize>>>,
    Arc<std::sync::atomic::AtomicBool>,
    Arc<RwLock<Vec<String>>>,
) {
    let reg = make_registry();
    reg.register(
        "mock",
        AgentInfo {
            display_name: "Mock".into(),
            description: "Scripted remediation".into(),
            tool_prefixes: vec!["mock/".into()],
            max_concurrency: 4,
        },
    );
    let calls = Arc::new(RwLock::new(HashMap::new()));
    let fixed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let executor: Arc<dyn ToolExecutor> = Arc::new(RemediationExecutor {
        calls: calls.clone(),
        fixed: fixed.clone(),
    });
    let prompts = Arc::new(RwLock::new(Vec::new()));
    let llm: Arc<dyn LlmClient> = Arc::new(RemediationLlm {
        response: response.to_string(),
        prompts: prompts.clone(),
    });
    let orch = TeamOrchestrator::new(reg, executor, Some(llm));
    (orch, calls, fixed, prompts)
}

fn remediation_plan(goal_id: &str, tool_id: &str) -> TeamPlan {
    TeamPlan {
        goal_id: goal_id.into(),
        tasks: vec![TaskNode {
            id: "t1".into(),
            agent_id: "mock".into(),
            tool_id: tool_id.into(),
            args: json!({}),
            depends_on: vec![],
            read_keys: vec![],
            write_keys: vec![],
        }],
    }
}

const APPLY_FIX_RESPONSE: &str = r#"{
    "diagnosis": "flaky until fix",
    "tasks": [{
        "id": "apply_fix",
        "agent": "mock",
        "tool_id": "mock/apply_fix",
        "args": {},
        "depends_on": [],
        "read_keys": ["src/lib.rs"],
        "write_keys": ["src/lib.rs"]
    }]
}"#;

#[tokio::test]
async fn llm_remediation_proposes_fix_tasks_and_recovers_failure() {
    let (orch, calls, fixed, prompts) = make_remediation_orchestrator(APPLY_FIX_RESPONSE);
    let plan = remediation_plan("llm-remediation", "mock/flaky_until_fix");
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .execute_plan_with_llm_remediation(plan, Some(tx), Arc::new(TeamContext::new()), 1)
        .await
        .expect("执行应完成");

    assert!(
        report.success,
        "补救任务 + 定向重试后应恢复成功: {report:?}"
    );
    assert_eq!(report.iterations, 2, "一次初始执行 + 一轮 LLM 补救");
    assert_eq!(
        report.task_results.len(),
        2,
        "原任务 + 补救任务都应进入报告"
    );
    assert!(
        report.task_results.iter().any(|r| r.task_id == "llm_fix_r1_apply_fix" && r.success),
        "补救任务应执行并合并进报告: {:?}",
        report.task_results
    );
    let original = report.task_results.iter().find(|r| r.task_id == "t1").expect("原任务结果");
    assert!(original.success, "原失败任务应在补救后定向重试成功");

    let counts = calls.read().unwrap();
    assert_eq!(
        counts.get("mock/flaky_until_fix"),
        Some(&2),
        "初始失败 + 补救后重试"
    );
    assert_eq!(counts.get("mock/apply_fix"), Some(&1), "补救任务执行一次");
    drop(counts);
    assert!(fixed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(
        report.synthesis.as_deref().unwrap_or("").contains("[llm-remediation]"),
        "synthesis 应标注 LLM 补救: {:?}",
        report.synthesis
    );

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let TeamEvent::LlmRemediation {
            round,
            failed_task_ids,
            remediation_task_count,
        } = ev
        {
            events.push((round, failed_task_ids, remediation_task_count));
        }
    }
    assert_eq!(
        events,
        vec![(1usize, vec!["t1".to_string()], 1usize)],
        "应广播一次 LlmRemediation 事件"
    );

    let prompt = prompts.read().unwrap().join("\n");
    assert!(
        prompt.contains("scripted temp failure"),
        "诊断提示词应包含失败任务信息: {prompt}"
    );
}

#[tokio::test]
async fn llm_remediation_zero_rounds_keeps_single_attempt() {
    let (orch, calls, fixed, _prompts) = make_remediation_orchestrator(APPLY_FIX_RESPONSE);
    let plan = remediation_plan("llm-remediation-off", "mock/flaky_until_fix");
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .execute_plan_with_llm_remediation(plan, Some(tx), Arc::new(TeamContext::new()), 0)
        .await
        .expect("执行应完成");

    assert!(!report.success);
    assert_eq!(report.iterations, 1, "0 轮时不追加重试轮次");
    assert_eq!(calls.read().unwrap().get("mock/flaky_until_fix"), Some(&1));
    assert!(!fixed.load(std::sync::atomic::Ordering::SeqCst));
    while let Ok(ev) = rx.try_recv() {
        assert!(
            !matches!(ev, TeamEvent::LlmRemediation { .. }),
            "0 轮时不应发出 LlmRemediation 事件"
        );
    }
}

#[tokio::test]
async fn llm_remediation_without_planner_llm_is_noop() {
    let calls = Arc::new(RwLock::new(HashMap::new()));
    let orch = make_recovery_mock_orchestrator(calls.clone());
    let plan = TeamPlan {
        goal_id: "llm-remediation-no-llm".into(),
        tasks: vec![recovery_task("always", "mock/fail")],
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .execute_plan_with_llm_remediation(plan, Some(tx), Arc::new(TeamContext::new()), 2)
        .await
        .expect("无 planner LLM 时应安全退化为普通执行");

    assert!(!report.success);
    assert_eq!(report.iterations, 1);
    assert_eq!(calls.read().unwrap().get("mock/fail"), Some(&1));
    while let Ok(ev) = rx.try_recv() {
        assert!(!matches!(ev, TeamEvent::LlmRemediation { .. }));
    }
}

#[tokio::test]
async fn llm_remediation_malformed_response_stops_gracefully() {
    let (orch, calls, fixed, _prompts) = make_remediation_orchestrator("not json at all");
    let plan = remediation_plan("llm-remediation-bad-json", "mock/flaky_until_fix");
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .execute_plan_with_llm_remediation(plan, Some(tx), Arc::new(TeamContext::new()), 2)
        .await
        .expect("LLM 解析失败不应把执行放大为 Err");

    assert!(!report.success);
    assert_eq!(report.iterations, 1, "解析失败时应停止补救，不伪造轮次");
    assert_eq!(calls.read().unwrap().get("mock/flaky_until_fix"), Some(&1));
    assert!(!fixed.load(std::sync::atomic::Ordering::SeqCst));
    while let Ok(ev) = rx.try_recv() {
        assert!(!matches!(ev, TeamEvent::LlmRemediation { .. }));
    }
}

#[tokio::test]
async fn llm_remediation_respects_max_rounds() {
    let response = r#"{"diagnosis":"noop","tasks":[{"id":"noop","agent":"mock","tool_id":"mock/noop","args":{},"depends_on":[]}]}"#;
    let (orch, calls, fixed, _prompts) = make_remediation_orchestrator(response);
    let plan = remediation_plan("llm-remediation-cap", "mock/flaky_until_fix");
    let report = orch
        .execute_plan_with_llm_remediation(plan, None, Arc::new(TeamContext::new()), 2)
        .await
        .expect("执行应完成");

    assert!(!report.success, "无效补救不应被放大为成功");
    assert_eq!(report.iterations, 3, "一次初始执行 + 上限 2 轮补救");
    let counts = calls.read().unwrap();
    assert_eq!(
        counts.get("mock/flaky_until_fix"),
        Some(&3),
        "初始 + 每轮定向重试"
    );
    assert_eq!(counts.get("mock/noop"), Some(&2), "每轮执行一次补救任务");
    drop(counts);
    assert!(!fixed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(
        report.task_results.iter().any(|r| r.task_id == "llm_fix_r1_noop")
            && report.task_results.iter().any(|r| r.task_id == "llm_fix_r2_noop"),
        "两轮补救任务结果都应保留: {:?}",
        report.task_results
    );
}

#[tokio::test]
async fn llm_remediation_skips_oversized_proposal() {
    // 9 个补救任务 > 上限 8：整份补救计划跳过（预算保护），保持原报告。
    let tasks: Vec<serde_json::Value> = (0..9)
        .map(|i| {
            json!({
                "id": format!("fix{i}"),
                "agent": "mock",
                "tool_id": "mock/noop",
                "args": {},
                "depends_on": []
            })
        })
        .collect();
    let response = json!({"diagnosis": "too many", "tasks": tasks}).to_string();
    let (orch, calls, _fixed, _prompts) = make_remediation_orchestrator(&response);
    let plan = remediation_plan("llm-remediation-cap-tasks", "mock/flaky_until_fix");
    let report = orch
        .execute_plan_with_llm_remediation(plan, None, Arc::new(TeamContext::new()), 1)
        .await
        .expect("执行应完成");

    assert!(!report.success);
    assert_eq!(report.iterations, 1);
    assert_eq!(calls.read().unwrap().get("mock/flaky_until_fix"), Some(&1));
    assert_eq!(
        calls.read().unwrap().get("mock/noop"),
        None,
        "超限补救计划不得执行"
    );
}

#[tokio::test]
async fn llm_remediation_uses_verification_failure_when_no_task_failed() {
    let (orch, calls, fixed, prompts) = make_remediation_orchestrator(APPLY_FIX_RESPONSE);
    let plan = remediation_plan("llm-remediation-verify", "mock/ok");
    let report = orch
        .execute_plan_with_resume(plan.clone(), None, Arc::new(TeamContext::new()), None)
        .await
        .expect("初始执行应成功");
    assert!(report.success, "初始任务本身成功");
    prompts.write().unwrap().clear();

    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    let report = orch
        .remediate_plan_failures(
            &plan,
            report,
            Some(tx),
            Arc::new(TeamContext::new()),
            1,
            Some("cargo test failed: assertion `left == right`"),
        )
        .await
        .expect("补救应完成");

    assert!(report.success, "补救任务成功后报告应成功: {report:?}");
    assert_eq!(report.iterations, 2);
    assert_eq!(calls.read().unwrap().get("mock/apply_fix"), Some(&1));
    assert!(fixed.load(std::sync::atomic::Ordering::SeqCst));
    assert!(
        report.task_results.iter().any(|r| r.task_id == "llm_fix_r1_apply_fix"),
        "验证失败触发的补救任务应合并进报告: {:?}",
        report.task_results
    );

    let joined = prompts.read().unwrap().join("\n");
    assert!(
        joined.contains("assertion `left == right`"),
        "诊断提示词应包含验证失败输出: {joined}"
    );

    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        if let TeamEvent::LlmRemediation {
            round,
            failed_task_ids,
            remediation_task_count,
        } = ev
        {
            events.push((round, failed_task_ids, remediation_task_count));
        }
    }
    assert_eq!(
        events,
        vec![(1usize, Vec::<String>::new(), 1usize)],
        "仅验证失败无任务失败时 failed_task_ids 应为空"
    );
}
