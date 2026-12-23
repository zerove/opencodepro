//! 桥接构造与控制面访问器。
//!
//! 本模块逐字承接原 `bridge_service.rs` 中 `MySisyphusBridge` 的
//! 三个控制面 getter 与异步构造入口 `new()`，仅在模块路径层面
//! 与根文件分离，装配顺序、错误文案与 cfg 条件保持不变。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
use std::sync::{Arc, RwLock};

use crate::jcode_caller::DebugSocketToolCaller;
use sisyphus_core::SisyphusKernel;
use sisyphus_mem::skill_store::SkillStore;
use sisyphus_mem::SisyphusStore;
#[cfg(feature = "sandbox")]
use sisyphus_sandbox::{PluginManager, WasmToolExecutor};
use sisyphus_tools_agent::agent_registry::AgentRegistry;
use sisyphus_tools_agent::jcode_executor::JcodeToolExecutor;
use sisyphus_tools_agent::skill_registry::RemoteSkillRegistry;
use sisyphus_tools_agent::team::TeamOrchestrator;
use sisyphus_tools_core::feedback::FeedbackStore;
use sisyphus_tools_core::hook::{hooks_from_skill, HookRegistry};
use sisyphus_tools_executor::executor::BuiltinToolExecutor;
use sisyphus_tools_executor::executor_mcp::MCPToolExecutor;
use sisyphus_tools_llm::{DynamicLlmClient, LlmClient};
use sisyphus_tools_mcp::custom_tool::CustomToolLoader;
use sisyphus_tools_mcp::mcp::McpTool;
use sisyphus_tools_mcp::tool_registry::{ToolInfo, ToolRegistry, ToolSource};
use sisyphus_tools_session::skill::SkillLoader;
use sisyphus_types::{Config, ExecutorRouter, PluginManagerTrait, ToolExecutor};

use super::{ClusterRuntime, McpServerCatalog, MySisyphusBridge};
use crate::consensus::LocalConsensus;
use crate::strategic_executor::StrategicExecutor;
use crate::tools::{register_builtin_tools, register_strategic_tools};
use sisyphus_intel::MetaLearningSynthesizer;
use tracing::{info, warn};

impl MySisyphusBridge {
    /// New.
    ///
    /// `cluster` 传入集群运行时（peer 管理器 + 本节点 ID）时，内核的经验库
    /// 会被 [`PeerBroadcastExperienceBank`] 装饰，本地新增经验在落库成功后自动
    /// 推送给所有 peer；`None` 表示单节点运行，行为与集群之前完全一致。
    pub async fn new(
        shared_config: Arc<RwLock<Config>>,
        llm_client_override: Option<Arc<dyn LlmClient>>,
        cluster: Option<ClusterRuntime>,
    ) -> Result<Self, sisyphus_types::TypesError> {
        let config_snapshot = shared_config
            .read()
            .map_err(|e| sisyphus_types::TypesError::ToolExecutionError {
                tool_id: "init".into(),
                details: format!("Config lock poisoned: {e}"),
            })?
            .clone();
        let (
            cache_config,
            max_tasks,
            _wasm_tools_dir,
            _max_mem_pages,
            stdio_servers,
            http_servers,
            default_fuel,
            embedding_provider,
            embedding_model,
            embedding_endpoint,
            _use_sandboxd,
            _sandboxd_path,
        ) = (
            config_snapshot.cache.clone(),
            config_snapshot.executor.max_concurrent_tasks,
            config_snapshot.sandbox.wasm_tools_dir.clone(),
            config_snapshot.sandbox.max_memory_pages,
            config_snapshot.mcp.stdio_servers.clone(),
            config_snapshot.mcp.http_servers.clone(),
            config_snapshot.executor.default_fuel,
            config_snapshot.llm.embedding.provider.clone(),
            config_snapshot.llm.embedding.model.clone(),
            config_snapshot.llm.embedding.endpoint.clone(),
            config_snapshot.sandbox.use_sandboxd,
            config_snapshot.sandbox.sandboxd_path.clone(),
        );

        // Destructure sandbox-specific vars (underscore-prefixed to suppress unused warnings when sandbox is disabled)
        #[cfg(feature = "sandbox")]
        let (wasm_tools_dir, max_mem_pages, use_sandboxd, sandboxd_path) = (
            _wasm_tools_dir,
            _max_mem_pages,
            _use_sandboxd,
            _sandboxd_path,
        );

        // Create shared DynamicLlmClient for all LLM-dependent components.
        // Keep concrete client when we own it so bridge can use execution-scoped token
        // attribution (`DynamicLlmClient::scope_usage`) instead of global lease+delta.
        //
        // 提前到这里构造：embedding 客户端随后复用同一 SharedHttpClient
        //（连接池 / 统计 / shutdown 与默认端点、provider 流量合一）。
        let (dyn_llm_client, llm_usage_scope_client): (
            Arc<dyn LlmClient>,
            Option<Arc<DynamicLlmClient>>,
        ) = match llm_client_override {
            Some(client) => (client, None),
            None => {
                let c = Arc::new(DynamicLlmClient::new(shared_config.clone()));
                (c.clone() as Arc<dyn LlmClient>, Some(c))
            },
        };

        let store = Arc::new(
            SisyphusStore::new(&cache_config.database_url, &config_snapshot).await.map_err(
                |e| {
                    sisyphus_types::TypesError::StateStoreError(format!(
                        "Failed to init SisyphusStore: {e}"
                    ))
                },
            )?,
        );
        let state_store = store.state.clone();

        let vector_store = Arc::new(
            sisyphus_mem::VectorMemoryStore::new(store.pool()).await.map_err(|e| {
                sisyphus_types::TypesError::StateStoreError(format!(
                    "Failed to init VectorMemoryStore: {e}"
                ))
            })?,
        );

        let sim_iterations = max_tasks.max(1) * 64;
        let allow_dummy_embeddings = config_snapshot.llm.embedding.allow_dummy_embeddings;
        let embedding_client: Arc<dyn sisyphus_tools_llm::EmbeddingClient> = {
            if embedding_provider == "openai" {
                let (api_key, shared_http) = {
                    let config = shared_config.read().map_err(|e| {
                        sisyphus_types::TypesError::ToolExecutionError {
                            tool_id: "init".into(),
                            details: format!("Config lock poisoned: {e}"),
                        }
                    })?;
                    (
                        config.llm.api_key.clone(),
                        llm_usage_scope_client.as_ref().and_then(|c| c.shared_http()),
                    )
                };
                let endpoint = embedding_endpoint
                    .clone()
                    .unwrap_or_else(|| "https://api.openai.com/v1".into());
                let client = match shared_http {
                    Some(shared) => Ok(sisyphus_tools_llm::OpenAiEmbeddingClient::new_with_http(
                        api_key,
                        endpoint,
                        embedding_model,
                        shared,
                    )),
                    // 传入 llm_client_override 时无法取得其内部共享客户端：
                    // 仍走 SharedHttpClient（同一 SISYPHUS_HTTP_* 口径），但不与 override 共池。
                    None => sisyphus_tools_llm::OpenAiEmbeddingClient::new(
                        api_key,
                        endpoint,
                        embedding_model,
                    ),
                }
                .map_err(|e| sisyphus_types::TypesError::ConfigReadError {
                    path: "embedding_config".into(),
                    source: std::io::Error::other(e),
                })?;
                Arc::new(client)
            } else if allow_dummy_embeddings {
                // 允许使用 DummyEmbeddingClient（测试/开发模式）。
                // 此模式下，嵌入向量为文本哈希的伪向量，无语义区分度，
                // 语义经验检索将退化为噪声。
                tracing::warn!(
                    provider = %embedding_provider,
                    "Embedding provider is not \"openai\"; using DummyEmbeddingClient \
                     (hash-based pseudo-vectors, NO semantic quality). \
                     Semantic experience recall is degraded. \
                     Set [llm.embedding] allow_dummy_embeddings = false and \
                     provider = \"openai\" for production use."
                );
                Arc::new(sisyphus_tools_llm::DummyEmbeddingClient)
            } else {
                // B1 修复：禁止静默降级。缺少有效嵌入provider时，必须在启动时失败，
                // 而不是仅警告后继续使用伪嵌入。
                return Err(sisyphus_types::TypesError::ToolExecutionError {
                    tool_id: "init".into(),
                    details: format!(
                        "Embedding provider '{}' is not 'openai' and allow_dummy_embeddings is false. \
                         Configure [llm.embedding] provider='openai' with a valid API key, \
                         or set allow_dummy_embeddings = true only for testing/development.",
                        embedding_provider
                    ),
                });
            }
        };
        let experience_bank = Arc::new(
            sisyphus_mem::experience_bank::VectorExperienceBank::new(
                state_store.clone(),
                vector_store.clone(),
                embedding_client.clone(),
            )
            .await
            .map_err(|e| {
                sisyphus_types::TypesError::StateStoreError(format!(
                    "Failed to init VectorExperienceBank: {e}"
                ))
            })?,
        );
        let simulator = Arc::new(sisyphus_intel::MonteCarloSimulator::with_experience_bank(
            sim_iterations,
            experience_bank.clone(),
        ));

        // ── Primary executor ──────────────────────────────────
        // WASM executor (requires wasmtime); falls back to noop when sandbox is disabled.
        // When use_sandboxd is true, spawns sandboxd as a subprocess instead of embedding wasmtime.
        // PluginManager is initialized alongside the wasm executor.
        #[allow(unused_mut)]
        let (wasm_executor, plugin_manager): (
            Arc<dyn ToolExecutor>,
            Arc<dyn PluginManagerTrait>,
        ) = {
            #[cfg(feature = "sandbox")]
            {
                use crate::sandboxd_client::SandboxdClient;
                use async_trait::async_trait;
                use sisyphus_types::types::PluginDescriptor;

                // Minimal empty PluginManager for sandboxd mode (plugin lifecycle
                // is managed by the daemon process, not the bridge).
                struct SandboxdPluginManager;
                #[async_trait]
                impl PluginManagerTrait for SandboxdPluginManager {
                    async fn register_plugin(&self, _d: PluginDescriptor) -> Result<(), String> {
                        Err("Plugins handled by sandboxd process, not bridge".into())
                    }
                    fn unload_plugin(&self, _n: &str) -> Result<(), String> {
                        Err("Plugins handled by sandboxd process, not bridge".into())
                    }
                    fn list_plugins(&self) -> Vec<PluginDescriptor> {
                        Vec::new()
                    }
                }

                let (exec, pm): (Arc<dyn ToolExecutor>, Arc<dyn PluginManagerTrait>) =
                    if use_sandboxd {
                        let sandboxd_bin =
                            sandboxd_path.unwrap_or_else(|| "sisyphus-sandboxd".into());
                        info!(
                            "Using sandboxd at {sandboxd_bin} (wasm_tools_dir={wasm_tools_dir}, max_mem_pages={max_mem_pages})",
                        );
                        let client =
                            SandboxdClient::spawn(&sandboxd_bin, &wasm_tools_dir, max_mem_pages)
                                .await
                                .map_err(|e| sisyphus_types::TypesError::ToolExecutionError {
                                    tool_id: "sandboxd".into(),
                                    details: format!("Failed to spawn sandboxd: {e}"),
                                })?;
                        let noop_pm: Arc<dyn PluginManagerTrait> = Arc::new(SandboxdPluginManager);
                        (Arc::new(client) as Arc<dyn ToolExecutor>, noop_pm)
                    } else {
                        let exec = WasmToolExecutor::with_config(
                            Some(PathBuf::from(&wasm_tools_dir)),
                            Some(max_mem_pages),
                        )
                        .map_err(|e| {
                            sisyphus_types::TypesError::ToolExecutionError {
                                tool_id: "init".into(),
                                details: format!("Failed to create WasmToolExecutor: {e}"),
                            }
                        })?;
                        let inner = exec.clone();
                        let pm = PluginManager::new(inner);
                        (
                            Arc::new(exec) as Arc<dyn ToolExecutor>,
                            pm as Arc<dyn PluginManagerTrait>,
                        )
                    };
                (exec, pm)
            }
            #[cfg(not(feature = "sandbox"))]
            {
                warn!("Sandbox disabled: WASM execution & plugin management unavailable");
                let noop_exec: Arc<dyn ToolExecutor> =
                    Arc::new(super::noop_fallbacks::NoopToolExecutor);
                let noop_pm: Arc<dyn PluginManagerTrait> =
                    Arc::new(super::noop_fallbacks::NoopPluginManager);
                (noop_exec, noop_pm)
            }
        };

        // Secondary executor: built-in tools
        let mut registry = HookRegistry::new();
        let loader = SkillLoader::new().with_user_dir().with_project_dir(std::path::Path::new("."));
        let skills = loader.load_all();
        for skill in skills {
            let hooks = hooks_from_skill(&skill.name, &skill.triggers, &skill.instructions);
            registry.register_all(hooks);
        }

        let llm_client_for_bridge = dyn_llm_client.clone();

        let builtin_executor: Arc<dyn ToolExecutor> = Arc::new(BuiltinToolExecutor {
            registry,
            llm_client: {
                let c: Arc<dyn LlmClient> = dyn_llm_client.clone();
                c
            },
            feedback_store: Arc::new(FeedbackStore::new(".omo/feedback")),
            file_mutation_sink: None,
            // 默认装载工具轨权限检查：危险工具 deny，配置显式放行可覆盖。
            permission_checker: Some(Arc::new(
                sisyphus_tools_system::permissions::PermissionChecker::with_default_dangerous_deny(
                    config_snapshot
                        .tool_allow_dangerous
                        .iter()
                        .map(|p| (p.clone(), sisyphus_tools_core::Permission::Allow))
                        .collect(),
                ),
            )),
        });

        // Build router: WASM = default (backward compat), builtin = "builtin:" prefix
        let router = Arc::new(ExecutorRouter::new(wasm_executor.clone()));
        router.register("builtin", builtin_executor);

        // Register Jcode high-order agent via privileged RPC channel
        let jcode_executor = Arc::new(JcodeToolExecutor::new());
        router.register("jcode", jcode_executor.clone());

        // ── Roadmap Storage Init ──────────────────────────────────────────
        let sql_store = store.roadmap.clone();
        let _proposal_manager = Arc::new(sisyphus_roadmap::proposal_manager::ProposalManager::new(
            state_store.clone(),
        ));

        let proposal_manager = Arc::new(sisyphus_roadmap::proposal_manager::ProposalManager::new(
            state_store.clone(),
        ));

        let strategic_executor = Arc::new(StrategicExecutor::new(
            state_store.clone(),
            sql_store.clone(),
            dyn_llm_client.clone(),
            cache_config.database_url.clone().into(),
            proposal_manager.clone(),
        ));

        router.register("strategic", strategic_executor.clone());

        // ── Tool Registry & Custom Tools ──
        let tool_registry = Arc::new(ToolRegistry::new());

        // Load custom tools (.opencode/tools/*.toml)
        let custom_loader = CustomToolLoader::new(".opencode/tools");
        let custom_defs = custom_loader.load_and_register(&tool_registry).await.unwrap_or_default();

        // Create CustomToolExecutor for these tools (requires sandbox)
        #[allow(unused_variables)]
        let custom_executor: Option<Arc<dyn ToolExecutor>> = {
            #[cfg(feature = "sandbox")]
            {
                let exec = Arc::new(
                    sisyphus_sandbox::CustomToolExecutor::new(custom_defs).map_err(|e| {
                        sisyphus_types::TypesError::ToolExecutionError {
                            tool_id: "init".into(),
                            details: format!("Failed to create CustomToolExecutor: {e}"),
                        }
                    })?,
                );
                Some(exec as Arc<dyn ToolExecutor>)
            }
            #[cfg(not(feature = "sandbox"))]
            {
                if !custom_defs.is_empty() {
                    warn!("Sandbox disabled: custom tools from .opencode/tools are not available");
                }
                None
            }
        };
        if let Some(exec) = custom_executor {
            router.register("tools", exec);
        }

        // Collect MCP tool/resource/prompt info for agent registration and catalog
        let mut mcp_servers: Vec<(String, String, Vec<McpTool>)> = Vec::new();
        let mut mcp_catalog: Vec<McpServerCatalog> = Vec::new();
        let mut mcp_executors: std::collections::HashMap<String, Arc<MCPToolExecutor>> =
            std::collections::HashMap::new();

        // Optional MCP executors
        for (prefix, command_line) in &stdio_servers {
            let parts: Vec<&str> = command_line.split_whitespace().collect();
            if parts.is_empty() {
                warn!("Empty MCP stdio command for prefix '{prefix}', skipping");
                continue;
            }
            let cmd = parts[0];
            let args: Vec<&str> = parts[1..].to_vec();
            match MCPToolExecutor::from_stdio(cmd, &args).await {
                Ok(mcp) => {
                    let mcp = Arc::new(mcp);
                    let tools = mcp.list_tools().await.unwrap_or_default();
                    let (resources, resource_templates) = match mcp.list_resources().await {
                        Ok(r) => (r.resources, r.resource_templates),
                        Err(_) => (Vec::new(), Vec::new()),
                    };
                    let prompts = match mcp.list_prompts().await {
                        Ok(p) => p.prompts,
                        Err(_) => Vec::new(),
                    };
                    info!(
                        "Connected MCP server '{prefix}' via stdio: {command_line} ({} tools, {} resources, {} prompts)",
                        tools.len(),
                        resources.len(),
                        prompts.len()
                    );
                    mcp_catalog.push(McpServerCatalog {
                        server_prefix: prefix.clone(),
                        label: command_line.clone(),
                        resources,
                        resource_templates,
                        prompts,
                    });
                    mcp_servers.push((prefix.clone(), command_line.clone(), tools));
                    mcp_executors.insert(prefix.clone(), mcp.clone());
                    router.register(prefix, mcp);
                },
                Err(e) => {
                    warn!("Failed to start MCP server for prefix '{prefix}': {e}");
                },
            }
        }
        for (prefix, url) in &http_servers {
            match MCPToolExecutor::from_url(url).await {
                Ok(mcp) => {
                    let mcp = Arc::new(mcp);
                    let tools = mcp.list_tools().await.unwrap_or_default();
                    let (resources, resource_templates) = match mcp.list_resources().await {
                        Ok(r) => (r.resources, r.resource_templates),
                        Err(_) => (Vec::new(), Vec::new()),
                    };
                    let prompts = match mcp.list_prompts().await {
                        Ok(p) => p.prompts,
                        Err(_) => Vec::new(),
                    };
                    info!(
                        "Connected MCP server '{prefix}' via HTTP: {url} ({} tools, {} resources, {} prompts)",
                        tools.len(),
                        resources.len(),
                        prompts.len()
                    );
                    mcp_catalog.push(McpServerCatalog {
                        server_prefix: prefix.clone(),
                        label: url.to_string(),
                        resources,
                        resource_templates,
                        prompts,
                    });
                    mcp_servers.push((prefix.clone(), url.to_string(), tools));
                    mcp_executors.insert(prefix.clone(), mcp.clone());
                    router.register(prefix, mcp);
                },
                Err(e) => {
                    warn!("Failed to connect MCP server for '{prefix}' at {url}: {e}");
                },
            }
        }

        let tool_executor: Arc<dyn ToolExecutor> = router.clone();
        let standard_reflector = Arc::new(sisyphus_intel::StandardReflector);
        // B3：循环内各 LLM 阶段统一使用 cognitive_loop.llm_stage_timeout_secs。
        let stage_timeout =
            std::time::Duration::from_secs(config_snapshot.cognitive_loop.llm_stage_timeout_secs);
        let llm_reflector = Arc::new(sisyphus_intel::LlmReflector::with_timeout(
            dyn_llm_client.clone(),
            stage_timeout,
        ));
        let reflector = Arc::new(sisyphus_intel::HybridReflector::new(
            standard_reflector,
            llm_reflector,
        ));
        let topo_evolver = Arc::new(sisyphus_intel::TopologicalSOPEvolver::new());
        let evolver = Arc::new(sisyphus_intel::LlmEvolver::with_timeout(
            dyn_llm_client.clone(),
            topo_evolver,
            tool_executor.clone(),
            stage_timeout,
        ));
        let llm_logical_simulator = Arc::new(
            sisyphus_intel::simulation::LlmLogicalSimulator::with_timeout(
                dyn_llm_client.clone(),
                stage_timeout,
            ),
        );
        let intel = Arc::new(sisyphus_intel::SisyphusIntel::new(
            simulator.clone(),
            llm_logical_simulator,
            reflector,
            evolver,
        ));

        let meta_learner = Arc::new(parking_lot::Mutex::new(
            sisyphus_tools_llm_tools::meta_learner::MetaLearner::new(".omo/meta"),
        ));
        // 联邦策略权重视图（v0.4.0 Phase B/E，ADR-017）：必须**提前**构造。
        // 此前它只在末尾的 struct literal 里内联创建，synthesizer 拿不到同一个
        // Arc，于是「执行路径消费集群权重」只能是空话——读的是一份永远为空的
        // 视图。现在 handler 写、synthesizer 读的是同一份。
        let strategy_weights = Arc::new(parking_lot::RwLock::new(
            sisyphus_types::strategy_weights::FederatedStrategyWeights::default(),
        ));
        let strategy_selection = config_snapshot.cluster.strategy_selection;
        if strategy_selection.enabled {
            tracing::info!(
                min_uses = strategy_selection.min_uses,
                "Cluster strategy selection enabled: execution path may use federated weights"
            );
        }
        let meta_synthesizer = Arc::new(
            MetaLearningSynthesizer::new(
                Arc::new(sisyphus_intel::GoalDrivenSynthesizer::new(
                    tool_executor.clone(),
                )),
                meta_learner.clone(),
            )
            .with_federated_selection(strategy_weights.clone(), strategy_selection),
        );
        let synthesizer = Arc::new(sisyphus_intel::StrategicSopSynthesizer::new(
            meta_synthesizer,
            simulator.clone(),
        ));

        let consensus = Arc::new(LocalConsensus);

        // 复用上方按 provider 配置构造的嵌入客户端（kernel 当前未消费
        // 该参数，但签名上应传入配置一致的实例而非无条件 Dummy）。
        let embedding_client = embedding_client.clone();
        let bridge_embedding_client = embedding_client.clone();

        // ── SOP Structured Store Init & Migration ──────────────────────────────
        let sop_store = store.sop.clone();

        match sop_store.migrate_from_mfs(&state_store).await {
            Ok(count) => info!(
                count,
                "Successfully migrated {} SOPs to structured storage", count
            ),
            Err(e) => warn!(error = %e, "SOP migration failed (might be already migrated"),
        }

        let workspace_manager = Arc::new(
            sisyphus_tools_agent::workspace_manager::WorkspaceManager::new(state_store.clone()),
        );
        workspace_manager.init().await.map_err(|e| {
            sisyphus_types::TypesError::StateStoreError(format!(
                "Failed to init WorkspaceManager: {e}"
            ))
        })?;
        // 集群模式下，内核写经验时顺带广播到 peer；接收端走 apply_remote，
        // 不经过该装饰器，因此不会形成广播回环。
        let kernel_experience_bank: Arc<dyn sisyphus_types::experience::ExperienceBank> =
            match cluster.as_ref() {
                Some(runtime) => Arc::new(crate::peer::PeerBroadcastExperienceBank::new(
                    experience_bank.clone(),
                    runtime.peer_manager.clone(),
                )),
                None => experience_bank.clone(),
            };

        let kernel = Arc::new(SisyphusKernel::new(
            state_store.clone(),
            sop_store.clone(),
            vector_store.clone(),
            kernel_experience_bank,
            tool_executor,
            Arc::new(sisyphus_tools_executor::executor::test_cmds::TestExecutor::new()),
            intel,
            dyn_llm_client.clone(),
            dyn_llm_client.clone(),
            Arc::new(sisyphus_tools_llm_tools::expert_reviewer::DefaultExpertReviewer),
            synthesizer,
            meta_learner,
            consensus.clone(),
            sql_store.clone(),
            embedding_client,
        ));

        // ── 认知循环配置接线（评审 A4）─────────────────────────────────
        // 此前 SisyphusKernel 内部硬编码 CognitiveLoopConfig::default()，
        // 配置文件/环境变量中的 [cognitive_loop] 与 [cognitive_loop.adaptive_depth]
        // 从不生效。此处把用户配置应用到 StrategicManager。
        kernel
            .strategic_manager
            .apply_cognitive_loop_config(config_snapshot.cognitive_loop.clone());

        // ── 自编程产物目录接线 ────────────────────────────────────────
        // 自编程编译出的 wasm 必须落在沙箱读取的同一个目录，否则行为探针
        // 加载不到刚编译的模块（`WasmCompiler` 的默认值只是 `tools`）。
        kernel
            .strategic_manager
            .sp_manager
            .set_tools_dir(PathBuf::from(&config_snapshot.sandbox.wasm_tools_dir));

        strategic_executor.set_kernel(Arc::downgrade(&kernel));

        // Create and populate the agent registry
        let agent_registry = Arc::new(AgentRegistry::new(dyn_llm_client.clone()));
        agent_registry.register_builtin();
        // Bridge 团队端点接受显式 TeamPlan，需有代理承接 `builtin:` 前缀工具
        //（如 `builtin:file_write`）。仅 Bridge 注册，不改变 CLI 内置代理列表。
        agent_registry.register(
            "builtin",
            sisyphus_tools_agent::agent_registry::AgentInfo {
                display_name: "内置工具".into(),
                description: "Bridge 内置工具（builtin: 前缀）".into(),
                tool_prefixes: vec!["builtin:".into()],
                max_concurrency: 8,
            },
        );

        // Populate tool registry from MCP servers
        for (prefix, _label, tools) in &mcp_servers {
            for tool in tools {
                let tool_id = format!("{}:{}", prefix, tool.name);
                tool_registry.register(
                    &tool_id,
                    ToolInfo {
                        name: tool.name.clone(),
                        description: tool.description.clone().unwrap_or_default(),
                        parameters: tool.input_schema.clone(),
                        source: ToolSource::Mcp {
                            server_prefix: prefix.clone(),
                        },
                    },
                );
            }
        }
        // Register built-in and agent tools from BuiltinToolExecutor
        register_builtin_tools(&tool_registry);
        // Register strategic tools from StrategicExecutor
        register_strategic_tools(&tool_registry);

        info!(
            "Tool registry initialized with {} tools",
            tool_registry.len()
        );

        // Register MCP server agents with their tool prefixes
        for (prefix, label, tools) in &mcp_servers {
            agent_registry.register_mcp_server(prefix, label, tools.len());
        }
        info!(
            "Agent registry initialized with {} agents",
            agent_registry.list().len()
        );

        // 装配 planner LLM，使 gRPC `DecomposeGoal`（以及需要时由调用方触发的
        // 目标分解）在 Bridge 路径可用；与 CLI 路径使用同一 LLM 客户端实例。
        let team_llm: Option<Arc<dyn LlmClient>> = Some(dyn_llm_client);
        let team_orchestrator = TeamOrchestrator::new(
            agent_registry.clone(),
            kernel.execution_manager.tool_router.clone(),
            team_llm,
        );

        // ── Roadmap Migration ──────────────────────────────────────────────
        let roadmap_manager = sisyphus_roadmap::RoadmapManager::new(
            state_store.clone(),
            sql_store.clone(),
            proposal_manager.clone(),
        );
        match roadmap_manager.migrate_to_sql(&sql_store).await {
            Ok(count) => info!(
                count,
                "Successfully migrated {} projects to structured storage", count
            ),
            Err(e) => warn!(error = %e, "Roadmap migration failed (might be already migrated)"),
        }

        // ── Skill Registry Init ──────────────────────────────────────────
        let skill_store = Arc::new(SkillStore::new(store.pool()).await.map_err(|e| {
            sisyphus_types::TypesError::StateStoreError(format!("Failed to init SkillStore: {e}"))
        })?);

        let registry_url = {
            let config = shared_config.read().map_err(|e| {
                sisyphus_types::TypesError::ToolExecutionError {
                    tool_id: "init".into(),
                    details: format!("Config lock poisoned: {e}"),
                }
            })?;
            config.registry.registry_url.clone()
        };

        let skill_registry = Arc::new(RemoteSkillRegistry::new(
            registry_url.clone(),
            skill_store.clone(),
            router.clone(),
        ));

        // Skill market: multi-registry search / publish client.
        let skill_market = Arc::new(sisyphus_mem::skill_market::SkillMarket::new(
            sisyphus_mem::skill_market::SkillMarketConfig {
                registries: vec![registry_url],
                ..sisyphus_mem::skill_market::SkillMarketConfig::default()
            },
        ));

        // ── Workspace Management Init ──────────────────────────────────────

        // ── Chaos Config ─────────────────────────────────────────────────
        let (chaos_enabled, chaos_fault_probability) = {
            let config = shared_config.read().map_err(|e| {
                sisyphus_types::TypesError::ToolExecutionError {
                    tool_id: "init".into(),
                    details: format!("Config lock poisoned: {e}"),
                }
            })?;
            (config.chaos.enabled, config.chaos.default_fault_probability)
        };

        let (peer_manager, cluster_config) = match cluster.as_ref() {
            Some(rt) => (Some(rt.peer_manager.clone()), rt.cluster_config.clone()),
            None => (None, config_snapshot.cluster.clone()),
        };

        let bridge = MySisyphusBridge {
            kernel,
            state_store,
            concrete_store: store.state.clone(),
            vector_store,
            embedding_client: bridge_embedding_client,
            default_fuel,
            agent_registry,
            tool_registry,
            team_orchestrator: Arc::new(team_orchestrator),
            skill_registry,
            skill_store,
            skill_market,
            workspace_manager,
            experience_bank,
            skill_loader: Arc::new(loader),
            llm_client: llm_client_for_bridge,
            llm_usage_scope_client,
            llm_in_flight: Arc::new(AtomicUsize::new(0)),
            consensus,
            event_bus: tokio::sync::broadcast::channel(1024).0,
            plugin_manager,
            jcode_caller: Arc::new(DebugSocketToolCaller::new(
                shared_config
                    .read()
                    .map_err(|_| sisyphus_types::TypesError::ToolExecutionError {
                        tool_id: "init".into(),
                        details: "Config lock poisoned".into(),
                    })?
                    .jcode
                    .socket_path
                    .clone(),
            )),
            chaos_runner: Arc::new(sisyphus_core::ChaosRunner::new()),
            chaos_enabled,
            chaos_fault_probability,
            chaos_fault_counter: Arc::new(AtomicU64::new(0)),
            chaos_fault_type_counters: Arc::new(parking_lot::Mutex::new(HashMap::new())),
            chaos_auto_fix_triggered: Arc::new(AtomicBool::new(false)),
            strategy_weights,
            peer_manager,
            cluster_config,
            mcp_catalog: Arc::new(mcp_catalog),
            mcp_executors: Arc::new(mcp_executors),
        };

        let bridge_arc = Arc::new(bridge);
        jcode_executor.set_caller(bridge_arc.clone());

        Ok(bridge_arc.as_ref().clone())
    }
}

#[cfg(test)]
mod planner_wiring_tests {
    use super::*;
    use sisyphus_bridge_api::DecomposeGoalRequest;

    /// Bridge 构造必须把 LLM 客户端装配为团队 planner，使 gRPC `DecomposeGoal`
    /// 不再恒返回 `NoPlanner`；用确定性固定响应客户端验证分解链路可用。
    #[tokio::test]
    async fn bridge_team_planner_decomposes_goal() {
        let mut cfg = Config::default();
        cfg.llm.embedding.allow_dummy_embeddings = true;
        cfg.cache.database_url = "sqlite::memory:".to_string();
        let llm = Arc::new(sisyphus_tools_llm::metis::FixedResponseClient(
            r#"{"tasks":[{"id":"inspect","agent":"builtin","tool_id":"builtin:file_read","args":{"path":"/tmp/x"},"depends_on":[]}]}"#
                .to_string(),
        ));
        let bridge = MySisyphusBridge::new(Arc::new(RwLock::new(cfg)), Some(llm), None)
            .await
            .expect("构造 bridge");

        let resp = bridge
            .decompose_goal_impl(tonic::Request::new(DecomposeGoalRequest {
                goal_id: "goal-wired".to_string(),
                objective: "inspect a file".to_string(),
                context: String::new(),
            }))
            .await
            .expect("DecomposeGoal RPC 应返回");
        let inner = resp.into_inner();
        assert!(inner.success, "分解应成功: {}", inner.error);
        assert_eq!(inner.tasks.len(), 1);
        assert_eq!(inner.tasks[0].id, "inspect");
        assert_eq!(inner.tasks[0].agent_id, "builtin");
        assert_eq!(inner.tasks[0].tool_id, "builtin:file_read");
    }
}
