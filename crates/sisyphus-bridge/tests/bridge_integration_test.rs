//! Full gRPC integration tests for the Sisyphus Bridge.
//!
//! These tests spin up a real gRPC server backed by `MySisyphusBridge`
//! with a minimal in-memory configuration, then connect as a client and
//! exercise every RPC method defined in `bridge.proto`.
//!
//! # CI note
//!
//! The bridge's default features enable `sisyphus-sandbox` (wasmtime).
//! Run these tests in isolation (`-p sisyphus-bridge`) to avoid OOM.
//! With `--no-default-features`, the sandbox is replaced by noop stubs.

use sisyphus_bridge::bridge_service::MySisyphusBridge;
use sisyphus_bridge_api::sisyphus_bridge_client::SisyphusBridgeClient;
use sisyphus_bridge_api::sisyphus_bridge_server::SisyphusBridgeServer;
use sisyphus_bridge_api::{
    AddMessageRequest, BreakerMetricsRequest, DecomposeGoalRequest, ExecuteSopRequest,
    ExecuteToolRequest, HealthCheckRequest, InstallSkillRequest, LearningInsightsRequest,
    ListAgentsRequest, ListBenchmarksRequest, ListPluginsRequest, ListSkillsRequest,
    ListSoPsRequest, ListToolsRequest, LoadPluginRequest, RemoveSkillRequest, ShowSkillRequest,
    UnloadPluginRequest,
};
use sisyphus_tools_llm::metis::DummyLlmClient;
use sisyphus_types::Config;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tokio_stream::StreamExt;
use tonic::transport::Server;

/// Helper: create a minimal config + shared bridge, then return
/// a connected client and the server handle.
async fn setup_bridge() -> (
    SisyphusBridgeClient<tonic::transport::Channel>,
    tokio::task::JoinHandle<()>,
) {
    let (_, client, server) = setup_bridge_with_kernel().await;
    (client, server)
}

/// 保留桥接实例，供测试通过公开内核接口准备数据和检查持久化结果。
async fn setup_bridge_with_kernel() -> (
    MySisyphusBridge,
    SisyphusBridgeClient<tonic::transport::Channel>,
    tokio::task::JoinHandle<()>,
) {
    let mut config = Config::default();
    config.cache.database_url = "sqlite::memory:".to_string();
    config.sandbox.wasm_tools_dir = "tests/wasm_tools".to_string();
    // Skill registry 默认指向 https://registry.sisyphus.ai。测试不应依赖
    // 外部网络：本机/CI 若有 HTTP 代理或 DNS 缓慢，install_skill 的
    // `reqwest::Client`（未设超时）会长时间挂起——2026-12-05 的 flaky 扫描
    // 实测两个实例并发时卡在 test_negative_install_skill_invalid_name
    // 超过 180s。用一个 reqwest 会立即拒绝的非法 scheme：不产生任何网络
    // 请求，也不依赖本机端口是否被防火墙黑洞。
    config.registry.registry_url = "invalid://registry".to_string();
    // 关键：DummyLlmClient 没有 embedding 凭据，
    // 显式允许 dummy embedding 避免桥接启动失败。
    config.llm.embedding.allow_dummy_embeddings = true;
    config.llm.embedding.provider = "dummy".into();
    // 工具轨默认拒绝危险工具；集成用例需真实 bash_exec，用例须显式放行。
    config.tool_allow_dangerous = vec!["bash_exec".to_string()];
    let shared_config = Arc::new(RwLock::new(config));

    let bridge = MySisyphusBridge::new(shared_config, Some(Arc::new(DummyLlmClient)), None)
        .await
        .expect("Failed to create bridge");

    let listener =
        tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("Failed to bind listener");
    let addr = listener.local_addr().expect("Failed to get local addr");
    let server_addr = format!("http://{}", addr);

    let bridge_clone = bridge.clone();
    let server_handle = tokio::spawn(async move {
        Server::builder()
            .add_service(SisyphusBridgeServer::new(bridge_clone))
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener))
            .await
            .expect("Server failed");
    });

    let client =
        SisyphusBridgeClient::connect(server_addr).await.expect("Failed to connect client");

    (bridge, client, server_handle)
}

// ── Core RPCs ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn test_health_check() {
    let (mut client, server) = setup_bridge().await;
    let response = client.health_check(HealthCheckRequest {}).await.expect("HealthCheck failed");
    let inner = response.into_inner();
    assert_eq!(inner.status, "SERVING");
    assert!(!inner.version.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_list_sops_empty() {
    let (mut client, server) = setup_bridge().await;
    let response = client.list_so_ps(ListSoPsRequest {}).await.expect("ListSoPs failed");
    assert!(response.into_inner().sops.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_execute_sop_missing() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_sop(ExecuteSopRequest {
            sop_id: "nonexistent".to_string(),
            args: HashMap::new(),
        })
        .await;
    // 不存在的 SOP：`load_sop` 失败后 `run_execution` 会合成一个单节点图，
    // 节点 tool_id 无 `builtin:` 前缀 → 落到 default 执行器。无 sandbox 时
    // default 是 `NoopToolExecutor`，节点必然执行失败。
    //
    // 内核现在会把这个失败如实上报（`CoreError::AllIterationsPivoted`），
    // 而不是伪装成 `status="SUCCESS"`。因此本用例断言的是
    // **错误被如实传递**，而不是某个具体业务结局：
    //
    // - 若将来 default 执行器能真正执行（如启用了 sandbox），Ok 分支仍成立；
    // - 当前无 sandbox 环境下，应收到 `Code::Internal` 业务错误。
    //
    // 两者都合法。真正要防的是 panic / 传输层错误 / 服务崩溃。
    match response {
        Ok(resp) => {
            let inner = resp.into_inner();
            assert_eq!(
                inner.status, "SUCCESS",
                "SOP 执行成功时状态必须为 SUCCESS: {}",
                inner.result
            );
        },
        Err(e) => {
            assert_eq!(
                e.code(),
                tonic::Code::Internal,
                "失败必须是可解释的业务错误，否则可能死锁或服务崩溃: {e:?}"
            );
            assert!(
                e.message().contains("ended in StrategicPivot without any real execution result"),
                "内核应如实上报 StrategicPivot 全程零真实产出，实际: {e:?}"
            );
        },
    }
    server.abort();
}

// ── List RPCs ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn test_list_agents() {
    let (mut client, server) = setup_bridge().await;
    let response = client.list_agents(ListAgentsRequest {}).await.expect("ListAgents failed");
    // Bridge registers builtin agents; at minimum metis, librarian, etc.
    let agents = response.into_inner().agents;
    assert!(!agents.is_empty(), "Expected at least one registered agent");
    eprintln!(
        "Agents: {:?}",
        agents.iter().map(|a| &a.agent_id).collect::<Vec<_>>()
    );
    server.abort();
}

#[tokio::test]
async fn test_list_tools() {
    let (mut client, server) = setup_bridge().await;
    let response = client.list_tools(ListToolsRequest {}).await.expect("ListTools failed");
    let tools = response.into_inner().tools;
    assert!(!tools.is_empty(), "Expected at least builtin tools");
    // Verify a well-known tool exists
    assert!(
        tools.iter().any(|t| t.tool_id == "builtin:file_read"),
        "Expected builtin:file_read in tool list"
    );
    server.abort();
}

#[tokio::test]
async fn test_list_skills_empty() {
    let (mut client, server) = setup_bridge().await;
    let response =
        client.list_skills(ListSkillsRequest { remote: false }).await.expect("ListSkills failed");
    assert!(response.into_inner().skills.is_empty());
    server.abort();
}

// ── Skill RPCs (remote-only with DummyLlmClient) ─────────────────────────

#[tokio::test]
async fn test_show_skill_not_found() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .show_skill(ShowSkillRequest {
            name: "nonexistent_skill".into(),
        })
        .await
        .expect("ShowSkill failed");
    assert!(!response.into_inner().found);
    server.abort();
}

#[tokio::test]
async fn test_install_skill_with_dummy_llm() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .install_skill(InstallSkillRequest {
            skill_id: "nonexistent_skill".into(),
        })
        .await
        .expect("InstallSkill failed");
    let inner = response.into_inner();
    // With DummyLlmClient, remote skill registry calls fail gracefully
    assert!(!inner.success || !inner.name.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_remove_skill_nonexistent() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .remove_skill(RemoveSkillRequest {
            name: "nonexistent_skill".into(),
        })
        .await
        .expect("RemoveSkill failed");
    let inner = response.into_inner();
    // The skill registry is idempotent: removing a nonexistent skill returns success.
    // We verify the operation completes without error.
    eprintln!("RemoveSkill result: success={}", inner.success);
    server.abort();
}

// ── Plugin RPCs ───────────────────────────────────────────────────────────

#[tokio::test]
async fn test_list_plugins_empty() {
    let (mut client, server) = setup_bridge().await;
    let response = client.list_plugins(ListPluginsRequest {}).await.expect("ListPlugins failed");
    assert!(response.into_inner().plugins.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_load_plugin_missing_path() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .load_plugin(LoadPluginRequest {
            name: "test".into(),
            version: "1.0".into(),
            wasm_path: "/tmp/nonexistent.wasm".into(),
            tool_id: "test_tool".into(),
            fuel_limit: 0,
        })
        .await
        .expect("LoadPlugin failed");
    let inner = response.into_inner();
    assert!(!inner.success);
    assert!(!inner.error.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_unload_plugin_nonexistent() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .unload_plugin(UnloadPluginRequest {
            name: "nonexistent".into(),
        })
        .await
        .expect("UnloadPlugin failed");
    let inner = response.into_inner();
    // Unloading a plugin that was never registered is a client error, not an
    // idempotent success.
    //
    // The previous assertion here was `inner.success || !inner.error.is_empty()`,
    // which is a tautology: it holds for *every* possible response, so it could
    // never have caught the handler returning `200 {"success": true}` for an
    // unknown plugin. Assert the specific outcome instead.
    assert!(
        !inner.success,
        "unloading an unregistered plugin must not report success: {:?}",
        inner.error
    );
    // 断言**具体**错误文本，而不是 `success || !error.is_empty()` 那种恒真式。
    // 两种 feature 组合下的失败原因不同，必须分开断言：
    //   - 默认（有 sandbox）：插件确实不存在 → "not found"
    //   - --no-default-features：插件子系统整体是 noop → "Sandbox disabled"
    // 之前只断言了后者，导致 CI 的 `Bridge Integration Tests (no sandbox)`
    // job 稳定失败（本地默认 feature 下跑又能过）。
    #[cfg(feature = "sandbox")]
    assert!(
        inner.error.contains("not found"),
        "the error should say the plugin is missing, got: {}",
        inner.error
    );
    #[cfg(not(feature = "sandbox"))]
    assert!(
        inner.error.contains("Sandbox disabled"),
        "with the sandbox feature off the handler must report the disabled \
         subsystem instead of inventing a plugin-missing error, got: {}",
        inner.error
    );
    server.abort();
}

// ── Execute RPCs ──────────────────────────────────────────────────────────

#[tokio::test]
async fn test_execute_tool_builtin_read() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:file_read".into(),
            args_json: r#"{"path": "/nonexistent/test_file_for_integration_test"}"#.into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool failed");
    let inner = response.into_inner();
    // The file doesn't exist, so the tool should fail — but it should NOT be a WASM error.
    // This verifies the ExecutorRouter routes "builtin:" prefix to BuiltinToolExecutor.
    assert_ne!(
        inner.status, "SUCCESS",
        "Expected builtin:file_read to fail (file doesn't exist), got: {}",
        inner.result_json
    );
    assert!(
        !inner.status.contains("WASM"),
        "Expected non-WASM error, got: {}",
        inner.status
    );
    server.abort();
}

/// 战略循环公共接口验收：构造桥接时已创建并注入内核，
/// strategic:next_goal 经由真实远程过程调用（gRPC）路由到 StrategicExecutor。
/// 此用例覆盖项目不存在的错误映射，不覆盖目标执行。
#[tokio::test]
// 此前带 `#[ignore = "requires dedicated runner"]`：忽略的理由不是资源受限，
// 而是当时它们失败（内核未注入、失败被吞成成功）。本轮两个成因均已修复，
// 用例本身自包含（内存 SQLite + DummyLlmClient），故移出忽略——
// 否则本轮修复的失败传播语义在 CI 中将没有任何回归保护。
async fn test_execute_tool_strategic_next_goal_missing_project() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "strategic:next_goal".into(),
            args_json: r#"{"project_id": "nonexistent-project"}"#.into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool failed");
    let inner = response.into_inner();
    // 内核已注入，失败原因必须是项目不存在。
    assert_ne!(
        inner.status, "SUCCESS",
        "项目不存在时不应成功: {}",
        inner.result_json
    );
    // 错误必须携带结构化上下文：工具名与失败原因。
    assert!(
        inner.status.contains("next_goal"),
        "status 应包含工具名，实际: {}",
        inner.status
    );
    assert!(
        inner.status.contains("Project 'nonexistent-project' not found"),
        "status 应指明项目不存在，实际: {}",
        inner.status
    );
    assert_eq!(inner.result_json, "", "失败响应不应携带结果");
    server.abort();
}

/// 真实桥接内核路径验收：项目、里程碑、阶段、目标均通过公开内核准备。
/// DummyLlmClient.generate 遇 SOPGraphConfig 提示词时会原样回显内嵌配置
/// （见 metis.rs::extract_embedded_sop_config），因此提案是**合法**的，
/// 内核能真正完成执行并记录成功。
///
/// 此前本用例断言的是相反的结论（`!outcome.success` 且错误包含
/// "Failed to parse proposal JSON:"），那是 DummyLlmClient 尚未学会回显配置
/// 时的行为。4b60559 解除了本用例的 `#[ignore]` 但未同步断言，而回显能力
/// 早已实现，导致用例被解除忽略后一直失败，却因 CI 从不使用 `--include-ignored`
/// 而无人发现。现改为断言真实成功路径——覆盖强度不低于原断言，因为它同时
/// 验证了内核执行、持久化记录与 RPC 响应的三者一致性。
///
/// **重要修正（StrategicPivot 缺陷修复后）**：本用例曾断言 `outcome.success`
/// 为真。实测发现该“成功”是假的——规划器合成的节点 tool_id 是语义标签
/// `ActionType::Fetch`（字面量 `"fetch"`），并非真实工具 `builtin:web_fetch`；
/// 无 `builtin:` 前缀 → `NoopToolExecutor` → 节点执行失败 → 监督器判
/// StrategicPivot → 该失败被 `execute_phase` 吞掉并伪造成成功。
/// 修复后内核如实以 `AllIterationsPivoted` 上报，故本用例改为断言
/// 「记录与实际发生的事自洽」，而非断言某个具体结局。
#[tokio::test]
async fn test_execute_tool_strategic_next_goal_records_kernel_outcome_with_dummy() {
    use sisyphus_types::{GoalRef, Milestone, MilestoneStatus, Phase};

    let (bridge, mut client, server) = setup_bridge_with_kernel().await;
    let manager = &bridge.kernel().roadmap_manager;
    let project_id = "bridge-kernel-project";
    let milestone_id = "bridge-kernel-milestone";
    let phase_id = "bridge-kernel-phase";
    let goal_id = "bridge-kernel-goal";

    // 在请求前准备完整层级，避免项目缺失或无待办目标分支提前返回。
    manager
        .create_project(project_id, "桥接内核验收", "仅使用虚拟客户端")
        .await
        .expect("创建验收项目失败");
    manager
        .add_milestone(
            project_id,
            Milestone {
                id: milestone_id.into(),
                name: "验收里程碑".into(),
                status: MilestoneStatus::Pending,
                phases: vec![Phase {
                    id: phase_id.into(),
                    name: "验收阶段".into(),
                    depends_on: vec![],
                    goals: vec![GoalRef {
                        goal_id: goal_id.into(),
                        description: "Explain this project".into(),
                        status: MilestoneStatus::Pending,
                        priority: None,
                    }],
                }],
            },
        )
        .await
        .expect("创建里程碑、阶段及目标失败");
    let next_goal = manager
        .get_next_goal(project_id)
        .await
        .expect("读取待办目标失败")
        .expect("必须存在待办目标");
    assert_eq!(next_goal.goal_id, goal_id);
    assert_eq!(next_goal.status, MilestoneStatus::Pending);
    assert!(manager.get_outcomes(project_id).await.expect("读取初始执行记录失败").is_empty());

    let response = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        client.execute_tool(ExecuteToolRequest {
            tool_id: "strategic:next_goal".into(),
            args_json: serde_json::json!({"project_id": project_id}).to_string(),
            fuel_limit: 0,
        }),
    )
    .await;
    server.abort();
    let inner = response
        .expect("战略目标请求不应挂起")
        .expect("战略目标失败应通过响应表达，而非传输错误")
        .into_inner();

    // 记录只能由真实内核执行路径产生，不能用任意非成功响应蒙混过关。
    let outcomes = manager.get_outcomes(project_id).await.expect("读取内核执行记录失败");
    assert_eq!(outcomes.len(), 1, "必须且只能记录本次目标执行");
    let outcome = &outcomes[0];
    assert_eq!(outcome.project_id, project_id);
    assert_eq!(outcome.milestone_id, milestone_id);
    assert_eq!(outcome.phase_id, phase_id);
    assert_eq!(outcome.goal_id, goal_id);
    // 内核执行记录必须与「实际发生了什么」一致。
    //
    // 本用例**不**断言成功：在 `--no-default-features` 下没有可用工具执行器，
    // 规划器合成的节点 tool_id 是语义标签（`ActionType::Fetch` → 字面量
    // `"fetch"`，见 sisyphus-intel/src/synthesis.rs:120），并非真实工具
    // `builtin:web_fetch`；无 `builtin:` 前缀 → 落到 default 执行器
    // `NoopToolExecutor` → 节点必然失败 → 监督器判 StrategicPivot →
    // 全程零真实产出 → 内核以 `AllIterationsPivoted` 上报。
    //
    // 修复前这个失败被 `execute_phase` 吞掉、伪造成 `success=true`，
    // 断言因此“通过”，但工具从未真正执行。修复后必须如实断言失败。
    //
    // 断言结构：`success` 与 `error` 必须自洽（要么真成功、要么如实报错），
    // 这样无论后续是否接上真实执行器，用例都不会因语义变化而假红。
    if outcome.success {
        assert!(
            outcome.error.is_none(),
            "成功执行不应携带内核错误，实际: {:?}",
            outcome.error
        );
        let deviation =
            outcome.deviation_score.expect("成功执行应记录偏差分（认知循环已产出度量）");
        assert!(
            deviation.is_finite() && deviation >= 0.0,
            "偏差分应为有限非负值，实际: {deviation}"
        );
    } else {
        // 失败路径：错误信息必须具体指出「零真实产出」这一根因，
        // 而不是空字符串或泛化描述，否则等于把失败原因又藏起来。
        let err = outcome.error.as_deref().expect("失败执行必须携带内核错误，不得静默");
        assert!(
            err.contains("ended in StrategicPivot without any real execution result"),
            "失败原因应明确指出 StrategicPivot 全程零真实产出，实际: {err}"
        );
    }
    // RPC 响应必须与内核记录一致：内核报错时响应不得声称成功。
    // 这条约束正是本次缺陷的要害——修复前内核记录与 RPC 都声称成功，
    // 而工具从未真正执行。
    if outcome.success {
        assert_eq!(inner.status, "SUCCESS", "实际响应: {}", inner.status);
        // 成功时 status 为平铺的 SUCCESS，认知度量与反思段落都在 result_json 正文里
        // （见 strategic_executor.rs::execute_and_record 成功分支；该字段是纯文本，
        // 不是 JSON——失败路径才会填结构化的 error 字段）。
        let details = &inner.result_json;
        assert!(
            details.contains(goal_id) && details.contains("Completed"),
            "结果正文必须回指被执行的战略目标并标记完成，实际: {details}"
        );
        assert!(
            details.contains("Reflection") && details.contains("Execution Trace"),
            "成功执行应附带反思段落与执行轨迹，实际: {details}"
        );
    } else {
        assert!(
            inner.status.starts_with("ERROR: "),
            "内核记录失败时 RPC 响应不得声称成功，实际: {}",
            inner.status
        );
        assert!(
            inner.status.contains("StrategicPivot"),
            "失败响应应保留根因（StrategicPivot 全程零真实产出），实际: {}",
            inner.status
        );
    }
}

#[tokio::test]
async fn test_execute_tool_builtin_bash() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:bash_exec".into(),
            args_json: r#"{"command": "echo hello", "timeout_ms": 5000}"#.into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool failed");
    let inner = response.into_inner();
    // bash_exec should succeed and return "hello"
    assert_eq!(
        inner.status, "SUCCESS",
        "builtin:bash_exec failed: {}",
        inner.result_json
    );
    assert!(
        inner.result_json.contains("hello"),
        "Expected bash output to contain 'hello', got: {}",
        inner.result_json
    );
    server.abort();
}

#[tokio::test]
async fn test_execute_tool_unknown() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "unknown/unknown_tool".into(),
            args_json: "{}".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool failed");
    let inner = response.into_inner();
    assert!(
        inner.status != "SUCCESS",
        "Expected unknown tool to fail, got success: {}",
        inner.result_json
    );
    server.abort();
}

// ── Decompose RPC ─────────────────────────────────────────────────────────

#[tokio::test]
async fn test_decompose_goal_with_dummy() {
    // With DummyLlmClient (echo mode), decompose should succeed
    let (mut client, server) = setup_bridge().await;
    let response = client
        .decompose_goal(DecomposeGoalRequest {
            goal_id: "test".into(),
            objective: "Write a test".into(),
            context: "".into(),
        })
        .await
        .expect("DecomposeGoal failed");
    let inner = response.into_inner();
    // DummyLlmClient returns structured JSON; decompose should either
    // succeed with tasks or fail gracefully with an error
    if inner.success {
        eprintln!("Decompose tasks: {:?}", inner.tasks);
    } else {
        eprintln!("Decompose error (expected with dummy): {}", inner.error);
    }
    server.abort();
}

// ── AddMessage RPC ────────────────────────────────────────────────────────

#[tokio::test]
async fn test_add_message_session() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .add_message(AddMessageRequest {
            session_id: "test_session".into(),
            role: "user".into(),
            content: "Hello".into(),
            session_db_path: ":memory:".into(),
        })
        .await
        .expect("AddMessage failed");
    let inner = response.into_inner();
    assert!(inner.success || !inner.error.is_empty());
    server.abort();
}

// ── Meta RPCs ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn test_list_benchmarks_empty() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .list_benchmarks(ListBenchmarksRequest {
            name_filter: "".into(),
        })
        .await
        .expect("ListBenchmarks failed");
    assert!(response.into_inner().benchmarks.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_get_breaker_metrics() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .get_breaker_metrics(BreakerMetricsRequest {
            model_name: "".into(),
        })
        .await
        .expect("GetBreakerMetrics failed");
    // May return empty but should not error
    response.into_inner();
    server.abort();
}

#[tokio::test]
async fn test_get_learning_insights() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .get_learning_insights(LearningInsightsRequest {
            strategy_filter: "".into(),
        })
        .await
        .expect("GetLearningInsights failed");
    let inner = response.into_inner();
    // Chaos auto-fix may have recorded many samples; accept plausible count
    // Other tests may add samples, so use a more generous threshold
    assert!(
        inner.total_samples < 10000,
        "too many samples: {}",
        inner.total_samples
    );
    assert!(inner.overall_success_rate >= 0.0);
    server.abort();
}

// ── Stream RPC ────────────────────────────────────────────────────────────

#[tokio::test]
async fn test_stream_execution_returns_event() {
    let (mut client, server) = setup_bridge().await;
    let mut stream = client
        .stream_execution(ExecuteSopRequest {
            sop_id: "stream_test".into(),
            args: HashMap::new(),
        })
        .await
        .expect("StreamExecution failed")
        .into_inner();

    // Should get at least one event (the server sends a completion event)
    let event = stream.next().await;
    assert!(event.is_some(), "Expected at least one stream event");
    let event = event.unwrap();
    assert!(event.is_ok(), "Stream event should be OK");
    let event = event.unwrap();
    assert!(!event.status.is_empty());
    server.abort();
}

// ── Negative Tests ─────────────────────────────────────────────────────────

#[tokio::test]
async fn test_negative_concurrent_requests() {
    // Fire 20 concurrent SOP executions to verify the bridge handles
    // concurrent load without panicking or deadlocking.
    //
    // 本用例的目的是**并发健壮性**（不死锁、不 panic、服务不崩），而不是
    // 工具执行成功。`--no-default-features` 下 `ExecutorRouter` 的 default
    // 执行器是 `NoopToolExecutor`，对任何 tool 都返回 `Sandbox disabled`，
    // 因此这 20 路**在当前实现下全是业务失败**（实测 20/20 为
    // `Code::Internal` + `AllIterationsPivoted`），而非成功。
    //
    // 注意：历史上这些请求曾被伪装成 `status="SUCCESS"`——`execute_phase`
    // 吞掉 `CoreError::StrategicPivot` 并构造占位文本当结果，桥接层再硬编码
    // SUCCESS。现已修复（core 新增 `CoreError::AllIterationsPivoted`）。
    // 因此本用例**不应**断言「20 路都 SUCCESS」，那等于把掩盖失败的
    // 行为固化为期望。
    //
    // 正确判据：20 路请求都必须要**得到应答**——要么 OK，要么是可解释的
    // 业务错误（gRPC `Status::internal`，因为 `execute_sop_impl` 把内核错误
    // 经 `run_execution` 传播为 `Status::internal`，不会降级成 "ERROR: " 状态）。
    // 真正的回归（panic / deadlock / 连接中断）表现为任务 panic、**非** Internal
    // 的状态码（Unavailable / Cancelled / 未知）或测试超时。
    let (client, server) = setup_bridge().await;
    let mut handles = Vec::with_capacity(20);
    for i in 0..20usize {
        let mut cl = client.clone();
        handles.push(tokio::spawn(async move {
            let resp = cl
                .execute_sop(ExecuteSopRequest {
                    sop_id: format!("concurrent_{i}"),
                    args: HashMap::new(),
                })
                .await;
            (i, resp)
        }));
    }

    let mut ok_count = 0usize;
    let mut biz_err_count = 0usize;
    for handle in handles {
        let (i, result) = handle.await.expect("Task panicked");
        match result {
            Ok(resp) => {
                let inner = resp.into_inner();
                assert_eq!(
                    inner.status, "SUCCESS",
                    "concurrent request {i} 返回了非 SUCCESS 状态: {}",
                    inner.result
                );
                ok_count += 1;
            },
            Err(e) => {
                assert_eq!(
                    e.code(),
                    tonic::Code::Internal,
                    "concurrent request {i} 返回非业务错误，可能死锁或服务崩溃: {e:?}"
                );
                biz_err_count += 1;
            },
        }
    }
    assert_eq!(
        ok_count + biz_err_count,
        20,
        "Not all concurrent requests were answered"
    );
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_empty_args() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:file_read".into(),
            args_json: "".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with empty args should not panic");
    let inner = response.into_inner();
    // Empty JSON is invalid, so it should fail — but the bridge should handle
    // it gracefully (no panic, no crash).
    assert_ne!(
        inner.status, "SUCCESS",
        "Expected file_read with empty args to fail"
    );
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_malformed_json() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:bash_exec".into(),
            args_json: "this is not valid json".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with malformed JSON should not panic");
    let inner = response.into_inner();
    // Malformed JSON should be rejected gracefully
    assert_ne!(
        inner.status, "SUCCESS",
        "Expected bash_exec with malformed JSON to fail"
    );
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_sop_empty_id() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_sop(ExecuteSopRequest {
            sop_id: "".into(),
            args: HashMap::new(),
        })
        .await;
    // 桥接会为任意 ID（含空串）合成一个单节点图。该节点的 tool_id 无
    // `builtin:` 前缀，在无 sandbox 环境下必然执行失败，内核以
    // `AllIterationsPivoted` 如实上报。
    //
    // 本用例的意图是「空 ID 不得引发 panic / 传输错误」，
    // 因此 Ok 与可解释的 Internal 都合法；真正要防的是死锁与服务崩溃。
    match response {
        Ok(resp) => {
            let inner = resp.into_inner();
            assert!(!inner.status.is_empty(), "Expected non-empty status");
        },
        Err(e) => {
            assert_eq!(
                e.code(),
                tonic::Code::Internal,
                "失败必须是可解释的业务错误，否则可能死锁或服务崩溃: {e:?}"
            );
        },
    }
    server.abort();
}

#[tokio::test]
async fn test_negative_add_message_empty_content() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .add_message(AddMessageRequest {
            session_id: "test_session".into(),
            role: "user".into(),
            content: "".into(),
            session_db_path: ":memory:".into(),
        })
        .await
        .expect("AddMessage with empty content should not panic");
    let inner = response.into_inner();
    assert!(inner.success || !inner.error.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_decompose_goal_empty_objective() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .decompose_goal(DecomposeGoalRequest {
            goal_id: "test".into(),
            objective: "".into(),
            context: "".into(),
        })
        .await
        .expect("DecomposeGoal with empty objective should not panic");
    let inner = response.into_inner();
    // Should handle gracefully — either success or error
    assert!(inner.success || !inner.error.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_large_sop_args() {
    // Verify that sending a large args payload doesn't crash the bridge
    let (mut client, server) = setup_bridge().await;
    let large_value = "x".repeat(100_000);
    let mut large_args = HashMap::new();
    large_args.insert("large_key".to_string(), large_value);

    let response = client
        .execute_sop(ExecuteSopRequest {
            sop_id: "large_args".into(),
            args: large_args,
        })
        .await;
    // 大 payload 不应引发 OOM / panic / 传输错误。本用例的真正目的是
    // 「大入参不崩溃」，因此 Ok 与可解释的 Internal 都算通过；
    // `large_args` 同样无 `builtin:` 前缀，内核会如实报 AllIterationsPivoted。
    match response {
        Ok(resp) => {
            let inner = resp.into_inner();
            assert!(!inner.status.is_empty());
        },
        Err(e) => {
            assert_eq!(
                e.code(),
                tonic::Code::Internal,
                "失败必须是可解释的业务错误，否则可能 OOM 或服务崩溃: {e:?}"
            );
        },
    }
    server.abort();
}

#[tokio::test]
async fn test_negative_repeated_execute_tool_builtin() {
    // Execute the same builtin tool 100 times to check for resource leaks
    let (mut client, server) = setup_bridge().await;
    for i in 0..100usize {
        let response = client
            .execute_tool(ExecuteToolRequest {
                tool_id: "builtin:bash_exec".into(),
                args_json: r#"{"command": "echo ok", "timeout_ms": 1000}"#.into(),
                fuel_limit: 0,
            })
            .await
            .expect("Repeated ExecuteTool should not fail");
        let inner = response.into_inner();
        if i == 0 {
            assert_eq!(inner.status, "SUCCESS", "First bash_exec should succeed");
        }
        // Subsequent calls should also work — we verify no resource leak
        assert!(
            inner.status == "SUCCESS",
            "Iteration {i}: unexpected status: {}",
            inner.status
        );
    }
    server.abort();
}

#[tokio::test]
async fn test_negative_load_plugin_empty_fields() {
    let (mut client, server) = setup_bridge().await;
    let response = client
        .load_plugin(LoadPluginRequest {
            name: "".into(),
            version: "".into(),
            wasm_path: "".into(),
            tool_id: "".into(),
            fuel_limit: 0,
        })
        .await
        .expect("LoadPlugin with empty fields should not panic");
    let inner = response.into_inner();
    // LoadPlugin with all empty fields must fail gracefully
    assert!(!inner.success, "Expected load with empty fields to fail");
    server.abort();
}

#[tokio::test]
async fn test_negative_fuel_limit_exceeded() {
    // Test with an extremely large fuel_limit value to ensure no overflow
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:bash_exec".into(),
            args_json: r#"{"command": "echo hello"}"#.into(),
            fuel_limit: u64::MAX,
        })
        .await
        .expect("ExecuteTool with MAX fuel should not panic/overflow");
    let inner = response.into_inner();
    // Should either succeed or fail gracefully — no panic
    assert!(
        inner.status == "SUCCESS",
        "Unexpected status: {}",
        inner.status
    );
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_with_timeout() {
    // Test that a builtin tool with an extremely short timeout_ms
    // is handled gracefully (no panic, no hang).
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:bash_exec".into(),
            // 1ms timeout should be too short for any real command
            args_json: r#"{"command": "sleep 10", "timeout_ms": 1}"#.into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with short timeout should not panic or hang");
    let inner = response.into_inner();
    // The tool should either timeout (non-SUCCESS) or somehow complete
    // Either way, the bridge should respond without panicking.
    eprintln!(
        "Timeout test result: status={} result={}",
        inner.status, inner.result_json
    );
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_timeout_zero_ms() {
    // Test with explicit 0ms timeout to verify edge case handling
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:bash_exec".into(),
            args_json: r#"{"command": "echo hi", "timeout_ms": 0}"#.into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with 0ms timeout should not panic");
    let inner = response.into_inner();
    // 0ms timeout may be treated as "no timeout" or "immediate timeout".
    // Either way, the bridge should respond without panic.
    // We primarily test that the request completes, not the specific outcome.
    eprintln!(
        "0ms timeout test result: status={} result={}",
        inner.status, inner.result_json
    );
    server.abort();
}

// ── Chaos Engineering tests ─────────────────────────────────────────────

/// Helper: create bridge with chaos enabled at the given fault probability.
async fn setup_bridge_chaos(
    fault_probability: f64,
) -> (
    SisyphusBridgeClient<tonic::transport::Channel>,
    tokio::task::JoinHandle<()>,
) {
    let mut config = Config::default();
    config.cache.database_url = "sqlite::memory:".to_string();
    config.sandbox.wasm_tools_dir = "tests/wasm_tools".to_string();
    // 关键：DummyLlmClient 没有 embedding 凭据，
    // 显式允许 dummy embedding 避免桥接启动失败。
    config.llm.embedding.allow_dummy_embeddings = true;
    // 工具轨默认拒绝危险工具；chaos 用例直接执行 bash_exec，须显式放行
    // （与 setup_bridge_with_kernel 保持一致）。
    config.tool_allow_dangerous = vec!["bash_exec".to_string()];
    config.chaos.enabled = true;
    config.chaos.default_fault_probability = fault_probability;
    let shared_config = Arc::new(RwLock::new(config));

    let bridge = MySisyphusBridge::new(shared_config, Some(Arc::new(DummyLlmClient)), None)
        .await
        .expect("Failed to create bridge with chaos enabled");

    let listener =
        tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("Failed to bind listener");
    let addr = listener.local_addr().expect("Failed to get local addr");
    let server_addr = format!("http://{}", addr);

    let bridge_clone = bridge.clone();
    let server_handle = tokio::spawn(async move {
        Server::builder()
            .add_service(SisyphusBridgeServer::new(bridge_clone))
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener))
            .await
            .expect("Server failed");
    });

    let client =
        SisyphusBridgeClient::connect(server_addr).await.expect("Failed to connect client");

    (client, server_handle)
}

#[tokio::test]
async fn test_chaos_enabled_does_not_crash() {
    // Verify that enabling chaos (100% fault probability) does not crash
    // the bridge — every call either succeeds or returns a chaos error.
    let (mut client, server) = setup_bridge_chaos(1.0).await;

    for i in 0..20usize {
        let response = client
            .execute_tool(ExecuteToolRequest {
                tool_id: "builtin:bash_exec".into(),
                args_json: r#"{"command": "echo ok", "timeout_ms": 1000}"#.into(),
                fuel_limit: 0,
            })
            .await
            .expect("ExecuteTool with chaos enabled should not panic/gRPC-error");
        let inner = response.into_inner();
        // Status is either SUCCESS (no fault this call) or CHAOS_ERROR (fault injected)
        assert!(
            inner.status == "SUCCESS" || inner.status.starts_with("CHAOS_ERROR"),
            "Iteration {i}: unexpected status: {}",
            inner.status
        );
    }
    server.abort();
}

#[tokio::test]
async fn test_chaos_faults_occur_with_high_probability() {
    // With 90% fault probability, expect most calls to receive CHAOS_ERROR.
    let (mut client, server) = setup_bridge_chaos(0.9).await;

    let mut chaos_count = 0u64;
    let total = 50usize;
    for _ in 0..total {
        let response = client
            .execute_tool(ExecuteToolRequest {
                tool_id: "builtin:bash_exec".into(),
                args_json: r#"{"command": "echo ok", "timeout_ms": 1000}"#.into(),
                fuel_limit: 0,
            })
            .await
            .expect("ExecuteTool should not panic");
        let inner = response.into_inner();
        if inner.status.starts_with("CHAOS_ERROR") {
            chaos_count += 1;
        }
    }
    let rate = chaos_count as f64 / total as f64;
    // Expected CHAOS_ERROR rate ≈ probability × 0.5 (50/50 split with delay).
    // With 90% probability, expected ≈ 45%; we assert > 25% to allow variance.
    assert!(
        rate > 0.25,
        "Expected >25% fault rate with 90% probability, got {}%",
        rate * 100.0
    );
    server.abort();
}

/// Like setup_bridge_chaos but also returns the bridge Arc so callers can
/// inspect counters and the auto-fix flag (Direction 4 testing).
async fn setup_bridge_chaos_with_bridge(
    fault_probability: f64,
) -> (
    MySisyphusBridge,
    SisyphusBridgeClient<tonic::transport::Channel>,
    tokio::task::JoinHandle<()>,
) {
    let mut config = Config::default();
    config.cache.database_url = "sqlite::memory:".to_string();
    config.sandbox.wasm_tools_dir = "tests/wasm_tools".to_string();
    // 关键：DummyLlmClient 没有 embedding 凭据，
    // 显式允许 dummy embedding 避免桥接启动失败。
    config.llm.embedding.allow_dummy_embeddings = true;
    // 工具轨默认拒绝危险工具；chaos 用例直接执行 bash_exec，须显式放行
    // （与 setup_bridge_with_kernel 保持一致）。
    config.tool_allow_dangerous = vec!["bash_exec".to_string()];
    config.chaos.enabled = true;
    config.chaos.default_fault_probability = fault_probability;
    let shared_config = Arc::new(RwLock::new(config));

    let bridge = MySisyphusBridge::new(shared_config, Some(Arc::new(DummyLlmClient)), None)
        .await
        .expect("Failed to create bridge with chaos enabled");

    let listener =
        tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("Failed to bind listener");
    let addr = listener.local_addr().expect("Failed to get local addr");
    let server_addr = format!("http://{}", addr);

    let bridge_clone = bridge.clone();
    let server_handle = tokio::spawn(async move {
        Server::builder()
            .add_service(SisyphusBridgeServer::new(bridge_clone))
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener))
            .await
            .expect("Server failed");
    });

    let client =
        SisyphusBridgeClient::connect(server_addr).await.expect("Failed to connect client");

    (bridge, client, server_handle)
}

#[tokio::test]
async fn test_chaos_auto_triggers_fix() {
    // Direction 4: verify that after >3 CHAOS_ERROR faults the bridge
    // automatically triggers the self-programming auto-fix pipeline.
    //
    // With 100% fault probability, each call has 50% chance of CHAOS_ERROR
    // (the other 50% injects a delay instead). We run enough iterations
    // to reliably accumulate >3 CHAOS_ERRORs.
    let (bridge, mut client, server) = setup_bridge_chaos_with_bridge(1.0).await;

    for _i in 0..30usize {
        // Fire enough ExecuteTool calls to reliably accumulate >3
        // CHAOS_ERROR faults on the bridge (authoritative counter asserted
        // below); per-response status is intentionally not checked here.
        let response = client
            .execute_tool(ExecuteToolRequest {
                tool_id: "builtin:bash_exec".into(),
                args_json: r#"{"command": "echo ok", "timeout_ms": 1000}"#.into(),
                fuel_limit: 0,
            })
            .await
            .expect("ExecuteTool should not panic even under chaos");
        let _ = response.into_inner();
    }

    // Allow background tokio tasks (the auto-fix spawn) to start processing.
    tokio::task::yield_now().await;

    // Verify the bridge counters and auto-fix flag.
    let count = bridge.chaos_fault_count();
    assert!(
        count >= 5,
        "Expected at least 5 CHAOS_ERROR faults, got {count}"
    );
    assert!(
        bridge.chaos_auto_fix_was_triggered(),
        "Auto-fix should have been triggered after >3 faults"
    );

    server.abort();
}

#[tokio::test]
async fn test_chaos_disabled_no_faults() {
    // With chaos disabled (the default), all execute_tool calls must
    // succeed normally without any CHAOS_ERROR.
    let (mut client, server) = setup_bridge().await;

    for i in 0..10usize {
        let response = client
            .execute_tool(ExecuteToolRequest {
                tool_id: "builtin:bash_exec".into(),
                args_json: r#"{"command": "echo ok", "timeout_ms": 1000}"#.into(),
                fuel_limit: 0,
            })
            .await
            .expect("ExecuteTool should not panic");
        let inner = response.into_inner();
        assert_eq!(
            inner.status, "SUCCESS",
            "Iteration {i}: expected SUCCESS when chaos disabled, got: {}",
            inner.status
        );
    }
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_invalid_prefix() {
    // Test tool with invalid prefix format
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "invalidprefix".into(), // Missing colon
            args_json: "{}".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with invalid prefix should not panic");
    let inner = response.into_inner();
    // Should fail gracefully - either "not found" or routed to default
    assert!(!inner.status.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_colon_only() {
    // Test tool ID with just a colon
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: ":".into(),
            args_json: "{}".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with colon-only ID should not panic");
    let inner = response.into_inner();
    assert!(!inner.status.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_multiple_colons() {
    // Test tool ID with multiple colons
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:file:read".into(),
            args_json: r#"{"path": "/test"}"#.into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with multiple colons should not panic");
    let inner = response.into_inner();
    // Should handle gracefully
    assert!(!inner.status.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_very_long_tool_id() {
    // Test with extremely long tool_id (potential DoS vector)
    let (mut client, server) = setup_bridge().await;
    let long_tool_id = "a".repeat(10_000);
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: long_tool_id,
            args_json: "{}".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with very long tool_id should not panic");
    let inner = response.into_inner();
    assert!(!inner.status.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_unicode_tool_id() {
    // Test with unicode tool_id
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "builtin:file_read_测试_🎉".into(),
            args_json: "{}".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with unicode tool_id should not panic");
    let inner = response.into_inner();
    assert!(!inner.status.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_concurrent_different_tools() {
    // Fire concurrent requests to DIFFERENT tools
    let (client, server) = setup_bridge().await;
    let mut handles = Vec::with_capacity(15);
    let tools = ["builtin:bash_exec", "builtin:file_read", "unknown/tool"];
    for i in 0..15usize {
        let mut cl = client.clone();
        let tool_id = tools[i % tools.len()].to_string();
        handles.push(tokio::spawn(async move {
            let resp = cl
                .execute_tool(ExecuteToolRequest {
                    tool_id,
                    args_json: r#"{"command": "echo ok", "timeout_ms": 1000}"#.into(),
                    fuel_limit: 0,
                })
                .await;
            (i, resp)
        }));
    }

    let mut ok_count = 0usize;
    for handle in handles {
        let (i, result) = handle.await.expect("Task panicked");
        match result {
            Ok(resp) => {
                let inner = resp.into_inner();
                // Different tools may succeed or fail, but no panic/crash
                assert!(!inner.status.is_empty(), "Iteration {i}: empty status");
                ok_count += 1;
            },
            Err(e) => {
                panic!("concurrent request {i} returned gRPC error: {e}");
            },
        }
    }
    assert_eq!(ok_count, 15, "Not all concurrent requests completed");
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_sop_with_invalid_args_json() {
    // Test SOP with args that aren't valid JSON values
    let (mut client, server) = setup_bridge().await;
    let mut args = HashMap::new();
    args.insert("key".to_string(), "valid".to_string());
    args.insert(
        "nested".to_string(),
        serde_json::json!({"inner": "object"}).to_string(),
    );
    args.insert(
        "array".to_string(),
        serde_json::json!([1, 2, 3]).to_string(),
    );

    let response = client
        .execute_sop(ExecuteSopRequest {
            sop_id: "complex_args".into(),
            args,
        })
        .await;
    // 嵌套对象 / 数组等复杂入参不得引发 panic 或传输错误。
    // `complex_args` 无 `builtin:` 前缀，内核会如实报 AllIterationsPivoted，
    // 因此 Ok 与可解释的 Internal 都算通过。
    match response {
        Ok(resp) => {
            let inner = resp.into_inner();
            assert!(!inner.status.is_empty());
        },
        Err(e) => {
            assert_eq!(
                e.code(),
                tonic::Code::Internal,
                "失败必须是可解释的业务错误，否则可能 panic 或服务崩溃: {e:?}"
            );
        },
    }
    server.abort();
}

#[tokio::test]
async fn test_negative_stream_execution_multiple_requests() {
    // Start multiple stream_execution requests concurrently
    let (client, server) = setup_bridge().await;
    let mut handles = Vec::with_capacity(10);
    for i in 0..10usize {
        let mut cl = client.clone();
        handles.push(tokio::spawn(async move {
            let stream = cl
                .stream_execution(ExecuteSopRequest {
                    sop_id: format!("stream_{i}"),
                    args: HashMap::new(),
                })
                .await;
            (i, stream)
        }));
    }

    let mut ok_count = 0usize;
    for handle in handles {
        let (i, result) = handle.await.expect("Task panicked");
        match result {
            Ok(stream) => {
                let mut stream = stream.into_inner();
                // Should get at least one event
                let event = stream.next().await;
                assert!(
                    event.is_some(),
                    "Iteration {i}: expected at least one stream event"
                );
                ok_count += 1;
            },
            Err(e) => {
                panic!("stream_execution {i} returned gRPC error: {e}");
            },
        }
    }
    assert_eq!(ok_count, 10, "Not all stream requests completed");
    server.abort();
}

#[tokio::test]
async fn test_negative_list_tools_with_invalid_filter() {
    // ListTools doesn't take filter, but test edge case behavior
    let (mut client, server) = setup_bridge().await;
    let response = client.list_tools(ListToolsRequest {}).await;
    assert!(response.is_ok(), "ListTools should not fail");
    let tools = response.unwrap().into_inner().tools;
    assert!(!tools.is_empty(), "Expected builtin tools to be listed");
    server.abort();
}

#[tokio::test]
async fn test_negative_rapid_sequential_requests() {
    // Rapid sequential requests to verify no resource buildup
    let (mut client, server) = setup_bridge().await;
    let iterations = 200;
    for i in 0..iterations {
        let response = client
            .execute_tool(ExecuteToolRequest {
                tool_id: "builtin:bash_exec".into(),
                args_json: r#"{"command": "echo rapid", "timeout_ms": 500}"#.into(),
                fuel_limit: 0,
            })
            .await
            .expect("Rapid sequential request should not panic");
        let inner = response.into_inner();
        if i == 0 {
            assert_eq!(inner.status, "SUCCESS", "First request should succeed");
        }
        // All requests should at least get a response
        assert!(!inner.status.is_empty(), "Iteration {i}: empty status");
    }
    server.abort();
}

#[tokio::test]
async fn test_negative_execute_tool_empty_tool_id() {
    // Test with completely empty tool_id
    let (mut client, server) = setup_bridge().await;
    let response = client
        .execute_tool(ExecuteToolRequest {
            tool_id: "".into(),
            args_json: "{}".into(),
            fuel_limit: 0,
        })
        .await
        .expect("ExecuteTool with empty tool_id should not panic");
    let inner = response.into_inner();
    assert!(!inner.status.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_decompose_goal_very_long_objective() {
    // Test decompose with very long objective (potential DoS)
    let (mut client, server) = setup_bridge().await;
    let long_objective = "Write a ".to_string() + &"very ".repeat(5000) + "long description";
    let response = client
        .decompose_goal(DecomposeGoalRequest {
            goal_id: "test".into(),
            objective: long_objective,
            context: "".into(),
        })
        .await
        .expect("DecomposeGoal with very long objective should not panic");
    let inner = response.into_inner();
    assert!(inner.success || !inner.error.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_add_message_special_characters() {
    // Test add_message with special characters that could cause issues
    let (mut client, server) = setup_bridge().await;
    let special_content = "Special: \x00\x01\x02\n\r\t\"'\\/ Unicode: 测试 🎉 \u{0000}";
    let response = client
        .add_message(AddMessageRequest {
            session_id: "special_chars".into(),
            role: "user".into(),
            content: special_content.into(),
            session_db_path: ":memory:".into(),
        })
        .await
        .expect("AddMessage with special chars should not panic");
    let inner = response.into_inner();
    assert!(inner.success || !inner.error.is_empty());
    server.abort();
}

#[tokio::test]
async fn test_negative_install_skill_invalid_name() {
    // Test install_skill with various invalid names
    let (mut client, server) = setup_bridge().await;
    let long_name = "a".repeat(500);
    let invalid_names = vec!["", &long_name, "skill with spaces", "skill/../traversal"];
    for name in invalid_names {
        let response = client
            .install_skill(InstallSkillRequest {
                skill_id: name.into(),
            })
            .await
            .expect("InstallSkill with invalid name should not panic");
        let inner = response.into_inner();
        // Should handle gracefully
        assert!(!inner.name.is_empty() || !inner.success);
    }
    server.abort();
}

#[tokio::test]
async fn test_negative_load_plugin_path_traversal() {
    // Test load_plugin with path traversal attempts
    // The goal is to verify the bridge handles these inputs gracefully (no panic/crash)
    // rather than strictly blocking path traversal (which is a security hardening feature)
    let (mut client, server) = setup_bridge().await;
    let traversal_paths = vec![
        "/etc/passwd",
        "../../../etc/passwd",
        "..\\..\\..\\windows\\system32",
        "/proc/self/environ",
    ];
    for path in traversal_paths {
        let response = client
            .load_plugin(LoadPluginRequest {
                name: "test".into(),
                version: "1.0".into(),
                wasm_path: path.into(),
                tool_id: "test".into(),
                fuel_limit: 0,
            })
            .await
            .expect("LoadPlugin with traversal path should not panic");
        let inner = response.into_inner();
        // The bridge must respond without panic/crash.
        // Whether it succeeds or fails is implementation-dependent (the file may or may not exist).
        // We primarily test that the request completes gracefully.
        assert!(
            !inner.error.is_empty() || inner.success,
            "LoadPlugin must return a result for path: {path}"
        );
        eprintln!(
            "Path traversal test for {path}: success={}, error={}",
            inner.success, inner.error
        );
    }
    server.abort();
}
