//! REST API for Sisyphus Bridge (axum HTTP layer alongside gRPC).
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use sisyphus_core::{Consensus, SisyphusKernel};
use sisyphus_intel::ToolGap;

use sisyphus_tools_agent::agent_registry::AgentRegistry;
use sisyphus_tools_agent::jcode_executor::JcodeToolCaller;
use sisyphus_tools_agent::skill_registry::SkillRegistry;
use sisyphus_tools_agent::team::TeamOrchestrator;
use sisyphus_tools_agent::workspace_manager::WorkspaceManager;
use sisyphus_tools_executor::executor_mcp::MCPToolExecutor;
use sisyphus_tools_llm::{DynamicLlmClient, LlmClient};
use sisyphus_tools_mcp::tool_registry::ToolRegistry;
use sisyphus_tools_session::skill::SkillLoader;
use sisyphus_types::tools::ToolSpec;
#[cfg(not(feature = "sandbox"))]
use sisyphus_types::{CacheInvalidatable, PluginDescriptor, ToolMetadata, TypesError};
use sisyphus_types::{MetaLearningSample, PluginManagerTrait};

/// MCP 服务器启动时采集的 resources/prompts 快照（HTTP API 与目录展示用）。
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct McpServerCatalog {
    pub server_prefix: String,
    pub label: String,
    pub resources: Vec<sisyphus_tools_mcp::mcp::McpResource>,
    pub resource_templates: Vec<sisyphus_tools_mcp::mcp::McpResourceTemplate>,
    pub prompts: Vec<sisyphus_tools_mcp::mcp::McpPrompt>,
}

/// My Sisyphus Bridge.
pub struct MySisyphusBridge {
    pub(crate) kernel: Arc<SisyphusKernel>,
    pub(crate) event_bus: tokio::sync::broadcast::Sender<sisyphus_bridge_api::BridgeEvent>,
    pub(crate) consensus: Arc<dyn Consensus>,
    pub(crate) state_store: Arc<dyn sisyphus_types::StateStore>,
    /// Concrete L2-backed store. `state_store` is a trait object, which hides
    /// key-listing; the `/api/state` family needs it.
    pub(crate) concrete_store: Arc<sisyphus_mem::store::MfsStore>,
    /// Semantic index backing `/api/vector/search`.
    pub(crate) vector_store: Arc<sisyphus_mem::VectorMemoryStore>,
    pub(crate) embedding_client: Arc<dyn sisyphus_tools_llm::EmbeddingClient>,
    pub(crate) default_fuel: u64,
    pub(crate) agent_registry: Arc<AgentRegistry>,
    pub(crate) tool_registry: Arc<ToolRegistry>,
    pub(crate) team_orchestrator: Arc<TeamOrchestrator>,
    pub(crate) skill_registry: Arc<dyn SkillRegistry>,
    pub(crate) skill_store: Arc<sisyphus_mem::skill_store::SkillStore>,
    pub(crate) skill_market: Arc<sisyphus_mem::skill_market::SkillMarket>,
    pub(crate) workspace_manager: Arc<WorkspaceManager>,
    pub(crate) experience_bank: Arc<sisyphus_mem::experience_bank::VectorExperienceBank>,
    pub(crate) skill_loader: Arc<SkillLoader>,
    pub(crate) llm_client: Arc<dyn LlmClient>,
    /// 默认构造时持有的具体 DynamicLlmClient，用于执行级 token 作用域
    /// （`DynamicLlmClient::scope_usage`）。override 为 `dyn LlmClient` 时为 `None`，
    /// 此时回退到 best-effort 租约+累计差值采集。
    pub(crate) llm_usage_scope_client: Option<Arc<DynamicLlmClient>>,
    /// LLM 任务级用量互斥计数：独占任务（`begin_llm_task` 返回 true）时可
    /// 对同一任务采集 before/after usage 增量；并发任务返回 false，保持 `None`。
    pub(crate) llm_in_flight: Arc<AtomicUsize>,
    pub(crate) plugin_manager: Arc<dyn PluginManagerTrait>,
    pub(crate) jcode_caller: Arc<dyn JcodeToolCaller>,
    pub(crate) chaos_runner: Arc<sisyphus_core::ChaosRunner>,
    /// Whether chaos fault injection is enabled at startup (from ChaosConfig).
    pub(crate) chaos_enabled: bool,
    /// Default fault probability for bridge-level chaos injection.
    pub(crate) chaos_fault_probability: f64,
    /// Total count of CHAOS_ERROR faults injected (direction 4: auto-fix pipeline).
    pub(crate) chaos_fault_counter: Arc<AtomicU64>,
    /// Per-fault-type counter: maps fault type string → occurrence count.
    pub(crate) chaos_fault_type_counters: Arc<parking_lot::Mutex<HashMap<String, u64>>>,
    /// Set to true when auto-fix is triggered (for testing).
    pub(crate) chaos_auto_fix_triggered: Arc<AtomicBool>,
    /// 联邦策略权重聚合视图（v0.4.0 Phase B，ADR-017）。
    ///
    /// `StrategyWeightsHandler` 持有这份共享视图：本地发布写入、入站合并更新。
    /// 挂载在桥接上而非 `RestApiState`，避免改 `RestApiState` 的 3 处构造点。
    pub(crate) strategy_weights:
        Arc<parking_lot::RwLock<sisyphus_types::strategy_weights::FederatedStrategyWeights>>,
    /// 集群 peer 管理器（`None` = 单节点/集群未启用时未创建运行时）。
    pub(crate) peer_manager: Option<Arc<crate::peer::PeerManager>>,
    /// 集群配置快照（只读，用于状态端点）。
    pub(crate) cluster_config: sisyphus_types::ClusterConfig,
    /// ADR-019：控制面协调器（门禁装配时可用；A=gRPC/内部路径）。
    pub(crate) control_plane_coordinator:
        Option<Arc<crate::peer::control_plane::ControlPlaneCoordinator>>,
    pub(crate) control_plane_state: Option<Arc<crate::peer::control_plane::ControlPlaneState>>,
    pub(crate) control_plane_tls_wired: bool,
    /// MCP 服务器 resources/prompts 快照（启动时采集，按 server prefix 聚合）。
    pub(crate) mcp_catalog: Arc<Vec<McpServerCatalog>>,
    /// MCP 执行器按 prefix 索引（用于按需 resources/read、prompts/get 代理）。
    pub(crate) mcp_executors: Arc<std::collections::HashMap<String, Arc<MCPToolExecutor>>>,
}

impl Clone for MySisyphusBridge {
    fn clone(&self) -> Self {
        Self {
            kernel: self.kernel.clone(),
            event_bus: self.event_bus.clone(),
            consensus: self.consensus.clone(),
            state_store: self.state_store.clone(),
            concrete_store: self.concrete_store.clone(),
            vector_store: self.vector_store.clone(),
            embedding_client: self.embedding_client.clone(),
            default_fuel: self.default_fuel,
            agent_registry: self.agent_registry.clone(),
            tool_registry: self.tool_registry.clone(),
            team_orchestrator: self.team_orchestrator.clone(),
            skill_registry: self.skill_registry.clone(),
            skill_store: self.skill_store.clone(),
            skill_market: self.skill_market.clone(),
            workspace_manager: self.workspace_manager.clone(),
            experience_bank: self.experience_bank.clone(),
            skill_loader: self.skill_loader.clone(),
            llm_client: self.llm_client.clone(),
            llm_usage_scope_client: self.llm_usage_scope_client.clone(),
            llm_in_flight: self.llm_in_flight.clone(),
            plugin_manager: self.plugin_manager.clone(),
            jcode_caller: self.jcode_caller.clone(),
            chaos_runner: self.chaos_runner.clone(),
            chaos_enabled: self.chaos_enabled,
            chaos_fault_probability: self.chaos_fault_probability,
            chaos_fault_counter: self.chaos_fault_counter.clone(),
            chaos_fault_type_counters: self.chaos_fault_type_counters.clone(),
            chaos_auto_fix_triggered: self.chaos_auto_fix_triggered.clone(),
            strategy_weights: self.strategy_weights.clone(),
            peer_manager: self.peer_manager.clone(),
            cluster_config: self.cluster_config.clone(),
            control_plane_coordinator: self.control_plane_coordinator.clone(),
            control_plane_state: self.control_plane_state.clone(),
            control_plane_tls_wired: self.control_plane_tls_wired,
            mcp_catalog: self.mcp_catalog.clone(),
            mcp_executors: self.mcp_executors.clone(),
        }
    }
}

/// 集群运行时：由 `main` 在构造桥接之前创建，供内核经验库装饰与后续
/// ClusterService / 经验同步处理器共享同一个 peer 管理器。
#[derive(Clone)]
pub struct ClusterRuntime {
    pub peer_manager: Arc<crate::peer::PeerManager>,
    pub node_id: String,
    /// 集群配置快照（用于 `/api/cluster/status` 可观测，不改变行为）。
    pub cluster_config: sisyphus_types::ClusterConfig,
    /// ADR-019：TLS/mTLS 是否实际装配（`tls_enabled` 且加载/接线成功）。
    pub control_plane_tls_wired: bool,
    /// ADR-019：控制面租约状态（`cluster.control_plane.enabled` 时装配）。
    pub control_plane_state: Option<Arc<crate::peer::control_plane::ControlPlaneState>>,
    /// ADR-019：多数派租约协调器（门禁/装配就绪时可用）。
    pub control_plane_coordinator: Option<Arc<crate::peer::control_plane::ControlPlaneCoordinator>>,
}

mod construction;
mod noop_fallbacks;

#[async_trait]
impl JcodeToolCaller for MySisyphusBridge {
    async fn call_tool(&self, tool_id: &str, args: Vec<u8>) -> Result<Vec<u8>, String> {
        tracing::info!(tool_id = %tool_id, "Executing jcode tool via debug socket");
        self.jcode_caller.call_tool(tool_id, args).await
    }
}

impl MySisyphusBridge {
    /// Kernel.
    pub fn kernel(&self) -> &Arc<SisyphusKernel> {
        &self.kernel
    }

    /// 未被集群广播装饰的底层经验库。
    ///
    /// 经验同步处理器必须拿这个实例而不是内核里的 `dyn ExperienceBank`：
    /// 内核那份在集群模式下被 [`PeerBroadcastExperienceBank`] 包了，远程经验
    /// 经它落库会再次广播，形成回环。
    pub fn experience_bank(&self) -> &Arc<sisyphus_mem::experience_bank::VectorExperienceBank> {
        &self.experience_bank
    }

    /// 优雅关闭 bridge：等待 in-flight LLM 请求完成。
    ///
    /// 推荐由 main.rs 在收到 SIGINT/SIGTERM 后调用。
    /// 默认 5 秒超时（与 HTTP/gRPC graceful shutdown 对齐）。
    pub async fn shutdown(&self, wait: std::time::Duration) -> Result<(), String> {
        // 先把认知追踪队列排空：SOP 执行完毕到进程退出之间仍可能有记录
        // 只待在 writer 队列里，进程一退就再也检索不到跨会话历史。
        // flush 现在会如实报告写入失败/超时，不能静默丢弃：即使后续 LLM
        // shutdown 成功，也要把「认知追踪未持久化」这件事带回给调用方。
        let trace_flush = self.kernel().execution_manager.flush_cognitive_traces().await.err();
        // 委托给 LLM client；DynamicLlmClient 内部会调用
        // provider_registry.shared_http().shutdown(wait).
        let llm = self.llm_client.shutdown(wait).await;
        match (trace_flush, llm) {
            (Some(trace_err), Ok(())) => Err(trace_err.to_string()),
            (Some(trace_err), Err(llm_err)) => Err(format!("{llm_err}; {trace_err}")),
            (None, result) => result,
        }
    }

    /// 返回共享 HTTP 客户端的**实时**统计读取器（供 `/api/metrics` 使用）。
    ///
    /// 刻意只暴露计数快照的读取闭包而非客户端句柄：`LlmClient` 定义在
    /// `sisyphus-types`，而客户端内部包装 `reqwest`，让 trait 泄漏它会把
    /// `reqwest` 引入被全 workspace 依赖的基础 crate（ADR-014 阶段 3）。
    /// None 表示桥接未启用 LLM（开发/CLI 模式）。
    pub fn http_stats_provider(
        &self,
    ) -> Option<Arc<dyn Fn() -> sisyphus_types::HttpClientStats + Send + Sync>> {
        let llm = self.llm_client.clone();
        // No LLM configured means no client to read stats from.
        llm.http_stats()?;
        Some(Arc::new(move || llm.http_stats().unwrap_or_default()))
    }
    pub(crate) fn tool_registry(&self) -> &Arc<ToolRegistry> {
        &self.tool_registry
    }
    pub(crate) fn agent_registry(&self) -> &Arc<AgentRegistry> {
        &self.agent_registry
    }
    pub(crate) fn mcp_catalog(&self) -> &Arc<Vec<McpServerCatalog>> {
        &self.mcp_catalog
    }
    pub(crate) fn mcp_executors(
        &self,
    ) -> &Arc<std::collections::HashMap<String, Arc<MCPToolExecutor>>> {
        &self.mcp_executors
    }
    pub(crate) fn skill_loader(&self) -> &Arc<SkillLoader> {
        &self.skill_loader
    }
    pub(crate) fn default_fuel(&self) -> u64 {
        self.default_fuel
    }

    /// 尝试获取「任务级 LLM 用量观测」独占租约。
    ///
    /// bridge 的 `DynamicLlmClient` 暴露的是**进程累计**计数器且被所有并发请求共享；
    /// 只有在无其他并发观测任务时，`before/after` 差值才能安全归因到当前任务。
    /// 返回 `true` 表示租约已获取（调用方必须在任务结束时调用 [`end_llm_task`]）；
    /// `false` 表示存在并发观测，调用方应将 token 记为 `None`（未知 ≠ 0），
    /// 不得把他人用量归因到本任务。
    ///
    /// 注意：这只是 best-effort 归因闸门，不会阻塞其他 LLM 请求本身；若并发请求
    /// 在租约持有期间发生了未被本闸门计入的 LLM 调用，差值仍可能污染，但该情况
    /// 要求调用方也走本闸门协议（当前 bridge 记录路径已统一接入）。
    pub(crate) fn begin_llm_task(&self) -> bool {
        self.llm_in_flight.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }

    /// 释放 [`begin_llm_task`] 获取的独占租约。
    pub(crate) fn end_llm_task(&self) {
        self.llm_in_flight.store(0, Ordering::Release);
    }

    /// 读取当前累计 LLM token 用量快照（provider 未上报时为 `None`）。
    pub(crate) fn llm_token_usage_snapshot(&self) -> Option<sisyphus_types::LlmTokenUsage> {
        self.llm_client.token_usage()
    }

    /// 在执行级 token 归因上下文中运行 future，返回 `(结果, usage)`。
    ///
    /// - 若可用具体 `DynamicLlmClient`，优先使用 task-local 执行作用域
    ///   （`DynamicLlmClient::scope_usage`），对作用域内可见的 LLM 调用实现确定性归因，
    ///   不依赖全局累计差值与独占租约。
    /// - 否则回退到 best-effort 租约+累计差值：仅在独占观测租约下采集，
    ///   并发/不可归因时返回 `None`（未知 ≠ 0，不伪造）。
    pub(crate) async fn run_with_usage_scope<Fut, T>(
        &self,
        fut: Fut,
    ) -> (T, Option<sisyphus_types::LlmTokenUsage>)
    where
        Fut: std::future::Future<Output = T>,
    {
        if self.llm_usage_scope_client.is_some() {
            // 执行作用域归因（确定性，作用域内可见调用）。
            return DynamicLlmClient::scope_usage(fut).await;
        }

        // 回退：独占租约 + 全局累计差值（best-effort）。
        let usage_lease = self.begin_llm_task();
        let usage_before = if usage_lease {
            self.llm_token_usage_snapshot()
        } else {
            None
        };
        let result = fut.await;
        let usage = if usage_lease {
            let after = self.llm_token_usage_snapshot();
            self.end_llm_task();
            crate::quality_record::token_usage_delta(usage_before, after)
        } else {
            (None, None)
        };
        let (p, c) = usage;
        let usage = match (p, c) {
            (None, None) => None,
            (Some(prompt), Some(completion)) => Some(sisyphus_types::LlmTokenUsage {
                prompt_tokens: prompt,
                completion_tokens: completion,
                calls: 0,
            }),
            (Some(prompt), None) => Some(sisyphus_types::LlmTokenUsage {
                prompt_tokens: prompt,
                completion_tokens: 0,
                calls: 0,
            }),
            (None, Some(completion)) => Some(sisyphus_types::LlmTokenUsage {
                prompt_tokens: 0,
                completion_tokens: completion,
                calls: 0,
            }),
        };
        (result, usage)
    }

    #[expect(dead_code)]
    pub(crate) async fn get_current_project_id(&self) -> Option<String> {
        self.workspace_manager.get_current().await.map(|ws| ws.project_id)
    }

    pub(crate) fn publish_event(&self, event: sisyphus_bridge_api::BridgeEvent) {
        let _ = self.event_bus.send(event);
    }

    // ── Chaos Engineering: bridge-level fault injection ───────────────────

    /// Returns the total number of CHAOS_ERROR faults injected.
    pub fn chaos_fault_count(&self) -> u64 {
        self.chaos_fault_counter.load(Ordering::Relaxed)
    }

    /// Returns true if the auto-fix background task has been spawned.
    pub fn chaos_auto_fix_was_triggered(&self) -> bool {
        self.chaos_auto_fix_triggered.load(Ordering::Relaxed)
    }

    /// Simple pseudo-random f64 in [0.0, 1.0) using a static atomic counter.
    fn chaos_rand_f64() -> f64 {
        use std::hash::{Hash, Hasher};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        COUNTER.fetch_add(1, Ordering::Relaxed).hash(&mut hasher);
        (hasher.finish() as f64) / (u64::MAX as f64)
    }

    /// 联邦策略权重聚合视图（v0.4.0 Phase B，ADR-017）。
    ///
    /// 共享视图由 [`crate::peer::StrategyWeightsHandler`] 持有：本地发布写入、
    /// 入站合并更新。暴露给 REST `/api/strategy/weights` 读取。
    pub fn strategy_weights(
        &self,
    ) -> &Arc<parking_lot::RwLock<sisyphus_types::strategy_weights::FederatedStrategyWeights>> {
        &self.strategy_weights
    }

    /// 集群 peer 管理器（Phase 6.1 只读状态端点用；`None` = 单节点）。
    pub fn peer_manager(&self) -> Option<&Arc<crate::peer::PeerManager>> {
        self.peer_manager.as_ref()
    }

    /// 集群配置快照（只读）。
    pub fn cluster_config(&self) -> &sisyphus_types::ClusterConfig {
        &self.cluster_config
    }

    /// If chaos is enabled, randomly inject a delay or error with the
    /// configured probability.  Returns `Some(ExecuteToolResponse)` when a
    /// fault is injected, or `None` to continue normal execution.
    ///
    /// ## Direction 4: Chaos → Auto-repair pipeline
    ///
    /// Every injected fault is counted.  When the total exceeds 3 the bridge
    /// automatically spawns a background self-programming repair cycle:
    /// 1. Records the fault as a `MetaLearningSample` in the kernel's meta-learner.
    /// 2. Calls `SelfProgrammingManager::resolve_gap(gap)` with a synthetic
    ///    `ToolGap` that describes the chaos-robustness improvement needed.
    pub(crate) async fn maybe_inject_chaos_fault(
        &self,
    ) -> Option<sisyphus_bridge_api::ExecuteToolResponse> {
        if !self.chaos_enabled {
            return None;
        }

        // Probability gate
        if Self::chaos_rand_f64() >= self.chaos_fault_probability {
            return None;
        }

        // 50/50 split between delay injection and error injection
        if Self::chaos_rand_f64() < 0.5 {
            // Inject an asynchronous delay in range [50, 500] ms
            let delay_ms = 50 + (Self::chaos_rand_f64() * 450.0) as u64;
            tracing::info!(delay_ms, "Chaos: injecting delay");
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            None // delay is transparent — allow execution to proceed
        } else {
            // Inject an artificial fault (return error without executing)
            tracing::info!("Chaos: injecting fault");
            let fault_type = "CHAOS_ERROR".to_string();

            // ── Increment fault counters ─────────────────────────────────
            self.chaos_fault_counter.fetch_add(1, Ordering::Relaxed);
            let total = self.chaos_fault_counter.load(Ordering::Relaxed);
            {
                let mut counters = self.chaos_fault_type_counters.lock();
                *counters.entry(fault_type.clone()).or_insert(0) += 1;
            }

            // ── Auto-fix: spawn background repair when faults exceed 3 ──
            //
            // `compare_exchange` 而不是 `store`：chaos 故障是并发的，
            // 两个请求可能同时越过阈值，各自 spawn 一个自编程循环
            // （每次都要 LLM + rustc + 沙箱，成本极高）。
            // 标志位是**闩锁**语义（`chaos_auto_fix_was_triggered` 表示
            // “是否曾触发”），因此任务结束后不复位——一次性安全阀。
            if total > 3
                && self
                    .chaos_auto_fix_triggered
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
                    .is_ok()
            {
                let kernel = self.kernel.clone();
                let enabled = self.chaos_enabled;
                let ft_for_spawn = fault_type.clone();
                // usage-scope: no-llm:non_llm_task
                tokio::spawn(async move {
                    // 1. Record fault sample to MetaLearner
                    let sample = MetaLearningSample {
                        context: serde_json::json!({
                            "fault_type": ft_for_spawn.clone(),
                            "source": "bridge_maybe_inject_chaos_fault",
                        }),
                        strategy: "chaos_auto_fix".into(),
                        params: serde_json::json!({}),
                        success: false,
                        duration_secs: 0.0,
                        timestamp: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs(),
                    };
                    {
                        let mut ml = kernel.meta_learner.lock();
                        let _ = ml.record_outcome(sample);
                    }

                    // 2. If chaos is still enabled, try to resolve the gap
                    //    via the self-programming manager.
                    if enabled {
                        let spec = ToolSpec {
                            tool_id: "chaos_auto_repair".into(),
                            required_capability: format!(
                                "Handle recurring chaos faults ({}) by implementing \
                                 retry logic, circuit breaker hardening, and error recovery",
                                ft_for_spawn
                            ),
                            expected_input: serde_json::json!({"error": ft_for_spawn}),
                            expected_output: serde_json::json!({"status": "recovered"}),
                            success_criteria: format!(
                                "System handles {} faults without crashing",
                                ft_for_spawn
                            ),
                            test_command: None,
                            workdir: None,
                        };
                        let gap = ToolGap {
                            gap_id: format!(
                                "chaos_fix_{}",
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_secs()
                            ),
                            required_capability: spec.required_capability.clone(),
                            failing_node: "bridge_execute_tool".into(),
                            suggested_tool_spec: spec,
                        };
                        let result = kernel.strategic_manager.sp_manager.resolve_gap(gap).await;
                        match result {
                            Ok(()) => tracing::info!("Chaos auto-fix resolved successfully"),
                            Err(e) => tracing::warn!("Chaos auto-fix failed: {e}"),
                        }
                    }
                });
            }

            Some(sisyphus_bridge_api::ExecuteToolResponse {
                status: format!("{}: injected fault", fault_type),
                result_json: String::new(),
            })
        }
    }
}
