//! Dynamic LLM client that retrieves configuration from a shared config store.
//!
//! Supports per-agent model overrides, circuit breaker, model router, and budget tracking.

use async_trait::async_trait;
use parking_lot::RwLock as ParkingRwLock;
use serde_json::{json, Value};
use sisyphus_types::Config;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

static LLM_CHAT_CALLS: AtomicU64 = AtomicU64::new(0);
static LLM_CHAT_REPEAT_CALLS: AtomicU64 = AtomicU64::new(0);
static LLM_CHAT_SEEN: OnceLock<parking_lot::Mutex<VecDeque<String>>> = OnceLock::new();
const LLM_CHAT_SEEN_CAP: usize = 256;

fn record_llm_chat_call(seen_key: &str) -> (u64, bool, u64) {
    let total = LLM_CHAT_CALLS.fetch_add(1, Ordering::Relaxed) + 1;
    let repeated = {
        let guard = LLM_CHAT_SEEN
            .get_or_init(|| parking_lot::Mutex::new(VecDeque::with_capacity(LLM_CHAT_SEEN_CAP)));
        let mut q = guard.lock();
        let is_repeat = q.iter().any(|k| k == seen_key);
        if !is_repeat {
            if q.len() == LLM_CHAT_SEEN_CAP {
                q.pop_front();
            }
            q.push_back(seen_key.to_owned());
        }
        is_repeat
    };
    let repeats = if repeated {
        LLM_CHAT_REPEAT_CALLS.fetch_add(1, Ordering::Relaxed) + 1
    } else {
        LLM_CHAT_REPEAT_CALLS.load(Ordering::Relaxed)
    };
    (total, repeated, repeats)
}

use crate::circuit_breaker::CircuitBreaker;
use crate::http_client::{RequestGuard, SharedHttpClient, SharedHttpClientConfig};
use crate::metis::LlmClient;
use crate::model_router::{ModelConfig, ModelRouter};
use crate::provider::registry::build_provider_registry_with;
use crate::provider::{ChatMessage, ChatRole, ProviderRegistry};

use super::{BudgetProvider, RequestContext};

/// A proxy client that retrieves LLM configuration dynamically from a shared config store.
///
/// Supports per-agent model overrides via `Config.llm.agents`.
///
/// Integrates a [`CircuitBreaker`] to prevent cascading failures and a [`ModelRouter`]
/// for cost tracking (model selection can be wired on top of the existing config-based resolution).
pub struct DynamicLlmClient {
    config: Arc<RwLock<Config>>,
    /// 一个共享 HTTP 客户端同时承载默认 `[llm]` 端点与 `[[llm.providers]]`
    /// 流量（连接池、统计、关闭生命周期只有一份）。
    http: Option<Arc<SharedHttpClient>>,
    /// 共享客户端构造失败原因（`new` 保持不 panic；`chat` 时显式返回该错误）。
    http_error: Option<String>,
    breaker: CircuitBreaker,
    router: Arc<ModelRouter>,
    budget_provider: Option<Arc<dyn BudgetProvider>>,
    pub(super) current_context: Arc<RwLock<Option<RequestContext>>>,
    current_category: Arc<RwLock<Option<String>>>,
    provider_registry: Option<ProviderRegistry>,
    /// Per-model fast-fail cooling: after a connection-level failure for a
    /// specific model, calls to that model are rejected immediately until the
    /// window expires. An unreachable model degrades quickly while others
    /// remain usable.
    fast_fail_until: Arc<ParkingRwLock<HashMap<String, std::time::Instant>>>,
    /// provider 上报的 token 用量（仅统计真实上报值，不混估算）。
    token_usage: Arc<TokenUsageCounters>,
    /// 检测到 provider **静默截断**了 prompt（上报的 prompt token 远小于我们
    /// 实际发出的量）。本地 provider（ollama 默认 num_ctx 较小）会保留尾部、
    /// 丢掉开头，且不报错 —— 模型因此可能在「没看到开头」的情况下作答。
    prompt_truncated: Arc<std::sync::atomic::AtomicBool>,
}

/// provider 上报的 token 计数（原子累加）。
#[derive(Debug, Default)]
struct TokenUsageCounters {
    prompt_tokens: std::sync::atomic::AtomicU64,
    completion_tokens: std::sync::atomic::AtomicU64,
    calls: std::sync::atomic::AtomicU64,
}

impl TokenUsageCounters {
    fn record(&self, prompt: Option<u64>, completion: Option<u64>) {
        use std::sync::atomic::Ordering;
        // 只有一个字段上报时也算一次有效上报：宁少不少，但不伪造。
        if prompt.is_none() && completion.is_none() {
            return;
        }
        if let Some(v) = prompt {
            self.prompt_tokens.fetch_add(v, Ordering::Relaxed);
        }
        if let Some(v) = completion {
            self.completion_tokens.fetch_add(v, Ordering::Relaxed);
        }
        self.calls.fetch_add(1, Ordering::Relaxed);

        // 同步写入当前执行作用域（若已激活），实现执行级归因。
        // 作用域本身由 `sisyphus_types::usage_scope` 提供：执行编排层（core 的
        // DAG 执行器）也依赖它来跨 spawn 传播，因此两边必须是同一个 task-local。
        sisyphus_types::usage_scope::record_current(prompt, completion);
    }

    fn snapshot(&self) -> sisyphus_types::LlmTokenUsage {
        use std::sync::atomic::Ordering;
        sisyphus_types::LlmTokenUsage {
            prompt_tokens: self.prompt_tokens.load(Ordering::Relaxed),
            completion_tokens: self.completion_tokens.load(Ordering::Relaxed),
            calls: self.calls.load(Ordering::Relaxed),
        }
    }
}

/// 默认端点单次请求超时：`llm.request_timeout_secs` 与共享 client 的传输层
/// 请求上限取较小者（显式的 HTTP 上限是硬天花板，避免默认端点绕过它）。
fn default_request_timeout(llm_request_timeout_secs: u64, shared_ceiling: Duration) -> Duration {
    Duration::from_secs(llm_request_timeout_secs).min(shared_ceiling)
}

/// 粗略估算一段文本的 token 数。
///
/// CJK 字符约 1 字 1 token，其余约 4 字符 1 token。只用于「provider 是不是
/// 截断了我们的 prompt」这一相对比较，不需要精确。
fn estimate_tokens(text: &str) -> u64 {
    let mut cjk = 0u64;
    let mut other = 0u64;
    for c in text.chars() {
        let is_cjk = matches!(c as u32,
            0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF | 0x20000..=0x2FA1F);
        if is_cjk {
            cjk += 1;
        } else {
            other += 1;
        }
    }
    cjk + other / 4
}

impl DynamicLlmClient {
    /// 本次运行中，provider 是否**静默截断**过 prompt。
    ///
    /// 典型场景：本地 ollama 的 `num_ctx` 默认较小（实测 37KB 的 prompt 被裁到
    /// ~2050 token，保留尾部、丢掉开头，且不报错）。此时模型可能根本没看到
    /// 任务的开头部分，却仍会给出自信的答案。
    pub fn prompt_truncated(&self) -> bool {
        self.prompt_truncated.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 比较「我们发出的 token 估算」与「provider 上报的 prompt token」，
    /// 差距过大即判定 provider 截断了 prompt。
    fn note_prompt_truncation(&self, sent_text: &str, reported_prompt_tokens: Option<u64>) {
        use std::sync::atomic::Ordering;
        let Some(reported) = reported_prompt_tokens else {
            return;
        };
        let estimate = estimate_tokens(sent_text);
        // 容忍 30% 的估算误差；低于 70% 视为被裁剪。
        if estimate > 512 && reported * 10 < estimate * 7 {
            self.prompt_truncated.store(true, Ordering::Relaxed);
            tracing::warn!(
                target: "llm",
                sent_estimate = estimate,
                reported_prompt_tokens = reported,
                "provider 截断了 prompt：模型可能没有看到上下文开头"
            );
        }
    }

    /// 为共享池解析传输层配置。
    ///
    /// - 连接池 / TLS / 重定向 / 重试 / 请求超时默认值来自 `SISYPHUS_HTTP_*`。
    /// - 显式 `SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS` 始终优先。
    /// - 未显式设置时：若配置了启用的 `[[llm.providers]]`，保留共享传输默认
    ///   connect timeout（10s），避免被 `[llm]` 默认 2s 钳制云端 provider；
    ///   否则共享池只服务默认端点，沿用 `llm.connect_timeout_secs`。
    fn shared_http_config(cfg: &Config) -> SharedHttpClientConfig {
        let has_enabled_provider = cfg.llm.providers.iter().any(|p| p.enabled);
        let default_connect_timeout = if has_enabled_provider {
            SharedHttpClientConfig::default().connect_timeout
        } else {
            Duration::from_secs(cfg.llm.connect_timeout_secs.max(1))
        };
        SharedHttpClientConfig::from_env_with_connect_timeout_default(default_connect_timeout)
    }

    fn from_http_result(
        config: Arc<RwLock<Config>>,
        http: Result<Arc<SharedHttpClient>, String>,
    ) -> Self {
        let (http, http_error, provider_registry) = match http {
            Ok(shared) => {
                let provider_registry = {
                    let cfg = config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                    build_provider_registry_with(&cfg.llm.providers, shared.clone()).ok()
                };
                (Some(shared), None, provider_registry)
            },
            Err(e) => (None, Some(e), None),
        };
        Self {
            config,
            http,
            http_error,
            breaker: CircuitBreaker::default(),
            router: Arc::new(ModelRouter::new(0.0)),
            budget_provider: None,
            current_context: Arc::new(RwLock::new(None)),
            current_category: Arc::new(RwLock::new(None)),
            provider_registry,
            fast_fail_until: Arc::new(ParkingRwLock::new(HashMap::new())),
            token_usage: Arc::new(TokenUsageCounters::default()),
            prompt_truncated: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub fn new(config: Arc<RwLock<Config>>) -> Self {
        // 默认端点与 [[llm.providers]] 必须共享同一 SharedHttpClient：
        // 一个连接池、一份统计、一次 shutdown 覆盖全部流量。
        //
        // 请求超时仍由每次调用按 `llm.request_timeout_secs` 下发（见 chat），
        // 因此不会被共享 client 的默认 300s 或 client 级硬编码钳制。
        let shared_cfg = {
            let cfg = config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            Self::shared_http_config(&cfg)
        };
        let http = SharedHttpClient::new(shared_cfg).map(Arc::new);
        Self::from_http_result(config, http)
    }

    /// Record a connection-level failure for a specific model and open the
    /// fast-fail cooling window so subsequent calls to that model are rejected
    /// without touching the network.
    fn trip_fast_fail(&self, model: &str) {
        let cooling_secs = {
            let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            cfg.llm.fast_fail_cooling_secs
        };
        self.fast_fail_until.write().insert(
            model.to_string(),
            std::time::Instant::now() + Duration::from_secs(cooling_secs),
        );
    }

    /// Clear the cooling window for a specific model after a successful call.
    fn clear_fast_fail(&self, model: &str) {
        self.fast_fail_until.write().remove(model);
    }

    /// True when the fast-fail cooling window for a model is active.
    fn fast_fail_active(&self, model: &str) -> bool {
        let cooling_secs = {
            let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
            cfg.llm.fast_fail_cooling_secs
        };
        if cooling_secs == 0 {
            return false;
        }
        let until = self.fast_fail_until.read().get(model).copied();
        matches!(until, Some(t) if t > std::time::Instant::now())
    }

    /// Get the current default-endpoint request deadline from config, capped by
    /// the shared HTTP client's transport-level total-request ceiling.
    fn default_request_timeout(&self, shared_ceiling: Duration) -> Duration {
        let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        default_request_timeout(cfg.llm.request_timeout_secs, shared_ceiling)
    }

    /// 暴露默认端点与 `ProviderRegistry` 共用的共享 HTTP 客户端。
    ///
    /// 供桥接把 embedding 等其他 LLM 相关流量接入同一连接池 / 统计 / shutdown；
    /// 构造期共享客户端失败时返回 `None`。
    pub fn shared_http(&self) -> Option<Arc<SharedHttpClient>> {
        self.http.clone()
    }

    /// With provider registry.
    pub fn with_provider_registry(mut self, registry: ProviderRegistry) -> Self {
        // 注入的 registry 若携带共享客户端，默认端点也切到同一实例，
        // 避免调用方构造出两套连接池。
        if let Some(shared) = registry.shared_http() {
            self.http = Some(shared);
            self.http_error = None;
        }
        self.provider_registry = Some(registry);
        self
    }

    /// With budget provider.
    pub fn with_budget_provider(mut self, provider: Arc<dyn BudgetProvider>) -> Self {
        self.budget_provider = Some(provider);
        self
    }

    /// Set context.
    pub fn set_context(&self, project_id: &str, goal_id: &str) {
        let mut ctx =
            self.current_context.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        *ctx = Some(RequestContext {
            project_id: project_id.to_string(),
            goal_id: goal_id.to_string(),
        });
    }

    /// Clear context.
    pub fn clear_context(&self) {
        let mut ctx =
            self.current_context.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        *ctx = None;
    }

    /// Set category.
    pub fn set_category(&self, category: &str) {
        let mut cat =
            self.current_category.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        *cat = Some(category.to_string());
    }

    /// Clear category.
    pub fn clear_category(&self) {
        let mut cat =
            self.current_category.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        *cat = None;
    }

    /// With breaker.
    pub fn with_breaker(mut self, breaker: CircuitBreaker) -> Self {
        self.breaker = breaker;
        self
    }

    /// With router.
    pub fn with_router(mut self, router: Arc<ModelRouter>) -> Self {
        self.router = router;
        self
    }

    /// Breaker.
    pub fn breaker(&self) -> &CircuitBreaker {
        &self.breaker
    }

    /// Router.
    pub fn router(&self) -> &Arc<ModelRouter> {
        &self.router
    }

    fn resolve_api_key(cfg_api_key: &str) -> String {
        std::env::var("GOOGLE_GENERATIVE_AI_API_KEY").unwrap_or_else(|_| cfg_api_key.to_string())
    }

    /// Get base (default) LLM parameters.
    pub(super) fn get_current_params(&self) -> (String, String, String) {
        let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let api_key = Self::resolve_api_key(&cfg.llm.api_key);
        (api_key, cfg.llm.endpoint.clone(), cfg.llm.model.clone())
    }

    /// Get LLM parameters for a specific agent.
    ///
    /// If the agent has a model override in `Config.llm.agents`, its
    /// endpoint / model / api_key take precedence.  Fallback fields
    /// come from the base config.
    /// Get LLM parameters for a specific category.
    ///
    /// If the category has an override in `Config.llm.categories`, its
    /// endpoint / model / api_key take precedence. Fallback fields
    /// come from the base config.
    pub fn get_params_for_category(&self, category: &str) -> (String, String, String) {
        let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let override_fields = cfg.llm.categories.get(category).map(|override_| {
            (
                override_.endpoint.clone(),
                override_.api_key.clone(),
                override_.model.clone(),
            )
        });
        Self::params_with_override(&cfg, override_fields)
    }

    fn params_with_override(
        cfg: &Config,
        override_fields: Option<(Option<String>, Option<String>, String)>,
    ) -> (String, String, String) {
        if let Some((endpoint_override, api_key_override, model_override)) = override_fields {
            let endpoint = endpoint_override.as_deref().unwrap_or(&cfg.llm.endpoint).to_string();
            let api_key = match &api_key_override {
                Some(k) => Self::resolve_api_key(k),
                None => Self::resolve_api_key(&cfg.llm.api_key),
            };
            (api_key, endpoint, model_override)
        } else {
            let api_key = Self::resolve_api_key(&cfg.llm.api_key);
            (api_key, cfg.llm.endpoint.clone(), cfg.llm.model.clone())
        }
    }

    /// 在“执行级 token 作用域”内运行 future，并返回作用域内累计的 provider 上报 usage。
    ///
    /// - `TokenUsageCounters::record` 会在更新全局累计的同时写入当前作用域（若存在），
    ///   因而在作用域覆盖到所有相关 LLM 调用时可实现确定性归因（不依赖全局差值/租约）。
    /// - `tokio::spawn` 的子任务不会自动继承 task-local；若执行在子任务中发起 LLM 调用，
    ///   需在相应边界显式传播/包裹作用域，否则该部分 usage 无法归因到本作用域（返回 `None`
    ///   或部分计数，按实际可见调用而定；调用方不得臆造）。
    /// - 作用域内从未收到 provider 上报 usage 时返回 `None`（未知 ≠ 0）。
    ///
    /// 实现委托给 [`sisyphus_types::usage_scope::with_scope`]：执行编排层
    /// （`sisyphus-core`）需要同一个 task-local 才能在 `JoinSet::spawn` 等边界
    /// 传播作用域，因此作用域不再由本 crate 私有持有。
    pub async fn scope_usage<Fut, T>(fut: Fut) -> (T, Option<sisyphus_types::LlmTokenUsage>)
    where
        Fut: std::future::Future<Output = T>,
    {
        sisyphus_types::usage_scope::with_scope(fut).await
    }

    /// 返回当前执行作用域的累计 usage 快照（若处于 `scope_usage` 作用域内且有上报）。
    /// 不在作用域内或无上报时返回 `None`。
    pub fn current_scope_usage_snapshot() -> Option<sisyphus_types::LlmTokenUsage> {
        sisyphus_types::usage_scope::current_snapshot()
    }
}

#[async_trait]
impl LlmClient for DynamicLlmClient {
    async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
        self.chat("", prompt, false).await
    }

    async fn chat(
        &self,
        system: &str,
        user: &str,
        json_mode: bool,
    ) -> Result<String, sisyphus_types::TypesError> {
        let start_time = std::time::Instant::now();

        // We'll need the model name for per-model fast-fail. Resolve early.
        let (api_key, endpoint, model) = {
            let category = self
                .current_category
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(cat_name) = category {
                let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(cat_cfg) = cfg.llm.categories.get(&cat_name) {
                    if let Some(strategy) = &cat_cfg.strategy {
                        if let Ok(selected) = self.router.select(user, strategy) {
                            let (resolved_api, _, _) = self.get_params_for_category(&cat_name);
                            (resolved_api, selected.endpoint, selected.name)
                        } else {
                            self.get_params_for_category(&cat_name)
                        }
                    } else {
                        self.get_params_for_category(&cat_name)
                    }
                } else {
                    self.get_params_for_category(&cat_name)
                }
            } else {
                self.get_current_params()
            }
        };

        let prompt_hash = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            system.hash(&mut h);
            "\n".hash(&mut h);
            user.hash(&mut h);
            format!("{:x}", h.finish())
        };
        let llm_key = format!("{}|{}|{}|{}", model, endpoint, json_mode, prompt_hash);
        let (llm_calls, repeated, llm_repeat_calls) = record_llm_chat_call(&llm_key);
        tracing::debug!(
            model = %model,
            json_mode,
            llm_calls,
            repeated,
            llm_repeat_calls,
            "llm.chat shadow (observe-only)"
        );

        // ── Per-model fast-fail cooling ───────────────────────────────
        // If a recent connection-level failure was recorded for this model,
        // reject the call immediately (no network attempt) so an unreachable
        // model degrades the cognitive loop in ~ms instead of stalling.
        if self.fast_fail_active(&model) {
            return Err(sisyphus_types::TypesError::InternalError(format!(
                "Model {model} unavailable (fast-fail cooling, previous call failed)"
            )));
        }

        // ── Try provider registry fallback chain first ─────────────
        if let Some(ref registry) = self.provider_registry {
            if !registry.fallback_order().is_empty() {
                let chat_messages = vec![ChatMessage {
                    role: ChatRole::User,
                    content: user.to_string(),
                }];
                match registry.chat_with_fallback(system, &chat_messages, json_mode).await {
                    Ok(response) => {
                        // Record cost via router
                        let token_estimate = (response.content.len() / 4).max(1) as u64;
                        self.router.record_usage(&response.model, 0.0, token_estimate);
                        self.token_usage.record(response.input_tokens, response.output_tokens);
                        self.note_prompt_truncation(
                            &format!("{system}\n{user}"),
                            response.input_tokens,
                        );
                        self.clear_fast_fail(&model);
                        return Ok(response.content);
                    },
                    Err(e) => {
                        // All providers failed — log warning and fall through to default endpoint
                        tracing::warn!(target: "llm", "All providers failed, falling back to default endpoint: {e}");
                    },
                }
            }
        }

        // 1. Budget Pre-check
        let context =
            self.current_context.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let (Some(provider), Some(ctx)) = (&self.budget_provider, context.clone()) {
            let estimated_cost = 0.01;
            if let Err(e) =
                provider.check_budget(&ctx.project_id, &ctx.goal_id, estimated_cost).await
            {
                let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                if cfg.llm.budget_mode == sisyphus_types::BudgetMode::Strict {
                    return Err(sisyphus_types::TypesError::InternalError(format!(
                        "Budget exceeded (Strict Mode): {e}"
                    )));
                }
                tracing::warn!(target: "llm", "Budget warning for {}: {}", ctx.goal_id, e);
            }
        }

        // Auto-register the current model with the router for cost tracking
        self.router.register_model(ModelConfig {
            name: model.clone(),
            cost_per_1k_tokens: 0.01,
            provider: "default".into(),
            max_tokens: 128_000,
            endpoint: endpoint.clone(),
            complexity_ceiling: 100,
        });

        // Check circuit breaker before making the call
        self.breaker.check_state(&model).map_err(|e| {
            sisyphus_types::TypesError::InternalError(format!(
                "LLM call blocked by circuit breaker ({model}): {e}"
            ))
        })?;

        // 共享客户端在构造期失败时（极少数：TLS/分配器），显式返回原因而非 panic。
        let http = match self.http.as_ref() {
            Some(http) => http,
            None => {
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "shared HTTP client unavailable: {}",
                    self.http_error.as_deref().unwrap_or("unknown error")
                )));
            },
        };

        let messages = vec![
            json!({ "role": "system", "content": system }),
            json!({ "role": "user", "content": user }),
        ];

        let mut body = json!({
            "model": model,
            "messages": messages,
            "temperature": 0.1,
        });

        if json_mode {
            body["response_format"] = json!({ "type": "json_object" });
        }

        let request_timeout = self.default_request_timeout(http.config().request_timeout);

        if !http.on_request_start() {
            return Err(sisyphus_types::TypesError::InternalError(format!(
                "shared HTTP client is closed; refusing LLM request for {model}"
            )));
        }
        // 从发送到响应体解析完成都持有 guard，任何错误/early-return 都会收尾计数。
        let mut req_guard = RequestGuard::new(http.clone());

        let res = match tokio::time::timeout(
            request_timeout,
            http.http()
                .post(&endpoint)
                // 每次调用按当前配置下发请求超时（请求级 timeout 覆盖共享 client
                // 的传输上限，并已与共享上限取 min）。
                .timeout(request_timeout)
                .header("Authorization", format!("Bearer {api_key}"))
                .json(&body)
                .send(),
        )
        .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                req_guard.mark_errored();
                self.breaker.on_failure(&model);
                self.trip_fast_fail(&model);
                // 连接/请求超时与「连不上」是两类不同问题，混在 "HTTP request failed"
                // 里用户无法判断该改超时还是改端点 —— 这里显式区分。
                if e.is_timeout() {
                    // 连接阶段与「已连上但响应慢」是两类问题：前者是端点不可达，
                    // 调大超时毫无用处；后者才是慢模型/慢网关。混为一谈会把用户
                    // 引向错误的修复方向。
                    return Err(sisyphus_types::TypesError::InternalError(
                        if e.is_connect() {
                            format!(
                            "LLM connect failed for {model} at {endpoint} (endpoint unreachable or port not listening)"
                        )
                        } else {
                            format!(
                            "LLM request timed out after {}s for {model} (raise `request_timeout_secs` for slow/local providers)",
                            request_timeout.as_secs()
                        )
                        },
                    ));
                }
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "HTTP request failed: {e}"
                )));
            },
            Err(_) => {
                req_guard.mark_errored();
                self.breaker.on_failure(&model);
                self.trip_fast_fail(&model);
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "HTTP request timed out for {model}"
                )));
            },
        };

        let status = res.status();
        let response_json: Value = match res.json().await {
            Ok(j) => j,
            Err(e) => {
                req_guard.mark_errored();
                self.breaker.on_failure(&model);
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "Failed to parse response JSON: {e}"
                )));
            },
        };

        if !status.is_success() {
            req_guard.mark_errored();
            self.breaker.on_failure(&model);
            let error_obj = if response_json.is_array() {
                &response_json[0]["error"]
            } else {
                &response_json["error"]
            };
            let error_msg = error_obj["message"].as_str().unwrap_or("unknown error");
            return Err(sisyphus_types::TypesError::InternalError(format!(
                "LLM API error ({}): {}",
                status.as_u16(),
                error_msg
            )));
        }

        let content = response_json["choices"][0]["message"]["content"]
            .as_str()
            .map(std::string::ToString::to_string);

        let duration_secs = start_time.elapsed().as_secs_f64();

        if let Some(text) = content {
            // HTTP 交互已完成，后续预算记录不应再计入 HTTP in-flight。
            drop(req_guard);
            self.breaker.on_success(&model);
            self.clear_fast_fail(&model);
            // provider 上报的 usage 才是真实值；缺失时保持「未知」而不是补 0。
            self.token_usage.record(
                response_json["usage"]["prompt_tokens"].as_u64(),
                response_json["usage"]["completion_tokens"].as_u64(),
            );
            self.note_prompt_truncation(
                &format!("{system}\n{user}"),
                response_json["usage"]["prompt_tokens"].as_u64(),
            );
            let token_estimate = (text.len() / 4).max(1) as u64;
            let actual_cost = (token_estimate as f64 / 1000.0) * 0.01;
            self.router.record_usage(&model, 0.0, token_estimate);

            if let (Some(provider), Some(ctx)) = (&self.budget_provider, context) {
                let _ = provider
                    .record_actual_cost(&ctx.project_id, &ctx.goal_id, actual_cost, duration_secs)
                    .await;
            }

            tracing::debug!(
                model = %model,
                json_mode,
                duration_ms = (duration_secs * 1000.0) as u64,
                response_chars = text.len(),
                prompt_tokens = response_json["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
                completion_tokens = response_json["usage"]["completion_tokens"].as_u64().unwrap_or(0),
                "llm.chat completed"
            );
            Ok(text)
        } else {
            req_guard.mark_errored();
            self.breaker.on_failure(&model);
            Err(sisyphus_types::TypesError::InternalError(
                "LLM response missing content field".into(),
            ))
        }
    }

    fn get_params_for(&self, agent_id: &str) -> (String, String, String) {
        let cfg = self.config.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        let override_fields = cfg.llm.agents.get(agent_id).map(|override_| {
            (
                override_.endpoint.clone(),
                override_.api_key.clone(),
                override_.model.clone(),
            )
        });
        Self::params_with_override(&cfg, override_fields)
    }

    fn breaker(&self) -> crate::circuit_breaker::CircuitBreaker {
        self.breaker.clone()
    }

    async fn shutdown(&self, wait: std::time::Duration) -> Result<(), String> {
        // 默认端点与 provider 共用同一 SharedHttpClient：一次 shutdown 覆盖全部流量。
        // None 表示构造期失败（无资源可关）→ Ok。
        match self.http.as_ref() {
            Some(shared) => shared.shutdown(wait).await,
            None => Ok(()),
        }
    }

    /// 暴露底层 shared_http（用于 /api/metrics 等指标端点）。
    /// 默认端点与 provider 流量都计入同一份计数。
    fn http_stats(&self) -> Option<sisyphus_types::HttpClientStats> {
        self.http.as_ref().map(|c| c.stats())
    }

    /// provider 上报的 token 用量；从未上报过则返回 `None`（未知 ≠ 0）。
    fn token_usage(&self) -> Option<sisyphus_types::LlmTokenUsage> {
        let snapshot = self.token_usage.snapshot();
        (snapshot.calls > 0).then_some(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::ENV_LOCK;
    use sisyphus_types::env_guard::EnvVarGuard;
    use sisyphus_types::{ProviderConfig, ProviderKind};
    use std::sync::Arc;
    use std::time::Duration;

    fn openai_provider_cfg() -> ProviderConfig {
        ProviderConfig {
            name: "test-provider".into(),
            kind: ProviderKind::OpenAi,
            endpoint: "http://127.0.0.1:1/v1/chat/completions".into(),
            api_key: "test-key".into(),
            model: "gpt-4o-mini".into(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: HashMap::new(),
        }
    }

    fn openai_provider_cfg_at(endpoint: &str) -> ProviderConfig {
        ProviderConfig {
            endpoint: endpoint.into(),
            ..openai_provider_cfg()
        }
    }

    fn client() -> DynamicLlmClient {
        let config = Arc::new(RwLock::new(Config::default()));
        DynamicLlmClient::new(config)
    }

    #[test]
    fn fast_fail_cooling_blocks_after_trip() {
        let c = client();
        assert!(
            !c.fast_fail_active("test-model"),
            "cooling should start inactive"
        );
        c.trip_fast_fail("test-model");
        assert!(
            c.fast_fail_active("test-model"),
            "cooling should activate after trip"
        );
        c.clear_fast_fail("test-model");
        assert!(
            !c.fast_fail_active("test-model"),
            "cooling should clear on success"
        );
        // Other models unaffected
        assert!(
            !c.fast_fail_active("other-model"),
            "other model should not be cooled"
        );
    }

    #[test]
    fn fast_fail_cooling_expires() {
        let c = client();
        c.trip_fast_fail("test-model");
        // Manually rewind the expiry so we don't sleep 30s in the test.
        c.fast_fail_until.write().insert(
            "test-model".to_string(),
            std::time::Instant::now() - Duration::from_secs(1),
        );
        assert!(
            !c.fast_fail_active("test-model"),
            "cooling should expire after window"
        );
    }

    #[tokio::test]
    async fn chat_rejected_during_cooling_without_network() {
        let c = client();
        c.trip_fast_fail("gpt-4o");
        let err = c.chat("sys", "user", false).await.unwrap_err();
        assert!(
            err.to_string().contains("fast-fail cooling"),
            "expected fast-fail error, got: {err}"
        );
    }
    /// 回归：`request_timeout_secs` 必须真正生效，不能被 client 级硬编码超时钳制。
    ///
    /// 旧实现把 `.timeout(5s)` 钉在 reqwest client 上，本用例的慢响应（6s）必然
    /// 超时；修好后按配置 10s 放行。响应延迟 6s 是刻意越过 5s 的旧硬编码。
    #[tokio::test]
    async fn request_timeout_secs_is_not_clamped() {
        use std::io::{Read, Write};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
        let addr = listener.local_addr().expect("读取本地地址");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                std::thread::sleep(Duration::from_secs(6));
                let body = r#"{"choices":[{"message":{"content":"PONG"}}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                // 写完后短暂持有 socket 再退出：立即 drop 会让 FIN 与客户端
                // 读取 body 竞争，偶发「空 body → error decoding response body」
                // 的假失败（与本用例想验证的超时钳制无关）。
                std::thread::sleep(Duration::from_millis(200));
            }
        });

        let mut cfg = Config::default();
        cfg.llm.endpoint = format!("http://{addr}/v1/chat/completions");
        cfg.llm.request_timeout_secs = 10;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        let out = client.chat("", "hi", false).await.expect("6s 慢响应应在 10s 超时内成功");
        assert_eq!(out, "PONG");
    }

    /// 起一个只回一次响应的本地 mock server，返回给定 body。
    fn mock_server_once(body: &'static str) -> String {
        mock_server_once_with_status("200 OK", body)
    }

    fn mock_server_once_with_status(status: &'static str, body: &'static str) -> String {
        format!(
            "{}/v1/chat/completions",
            crate::llm::test_support::mock_server_once(status, body)
        )
    }

    #[test]
    fn default_request_timeout_respects_shared_ceiling() {
        assert_eq!(
            super::default_request_timeout(10, Duration::from_secs(300)),
            Duration::from_secs(10),
            "默认端点按 llm.request_timeout_secs 生效"
        );
        assert_eq!(
            super::default_request_timeout(10, Duration::from_secs(2)),
            Duration::from_secs(2),
            "共享传输层的请求超时上限必须约束默认端点"
        );
    }

    #[tokio::test]
    async fn default_endpoint_traffic_counts_on_shared_http_client() {
        let endpoint =
            mock_server_once(r#"{"model":"m","choices":[{"message":{"content":"ok"}}]}"#);
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        let before = client.http_stats().expect("默认端点必须有共享 HTTP 客户端");
        assert_eq!(before.requests_total, 0);

        client.chat("", "hi", false).await.expect("mock 响应应成功");

        let stats = client.http_stats().expect("统计应来自共享客户端");
        assert_eq!(stats.requests_total, 1, "默认端点请求必须计入共享 client");
        assert_eq!(stats.errors_total, 0);
        assert_eq!(stats.in_flight, 0);
    }

    #[tokio::test]
    async fn default_endpoint_errors_counted_on_shared_http_client() {
        let endpoint = mock_server_once_with_status(
            "500 Internal Server Error",
            r#"{"error":{"message":"boom"}}"#,
        );
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        let err = client.chat("", "hi", false).await.expect_err("500 应返回错误");
        assert!(err.to_string().contains("LLM API error (500)"), "err={err}");

        let stats = client.http_stats().expect("统计应来自共享客户端");
        assert_eq!(stats.requests_total, 1);
        assert_eq!(
            stats.errors_total, 1,
            "错误响应必须回收 in-flight 并计入错误"
        );
        assert_eq!(stats.in_flight, 0);
    }

    /// 回归：传输层失败（连接被拒绝/不可达）必须恰好计一次 request + 一次 error，
    /// 并触发该模型的 fast-fail 冷却；冷却期间的后续调用不再发起网络请求，
    /// 因此不会继续累加 requests_total / errors_total。
    ///
    /// 对应真实观测：矩阵样本每个 goal 只出现 `requests_total +1 / errors_total +1`
    /// （goal 起点的 IntentGate LLM 调用失败后，其余 LLM 调用全部被 fast-fail 本地拒绝）。
    #[tokio::test]
    async fn transport_failure_counts_one_request_one_error_and_trips_fast_fail() {
        // 绑定后立即释放端口，保证连接被拒绝（而非等待 connect 超时）。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
        let addr = listener.local_addr().expect("读取本地地址");
        drop(listener);

        let mut cfg = Config::default();
        cfg.llm.endpoint = format!("http://{addr}/v1/chat/completions");
        cfg.llm.model = "transport-fail-model".into();
        cfg.llm.fast_fail_cooling_secs = 30;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        let err = client.chat("", "hi", false).await.expect_err("不可达端点必须失败");
        assert!(err.to_string().contains("HTTP request failed"), "err={err}");

        let stats = client.http_stats().expect("默认端点必须有共享 HTTP 客户端");
        assert_eq!(stats.requests_total, 1, "一次实际尝试只计一次 request");
        assert_eq!(stats.errors_total, 1, "一次传输失败只计一次 error");
        assert_eq!(stats.in_flight, 0);
        assert!(
            client.fast_fail_active("transport-fail-model"),
            "传输失败后必须进入 fast-fail 冷却"
        );

        // 冷却期内再次调用：本地拒绝，不触网、不增加任何计数。
        let err2 = client.chat("", "hi", false).await.expect_err("冷却期内必须被拒绝");
        assert!(err2.to_string().contains("fast-fail cooling"), "err={err2}");
        let stats2 = client.http_stats().expect("stats");
        assert_eq!(stats2.requests_total, 1, "fast-fail 本地拒绝不应计 request");
        assert_eq!(stats2.errors_total, 1, "fast-fail 本地拒绝不应计 error");
        assert_eq!(stats2.in_flight, 0);
    }

    #[tokio::test]
    async fn shutdown_closes_shared_client_for_default_endpoint() {
        let mut cfg = Config::default();
        cfg.llm.endpoint = "http://127.0.0.1:1/v1/chat/completions".into();
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        client.shutdown(Duration::from_millis(50)).await.expect("shutdown");
        assert_eq!(
            client.http_stats().expect("stats").shutdowns_total,
            1,
            "shutdown 必须作用于默认端点共用的共享客户端"
        );

        let err = client.chat("", "hi", false).await.expect_err("关闭后必须快速失败");
        assert!(err.to_string().contains("closed"), "err={err}");

        let stats = client.http_stats().expect("stats");
        assert_eq!(stats.requests_total, 0, "已关闭客户端不应再发起请求");
        assert_eq!(stats.errors_total, 0);
    }

    #[tokio::test]
    async fn provider_failure_falls_back_to_default_endpoint_on_same_shared_client() {
        let provider_endpoint = mock_server_once_with_status(
            "401 Unauthorized",
            r#"{"error":{"message":"invalid key"}}"#,
        );
        let fallback_endpoint =
            mock_server_once(r#"{"model":"m","choices":[{"message":{"content":"fallback ok"}}]}"#);
        let mut cfg = Config::default();
        cfg.llm.endpoint = fallback_endpoint;
        cfg.llm.api_key = "default-key".into();
        cfg.llm.model = "default-model".into();
        cfg.llm.providers.push(openai_provider_cfg_at(&provider_endpoint));

        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));
        let out = client.chat("", "hi", false).await.expect("应回退到默认端点");
        assert_eq!(out, "fallback ok");

        let stats = client.http_stats().expect("stats");
        assert_eq!(
            stats.requests_total, 2,
            "provider 401 + 默认端点回退都应计入同一共享 client"
        );
        assert_eq!(stats.errors_total, 1, "provider 401 应只记一次错误");
        assert_eq!(stats.in_flight, 0);

        let shared = client.http.as_ref().expect("shared");
        let registry_shared = client
            .provider_registry
            .as_ref()
            .and_then(|r| r.shared_http())
            .expect("registry shared");
        assert!(
            Arc::ptr_eq(shared, &registry_shared),
            "回退两跳必须使用同一共享 HTTP 客户端"
        );
    }

    #[test]
    fn shared_http_env_and_connect_timeout_precedence() {
        let _guard = ENV_LOCK.lock().unwrap();
        // 1) 未显式设置 SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS 且无 provider：
        //    共享池只服务默认端点，沿用 llm.connect_timeout_secs。
        let unset_connect = unsafe { EnvVarGuard::unset("SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS") };
        let _unset_req = unsafe { EnvVarGuard::unset("SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS") };
        let mut cfg = Config::default();
        cfg.llm.connect_timeout_secs = 7;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));
        let shared = client.http.as_ref().expect("shared http");
        assert_eq!(
            shared.config().connect_timeout,
            Duration::from_secs(7),
            "默认端点独享池应保留 llm.connect_timeout_secs"
        );
        drop(client);
        drop(unset_connect);

        // 2) 启用 provider：不得被 [llm] 默认 2s 钳制，共享池与 registry 是同一实例。
        let mut cfg = Config::default();
        cfg.llm.providers.push(openai_provider_cfg());
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));
        let shared = client.http.as_ref().expect("shared http");
        let exposed = client.shared_http().expect("shared_http() 应暴露同一实例");
        assert!(Arc::ptr_eq(shared, &exposed));
        assert_eq!(
            shared.config().connect_timeout,
            Duration::from_secs(10),
            "启用 provider 时应保留共享传输默认 connect timeout"
        );
        let registry_shared = client
            .provider_registry
            .as_ref()
            .and_then(|r| r.shared_http())
            .expect("registry 必须使用同一共享客户端");
        assert!(
            Arc::ptr_eq(shared, &registry_shared),
            "默认端点与 ProviderRegistry 必须共享同一 Arc<SharedHttpClient>"
        );
        drop(client);

        // 3) 显式 HTTP 环境变量始终优先。
        let _env_connect = unsafe { EnvVarGuard::set("SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS", "5") };
        let _env_req = unsafe { EnvVarGuard::set("SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS", "60") };
        let cfg = Config::default();
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));
        let shared = client.http.as_ref().expect("shared http");
        assert_eq!(shared.config().connect_timeout, Duration::from_secs(5));
        assert_eq!(shared.config().request_timeout, Duration::from_secs(60));
        drop(client);
        // 显式 env 守卫先恢复为 unset，再由最早的外层守卫恢复宿主原值。
        drop(_env_req);
        drop(_env_connect);
    }

    #[tokio::test]
    async fn token_usage_records_provider_reported_tokens() {
        let endpoint = mock_server_once(
            r#"{"model":"m","choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":120,"completion_tokens":34}}"#,
        );
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        client.chat("", "hi", false).await.expect("mock 响应应成功");

        let usage = client.token_usage().expect("provider 上报了 usage");
        assert_eq!(usage.prompt_tokens, 120);
        assert_eq!(usage.completion_tokens, 34);
        assert_eq!(usage.calls, 1);
        assert_eq!(usage.total_tokens(), 154);
    }

    #[tokio::test]
    async fn prompt_truncation_is_detected_when_provider_reports_fewer_tokens() {
        // provider 静默裁剪 prompt（本地 ollama 的 num_ctx 较小时会保留尾部、
        // 丢掉开头且不报错）→ 引擎必须能察觉并提示。
        let endpoint = mock_server_once(
            r#"{"model":"m","choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":20,"completion_tokens":5}}"#,
        );
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        let long_prompt = "x".repeat(8000);
        client.chat("sys", &long_prompt, false).await.expect("mock 响应应成功");

        assert!(
            client.prompt_truncated(),
            "上报 token 远小于实际发送量时应判定为截断"
        );
    }

    #[tokio::test]
    async fn prompt_truncation_not_flagged_when_tokens_match() {
        let endpoint = mock_server_once(
            r#"{"model":"m","choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":20,"completion_tokens":5}}"#,
        );
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        client.chat("sys", "hi", false).await.expect("mock 响应应成功");

        assert!(!client.prompt_truncated(), "正常长度不应判定为截断");
    }

    #[test]
    fn estimate_tokens_counts_cjk_and_ascii_differently() {
        // 100 个汉字 ≈ 100 token；400 个 ASCII ≈ 100 token。
        let cjk = "字".repeat(100);
        let ascii = "a".repeat(400);
        assert_eq!(estimate_tokens(&cjk), 100);
        assert_eq!(estimate_tokens(&ascii), 100);
    }

    #[tokio::test]
    async fn token_usage_is_unknown_when_provider_omits_usage() {
        // 没有 usage 字段时必须报「未知」（None），而不是补 0 ——
        // 补 0 会把「未上报」混进成本均值里。
        let endpoint =
            mock_server_once(r#"{"model":"m","choices":[{"message":{"content":"ok"}}]}"#);
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));

        client.chat("", "hi", false).await.expect("mock 响应应成功");

        assert!(client.token_usage().is_none(), "未上报 usage 时应为 None");
    }

    #[tokio::test]
    async fn scope_usage_captures_reported_tokens_deterministically() {
        let endpoint = mock_server_once(
            r#"{"model":"m","choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":11,"completion_tokens":7}}"#,
        );
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = Arc::new(DynamicLlmClient::new(Arc::new(RwLock::new(cfg))));
        let c = client.clone();

        let (res, usage) =
            DynamicLlmClient::scope_usage(async move { c.chat("", "hi", false).await }).await;
        res.expect("mock 响应应成功");
        let usage = usage.expect("作用域内应捕获上报 usage");
        assert_eq!(usage.prompt_tokens, 11);
        assert_eq!(usage.completion_tokens, 7);
        assert_eq!(usage.calls, 1);
        // 全局累计仍应可见
        let global = client.token_usage().expect("全局也应有 usage");
        assert_eq!(global.prompt_tokens, 11);
        assert_eq!(global.completion_tokens, 7);
    }

    #[tokio::test]
    async fn scope_usage_is_unknown_when_provider_omits_usage() {
        let endpoint =
            mock_server_once(r#"{"model":"m","choices":[{"message":{"content":"ok"}}]}"#);
        let mut cfg = Config::default();
        cfg.llm.endpoint = endpoint;
        let client = Arc::new(DynamicLlmClient::new(Arc::new(RwLock::new(cfg))));
        let c = client.clone();

        let (res, usage) =
            DynamicLlmClient::scope_usage(async move { c.chat("", "hi", false).await }).await;
        res.expect("mock 响应应成功");
        assert!(
            usage.is_none(),
            "未上报 usage 时作用域应为 None（未知 ≠ 0）"
        );
        assert!(DynamicLlmClient::current_scope_usage_snapshot().is_none());
    }

    #[tokio::test]
    async fn scope_usage_isolates_concurrent_scopes() {
        let ep1 = mock_server_once(
            r#"{"model":"m","choices":[{"message":{"content":"a"}}],"usage":{"prompt_tokens":10,"completion_tokens":1}}"#,
        );
        let ep2 = mock_server_once(
            r#"{"model":"m","choices":[{"message":{"content":"b"}}],"usage":{"prompt_tokens":20,"completion_tokens":2}}"#,
        );
        let mut cfg1 = Config::default();
        cfg1.llm.endpoint = ep1;
        let mut cfg2 = Config::default();
        cfg2.llm.endpoint = ep2;
        let c1 = Arc::new(DynamicLlmClient::new(Arc::new(RwLock::new(cfg1))));
        let c2 = Arc::new(DynamicLlmClient::new(Arc::new(RwLock::new(cfg2))));
        let c1a = c1.clone();
        let c2a = c2.clone();

        let f1 = DynamicLlmClient::scope_usage(async move { c1a.chat("", "hi", false).await });
        let f2 = DynamicLlmClient::scope_usage(async move { c2a.chat("", "hi", false).await });
        let ((r1, u1), (r2, u2)) = tokio::join!(f1, f2);
        r1.expect("mock1 ok");
        r2.expect("mock2 ok");

        let u1 = u1.expect("scope1 usage");
        let u2 = u2.expect("scope2 usage");
        assert_eq!(u1.prompt_tokens, 10);
        assert_eq!(u1.completion_tokens, 1);
        assert_eq!(u2.prompt_tokens, 20);
        assert_eq!(u2.completion_tokens, 2);

        // 各自全局累计仅反映自身调用（独立 client 实例）
        let g1 = c1.token_usage().expect("g1");
        let g2 = c2.token_usage().expect("g2");
        assert_eq!(g1.prompt_tokens, 10);
        assert_eq!(g2.prompt_tokens, 20);
    }
}
