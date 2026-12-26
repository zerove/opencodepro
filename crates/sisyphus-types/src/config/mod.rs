pub mod llm;
pub mod provider;
pub mod sub;

pub use llm::*;
pub use provider::*;
pub use sub::*;

use metrics::counter;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio::sync::watch;

use crate::errors::TypesError;

#[derive(Clone, Debug, Deserialize, Serialize)]
/// Config.
pub struct Config {
    /// LLM client parameters.
    #[serde(default)]
    pub llm: LlmConfig,

    /// Cognitive loop parameters.
    #[serde(default)]
    pub cognitive_loop: CognitiveLoopConfig,

    /// DAG executor parameters.
    #[serde(default)]
    pub executor: ExecutorConfig,

    /// Two-level cache (L1 DashMap + L2 SQLite) parameters.
    #[serde(default)]
    pub cache: CacheConfig,

    /// Prometheus metrics exporter.
    #[serde(default)]
    pub metrics: MetricsConfig,

    /// WASM sandbox parameters.
    #[serde(default)]
    pub sandbox: SandboxConfig,

    /// Optional MCP tool servers (stdio or HTTP).
    #[serde(default)]
    pub mcp: McpConfig,

    /// Remote skill registry parameters.
    #[serde(default)]
    pub registry: RegistryConfig,

    /// Jcode integration parameters.
    #[serde(default)]
    pub jcode: JcodeConfig,

    /// Chaos engineering parameters.
    #[serde(default)]
    pub chaos: ChaosConfig,

    /// Cluster peer protocol parameters (TODO 8.3.1 / ADR-009 § 1).
    /// 默认 disabled（保持单机行为），启用后启动 mDNS + 双向 stream。
    #[serde(default)]
    pub cluster: ClusterConfig,

    /// JWT authentication configuration for REST API.
    #[serde(default)]
    pub jwt: JwtConfig,

    /// Development loop defaults (`sisyphus dev` / TUI `/dev`).
    #[serde(default)]
    pub dev: DevConfig,

    /// Parallel team run defaults (`sisyphus team run`, M3.2).
    #[serde(default)]
    pub team: TeamRunConfig,

    /// 工具轨显式放行的危险工具（默认拒绝）。
    ///
    /// 空列表（默认）时，`bash_exec` 等危险工具在工具执行轨被拒绝；
    /// 列入此清单的工具名前缀会在默认拒绝规则之前匹配并放行。
    #[serde(default)]
    pub tool_allow_dangerous: Vec<String>,

    /// Bearer token for gRPC bridge authentication. Empty = no auth.
    #[serde(default)]
    pub auth_token: String,

    /// gRPC bridge address (e.g. `http://[::1]:50051`).
    #[serde(default = "default_bridge_address")]
    pub bridge_address: String,

    /// HTTP REST API address (e.g. `http://[::1]:8080`).
    #[serde(default = "default_http_address")]
    pub http_address: String,

    /// SSE 断线重连重放缓冲容量（条事件）。
    ///
    /// 决定 `/api/events` 的 `Last-Event-ID` 补发窗口：超出容量后旧事件淘汰。
    /// `0` 归一化为 `1`（见 `SseReplayBuffer::new`）。
    #[serde(default = "default_sse_replay_capacity")]
    pub sse_replay_capacity: usize,
}

fn default_bridge_address() -> String {
    "http://[::1]:50051".into()
}

fn default_http_address() -> String {
    "http://[::1]:8080".into()
}

fn default_sse_replay_capacity() -> usize {
    256
}

/// JWT configuration for REST API authentication.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct JwtConfig {
    /// Secret key for signing tokens. MUST be set via config or SISYPHUS_JWT_SECRET env var.
    /// No default provided - must be explicitly configured for production.
    #[serde(default)]
    pub secret: String,
    /// Access token TTL in seconds (default: 900 = 15 minutes)
    #[serde(default = "default_jwt_access_ttl")]
    pub access_ttl_secs: i64,
    /// Token issuer (default: "sisyphus-bridge")
    #[serde(default = "default_jwt_issuer")]
    pub issuer: String,
}

fn default_jwt_access_ttl() -> i64 {
    900
}

fn default_jwt_issuer() -> String {
    "sisyphus-bridge".to_string()
}

impl Default for JwtConfig {
    fn default() -> Self {
        Self {
            secret: String::new(), // Empty = must be configured via env or config file
            access_ttl_secs: default_jwt_access_ttl(),
            issuer: default_jwt_issuer(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            llm: default_llm_config(),
            cognitive_loop: CognitiveLoopConfig::default(),
            executor: ExecutorConfig::default(),
            cache: CacheConfig::default(),
            metrics: MetricsConfig::default(),
            sandbox: SandboxConfig::default(),
            mcp: McpConfig::default(),
            registry: RegistryConfig::default(),
            jcode: JcodeConfig::default(),
            chaos: ChaosConfig::default(),
            cluster: ClusterConfig::default(),
            jwt: JwtConfig::default(),
            dev: DevConfig::default(),
            team: TeamRunConfig::default(),
            tool_allow_dangerous: Vec::new(),
            auth_token: String::new(),
            bridge_address: default_bridge_address(),
            http_address: default_http_address(),
            sse_replay_capacity: default_sse_replay_capacity(),
        }
    }
}

impl Config {
    /// Save configuration to a TOML file.
    ///
    /// 原子写：先写同目录临时文件再 `rename` 覆盖，避免崩溃留下半截
    /// 配置导致下次启动解析失败（见 crate 原子写模块）。
    ///
    /// 整写前取 [`crate::atomic_write::StorageLock`] 文件锁：串行化并发整写
    /// 与外部工具写同一文件，避免后写者在不持锁时静默覆盖先写者的完整件。
    /// 锁只罩住本次写，不罩读改写窗口（需要读改写原子性的调用方须改走 [`Self::update_file`]）。
    pub fn save_to_file(&self, path: &str) -> Result<(), TypesError> {
        Self::ensure_parent_dir(path)?;
        // 锁守卫持有至写毕（作用域结束 Drop 删锁文件）。
        let _lock = Self::acquire_config_lock(path)?;
        self.save_to_file_unlocked(path)
    }

    /// 无锁原子写：只做序列化 + 同目录临时文件 rename，不取文件锁、不建父目录。
    ///
    /// 调用方必须已持有覆盖 `path` 的 [`crate::atomic_write::StorageLock`] 且父目录已存在，
    /// 否则并发整写可能互相覆盖。供 [`Self::save_to_file`] 与锁内读改写入口
    /// [`Self::update_file`] 复用；锁内切勿回头调 `save_to_file`（会二次取同一锁自死）。
    fn save_to_file_unlocked(&self, path: &str) -> Result<(), TypesError> {
        let content = toml::to_string_pretty(self).map_err(|e| {
            TypesError::StateStoreError(format!("Config serialization failed: {e}"))
        })?;
        crate::atomic_write::write_atomic(std::path::Path::new(path), content.as_bytes()).map_err(
            |source| TypesError::ConfigReadError {
                path: path.into(),
                source,
            },
        )
    }

    fn ensure_parent_dir(path: &str) -> Result<(), TypesError> {
        if let Some(parent) = std::path::Path::new(path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|source| TypesError::ConfigReadError {
                    path: path.into(),
                    source,
                })?;
            }
        }
        Ok(())
    }

    /// 取覆盖 `path` 的存储锁，错误映射沿用 `save_to_file` 既有惯例：落盘失败收敛为
    /// `ConfigReadError`，`ToolError::Io` 透传其 io::Error，其余变体转 io::Error 承载原文。
    fn acquire_config_lock(path: &str) -> Result<crate::atomic_write::StorageLock, TypesError> {
        crate::atomic_write::StorageLock::acquire_default(std::path::Path::new(path)).map_err(|e| {
            TypesError::ConfigReadError {
                path: path.into(),
                source: match e {
                    crate::tool_error::ToolError::Io(source) => source,
                    other => std::io::Error::other(other),
                },
            }
        })
    }

    /// 锁内读改写（严格版）：建父目录 → 取文件锁 → 读现有配置 → `mutate` 改 →
    /// `before_write`（在锁内、落盘前执行，如写前备份）→ 无锁原子写 → 释放锁。
    ///
    /// 读口径与 [`Self::from_file`] 一致：文件缺失走默认配置，解析/读取失败整批上抛且不写。
    /// `mutate` 返回错误时不落盘，原文件原样保留。整个窗口都在同一把文件锁内，跨进程并发
    /// 读改写因此串行化，后写者不会拿旧快照静默覆盖先写者的新增条目。
    /// 两闭包均在锁内执行：不得再调 [`Self::save_to_file`]（会二次取同锁自死），
    /// 也应避免长时间阻塞或回调进同一文件的其他读改写入口。
    pub fn update_file<F, B>(path: &str, mutate: F, before_write: B) -> Result<(), TypesError>
    where
        F: FnOnce(&mut Config) -> Result<(), TypesError>,
        B: FnOnce(&std::path::Path) -> Result<(), TypesError>,
    {
        Self::update_file_inner(
            path,
            None::<fn(&TypesError) -> Config>,
            mutate,
            before_write,
        )
    }

    /// 锁内读改写（读失败回退版）：语义同 [`Self::update_file`]，但文件存在却读取/解析失败时
    /// 改走 `on_read_error` 给出的起始配置（调用方通常在此打出告警并返回默认配置）而非整批失败。
    /// 文件缺失时仍静默走默认配置，不触发 `on_read_error`。
    pub fn update_file_with_read_fallback<F, B>(
        path: &str,
        on_read_error: impl FnOnce(&TypesError) -> Config,
        mutate: F,
        before_write: B,
    ) -> Result<(), TypesError>
    where
        F: FnOnce(&mut Config) -> Result<(), TypesError>,
        B: FnOnce(&std::path::Path) -> Result<(), TypesError>,
    {
        Self::update_file_inner(path, Some(on_read_error), mutate, before_write)
    }

    fn update_file_inner<F, B>(
        path: &str,
        on_read_error: Option<impl FnOnce(&TypesError) -> Config>,
        mutate: F,
        before_write: B,
    ) -> Result<(), TypesError>
    where
        F: FnOnce(&mut Config) -> Result<(), TypesError>,
        B: FnOnce(&std::path::Path) -> Result<(), TypesError>,
    {
        Self::ensure_parent_dir(path)?;
        let _lock = Self::acquire_config_lock(path)?;
        let mut config = match Self::from_file(path) {
            Ok(config) => config,
            Err(ref e @ TypesError::ConfigReadError { ref source, .. })
                if source.kind() == std::io::ErrorKind::NotFound =>
            {
                let _ = e;
                Config::default()
            },
            Err(error) => match on_read_error {
                Some(fallback) => fallback(&error),
                None => return Err(error),
            },
        };
        mutate(&mut config)?;
        before_write(std::path::Path::new(path))?;
        config.save_to_file_unlocked(path)
    }

    /// Load a configuration from a TOML file at `path`.
    ///
    /// 只读不取文件锁：写入方走原子写（临时文件 + rename），读者只能看到
    /// 替换前或替换后的完整件，不会读到半截内容，故无需与写锁互斥。
    ///
    /// Returns [`TypesError::ConfigReadError`] if the file cannot be read and
    /// [`TypesError::ConfigParseError`] if the TOML is malformed. Callers
    /// should treat both as fatal: the SOP engine cannot start without a
    /// valid config.
    pub fn from_file(path: &str) -> Result<Self, TypesError> {
        counter!("sisyphus_types_config_loads_total").increment(1);
        let content =
            std::fs::read_to_string(path).map_err(|source| TypesError::ConfigReadError {
                path: path.into(),
                source,
            })?;
        toml::from_str(&content).map_err(|source| TypesError::ConfigParseError {
            path: path.into(),
            source,
        })
    }

    /// Load configuration from environment variables, overriding file/default values.
    /// Prefix: `SISYPHUS_` — e.g. `SISYPHUS_SANDBOX_DEFAULT_FUEL=500000`.
    pub fn apply_env_overrides(&mut self) {
        fn env_parse<T>(key: &str) -> Option<T>
        where
            T: std::str::FromStr,
            <T as std::str::FromStr>::Err: std::fmt::Display,
        {
            let v = std::env::var(key).ok()?;
            match v.parse::<T>() {
                Ok(parsed) => Some(parsed),
                Err(error) => {
                    let preview: String = v.chars().take(128).collect();
                    tracing::warn!(key = %key, preview = %preview, error = %error, "环境变量数值解析失败，已忽略该覆盖");
                    None
                },
            }
        }
        fn env_u64(key: &str) -> Option<u64> {
            env_parse(key)
        }
        fn env_usize(key: &str) -> Option<usize> {
            env_parse(key)
        }
        fn env_u32(key: &str) -> Option<u32> {
            env_parse(key)
        }
        fn env_f64(key: &str) -> Option<f64> {
            env_parse(key)
        }
        fn env_u16(key: &str) -> Option<u16> {
            env_parse(key)
        }
        fn env_string(key: &str) -> Option<String> {
            // 不打日志：字符串变量可能含密钥（如 SISYPHUS_LLM_API_KEY）。
            std::env::var(key).ok()
        }
        fn env_bool(key: &str) -> Option<bool> {
            let v = std::env::var(key).ok()?;
            match v.to_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Some(true),
                "false" | "0" | "no" | "off" => Some(false),
                _ => {
                    let preview: String = v.chars().take(128).collect();
                    tracing::warn!(key = %key, preview = %preview, "环境变量布尔解析失败，已忽略该覆盖");
                    None
                },
            }
        }
        // Sentinel for explicit Option<T> clearing via env (empty string → None).
        fn env_optional_u64(key: &str) -> Option<Option<u64>> {
            std::env::var(key).ok().map(|v| {
                if v.is_empty() {
                    // 显式清除语义，保持静默。
                    None
                } else {
                    match v.parse() {
                        Ok(parsed) => Some(parsed),
                        Err(error) => {
                            let preview: String = v.chars().take(128).collect();
                            tracing::warn!(key = %key, preview = %preview, error = %error, "环境变量数值解析失败，已忽略该覆盖");
                            None
                        }
                    }
                }
            })
        }

        if let Some(v) = env_string("SISYPHUS_REGISTRY_URL") {
            self.registry.registry_url = v;
        }
        if let Some(v) = env_u64("SISYPHUS_REGISTRY_TIMEOUT_SECONDS") {
            self.registry.timeout_seconds = v;
        }
        if let Some(v) = env_string("SISYPHUS_JCODE_SOCKET_PATH") {
            self.jcode.socket_path = v;
        }
        // dev
        if let Some(v) = env_string("SISYPHUS_DEV_VERIFY_CMD") {
            self.dev.verify_cmd = v.trim().to_string();
        }
        // team（M3.2：SISYPHUS_TEAM_* 收敛到 Config.team）
        if let Some(v) = env_string("SISYPHUS_TEAM_CHECKPOINT_OUT") {
            self.team.checkpoint_out = v.trim().to_string();
        }
        if let Some(v) = env_string("SISYPHUS_TEAM_IMPACT_POLICY") {
            self.team.impact_policy = v.trim().to_string();
        }
        if let Some(v) = env_usize("SISYPHUS_TEAM_INTERRUPT_AFTER_BATCHES") {
            self.team.interrupt_after_batches = v;
        }
        if let Some(v) = env_usize("SISYPHUS_TEAM_IMPACT_RETRY_ROUNDS") {
            self.team.impact_retry_rounds = v;
        }
        if let Some(v) = env_string("SISYPHUS_TEAM_VERIFY_FIX_CMD") {
            self.team.verify_fix_cmd = v.trim().to_string();
        }
        if let Some(v) = env_bool("SISYPHUS_TEAM_VERIFY_RETRY") {
            self.team.verify_retry = v;
        }
        if let Some(v) = env_usize("SISYPHUS_TEAM_VERIFY_FIX_ROUNDS") {
            // 保持既有 CLI 语义：0 归一化为默认 1 轮。
            self.team.verify_fix_rounds = if v == 0 { 1 } else { v };
        }
        if let Some(v) = env_usize("SISYPHUS_TEAM_LLM_REMEDIATION_ROUNDS") {
            self.team.llm_remediation_rounds = v;
        }
        if let Some(v) = env_string("SISYPHUS_TOOL_ALLOW_DANGEROUS") {
            self.tool_allow_dangerous =
                v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        }
        if let Some(v) = env_usize("SISYPHUS_DEV_VERIFY_FIX_ATTEMPTS") {
            self.dev.verify_fix_attempts = v;
        }
        if let Some(v) = env_string("SISYPHUS_LLM_API_KEY") {
            self.llm.api_key = v;
        }
        if let Some(v) = env_string("SISYPHUS_LLM_ENDPOINT") {
            self.llm.endpoint = v;
        }
        if let Some(v) = env_string("SISYPHUS_LLM_MODEL") {
            self.llm.model = v;
        }
        if let Some(v) = env_string("SISYPHUS_LLM_BUDGET_MODE") {
            self.llm.budget_mode = match v.to_lowercase().as_str() {
                "strict" => BudgetMode::Strict,
                _ => BudgetMode::Warning,
            };
        }
        if let Some(v) = env_u64("SISYPHUS_LLM_FAST_FAIL_COOLING_SECS") {
            self.llm.fast_fail_cooling_secs = v;
        }
        if let Some(v) = env_u64("SISYPHUS_LLM_REQUEST_TIMEOUT_SECS") {
            self.llm.request_timeout_secs = v;
        }
        if let Some(v) = env_u64("SISYPHUS_LLM_CONNECT_TIMEOUT_SECS") {
            self.llm.connect_timeout_secs = v;
        }
        if let Some(v) = env_string("SISYPHUS_LLM_EMBEDDING_MODEL") {
            self.llm.embedding.model = v;
        }
        if let Some(v) = env_string("SISYPHUS_LLM_EMBEDDING_ENDPOINT") {
            self.llm.embedding.endpoint = Some(v);
        }
        if let Some(v) = env_string("SISYPHUS_LLM_EMBEDDING_PROVIDER") {
            self.llm.embedding.provider = v;
        }
        if let Some(v) = env_bool("SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY") {
            self.llm.embedding.allow_dummy_embeddings = v;
        }
        if let Some(v) = env_u32("SISYPHUS_COGNITIVE_LOOP_MAX_ITERATIONS") {
            self.cognitive_loop.max_iterations = v;
        }
        if let Some(v) = env_u64("SISYPHUS_COGNITIVE_LOOP_LLM_STAGE_TIMEOUT_SECS") {
            self.cognitive_loop.llm_stage_timeout_secs = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_CONVERGENCE_THRESHOLD") {
            self.cognitive_loop.convergence_threshold = v;
        }
        if let Some(v) = env_usize("SISYPHUS_EXECUTOR_MAX_CONCURRENT_TASKS") {
            self.executor.max_concurrent_tasks = v;
        }
        if let Some(v) = env_u64("SISYPHUS_EXECUTOR_DEFAULT_FUEL") {
            self.executor.default_fuel = v;
        }
        if let Some(v) = env_usize("SISYPHUS_CACHE_L1_CAPACITY") {
            self.cache.l1_capacity = v;
        }
        if let Some(v) = env_string("SISYPHUS_CACHE_DATABASE_URL") {
            self.cache.database_url = v;
        }
        if let Some(v) = env_bool("SISYPHUS_CACHE_ENABLE_VECTORS") {
            self.cache.enable_vectors = v;
        }
        if let Some(v) = env_usize("SISYPHUS_CACHE_VECTOR_DIMENSION") {
            self.cache.vector_dimension = v;
        }
        if let Some(v) = env_usize("SISYPHUS_CACHE_BATCH_SIZE") {
            self.cache.batch_size = v;
        }
        if let Some(v) = env_u64("SISYPHUS_CACHE_FLUSH_INTERVAL_MS") {
            self.cache.flush_interval_ms = v;
        }
        if let Some(v) = env_u16("SISYPHUS_METRICS_PROMETHEUS_PORT") {
            self.metrics.prometheus_port = v;
        }
        if let Some(v) = env_u32("SISYPHUS_SANDBOX_MAX_MEMORY_PAGES") {
            self.sandbox.max_memory_pages = v;
        }
        if let Some(v) = env_u64("SISYPHUS_SANDBOX_DEFAULT_FUEL") {
            self.sandbox.default_fuel = v;
        }
        if let Some(v) = env_string("SISYPHUS_SANDBOX_WASM_TOOLS_DIR") {
            self.sandbox.wasm_tools_dir = v;
        }
        if let Some(v) = env_bool("SISYPHUS_SANDBOX_USE_SANDBOXD") {
            self.sandbox.use_sandboxd = v;
        }
        if let Some(v) = env_string("SISYPHUS_SANDBOX_SANDBOXD_PATH") {
            self.sandbox.sandboxd_path = Some(v);
        }
        if let Some(v) = env_string("SISYPHUS_AUTH_TOKEN") {
            self.auth_token = v;
        }
        if let Some(v) = env_string("SISYPHUS_JWT_SECRET") {
            self.jwt.secret = v;
        }
        if let Some(v) = env_u64("SISYPHUS_JWT_ACCESS_TTL_SECS") {
            self.jwt.access_ttl_secs = v as i64;
        }
        if let Some(v) = env_string("SISYPHUS_JWT_ISSUER") {
            self.jwt.issuer = v;
        }
        if let Some(v) = env_string("SISYPHUS_BRIDGE_ADDRESS") {
            self.bridge_address = v;
        }
        if let Some(v) = env_string("SISYPHUS_HTTP_ADDRESS") {
            self.http_address = v;
        }
        if let Some(v) = env_usize("SISYPHUS_SSE_REPLAY_CAPACITY") {
            self.sse_replay_capacity = v;
        }
        if let Some(v) = env_bool("SISYPHUS_CHAOS_ENABLED") {
            self.chaos.enabled = v;
        }
        if let Some(v) = env_f64("SISYPHUS_CHAOS_DEFAULT_FAULT_PROBABILITY") {
            self.chaos.default_fault_probability = v;
        }
        if let Some(v) = env_u64("SISYPHUS_CHAOS_DEFAULT_DURATION_SECONDS") {
            self.chaos.default_duration_seconds = v;
        }
        if let Some(v) = env_bool("SISYPHUS_CLUSTER_ENABLED") {
            self.cluster.enabled = v;
        }
        if let Some(v) = env_string("SISYPHUS_CLUSTER_NODE_ID") {
            self.cluster.node_id = v;
        }
        if let Some(v) = env_string("SISYPHUS_CLUSTER_NAME") {
            self.cluster.cluster_name = v;
        }
        if let Some(v) = env_string("SISYPHUS_CLUSTER_PEERS") {
            self.cluster.peers =
                v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        }
        if let Some(v) = env_u64("SISYPHUS_CLUSTER_JOIN_TIMEOUT_SECS") {
            self.cluster.join_timeout_secs = v;
        }
        if let Some(v) = env_u64("SISYPHUS_CLUSTER_PEER_TTL_SECS") {
            self.cluster.peer_ttl_secs = v;
        }
        if let Some(v) = env_u64("SISYPHUS_CLUSTER_STRATEGY_SYNC_INTERVAL_SECS") {
            self.cluster.strategy_sync_interval_secs = v;
        }
        if let Some(v) = env_bool("SISYPHUS_CLUSTER_STRATEGY_SELECTION_ENABLED") {
            self.cluster.strategy_selection.enabled = v;
        }
        if let Some(v) = env_u64("SISYPHUS_CLUSTER_STRATEGY_SELECTION_MIN_USES") {
            self.cluster.strategy_selection.min_uses = v;
        }
        if let Some(v) = env_bool("SISYPHUS_CLUSTER_FEDERATED_ENABLED") {
            self.cluster.federated.enabled = v;
        }
        if let Some(v) = env_f64("SISYPHUS_CLUSTER_FEDERATED_MIN_QUALITY_SCORE") {
            self.cluster.federated.min_quality_score = v;
        }
        if let Some(v) = env_f64("SISYPHUS_CLUSTER_FEDERATED_SUCCESS_WEIGHT") {
            self.cluster.federated.success_weight = v;
        }
        if let Some(v) = env_f64("SISYPHUS_CLUSTER_FEDERATED_DEVIATION_WEIGHT") {
            self.cluster.federated.deviation_weight = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_INITIAL_BUDGET") {
            self.cognitive_loop.adaptive_depth.initial_budget = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_DECAY") {
            self.cognitive_loop.adaptive_depth.decay = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_MIN_IMPROVEMENT") {
            self.cognitive_loop.adaptive_depth.min_improvement = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_ADAPTIVE_DEPTH_CONVERGENCE_THRESHOLD") {
            self.cognitive_loop.adaptive_depth.convergence_threshold = v;
        }
        // anomaly_detector (cognitive loop v2)
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_FUEL_THRESHOLD") {
            self.cognitive_loop.anomaly_detector.fuel_threshold = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_DURATION_THRESHOLD") {
            self.cognitive_loop.anomaly_detector.duration_threshold = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_ERROR_RATE_THRESHOLD") {
            self.cognitive_loop.anomaly_detector.error_rate_threshold = v;
        }
        if let Some(v) = env_usize("SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_HISTORY_WINDOW") {
            self.cognitive_loop.anomaly_detector.history_window = v;
        }
        // token_budget: 空字符串表示清除上限 (None)，非空数字设置上限 (Some(cap))
        if let Some(v) = env_optional_u64("SISYPHUS_COGNITIVE_LOOP_TOKEN_BUDGET_CAP") {
            self.cognitive_loop.token_budget.cap = v;
        }
        if let Some(v) = env_f64("SISYPHUS_COGNITIVE_LOOP_TOKEN_BUDGET_RESERVE_RATIO") {
            self.cognitive_loop.token_budget.reserve_ratio = v;
        }
        // OpenTelemetry
        if let Some(v) = env_bool("SISYPHUS_METRICS_OTEL_ENABLED") {
            self.metrics.opentelemetry.enabled = v;
        }
        if let Some(v) = env_string("SISYPHUS_METRICS_OTEL_ENDPOINT") {
            self.metrics.opentelemetry.endpoint = v;
        }
        if let Some(v) = env_string("SISYPHUS_METRICS_OTEL_SERVICE_NAME") {
            self.metrics.opentelemetry.service_name = v;
        }
        if let Some(v) = env_f64("SISYPHUS_METRICS_OTEL_SAMPLE_RATE") {
            self.metrics.opentelemetry.sample_rate = v;
        }
    }

    /// Validate the loaded config against the engine invariants.
    ///
    /// Checks currently enforced:
    /// * When `auth_token` is set, `jwt.secret` must also be set
    ///   (otherwise the bridge cannot mint API tokens).
    /// * (Future) port ranges, retry bounds, provider model allow-list.
    ///
    /// Called automatically by [`Self::from_file`] and [`Self::apply_env_overrides`].
    pub fn validate(&self) -> Result<(), TypesError> {
        if self.auth_token.is_empty() {
            // auth_token is optional; empty = no auth
        }
        // Validate JWT config: secret is required if auth is enabled via auth_token
        if !self.auth_token.is_empty() && self.jwt.secret.is_empty() {
            return Err(TypesError::ConfigValidationError(
                "jwt.secret must be set when auth_token is configured (use SISYPHUS_JWT_SECRET env var)".to_string()
            ));
        }
        // Also warn if JWT is configured but auth_token is not (for REST API JWT auth)
        if self.jwt.secret.is_empty() && !self.auth_token.is_empty() {
            // This case is covered above
        }
        self.validate_address(&self.bridge_address, "bridge_address")?;
        self.validate_address(&self.http_address, "http_address")?;
        self.cognitive_loop.validate()?;
        self.jcode.validate()?;
        self.executor.validate()?;
        self.cache.validate()?;
        self.metrics.validate()?;
        self.sandbox.validate()?;
        self.registry.validate()?;
        self.chaos.validate()?;
        self.cluster.validate()?;
        self.dev.validate()?;
        self.team.validate()?;
        Ok(())
    }

    /// Resolve `{env:VAR}` and `{env:VAR|default}` placeholders in all string config values.
    pub fn resolve_env_placeholders(&mut self) {
        let mut content = toml::to_string_pretty(self).unwrap_or_default();
        content = resolve_env_placeholders_str(&content);
        if let Ok(resolved) = toml::from_str::<Config>(&content) {
            *self = resolved;
        }
    }

    fn validate_address(&self, addr: &str, field: &str) -> Result<(), TypesError> {
        let stripped = addr.strip_prefix("http://").or_else(|| addr.strip_prefix("https://"));
        match stripped {
            None => Err(TypesError::ConfigValidationError(format!(
                "{field}: \"{addr}\" must start with http:// or https://"
            ))),
            Some("") => Err(TypesError::ConfigValidationError(format!(
                "{field}: \"{addr}\" has no host after scheme prefix"
            ))),
            Some(rest) => {
                let host_port = rest.split('/').next().unwrap_or(rest);
                if host_port.contains(':') {
                    let port_str = host_port.split(':').next_back().unwrap_or("");
                    port_str.parse::<u16>().map_err(|_| {
                        TypesError::ConfigValidationError(format!(
                            "{field}: \"{addr}\" has invalid port number \"{port_str}\""
                        ))
                    })?;
                }
                Ok(())
            },
        }
    }
}

// Re-export LlmConfig's default function so Config's serde(default) attribute can find it.
// (It's defined in llm.rs, brought into scope via pub use llm::*.)

/// Resolve `{env:VAR}` and `{env:VAR|default}` placeholders in a string.
///
/// Patterns:
/// - `{env:VAR}` replaced with env var value, or empty string if unset
/// - `{env:VAR|default}` replaced with env var value, or `default` if unset
pub fn resolve_env_placeholders_str(input: &str) -> String {
    let mut result = input.to_string();
    while let Some(start) = result.find("{env:") {
        if let Some(end_rel) = result[start..].find('}') {
            let end = start + end_rel;
            let inner = &result[start + 5..end];
            let replacement = if let Some((var, default)) = inner.split_once('|') {
                std::env::var(var).unwrap_or_else(|_| default.to_string())
            } else {
                std::env::var(inner).unwrap_or_default()
            };
            result.replace_range(start..=end, &replacement);
        } else {
            break;
        }
    }
    result
}

/// A handle for watching a configuration file and receiving reload notifications.
///
/// Created by `Config::watch()` or `Config::watch_path()`.
/// Drop the handle to stop watching.
pub struct ConfigWatcher {
    _task: tokio::task::JoinHandle<()>,
    rx: watch::Receiver<Config>,
}

impl ConfigWatcher {
    /// Subscribe to configuration changes.
    pub fn subscribe(&self) -> watch::Receiver<Config> {
        self.rx.clone()
    }

    /// Get the current configuration (last known value).
    pub fn current(&self) -> Config {
        self.rx.borrow().clone()
    }
}

impl Config {
    /// Start watching a configuration file for changes and auto-reload.
    ///
    /// Returns a `ConfigWatcher` that broadcasts updates on changes.
    /// The watcher runs in the background until dropped.
    ///
    /// # Arguments
    /// * `path` - Path to the TOML config file to watch.
    ///
    /// # Example
    /// ```no_run
    /// # use sisyphus_types::Config;
    /// # #[tokio::main(flavor = "current_thread")]
    /// # async fn main() -> Result<(), sisyphus_types::TypesError> {
    /// let mut watcher = Config::watch("config.toml").await?;
    /// let mut rx = watcher.subscribe();
    /// while rx.changed().await.is_ok() {
    ///     println!("Config reloaded: {:?}", *rx.borrow());
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn watch(path: impl Into<PathBuf>) -> Result<ConfigWatcher, TypesError> {
        let path = path.into();
        let (tx, rx) = watch::channel(Config::default());

        // Load initial config
        let mut config = Config::from_file(path.to_str().unwrap_or(""))?;
        config.apply_env_overrides();
        config.resolve_env_placeholders();
        config.validate()?;
        tx.send_replace(config.clone());

        let path_clone = path.clone();
        let task = tokio::spawn(async move {
            use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
            use std::time::Duration;

            let (tx_event, mut rx_event) = tokio::sync::mpsc::channel(32);

            let mut watcher = match RecommendedWatcher::new(
                move |res| {
                    if let Ok(event) = res {
                        let _ = tx_event.try_send(event);
                    }
                },
                notify::Config::default().with_poll_interval(Duration::from_millis(100)),
            ) {
                Ok(w) => w,
                Err(e) => {
                    tracing::error!(error = %e, "Failed to create file watcher");
                    return;
                },
            };

            if let Err(e) = watcher.watch(&path_clone, RecursiveMode::NonRecursive) {
                tracing::error!(error = %e, path = %path_clone.display(), "Failed to watch config file");
                return;
            }

            while let Some(event) = rx_event.recv().await {
                // Only react to file modifications
                if matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_)) {
                    tracing::info!(path = %path_clone.display(), "Config file changed, reloading");
                    match Config::from_file(path_clone.to_str().unwrap_or("")) {
                        Ok(mut new_config) => {
                            new_config.apply_env_overrides();
                            new_config.resolve_env_placeholders();
                            if new_config.validate().is_ok() {
                                let _ = tx.send_replace(new_config);
                            } else {
                                tracing::error!(
                                    "Config validation failed after reload, keeping old config"
                                );
                            }
                        },
                        Err(e) => {
                            tracing::error!(error = %e, "Failed to reload config");
                        },
                    }
                }
            }
        });

        Ok(ConfigWatcher { _task: task, rx })
    }

    /// Start watching the config file at the given path.
    /// Alias for `Config::watch()`.
    pub async fn watch_path(path: impl Into<PathBuf>) -> Result<ConfigWatcher, TypesError> {
        Self::watch(path).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env_guard::lock_test_env;
    use std::fs;
    use tempfile::tempdir;

    // 同二进制内所有读写环境变量的测试共用 `lock_test_env()`：
    // 并行 libtest 下同一进程的 env 是共享状态，未持锁的断言会读到
    // 其他测试写入的覆盖值；且锁中毒后助手会自动恢复，不级联 panic。
    #[test]
    fn test_critique_timeout_validation_bounds() {
        let mut c = CognitiveLoopConfig {
            llm_stage_timeout_secs: 30,
            ..Default::default()
        };
        assert!(c.validate().is_ok());
        c.llm_stage_timeout_secs = 601;
        assert!(c.validate().is_err());
        c.llm_stage_timeout_secs = 600;
        assert!(c.validate().is_ok());
    }

    #[tokio::test]
    // 测试内串行化环境变量读写；current_thread 运行时下持有 std 锁不会死锁。
    #[allow(clippy::await_holding_lock)]
    async fn test_config_watch_and_reload() {
        let _env_lock = lock_test_env();
        let dir = tempdir().unwrap();
        let config_path = dir.path().join("config.toml");

        // Write initial config
        let initial_config = r#"
cognitive_loop = { max_iterations = 5, convergence_threshold = 0.1, llm_stage_timeout_secs = 12 }
sandbox = { max_memory_pages = 10, default_fuel = 1000000, wasm_tools_dir = "tools" }
"#;
        fs::write(&config_path, initial_config).unwrap();

        // Start watching
        let watcher = Config::watch(&config_path).await.unwrap();
        let mut rx = watcher.subscribe();

        // Get initial config (should be immediately available via watch channel)
        let config = rx.borrow().clone();
        assert_eq!(config.cognitive_loop.max_iterations, 5);
        assert_eq!(config.cognitive_loop.llm_stage_timeout_secs, 12);

        // Modify config file - ensure watcher is running first
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let updated_config = r#"
cognitive_loop = { max_iterations = 10, convergence_threshold = 0.1 }
sandbox = { max_memory_pages = 10, default_fuel = 1000000, wasm_tools_dir = "tools" }
"#;
        fs::write(&config_path, updated_config).unwrap();

        // Give the file system and watcher time to detect the change
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        // Wait for reload - use timeout to avoid hanging
        let changed = tokio::time::timeout(std::time::Duration::from_secs(5), rx.changed()).await;
        assert!(changed.is_ok(), "Timeout waiting for config reload");
        let _ = changed.unwrap();

        let config = rx.borrow().clone();
        assert_eq!(config.cognitive_loop.max_iterations, 10);

        drop(watcher);
    }

    #[test]
    fn test_resolve_env_placeholders_str() {
        let _env_lock = lock_test_env();
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名带 SISYPHUS_TEST_ 前缀。
        let _guard =
            unsafe { crate::env_guard::EnvVarGuard::set("SISYPHUS_TEST_VAR", "hello_world") };
        let input = "prefix_{env:SISYPHUS_TEST_VAR}_suffix";
        let result = resolve_env_placeholders_str(input);
        assert_eq!(result, "prefix_hello_world_suffix");
    }

    #[test]
    fn test_resolve_env_placeholders_with_default() {
        let _env_lock = lock_test_env();
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名带 SISYPHUS_UNLIKELY_ 前缀。
        let _guard =
            unsafe { crate::env_guard::EnvVarGuard::set("SISYPHUS_UNLIKELY_VAR_XYZ", "set_value") };
        let result = resolve_env_placeholders_str("{env:SISYPHUS_UNLIKELY_VAR_XYZ|fallback}");
        assert_eq!(result, "set_value");
    }

    #[test]
    fn test_resolve_env_placeholders_missing_uses_default() {
        let result =
            resolve_env_placeholders_str("{env:SISYPHUS_DEFINITELY_MISSING_VAR_999|my_default}");
        assert_eq!(result, "my_default");
    }

    #[test]
    fn test_resolve_env_placeholders_missing_no_default() {
        let result = resolve_env_placeholders_str("{env:SISYPHUS_DEFINITELY_MISSING_VAR_999}");
        assert_eq!(result, "");
    }

    #[test]
    fn test_resolve_env_placeholders_no_pattern() {
        let result = resolve_env_placeholders_str("no placeholders here");
        assert_eq!(result, "no placeholders here");
    }

    #[test]
    fn test_apply_env_overrides_cache_batch_and_flush() {
        let _env_lock = lock_test_env();
        static PAIRS: [(&str, &str); 2] = [
            ("SISYPHUS_CACHE_BATCH_SIZE", "250"),
            ("SISYPHUS_CACHE_FLUSH_INTERVAL_MS", "500"),
        ];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名均为配置覆盖专用。
        let _guard = unsafe { crate::env_guard::env_var_guards(&PAIRS) };
        let mut config = Config::default();
        config.apply_env_overrides();
        assert_eq!(config.cache.batch_size, 250);
        assert_eq!(config.cache.flush_interval_ms, 500);
    }

    #[test]
    fn test_apply_env_overrides_invalid_numeric_keeps_default_and_valid_overrides() {
        let _guard = lock_test_env();
        // 坏值：解析失败应保持默认（100/100），不 panic。
        {
            static PAIRS: [(&str, &str); 2] = [
                ("SISYPHUS_CACHE_BATCH_SIZE", "abc"),
                ("SISYPHUS_CACHE_FLUSH_INTERVAL_MS", "not-a-number"),
            ];
            // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
            let _env = unsafe { crate::env_guard::env_var_guards(&PAIRS) };
            let mut config = Config::default();
            config.apply_env_overrides();
            assert_eq!(config.cache.batch_size, 100);
            assert_eq!(config.cache.flush_interval_ms, 100);
        }
        // 对照合法值：应被覆盖，防假绿（若坏值分支误吞一切，此处会红）。
        {
            static PAIRS: [(&str, &str); 2] = [
                ("SISYPHUS_CACHE_BATCH_SIZE", "250"),
                ("SISYPHUS_CACHE_FLUSH_INTERVAL_MS", "500"),
            ];
            // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
            let _env = unsafe { crate::env_guard::env_var_guards(&PAIRS) };
            let mut config = Config::default();
            config.apply_env_overrides();
            assert_eq!(config.cache.batch_size, 250);
            assert_eq!(config.cache.flush_interval_ms, 500);
        }
    }

    #[test]
    fn test_apply_env_overrides_team_run_config() {
        static PAIRS: [(&str, &str); 8] = [
            ("SISYPHUS_TEAM_CHECKPOINT_OUT", "  .sisyphus/ckpt.json  "),
            ("SISYPHUS_TEAM_IMPACT_POLICY", "observe"),
            ("SISYPHUS_TEAM_INTERRUPT_AFTER_BATCHES", "2"),
            ("SISYPHUS_TEAM_IMPACT_RETRY_ROUNDS", "3"),
            ("SISYPHUS_TEAM_VERIFY_FIX_CMD", " cargo fmt --all "),
            ("SISYPHUS_TEAM_VERIFY_RETRY", "yes"),
            ("SISYPHUS_TEAM_VERIFY_FIX_ROUNDS", "0"),
            ("SISYPHUS_TEAM_LLM_REMEDIATION_ROUNDS", "4"),
        ];
        let _serial = lock_test_env();
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
        let _env = unsafe { crate::env_guard::env_var_guards(&PAIRS) };
        let mut config = Config::default();
        config.apply_env_overrides();
        assert_eq!(config.team.checkpoint_out, ".sisyphus/ckpt.json");
        assert_eq!(config.team.impact_policy, "observe");
        assert_eq!(config.team.interrupt_after_batches, 2);
        assert_eq!(config.team.impact_retry_rounds, 3);
        assert_eq!(config.team.verify_fix_cmd, "cargo fmt --all");
        assert!(config.team.verify_retry);
        assert_eq!(config.team.verify_fix_rounds, 1, "0 归一化为 1 轮");
        assert_eq!(config.team.llm_remediation_rounds, 4);
        config.validate().expect("合法 team 配置应通过校验");
    }

    #[test]
    fn test_team_config_deserializes_with_defaults_and_validates() {
        let config: Config = toml::from_str("[team]\nimpact_policy = \"observe\"\n")
            .expect("partial [team] should deserialize");
        assert_eq!(config.team.impact_policy, "observe");
        assert_eq!(config.team.verify_fix_rounds, 1);
        assert!(!config.team.verify_retry);
        assert_eq!(config.team.llm_remediation_rounds, 0);

        let mut bad = Config::default();
        bad.team.impact_policy = "not-a-policy".to_string();
        assert!(bad.validate().is_err());
        bad.team.impact_policy = "record_affected".to_string();
        bad.team.llm_remediation_rounds = 101;
        assert!(bad.validate().is_err());
        bad.team.llm_remediation_rounds = 100;
        bad.validate().expect("上界 100 合法");
    }

    #[test]
    fn test_apply_env_overrides_llm_timeouts_and_jwt() {
        let _env_lock = lock_test_env();
        static PAIRS: [(&str, &str); 6] = [
            ("SISYPHUS_LLM_FAST_FAIL_COOLING_SECS", "60"),
            ("SISYPHUS_LLM_REQUEST_TIMEOUT_SECS", "10"),
            ("SISYPHUS_LLM_CONNECT_TIMEOUT_SECS", "3"),
            ("SISYPHUS_JWT_SECRET", "test-secret"),
            ("SISYPHUS_JWT_ACCESS_TTL_SECS", "1800"),
            ("SISYPHUS_JWT_ISSUER", "test-issuer"),
        ];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名均为配置覆盖专用。
        let _guard = unsafe { crate::env_guard::env_var_guards(&PAIRS) };
        let mut config = Config::default();
        config.apply_env_overrides();
        assert_eq!(config.llm.fast_fail_cooling_secs, 60);
        assert_eq!(config.llm.request_timeout_secs, 10);
        assert_eq!(config.llm.connect_timeout_secs, 3);
        assert_eq!(config.jwt.secret, "test-secret");
        assert_eq!(config.jwt.access_ttl_secs, 1800);
        assert_eq!(config.jwt.issuer, "test-issuer");
    }

    #[test]
    fn test_sse_replay_capacity_default_and_env_override() {
        let _env_lock = lock_test_env();
        static PAIRS: [(&str, &str); 1] = [("SISYPHUS_SSE_REPLAY_CAPACITY", "1024")];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名为配置覆盖专用。
        let _guard = unsafe { crate::env_guard::env_var_guards(&PAIRS) };
        let mut config = Config::default();
        assert_eq!(config.sse_replay_capacity, 256, "默认重放窗口 256");
        config.apply_env_overrides();
        assert_eq!(config.sse_replay_capacity, 1024);
    }

    #[test]
    fn test_apply_env_overrides_embedding_allow_dummy() {
        let _env_lock = lock_test_env();
        // 先确保变量**不存在**，再验证默认值。必须用 unset 而非 set：
        // 本用例的第一个断言就是「未设置时应为 false」，预设成 "true"
        // 会让该断言必然失败。
        //
        // 用守卫而非裸 remove_var：后者在开发者本机恰好设过该变量时会
        // 永久删掉它。
        //
        // 注意守卫只恢复**它自己创建那一刻**的 previous 值，它管不到
        // 创建之后别人对同名变量的改动。所以下面两处显式设置也各自
        // 用独立守卫，而不是靠这一枚「兜住全部」。
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名为配置覆盖专用。
        let _env =
            unsafe { crate::env_guard::EnvVarGuard::unset("SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY") };
        // 默认值应为 false
        let mut config = Config::default();
        config.apply_env_overrides();
        assert!(
            !config.llm.embedding.allow_dummy_embeddings,
            "默认应为 false，生产环境应显式启用"
        );

        // 显式启用
        // 用守卫而非裸 set_var：守卫创建时只记住了「unset 之前的值」，
        // 中途的裸 set_var 完全在它的视野之外。原先的注释误以为
        // 「守卫能保证后续两处 set_var 结束后一并恢复」，实际不能——
        // panic 时变量会残留在 "false"，泄漏给同二进制的后续测试。
        {
            // SAFETY: 同上。
            let _on = unsafe {
                crate::env_guard::EnvVarGuard::set("SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY", "true")
            };
            let mut config = Config::default();
            config.apply_env_overrides();
            assert!(config.llm.embedding.allow_dummy_embeddings);
        }

        // 显式关闭
        {
            // SAFETY: 同上。
            let _off = unsafe {
                crate::env_guard::EnvVarGuard::set("SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY", "false")
            };
            let mut config = Config::default();
            config.apply_env_overrides();
            assert!(!config.llm.embedding.allow_dummy_embeddings);
        }
    }

    #[test]
    fn test_apply_env_overrides_anomaly_detector() {
        let _guard = lock_test_env();
        static PAIRS: [(&str, &str); 4] = [
            (
                "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_FUEL_THRESHOLD",
                "4.5",
            ),
            (
                "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_DURATION_THRESHOLD",
                "5.5",
            ),
            (
                "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_ERROR_RATE_THRESHOLD",
                "0.42",
            ),
            (
                "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_HISTORY_WINDOW",
                "50",
            ),
        ];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
        let _env = unsafe { crate::env_guard::env_var_guards(&PAIRS) };

        let mut config = Config::default();
        config.apply_env_overrides();

        assert!((config.cognitive_loop.anomaly_detector.fuel_threshold - 4.5).abs() < 1e-9);
        assert!((config.cognitive_loop.anomaly_detector.duration_threshold - 5.5).abs() < 1e-9);
        assert!((config.cognitive_loop.anomaly_detector.error_rate_threshold - 0.42).abs() < 1e-9);
        assert_eq!(config.cognitive_loop.anomaly_detector.history_window, 50);
    }

    #[test]
    fn test_apply_env_overrides_anomaly_detector_missing_keeps_defaults() {
        let _guard = lock_test_env();
        // 未设置环境变量时应保持 Default 值。用守卫而非裸 remove_var：
        // 后者会永久删掉开发者本机可能已设的同名变量，且不可恢复。
        const KEYS: [&str; 4] = [
            "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_FUEL_THRESHOLD",
            "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_DURATION_THRESHOLD",
            "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_ERROR_RATE_THRESHOLD",
            "SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_HISTORY_WINDOW",
        ];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
        let _envs = KEYS
            .iter()
            // SAFETY: 同上。
            .map(|k| unsafe { crate::env_guard::EnvVarGuard::unset(k) })
            .collect::<Vec<_>>();

        let mut config = Config::default();
        config.apply_env_overrides();
        assert!((config.cognitive_loop.anomaly_detector.fuel_threshold - 2.0).abs() < 1e-9);
        assert!((config.cognitive_loop.anomaly_detector.duration_threshold - 3.0).abs() < 1e-9);
        assert!((config.cognitive_loop.anomaly_detector.error_rate_threshold - 0.3).abs() < 1e-9);
        assert_eq!(config.cognitive_loop.anomaly_detector.history_window, 20);
    }

    // ── 联邦经验聚合配置（v0.4.0 Phase A）──────────────────────────

    /// TOML 中的 `[cluster.federated]` 必须真正被解析到 `ClusterConfig`。
    ///
    /// 光有字段没有接线是这类「策略开关」最常见的失败模式：配置写了、
    /// 启动日志也说开了，但 `main` 读到的还是 `Default`。
    #[test]
    fn test_cluster_federated_parsed_from_toml() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            r#"
[cluster]
enabled = true
[cluster.federated]
enabled = true
min_quality_score = 0.45
success_weight = 0.8
deviation_weight = 0.2
"#,
        )
        .unwrap();

        let config = Config::from_file(path.to_str().expect("utf-8 path")).expect("parse config");

        assert!(config.cluster.federated.enabled);
        assert!((config.cluster.federated.min_quality_score - 0.45).abs() < 1e-9);
        assert!((config.cluster.federated.success_weight - 0.8).abs() < 1e-9);
        assert!((config.cluster.federated.deviation_weight - 0.2).abs() < 1e-9);
    }

    /// 缺省（无 `[cluster.federated]`）时默认关闭，且默认参数是干净的。
    #[test]
    fn test_cluster_federated_defaults_disabled() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[cluster]\nenabled = false\n").unwrap();

        let config = Config::from_file(path.to_str().expect("utf-8 path")).expect("parse config");

        assert!(!config.cluster.federated.enabled, "默认必须关闭过滤");
        assert!((config.cluster.federated.min_quality_score - 0.2).abs() < 1e-9);
        assert!(config.cluster.federated.validate().is_ok());
    }

    /// 环境变量能覆盖联邦聚合的全部四个字段。
    #[test]
    fn test_apply_env_overrides_cluster_federated() {
        let _guard = lock_test_env();
        static PAIRS: [(&str, &str); 4] = [
            ("SISYPHUS_CLUSTER_FEDERATED_ENABLED", "true"),
            ("SISYPHUS_CLUSTER_FEDERATED_MIN_QUALITY_SCORE", "0.55"),
            ("SISYPHUS_CLUSTER_FEDERATED_SUCCESS_WEIGHT", "0.9"),
            ("SISYPHUS_CLUSTER_FEDERATED_DEVIATION_WEIGHT", "0.1"),
        ];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
        let _env = unsafe { crate::env_guard::env_var_guards(&PAIRS) };

        let mut config = Config::default();
        config.apply_env_overrides();

        assert!(config.cluster.federated.enabled);
        assert!((config.cluster.federated.min_quality_score - 0.55).abs() < 1e-9);
        assert!((config.cluster.federated.success_weight - 0.9).abs() < 1e-9);
        assert!((config.cluster.federated.deviation_weight - 0.1).abs() < 1e-9);
    }

    /// 策略权重同步周期：env 覆盖 + 默认值。
    #[test]
    fn test_apply_env_overrides_cluster_strategy_sync_interval_secs() {
        let _guard = lock_test_env();
        static PAIRS: [(&str, &str); 1] = [("SISYPHUS_CLUSTER_STRATEGY_SYNC_INTERVAL_SECS", "25")];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
        let _env = unsafe { crate::env_guard::env_var_guards(&PAIRS) };

        let mut config = Config::default();
        config.apply_env_overrides();
        assert_eq!(config.cluster.strategy_sync_interval_secs, 25);
    }

    /// 执行路径消费集群权重：env 覆盖 + 默认关闭。
    #[test]
    fn test_apply_env_overrides_cluster_strategy_selection() {
        let _guard = lock_test_env();
        static PAIRS: [(&str, &str); 2] = [
            ("SISYPHUS_CLUSTER_STRATEGY_SELECTION_ENABLED", "true"),
            ("SISYPHUS_CLUSTER_STRATEGY_SELECTION_MIN_USES", "9"),
        ];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
        let _env = unsafe { crate::env_guard::env_var_guards(&PAIRS) };

        let mut config = Config::default();
        assert!(!config.cluster.strategy_selection.enabled, "默认必须关闭");
        config.apply_env_overrides();
        assert!(config.cluster.strategy_selection.enabled);
        assert_eq!(config.cluster.strategy_selection.min_uses, 9);
    }

    /// 启用后 `min_uses = 0` 必须被校验拒绝；未启用时同一取值不影响启动。
    #[test]
    fn test_cluster_strategy_selection_validation() {
        let mut config = Config::default();
        config.cluster.strategy_selection.min_uses = 0;
        assert!(
            config.cluster.validate().is_ok(),
            "未启用时不应因不参与判定的字段拦住启动"
        );

        config.cluster.strategy_selection.enabled = true;
        let err = config.cluster.validate().expect_err("启用后 min_uses = 0 必须被拒");
        assert!(
            err.to_string().contains("strategy_selection.min_uses"),
            "错误信息应指明是哪个字段：{err}"
        );

        config.cluster.strategy_selection.min_uses = 1;
        assert!(config.cluster.validate().is_ok(), "1 是合法下限");
    }

    /// 策略权重同步周期默认值（60），且 0 表示「只收不发」是合法的。
    #[test]
    fn test_cluster_strategy_sync_interval_default_and_zero_allowed() {
        let _guard = lock_test_env();
        const KEYS: [&str; 1] = ["SISYPHUS_CLUSTER_STRATEGY_SYNC_INTERVAL_SECS"];
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试。
        let _env = KEYS
            .iter()
            .map(|k| unsafe { crate::env_guard::EnvVarGuard::unset(k) })
            .collect::<Vec<_>>();

        let config = Config::default();
        assert_eq!(config.cluster.strategy_sync_interval_secs, 60);

        let mut disabled = Config::default();
        disabled.cluster.strategy_sync_interval_secs = 0;
        assert!(disabled.cluster.validate().is_ok());
    }

    // ── save_to_file 原子写 ──────────────────────────────────────────

    fn assert_no_tmp_residue(dir: &std::path::Path) {
        let leftovers: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");
    }

    fn assert_no_tmp_or_lock_residue(dir: &std::path::Path) {
        assert_no_tmp_residue(dir);
        let leftovers: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".lock"))
            .collect();
        assert!(leftovers.is_empty(), "不应残留锁文件：{leftovers:?}");
    }

    /// 保存后 `from_file` 往返应与原配置序列化等价，并无临时残留。
    /// Config 未派生 PartialEq，故比较两侧的 TOML 序列化文本；
    /// 字段取最小显式改动（auth_token），避免与 Default 的差异掩盖丢字段。
    #[test]
    fn test_save_to_file_roundtrip_and_no_tmp_residue() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut config = Config::default();
        config.auth_token = "roundtrip-marker".to_string();

        config.save_to_file(path.to_str().expect("utf-8 path")).unwrap();

        let loaded = Config::from_file(path.to_str().expect("utf-8 path")).unwrap();
        assert_eq!(
            toml::to_string_pretty(&loaded).unwrap(),
            toml::to_string_pretty(&config).unwrap()
        );
        assert_eq!(loaded.auth_token, "roundtrip-marker");
        assert_no_tmp_residue(dir.path());
    }

    /// 重复保存应覆盖旧内容（rename 覆盖语义），且不残留临时文件。
    #[test]
    fn test_save_to_file_overwrites_existing() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let path_str = path.to_str().expect("utf-8 path");

        let mut first = Config::default();
        first.auth_token = "first".to_string();
        first.save_to_file(path_str).unwrap();

        let mut second = Config::default();
        second.auth_token = "second".to_string();
        second.save_to_file(path_str).unwrap();

        let loaded = Config::from_file(path_str).unwrap();
        assert_eq!(loaded.auth_token, "second");
        assert_no_tmp_residue(dir.path());
    }

    /// 保存到深层不存在的父目录应自动建目录并写成功（既有语义不变）。
    #[test]
    fn test_save_to_file_creates_deep_parent_dir() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("a/b/c/config.toml");
        let config = Config::default();

        config.save_to_file(path.to_str().expect("utf-8 path")).unwrap();

        assert!(path.exists());
        let loaded = Config::from_file(path.to_str().expect("utf-8 path")).unwrap();
        assert_eq!(
            toml::to_string_pretty(&loaded).unwrap(),
            toml::to_string_pretty(&config).unwrap()
        );
        assert_no_tmp_residue(path.parent().unwrap());
    }

    /// 两线程各持独立 Config 实例并发整写同一路径：全部应成功，落盘应为
    /// 某一完整写入版本（可被 from_file 解析且 auth_token 为两者之一）。
    /// 语义边界：后写者胜，不合并、不保证哪一方胜出；本锁只串行化整写临界区，
    /// 不提供读改写原子性。锁守卫 Drop 后不应残留 .tmp-/.lock 文件。
    #[test]
    fn test_save_to_file_concurrent_whole_writes_complete_and_clean() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let path_str = path.to_str().expect("utf-8 path").to_string();

        let mut handles = Vec::new();
        for marker in ["writer-a", "writer-b"] {
            let path_str = path_str.clone();
            handles.push(std::thread::spawn(move || {
                let mut config = Config::default();
                config.auth_token = marker.to_string();
                for _ in 0..10 {
                    config.save_to_file(&path_str).unwrap();
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }

        let loaded = Config::from_file(&path_str).unwrap();
        assert!(
            loaded.auth_token == "writer-a" || loaded.auth_token == "writer-b",
            "落盘应为某一完整写入版本，实得 auth_token={:?}",
            loaded.auth_token
        );
        assert_no_tmp_or_lock_residue(dir.path());
    }

    // ── update_file 锁内读改写 ─────────────────────────────────────

    /// 两线程各以独立 `update_file` 闭包向同一路径追加不同条目（各 5 次）：
    /// 每次读改写都在同一把文件锁内串行化，最终两方条目应全部保留。
    /// 这是真读改写不丢断言：旧的「读快照→改→整写」在并发下会后写者胜、丢先写者条目。
    /// 条目落在 `stdio_servers`（按前缀键的映射）。
    #[test]
    fn test_update_file_concurrent_read_modify_write_preserves_both_sides() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let path_str = path.to_str().expect("utf-8 path").to_string();
        // 起始件：默认配置落盘，双方首次读改写都从同一基线出发。
        Config::default().save_to_file(&path_str).unwrap();

        let mut handles = Vec::new();
        for prefix in ["side-a", "side-b"] {
            let path_str = path_str.clone();
            handles.push(std::thread::spawn(move || {
                for i in 0..5 {
                    let key = format!("{prefix}-{i}");
                    Config::update_file(
                        &path_str,
                        |cfg| {
                            cfg.mcp.stdio_servers.insert(key.clone(), format!("cmd-{key}"));
                            Ok(())
                        },
                        |_p| Ok(()),
                    )
                    .unwrap();
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }

        let loaded = Config::from_file(&path_str).unwrap();
        for prefix in ["side-a", "side-b"] {
            for i in 0..5 {
                let key = format!("{prefix}-{i}");
                assert_eq!(
                    loaded.mcp.stdio_servers.get(&key).map(String::as_str),
                    Some(format!("cmd-{key}").as_str()),
                    "并发读改写不应丢条目：{key}"
                );
            }
        }
        assert_eq!(loaded.mcp.stdio_servers.len(), 10, "应恰有两方各 5 条");
        assert_no_tmp_or_lock_residue(dir.path());
    }

    /// 闭包返回业务错误时应不落盘：原文件内容逐字节不变，且无 `.tmp-`/`.lock` 残留。
    #[test]
    fn test_update_file_mutate_error_leaves_file_unchanged_and_no_residue() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let path_str = path.to_str().expect("utf-8 path").to_string();
        let mut seed = Config::default();
        seed.auth_token = "seed-token".to_string();
        seed.save_to_file(&path_str).unwrap();
        let before = fs::read_to_string(&path).unwrap();

        let err = Config::update_file(
            &path_str,
            |cfg| {
                cfg.auth_token = "should-not-persist".to_string();
                Err(TypesError::InternalError("业务拒绝".to_string()))
            },
            |_p| Ok(()),
        )
        .expect_err("闭包错误必须整批上抛");
        assert!(
            err.to_string().contains("业务拒绝"),
            "应透传闭包错误原文：{err}"
        );

        let after = fs::read_to_string(&path).unwrap();
        assert_eq!(after, before, "闭包返错时文件内容必须逐字节不变");
        assert_no_tmp_or_lock_residue(dir.path());
    }
}
