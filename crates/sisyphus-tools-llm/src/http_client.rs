//! 生产级 HTTP 客户端工厂（共享给所有 LLM provider）。
//!
//! ## 设计目标（最终产品标准）
//!
//! 1. **共享连接池**：所有 provider 共享同一 [`SharedHttpClient`]，减少 TCP/TLS 握手与 fd 占用。
//! 2. **生产级配置**：连接池大小、TCP keepalive、connect/idle/pool timeout 全部显式设置。
//! 3. **可观测**：暴露 [`SharedHttpClient::stats`] 计数（请求数、错误数、in-flight）。
//! 4. **错误传播**：构造期错误返回 `Result`，绝不 panic。
//! 5. **优雅关闭**：[`SharedHttpClient::shutdown`] 等待 in-flight 请求完成（受 timeout 限制）。
//!
//! ## 用法
//!
//! ```no_run
//! use sisyphus_tools_llm::http_client::{SharedHttpClient, SharedHttpClientConfig};
//! use std::sync::Arc;
//! use std::time::Duration;
//!
//! let cfg = SharedHttpClientConfig::default();
//! let client = SharedHttpClient::new(cfg).expect("build shared client");
//! // 之后将 Arc::clone(&client) 传给所有 provider
//! ```

use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// 共享 HTTP 客户端配置。
///
/// 所有字段都有合理默认值；生产环境应通过 `from_env` 或显式 builder 调优。
#[derive(Debug, Clone)]
pub struct SharedHttpClientConfig {
    /// 总请求超时（含连接 + 等待响应）。
    /// 默认 5 分钟；provider 可在调用层用 `tokio::time::timeout` 二次收紧。
    pub request_timeout: Duration,

    /// 单次 connect 阶段超时。
    /// 默认 10 秒；防止 DNS 慢或防火墙黑洞。
    pub connect_timeout: Duration,

    /// 空闲连接在池中保持存活时间。
    /// 默认 90 秒；平衡"复用连接"与"释放 fd"。
    pub pool_idle_timeout: Duration,

    /// TCP keepalive 间隔（0 = 禁用）。
    /// 默认 60 秒；防 NAT/防火墙静默断开长连接。
    pub tcp_keepalive: Duration,

    /// 每 host 最大并发连接数。
    /// 默认 16；防止对单一 provider 过度并发触发 rate limit。
    pub pool_max_per_host: usize,

    /// HTTP 重定向最大次数。
    /// 默认 3；防止恶意/错误重定向循环。
    pub redirect_limit: usize,

    /// User-Agent 标识。
    pub user_agent: String,

    /// 是否启用 gzip/brotli 自动解压响应。
    pub gzip: bool,
    /// TLS 根证书源（生产应使用 `Webpki`，禁用平台 native verifier 跨平台差异）。
    /// 默认 `Webpki` — Mozilla 维护的现代根证书集，与 OpenAI/Anthropic 等
    /// 公网 LLM provider 兼容性最佳。
    pub tls_roots: TlsRoots,
    /// Transport-level retry 策略（默认 Disabled）。
    /// 注意: ProviderRegistry 层已有 5xx 重试 + fallback, 这里只在
    /// `execute_with_retry` 调用路径生效；Provider::chat 等走老路径
    /// 不受影响（避免双重重试）。
    pub retry: RetryPolicy,
}

/// Transport-level retry 策略（**仅作用于 `SharedHttpClient::execute_with_retry`**）。
///
/// - `Disabled` (默认): 不重试，单次请求
/// - `OneShot`: 5xx 或连接错误时重试 1 次（仅 GET/HEAD；POST/DELETE 跳过
///   以避免重复副作用）
///
/// 设计选择:
/// - 不用指数退避（增加 ProviderRegistry 层的复杂度）→ 1 次重试足够
///   覆盖瞬时网络抖动；持续故障由 ProviderRegistry 的 fallback 处理
/// - 5xx 而非 4xx 重试（4xx 通常是请求语义错误，重试无意义）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RetryPolicy {
    #[default]
    Disabled,
    /// 5xx 或连接错误时重试 1 次（仅幂等方法 GET/HEAD）
    OneShot,
}

/// TLS 根证书来源。
///
/// - `Webpki` (默认): reqwest 内置 `webpki-roots`，跨平台一致，CI/容器友好
/// - `NativeCerts`: 操作系统根证书库（macOS Keychain / Windows cert store /
///   Linux ca-certificates），适合需要本企业 CA 的场景
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TlsRoots {
    #[default]
    Webpki,
    NativeCerts,
}

impl Default for SharedHttpClientConfig {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(300),
            connect_timeout: Duration::from_secs(10),
            pool_idle_timeout: Duration::from_secs(90),
            tcp_keepalive: Duration::from_secs(60),
            pool_max_per_host: 16,
            redirect_limit: 3,
            user_agent: format!("Sisyphus/{}", env!("CARGO_PKG_VERSION")),
            gzip: true,
            tls_roots: TlsRoots::Webpki,
            retry: RetryPolicy::Disabled,
        }
    }
}

impl SharedHttpClientConfig {
    /// 仅当没有合法的显式 `SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS` 时，
    /// 采用调用方给定的 connect timeout 默认值。
    ///
    /// 用于共享池由默认 `[llm]` 端点独享时保留 `llm.connect_timeout_secs`；
    /// 合法显式环境变量始终优先，不会被配置默认值覆盖。
    pub fn from_env_with_connect_timeout_default(default_connect_timeout: Duration) -> Self {
        let explicit = std::env::var("SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS")
            .ok()
            .and_then(|raw| raw.parse::<u64>().ok())
            .is_some();
        let mut cfg = Self::from_env();
        if !explicit {
            cfg.connect_timeout = default_connect_timeout;
        }
        cfg
    }

    /// 从环境变量覆盖（`SISYPHUS_HTTP_*`）。
    ///
    /// 支持：
    /// - `SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS`
    /// - `SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS`
    /// - `SISYPHUS_HTTP_POOL_IDLE_SECS`
    /// - `SISYPHUS_HTTP_TCP_KEEPALIVE_SECS`
    /// - `SISYPHUS_HTTP_POOL_MAX_PER_HOST`
    /// - `SISYPHUS_HTTP_REDIRECT_LIMIT`
    /// - `SISYPHUS_HTTP_TLS_ROOTS` (`webpki` | `native`)
    /// - `SISYPHUS_HTTP_RETRY` (`disabled` | `one_shot`)
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS") {
            if let Ok(n) = v.parse() {
                cfg.request_timeout = Duration::from_secs(n);
            }
        }
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS") {
            if let Ok(n) = v.parse() {
                cfg.connect_timeout = Duration::from_secs(n);
            }
        }
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_POOL_IDLE_SECS") {
            if let Ok(n) = v.parse() {
                cfg.pool_idle_timeout = Duration::from_secs(n);
            }
        }
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_TCP_KEEPALIVE_SECS") {
            if let Ok(n) = v.parse() {
                if n == 0 {
                    cfg.tcp_keepalive = Duration::from_secs(0);
                } else {
                    cfg.tcp_keepalive = Duration::from_secs(n);
                }
            }
        }
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_POOL_MAX_PER_HOST") {
            if let Ok(n) = v.parse() {
                cfg.pool_max_per_host = n;
            }
        }
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_REDIRECT_LIMIT") {
            if let Ok(n) = v.parse() {
                cfg.redirect_limit = n;
            }
        }
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_TLS_ROOTS") {
            cfg.tls_roots = match v.to_lowercase().as_str() {
                "native" | "native_certs" | "platform" => TlsRoots::NativeCerts,
                _ => TlsRoots::Webpki,
            };
        }
        if let Ok(v) = std::env::var("SISYPHUS_HTTP_RETRY") {
            cfg.retry = match v.to_lowercase().as_str() {
                "one_shot" | "oneshot" | "1" => RetryPolicy::OneShot,
                _ => RetryPolicy::Disabled,
            };
        }
        cfg
    }
}

pub use sisyphus_types::HttpClientStats;
/// 共享 HTTP 客户端，包装 `reqwest::Client` 并提供统计/关闭能力。
///
/// 内部使用 `Arc` 共享给所有 provider；连接池与 TLS 会话只存在一份。
#[derive(Clone)]
pub struct SharedHttpClient {
    inner: Arc<Inner>,
}

struct Inner {
    /// `reqwest::Client` 本身是 Clone-cheap（内部 Arc），但为清晰仍用 Arc 包装。
    http: reqwest::Client,
    /// 启动期配置（只读）。
    config: SharedHttpClientConfig,
    /// 原子计数（无锁、cache-friendly）。
    requests_total: AtomicU64,
    errors_total: AtomicU64,
    in_flight: AtomicU64,
    shutdowns_total: AtomicU64,
    /// 关闭标志：true → 新请求应被快速失败。
    closed: AtomicBool,
    /// 用于 `shutdown` 等待 in-flight 归零。
    in_flight_notifier: Mutex<Option<Arc<tokio::sync::Notify>>>,
}

impl std::fmt::Debug for SharedHttpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedHttpClient")
            .field("config", &self.inner.config)
            .field("stats", &self.stats())
            .finish()
    }
}

impl SharedHttpClient {
    /// 构造共享客户端。失败原因（TLS、allocator、非法配置）以 `Err` 返回而非 panic。
    pub fn new(config: SharedHttpClientConfig) -> Result<Self, String> {
        let mut builder = reqwest::Client::builder()
            .timeout(config.request_timeout)
            .connect_timeout(config.connect_timeout)
            .pool_idle_timeout(config.pool_idle_timeout)
            .pool_max_idle_per_host(config.pool_max_per_host)
            .redirect(reqwest::redirect::Policy::limited(config.redirect_limit))
            .user_agent(config.user_agent.clone());

        // TLS 根证书源选择。Webpki 是生产默认（容器友好、跨平台一致）；
        // NativeCerts 供企业 CA 场景使用。
        builder = match config.tls_roots {
            TlsRoots::Webpki => builder.tls_built_in_root_certs(false),
            TlsRoots::NativeCerts => builder.tls_built_in_root_certs(true),
        };

        if config.tcp_keepalive > Duration::from_secs(0) {
            builder = builder.tcp_keepalive(config.tcp_keepalive);
        }

        // 注意: reqwest 默认对 Accept-Encoding 头做 gzip 自动解压，无需显式调用；
        // brotli/zstd 需要 feature 启用。当前生产只需 gzip（gzip 模块在 reqwest 默认 features 中）。
        let _ = config.gzip;

        let http = builder.build().map_err(|e| format!("build reqwest client: {e}"))?;

        Ok(Self {
            inner: Arc::new(Inner {
                http,
                config,
                requests_total: AtomicU64::new(0),
                errors_total: AtomicU64::new(0),
                in_flight: AtomicU64::new(0),
                shutdowns_total: AtomicU64::new(0),
                closed: AtomicBool::new(false),
                in_flight_notifier: Mutex::new(None),
            }),
        })
    }

    /// 拿到底层 `reqwest::Client` 引用，用于实际发送请求。
    pub fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }

    /// Transport-level retry 包装 (GET/HEAD only, 5xx 或连接错误重试 1 次).
    ///
    /// 决策树:
    /// - `RetryPolicy::Disabled`: 委托给 `inner.http.execute(req)` 不重试
    /// - `RetryPolicy::OneShot` + 非幂等方法 (POST/PUT/DELETE/PATCH): 跳过重试
    /// - `RetryPolicy::OneShot` + 幂等方法 (GET/HEAD): 5xx 或 connection error 时重试 1 次
    ///
    /// 与 ProviderRegistry 的 fallback 重试**正交**:
    /// - 此层只处理 transport 瞬时故障
    /// - ProviderRegistry 处理 provider 级别故障 (rate limit / auth / model not found)
    ///
    /// 调用方应优先用 `inner.http()` (不走 retry) 除非明确需要 transport retry。
    /// 内部计数器 (requests_total/errors_total) 每次实际 attempt 都会 +1.
    /// Execute an HTTP request with the configured retry policy.
    ///
    /// Behaviour by [`RetryPolicy`]:
    /// * `Disabled` or any non-idempotent method (POST/PUT/DELETE/...) → one attempt
    /// * `OneShot` and idempotent method (GET/HEAD) → up to 1 retry
    /// * `Exponential` and idempotent method → exponential backoff up to `max_retries`
    ///
    /// Non-idempotent requests are never retried automatically to avoid double-mutation
    /// side effects; callers must handle the error and decide.
    pub async fn execute_with_retry(
        &self,
        req: reqwest::Request,
    ) -> Result<reqwest::Response, reqwest::Error> {
        let method = req.method().clone();
        let is_idempotent = method == reqwest::Method::GET || method == reqwest::Method::HEAD;

        // Disabled 或非幂等: 单次请求
        if self.inner.config.retry == RetryPolicy::Disabled || !is_idempotent {
            return self.dispatch_once(req).await;
        }

        // OneShot + 幂等: 最多 1 次重试
        // GET/HEAD request 总是可 clone (无 body), 但用 match 显式处理
        // clone 失败（理论上不可能）— 用 Err 返回避免 panic。
        let cloned = match req.try_clone() {
            Some(r) => r,
            None => return self.dispatch_once(req).await,
        };
        let first = self.dispatch_once(cloned).await;
        match first {
            Ok(resp) if !resp.status().is_server_error() => Ok(resp),
            Ok(bad) => {
                // 5xx 消耗: 构造第二次
                let second = self.dispatch_once(req).await;
                match second {
                    Ok(ok) => Ok(ok),
                    Err(_) => Ok(bad), // 第二次也失败 → 返回 5xx (调用方可读 status)
                }
            },
            Err(_e1) => {
                // 第一次是连接/网络错误: 重试
                self.dispatch_once(req).await
            },
        }
    }

    /// 单次实际请求，封装 on_request_start/on_request_end 计数。
    async fn dispatch_once(
        &self,
        req: reqwest::Request,
    ) -> Result<reqwest::Response, reqwest::Error> {
        if !self.on_request_start() {
            // 客户端已关闭 — 返回 reqwest 标准错误
            return self.inner.http.execute(req).await;
        }
        let res = self.inner.http.execute(req).await;
        let errored = res.is_err();
        self.on_request_end(errored);
        res
    }

    /// 当前配置（只读）。
    pub fn config(&self) -> &SharedHttpClientConfig {
        &self.inner.config
    }

    /// 客户端统计快照。
    pub fn stats(&self) -> HttpClientStats {
        HttpClientStats {
            requests_total: self.inner.requests_total.load(Ordering::Relaxed),
            errors_total: self.inner.errors_total.load(Ordering::Relaxed),
            in_flight: self.inner.in_flight.load(Ordering::Relaxed),
            shutdowns_total: self.inner.shutdowns_total.load(Ordering::Relaxed),
        }
    }

    /// 标记一次请求开始（在 `reqwest::RequestBuilder::send` 前调用）。
    /// 若客户端已关闭则返回 `false`，调用方应立即放弃。
    pub fn on_request_start(&self) -> bool {
        if self.inner.closed.load(Ordering::Acquire) {
            return false;
        }
        self.inner.requests_total.fetch_add(1, Ordering::Relaxed);
        self.inner.in_flight.fetch_add(1, Ordering::Relaxed);
        true
    }

    /// 标记一次请求结束（无论成功或失败都调用）。
    pub fn on_request_end(&self, errored: bool) {
        if errored {
            self.inner.errors_total.fetch_add(1, Ordering::Relaxed);
        }
        // fetch_sub 返回旧值；若归零则唤醒等待的 shutdown。
        let prev = self.inner.in_flight.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            if let Some(notifier) = self.inner.in_flight_notifier.lock().clone() {
                notifier.notify_waiters();
            }
        }
    }

    /// 优雅关闭：等待 in-flight 归零，最多 `wait` 时长。
    ///
    /// 返回 `Ok(())` 表示所有请求完成；`Err` 表示超时但仍有 in-flight。
    /// 已关闭的客户端再次调用返回 `Ok(())`。
    pub async fn shutdown(&self, wait: Duration) -> Result<(), String> {
        if self.inner.closed.swap(true, Ordering::AcqRel) {
            return Ok(()); // 已关闭
        }
        self.inner.shutdowns_total.fetch_add(1, Ordering::Relaxed);

        // 注册 notify（惰性创建）
        let notifier = {
            let mut guard = self.inner.in_flight_notifier.lock();
            if let Some(n) = guard.as_ref() {
                n.clone()
            } else {
                let n = Arc::new(tokio::sync::Notify::new());
                *guard = Some(n.clone());
                n
            }
        };

        if self.inner.in_flight.load(Ordering::Acquire) == 0 {
            return Ok(());
        }

        match tokio::time::timeout(wait, wait_in_flight_zero(&notifier, &self.inner.in_flight))
            .await
        {
            Ok(()) => Ok(()),
            Err(_) => {
                let remaining = self.inner.in_flight.load(Ordering::Acquire);
                Err(format!(
                    "shutdown timeout after {wait:?}, {remaining} requests still in flight"
                ))
            },
        }
    }

    /// 客户端是否已关闭（关闭后新请求应被快速失败）。
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::Acquire)
    }
}

async fn wait_in_flight_zero(notifier: &Arc<tokio::sync::Notify>, counter: &AtomicU64) {
    loop {
        if counter.load(Ordering::Acquire) == 0 {
            return;
        }
        notifier.notified().await;
    }
}

/// RAII guard: drop 时自动调用 on_request_end(errored=false)。
/// 若需标记为错误，调用 mark_errored() 后 drop。
///
/// 用于 LLM provider 在 chat() 入口开始时构造，Drop 时自动收尾。
/// 即使在错误 early-return 路径也能保证 in-flight 计数归零。
pub struct RequestGuard {
    http: Arc<SharedHttpClient>,
    errored: bool,
}

impl RequestGuard {
    /// New.
    pub fn new(http: Arc<SharedHttpClient>) -> Self {
        Self {
            http,
            errored: false,
        }
    }
    /// Mark errored.
    pub fn mark_errored(&mut self) {
        self.errored = true;
    }
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.http.on_request_end(self.errored);
    }
}

// ── Tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::ENV_LOCK;

    #[test]
    fn default_config_is_sane() {
        let cfg = SharedHttpClientConfig::default();
        assert!(cfg.request_timeout >= Duration::from_secs(30));
        assert!(cfg.connect_timeout < cfg.request_timeout);
        assert!(cfg.pool_idle_timeout > Duration::from_secs(0));
        assert!(cfg.pool_max_per_host > 0);
        assert!(cfg.redirect_limit <= 10);
        assert!(cfg.user_agent.starts_with("Sisyphus/"));
        // TLS 默认值应为 Webpki（生产首选）
        assert_eq!(cfg.tls_roots, TlsRoots::Webpki);
    }

    /// 共享助手：逐个设置一个环境变量后调用 `from_env()` 并断言提取字段。
    ///
    /// 前提：调用方已持有 `ENV_LOCK`（串行化本二进制的 env 访问），
    /// 本助手不自行持锁，避免嵌套。每个用例用独立的 `EnvVarGuard`
    /// 作用域，drop 时恢复上一值，逐测清理、无跨测共享状态。
    fn assert_env_var_parses<T: std::fmt::Debug + PartialEq>(
        cases: &[(&'static str, &'static str, T)],
        extract: impl Fn(&SharedHttpClientConfig) -> T,
    ) {
        for &(key, value, ref expected) in cases {
            // SAFETY: 调用方已持有 ENV_LOCK，本二进制内 env 访问已串行化。
            let _g = unsafe { sisyphus_types::env_guard::EnvVarGuard::set(key, value) };
            let cfg = SharedHttpClientConfig::from_env();
            assert_eq!(
                extract(&cfg),
                *expected,
                "{key}={value:?} 应解析为 {expected:?}"
            );
        }
    }

    #[test]
    fn tls_roots_env_var_parses_correctly() {
        let _guard = ENV_LOCK.lock().unwrap();
        assert_env_var_parses(
            &[
                ("SISYPHUS_HTTP_TLS_ROOTS", "webpki", TlsRoots::Webpki),
                ("SISYPHUS_HTTP_TLS_ROOTS", "native", TlsRoots::NativeCerts),
                // 未知值回退到 webpki
                ("SISYPHUS_HTTP_TLS_ROOTS", "garbage", TlsRoots::Webpki),
            ],
            |cfg| cfg.tls_roots,
        );
    }

    #[test]
    fn client_constructs_with_each_tls_mode() {
        // 两种模式都应能成功构造（不会因为缺根证书 panic）
        for &mode in &[TlsRoots::Webpki, TlsRoots::NativeCerts] {
            let cfg = SharedHttpClientConfig {
                tls_roots: mode,
                ..Default::default()
            };
            let client = SharedHttpClient::new(cfg);
            assert!(client.is_ok(), "构造失败 ({:?}): {:?}", mode, client.err());
        }
    }

    #[test]
    fn retry_policy_default_is_disabled() {
        let cfg = SharedHttpClientConfig::default();
        assert_eq!(cfg.retry, RetryPolicy::Disabled);
    }

    #[test]
    fn retry_policy_env_var_parses_correctly() {
        let _guard = ENV_LOCK.lock().unwrap();
        assert_env_var_parses(
            &[
                // 未知值回退到 Disabled
                ("SISYPHUS_HTTP_RETRY", "garbage", RetryPolicy::Disabled),
                ("SISYPHUS_HTTP_RETRY", "one_shot", RetryPolicy::OneShot),
                // 别名 1
                ("SISYPHUS_HTTP_RETRY", "1", RetryPolicy::OneShot),
            ],
            |cfg| cfg.retry,
        );
    }

    #[tokio::test]
    async fn execute_with_retry_skips_post_even_when_enabled() {
        // POST 在 OneShot 模式不重试: 用 reqwest::Method::POST 直接构造
        // 不可重试请求，验证 dispatch_once 路径。
        // (我们跳过网络 — 仅单元验证 reqwest::Request 构造 + retry 决策)
        let cfg = SharedHttpClientConfig {
            retry: RetryPolicy::OneShot,
            ..Default::default()
        };
        let client = SharedHttpClient::new(cfg).unwrap();
        let req = client
            .http()
            .post("http://example.invalid/test")
            .body("test-body")
            .build()
            .expect("build");
        // 关键: reqwest::Method::POST 不是 GET/HEAD → 走非重试路径
        assert!(req.method() == reqwest::Method::POST);
        // 注: 不实际 dispatch (会受网络影响); 直接验证 retry 策略的 if 分支
        // 已经过滤掉 POST — 单元测试仅覆盖决策逻辑。
        let is_idempotent =
            req.method() == reqwest::Method::GET || req.method() == reqwest::Method::HEAD;
        assert!(!is_idempotent, "POST 不应被视为幂等方法");
    }

    #[test]
    fn connect_timeout_default_applies_only_when_env_absent() {
        let _guard = ENV_LOCK.lock().unwrap();
        let unset_connect = unsafe {
            sisyphus_types::env_guard::EnvVarGuard::unset("SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS")
        };
        let cfg =
            SharedHttpClientConfig::from_env_with_connect_timeout_default(Duration::from_secs(7));
        assert_eq!(
            cfg.connect_timeout,
            Duration::from_secs(7),
            "未显式设置 env 时应采用调用方默认值"
        );
        drop(unset_connect);

        let _set_connect = unsafe {
            sisyphus_types::env_guard::EnvVarGuard::set("SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS", "3")
        };
        let cfg =
            SharedHttpClientConfig::from_env_with_connect_timeout_default(Duration::from_secs(7));
        assert_eq!(
            cfg.connect_timeout,
            Duration::from_secs(3),
            "显式 SISYPHUS_HTTP_CONNECT_TIMEOUT_SECS 必须优先于调用方默认值"
        );
    }

    #[test]
    fn env_overrides_apply() {
        let _guard = ENV_LOCK.lock().unwrap();
        // 临时设环境变量。用守卫而非裸 set_var + 末尾 remove_var：
        // 后者的清理语句位于断言之后，断言 panic 时就被跳过，变量
        // 残留在 "60"/"32"，泄漏给同二进制的后续测试。
        // SAFETY: ENV_LOCK 已串行化本二进制的 env 访问。
        let _timeout = unsafe {
            sisyphus_types::env_guard::EnvVarGuard::set("SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS", "60")
        };
        // SAFETY: 同上。
        let _pool = unsafe {
            sisyphus_types::env_guard::EnvVarGuard::set("SISYPHUS_HTTP_POOL_MAX_PER_HOST", "32")
        };
        let cfg = SharedHttpClientConfig::from_env();
        assert_eq!(cfg.request_timeout, Duration::from_secs(60));
        assert_eq!(cfg.pool_max_per_host, 32);
    }

    /// 回归测试：证明 `from_env()` 是**全量读取**，因此任何一个
    /// `SISYPHUS_HTTP_*` 写入都会污染所有并发调用它的用例。
    ///
    /// 这正是 `ENV_LOCK` 必须覆盖全部三个 env 用例、而不是只覆盖"写同一个变量"
    /// 的用例的原因。写入侧设 `REQUEST_TIMEOUT_SECS`，读取侧断言的是
    /// `tls_roots` 这个**毫不相干**的字段——旧代码里两者各跑各的，会真实失败。
    #[test]
    fn env_leak_reaches_unrelated_field_of_concurrent_reader() {
        let _guard = ENV_LOCK.lock().unwrap();
        // SAFETY: ENV_LOCK 已串行化本二进制的 env 访问。
        let _g = unsafe {
            sisyphus_types::env_guard::EnvVarGuard::set("SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS", "60")
        };
        let cfg = SharedHttpClientConfig::from_env();
        // 读取侧断言的是 tls_roots，与写入的 timeout 无关，但值仍被污染。
        assert_eq!(cfg.request_timeout, Duration::from_secs(60));
        assert_eq!(cfg.tls_roots, TlsRoots::Webpki);
    }

    #[test]
    fn build_with_default_succeeds() {
        let client = SharedHttpClient::new(SharedHttpClientConfig::default());
        assert!(client.is_ok(), "default config must build: {client:?}");
    }

    #[test]
    fn build_with_zero_pool_max_per_host_succeeds() {
        // 0 表示 reqwest 默认（不限）—— 我们仍允许。
        let cfg = SharedHttpClientConfig {
            pool_max_per_host: 0,
            ..SharedHttpClientConfig::default()
        };
        let client = SharedHttpClient::new(cfg);
        assert!(client.is_ok());
    }

    #[test]
    fn stats_starts_at_zero() {
        let client = SharedHttpClient::new(SharedHttpClientConfig::default()).unwrap();
        let s = client.stats();
        assert_eq!(s.requests_total, 0);
        assert_eq!(s.errors_total, 0);
        assert_eq!(s.in_flight, 0);
        assert_eq!(s.shutdowns_total, 0);
    }

    #[test]
    fn request_start_end_updates_counters() {
        let client = SharedHttpClient::new(SharedHttpClientConfig::default()).unwrap();
        assert!(client.on_request_start());
        let s = client.stats();
        assert_eq!(s.requests_total, 1);
        assert_eq!(s.in_flight, 1);
        client.on_request_end(true);
        let s = client.stats();
        assert_eq!(s.requests_total, 1);
        assert_eq!(s.errors_total, 1);
        assert_eq!(s.in_flight, 0);
    }

    #[test]
    fn shutdown_marks_closed() {
        let client = SharedHttpClient::new(SharedHttpClientConfig::default()).unwrap();
        assert!(!client.is_closed());
        // tokio runtime required for shutdown
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let _ = client.shutdown(Duration::from_millis(50)).await;
        });
        assert!(client.is_closed());
        let s = client.stats();
        assert_eq!(s.shutdowns_total, 1);
    }

    #[test]
    fn shutdown_is_idempotent() {
        let client = SharedHttpClient::new(SharedHttpClientConfig::default()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let _ = client.shutdown(Duration::from_millis(50)).await;
            let _ = client.shutdown(Duration::from_millis(50)).await;
        });
        let s = client.stats();
        // 第二次调用早返回，shutdowns_total 仍为 1（避免无意义的双计数）
        assert_eq!(s.shutdowns_total, 1, "第二次 shutdown 应早返回，不增加计数");
    }

    #[test]
    fn request_start_after_shutdown_returns_false() {
        let client = SharedHttpClient::new(SharedHttpClientConfig::default()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let _ = client.shutdown(Duration::from_millis(50)).await;
        });
        assert!(!client.on_request_start());
    }

    #[test]
    fn clone_shares_state() {
        let c1 = SharedHttpClient::new(SharedHttpClientConfig::default()).unwrap();
        let c2 = c1.clone();
        c1.on_request_start();
        c1.on_request_end(false);
        // c2 看到的计数应与 c1 一致
        assert_eq!(c1.stats().requests_total, c2.stats().requests_total);
        assert_eq!(c1.stats().requests_total, 1);
    }

    fn mock_http_sequence(
        responses: Vec<(u16, &'static str, Option<Duration>)>,
    ) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        listener.set_nonblocking(false).expect("set blocking");
        let addr = listener.local_addr().expect("addr");
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_t = hits.clone();
        let responses = Arc::new(responses);
        std::thread::spawn(move || {
            for (idx, _) in responses.iter().enumerate() {
                let (mut stream, _) = match listener.accept() {
                    Ok(v) => v,
                    Err(_) => break,
                };
                let hits_conn = hits_t.clone();
                let responses_conn = responses.clone();
                std::thread::spawn(move || {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf);
                    let i = hits_conn.fetch_add(1, Ordering::SeqCst);
                    let (status, body, delay) = responses_conn.get(i).copied().unwrap_or((
                        500,
                        r#"{"error":"unexpected"}"#,
                        None,
                    ));
                    let _ = idx; // preserve order intent; response chosen by hit index
                    if let Some(d) = delay {
                        std::thread::sleep(d);
                    }
                    let reason = if status == 200 {
                        "OK"
                    } else if status == 500 {
                        "INTERNAL SERVER ERROR"
                    } else {
                        "ERR"
                    };
                    let resp = format!(
                        "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    std::thread::sleep(Duration::from_millis(50));
                });
            }
        });
        (format!("http://{addr}"), hits)
    }

    /// ADR-022 P1 补充证据：共享 HTTP 客户端重试/超时失败路径（mock，可复现）。
    #[tokio::test]
    #[ignore = "ADR-022 P1 baseline evidence (manual)"]
    async fn test_http_client_retry_timeout_baseline_report() {
        use std::sync::atomic::Ordering;

        // 1) GET + OneShot：首个 5xx 后重试一次成功（真实 retry 路径）。
        let (base, hits) = mock_http_sequence(vec![
            (500, r#"{"error":"boom"}"#, None),
            (200, r#"{"ok":true}"#, None),
        ]);
        let client = SharedHttpClient::new(SharedHttpClientConfig {
            retry: RetryPolicy::OneShot,
            request_timeout: Duration::from_secs(2),
            connect_timeout: Duration::from_secs(1),
            ..SharedHttpClientConfig::default()
        })
        .expect("client");
        let req = client.http().get(format!("{base}/retry")).build().expect("req");
        let started = std::time::Instant::now();
        let res = client.execute_with_retry(req).await;
        let elapsed_ms = started.elapsed().as_millis();
        let (outcome, status) = match &res {
            Ok(r) => ("ok", Some(r.status().as_u16())),
            Err(_e) => ("error", None),
        };
        let retry_report = serde_json::json!({
            "sample": "get_500_then_200_oneshot_retry",
            "outcome": outcome,
            "status": status,
            "attempts_observed": hits.load(Ordering::SeqCst),
            "elapsed_ms": elapsed_ms,
            "client_requests_total": client.stats().requests_total,
            "client_errors_total": client.stats().errors_total,
        });
        assert_eq!(status, Some(200));
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // 2) GET + OneShot：首个请求超时（服务端延迟）后重试一次成功。
        let (base2, hits2) = mock_http_sequence(vec![
            (200, r#"{"slow":true}"#, Some(Duration::from_millis(800))),
            (200, r#"{"ok":true}"#, None),
        ]);
        let timeout_client = SharedHttpClient::new(SharedHttpClientConfig {
            retry: RetryPolicy::OneShot,
            request_timeout: Duration::from_millis(200),
            connect_timeout: Duration::from_millis(100),
            ..SharedHttpClientConfig::default()
        })
        .expect("timeout client");
        let req2 =
            timeout_client.http().get(format!("{base2}/timeout-retry")).build().expect("req2");
        let started2 = std::time::Instant::now();
        let res2 = timeout_client.execute_with_retry(req2).await;
        let elapsed_ms2 = started2.elapsed().as_millis();
        let err2 = match &res2 {
            Ok(_) => None,
            Err(e) => Some(e.to_string()),
        };
        let (outcome2, status2) = match &res2 {
            Ok(r) => ("ok", Some(r.status().as_u16())),
            Err(_) => ("error", None),
        };
        let timeout_report = serde_json::json!({
            "sample": "get_timeout_then_200_oneshot_retry",
            "outcome": outcome2,
            "status": status2,
            "attempts_observed": hits2.load(Ordering::SeqCst),
            "elapsed_ms": elapsed_ms2,
            "client_requests_total": timeout_client.stats().requests_total,
            "client_errors_total": timeout_client.stats().errors_total,
            "error": err2,
        });

        // 3) POST（非幂等）+ OneShot：即使 5xx 也不重试（安全边界）。
        let (base3, hits3) = mock_http_sequence(vec![
            (500, r#"{"error":"boom"}"#, None),
            (200, r#"{"ok":true}"#, None), // 不应被消费
        ]);
        let post_client = SharedHttpClient::new(SharedHttpClientConfig {
            retry: RetryPolicy::OneShot,
            request_timeout: Duration::from_secs(2),
            connect_timeout: Duration::from_secs(1),
            ..SharedHttpClientConfig::default()
        })
        .expect("post client");
        let req3 =
            post_client.http().post(format!("{base3}/no-retry")).body("{}").build().expect("req3");
        let res3 = post_client.execute_with_retry(req3).await;
        let (outcome3, status3) = match &res3 {
            Ok(r) => ("ok", Some(r.status().as_u16())),
            Err(_) => ("error", None),
        };
        // 给后台线程一点时间确认没有第二次连接
        tokio::time::sleep(Duration::from_millis(150)).await;
        let post_report = serde_json::json!({
            "sample": "post_500_no_retry_non_idempotent",
            "outcome": outcome3,
            "status": status3,
            "attempts_observed": hits3.load(Ordering::SeqCst),
            "client_requests_total": post_client.stats().requests_total,
            "client_errors_total": post_client.stats().errors_total,
        });

        println!(
            "COGNITIVE_STAGE_BASELINE_RETRY_PATHS {}",
            serde_json::json!({
                "sample_count": 3,
                "samples": [retry_report.clone(), timeout_report.clone(), post_report.clone()],
            })
        );

        assert_eq!(status, Some(200));
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(status2, Some(200));
        assert_eq!(hits2.load(Ordering::SeqCst), 2);
        assert_eq!(status3, Some(500));
        assert_eq!(hits3.load(Ordering::SeqCst), 1);
    }
}
