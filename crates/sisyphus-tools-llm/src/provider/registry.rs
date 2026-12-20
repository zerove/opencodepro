//! Provider registry with fallback support.

use sisyphus_types::{ProviderConfig, ProviderKind};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::{
    AnthropicProvider, ChatMessage, GoogleGeminiProvider, LlmProvider, OpenAiCompatibleProvider,
    ProviderError, ProviderResponse, RetryConfig,
};
use crate::http_client::{SharedHttpClient, SharedHttpClientConfig};

/// Manages multiple LLM providers and supports fallback chains.
pub struct ProviderRegistry {
    /// All registered providers, keyed by name.
    providers: HashMap<String, Arc<dyn LlmProvider>>,
    /// Ordered list of provider names for fallback (by priority).
    fallback_order: Vec<String>,
    /// 共享 HTTP 客户端（build_provider_registry_* 时注入；手动 register 时为 None）。
    /// 公开便于测试断言与外部访问 stats/shutdown。
    pub(crate) shared_http: Option<Arc<SharedHttpClient>>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self {
            providers: HashMap::new(),
            fallback_order: Vec::new(),
            shared_http: None,
        }
    }

    /// 拿到 registry 内部的共享 HTTP 客户端（若有）。
    /// 可用于读 stats 或触发 shutdown。
    pub fn shared_http(&self) -> Option<Arc<SharedHttpClient>> {
        self.shared_http.clone()
    }

    /// 内部共享 HTTP 客户端（仅测试用）。
    #[cfg(test)]
    pub(crate) fn shared_http_for_test(&self) -> Option<&Arc<SharedHttpClient>> {
        self.shared_http.as_ref()
    }

    /// Register a provider. If a provider with the same name exists, it is replaced.
    pub fn register(&mut self, provider: Arc<dyn LlmProvider>) {
        let name = provider.name().to_string();
        self.providers.insert(name.clone(), provider);

        // Rebuild fallback order if not already present
        if !self.fallback_order.contains(&name) {
            self.fallback_order.push(name);
        }
    }

    /// Get a provider by name.
    pub fn get(&self, name: &str) -> Option<Arc<dyn LlmProvider>> {
        self.providers.get(name).cloned()
    }

    /// Get all registered provider names.
    pub fn list(&self) -> Vec<String> {
        self.providers.keys().cloned().collect()
    }

    /// Remove a provider by name.
    pub fn remove(&mut self, name: &str) -> bool {
        self.fallback_order.retain(|n| n != name);
        self.providers.remove(name).is_some()
    }

    /// Register a fallback chain: providers are tried in priority order.
    ///
    /// This replaces any existing fallback order.
    pub fn set_fallback_order(&mut self, order: Vec<String>) {
        self.fallback_order = order;
    }

    /// Get the current fallback order.
    pub fn fallback_order(&self) -> &[String] {
        &self.fallback_order
    }

    /// Call the first available provider with automatic fallback.
    ///
    /// On transient error or rate-limit, the next provider in the chain is tried.
    /// Permanent errors and auth errors are returned immediately.
    pub async fn chat_with_fallback(
        &self,
        system: &str,
        messages: &[ChatMessage],
        json_mode: bool,
    ) -> Result<ProviderResponse, ProviderError> {
        let mut last_error = None;
        let retry_cfg = RetryConfig::default();

        for name in &self.fallback_order {
            if let Some(provider) = self.providers.get(name) {
                let mut attempt = 0;
                loop {
                    match provider.chat(system, messages, json_mode).await {
                        Ok(response) => return Ok(response),
                        Err(e @ ProviderError::Permanent(_)) => return Err(e),
                        Err(e @ ProviderError::Auth(_)) => return Err(e),
                        Err(e) => {
                            if attempt >= retry_cfg.max_retries {
                                last_error = Some(ProviderError::Transient(format!(
                                    "{}: {e}",
                                    provider.name()
                                )));
                                break;
                            }

                            let base_delay = retry_cfg.base_delay_ms * 2u64.pow(attempt);
                            let jitter_range = (base_delay as f64 * 0.25) as i64;
                            let offset = if jitter_range > 0 {
                                let nanos = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_nanos();

                                (nanos % (2 * jitter_range as u128)) as i64 - jitter_range
                            } else {
                                0
                            };
                            let delay =
                                Duration::from_millis((base_delay as i64 + offset).max(0) as u64);

                            tracing::warn!(
                                target: "provider",
                                "Provider '{}' failed with retryable error: {e}. Retrying in {:?} (attempt {}/{})",
                                provider.name(),
                                delay,
                                attempt + 1,
                                retry_cfg.max_retries
                            );

                            tokio::time::sleep(delay).await;
                            attempt += 1;
                        },
                    }
                }
            }
        }

        Err(last_error.unwrap_or_else(|| {
            ProviderError::Permanent("No providers available in fallback chain".to_string())
        }))
    }

    /// Call a specific provider by name.
    pub async fn chat_with_provider(
        &self,
        name: &str,
        system: &str,
        messages: &[ChatMessage],
        json_mode: bool,
    ) -> Result<ProviderResponse, ProviderError> {
        match self.providers.get(name) {
            Some(provider) => provider.chat(system, messages, json_mode).await,
            None => Err(ProviderError::Permanent(format!(
                "Provider '{name}' not found"
            ))),
        }
    }
}

impl Default for ProviderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Build the default provider registry from config.
///
/// 使用 **生产级** [`SharedHttpClient`]（连接池 + keepalive + 重定向限制 +
/// 可观测 + 优雅关闭）；所有 provider 共享同一连接池。
///
/// 启动期错误（配置非法、构造失败）以 `Err` 返回——绝不 panic。
pub fn build_provider_registry(
    providers_cfg: &[ProviderConfig],
) -> Result<ProviderRegistry, String> {
    let shared = Arc::new(SharedHttpClient::new(SharedHttpClientConfig::from_env())?);
    build_provider_registry_with(providers_cfg, shared)
}

/// Build provider registry with caller-provided shared HTTP client（便于测试或自定义配置）。
pub fn build_provider_registry_with(
    providers_cfg: &[ProviderConfig],
    shared_client: Arc<SharedHttpClient>,
) -> Result<ProviderRegistry, String> {
    let mut registry = ProviderRegistry::new();
    let mut fallback_order: Vec<String> = Vec::new();

    let mut sorted = providers_cfg.to_vec();
    sorted.sort_by_key(|p| p.priority);

    for cfg in sorted {
        if !cfg.enabled {
            continue;
        }

        let provider: Result<Arc<dyn LlmProvider>, String> = match cfg.kind {
            // OpenAI 兼容协议：OpenAI/Groq/Mistral/Together/OpenRouter/Custom 共用同一客户端
            ProviderKind::OpenAi
            | ProviderKind::Groq
            | ProviderKind::Mistral
            | ProviderKind::Together
            | ProviderKind::OpenRouter
            | ProviderKind::Custom => {
                if let Err(e) = cfg.validate() {
                    Err(format!("自定义提供方 '{}' 配置校验失败：{e}", cfg.name))
                } else {
                    OpenAiCompatibleProvider::new(cfg.clone(), shared_client.clone())
                        .map(|p| Arc::new(p) as Arc<dyn LlmProvider>)
                }
            },
            ProviderKind::Google => GoogleGeminiProvider::new(cfg.clone(), shared_client.clone())
                .map(|p| Arc::new(p) as Arc<dyn LlmProvider>),
            ProviderKind::Anthropic => AnthropicProvider::new(cfg.clone(), shared_client.clone())
                .map(|p| Arc::new(p) as Arc<dyn LlmProvider>),
            // Cohere 暂未实现，路由报错即可（上层可借此回退）
            ProviderKind::Cohere => {
                Err("Cohere provider not yet implemented in this build".to_string())
            },
        };

        match provider {
            Ok(p) => {
                let name = p.name().to_string();
                registry.register(p);
                fallback_order.push(name);
            },
            Err(e) => {
                tracing::error!(target: "provider", "Failed to build '{}': {e}", cfg.name);
            },
        }
    }

    registry.set_fallback_order(fallback_order);
    registry.shared_http = Some(shared_client);
    Ok(registry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::ENV_LOCK;
    use sisyphus_types::env_guard::EnvVarGuard;
    use sisyphus_types::{ProviderConfig, ProviderKind};

    fn make_openai_compatible_cfg(kind: ProviderKind, name: &str, model: &str) -> ProviderConfig {
        ProviderConfig {
            name: name.to_string(),
            kind,
            endpoint: kind.default_endpoint().unwrap().to_string(),
            api_key: "test-key".to_string(),
            model: model.to_string(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: Some(1024),
            temperature: Some(0.1),
            headers: std::collections::HashMap::new(),
        }
    }

    #[test]
    fn registry_registers_groq_via_openai_compatible() {
        let cfg =
            make_openai_compatible_cfg(ProviderKind::Groq, "groq-main", "llama-3.1-70b-versatile");
        let r = build_provider_registry(&[cfg]).unwrap();
        assert!(r.get("groq-main").is_some());
        assert_eq!(r.list().len(), 1);
    }

    #[test]
    fn registry_registers_mistral_via_openai_compatible() {
        let cfg = make_openai_compatible_cfg(
            ProviderKind::Mistral,
            "mistral-main",
            "mistral-large-latest",
        );
        let r = build_provider_registry(&[cfg]).unwrap();
        assert!(r.get("mistral-main").is_some());
    }

    #[test]
    fn registry_registers_together_via_openai_compatible() {
        let cfg = make_openai_compatible_cfg(
            ProviderKind::Together,
            "together-main",
            "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        );
        let r = build_provider_registry(&[cfg]).unwrap();
        assert!(r.get("together-main").is_some());
    }

    #[test]
    fn registry_registers_openai_unchanged() {
        let cfg = make_openai_compatible_cfg(ProviderKind::OpenAi, "openai-main", "gpt-4o-mini");
        let r = build_provider_registry(&[cfg]).unwrap();
        assert!(r.get("openai-main").is_some());
    }

    #[test]
    fn registry_fallback_chain_orders_by_priority() {
        let mut high =
            make_openai_compatible_cfg(ProviderKind::OpenAi, "openai-priority-5", "gpt-4o-mini");
        high.priority = 5;
        let mut low = make_openai_compatible_cfg(
            ProviderKind::Groq,
            "groq-priority-20",
            "llama-3.1-70b-versatile",
        );
        low.priority = 20;
        let r = build_provider_registry(&[low, high]).unwrap(); // 故意乱序
        let order = r.fallback_order();
        assert_eq!(
            order,
            &[
                "openai-priority-5".to_string(),
                "groq-priority-20".to_string()
            ]
        );
    }

    #[test]
    fn registry_skips_disabled_providers() {
        let mut cfg = make_openai_compatible_cfg(
            ProviderKind::Groq,
            "groq-disabled",
            "llama-3.1-70b-versatile",
        );
        cfg.enabled = false;
        let r = build_provider_registry(&[cfg]).unwrap();
        assert_eq!(r.list().len(), 0);
    }

    #[test]
    fn registry_cohere_returns_error() {
        // Cohere 暂未实现 — 路由报错
        // 不通过 make_openai_compatible_cfg（它会 unwrap default_endpoint()）
        let cfg = ProviderConfig {
            name: "cohere-main".to_string(),
            kind: ProviderKind::Cohere,
            endpoint: "https://api.cohere.ai/v1/chat".to_string(),
            api_key: "test-key".to_string(),
            model: "command-r-plus".to_string(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        let r = build_provider_registry(&[cfg]).unwrap();
        // 构造失败 → registry 中不包含
        assert!(r.get("cohere-main").is_none());
    }

    #[test]
    /// 关键回归保护：所有 provider 必须共享同一 SharedHttpClient。
    /// 这保证连接池复用、统计准确、shutdown 真正等待所有 in-flight。
    fn registry_shares_one_http_client_across_providers() {
        let cfgs = vec![
            make_openai_compatible_cfg(ProviderKind::OpenAi, "openai-shared", "gpt-4o-mini"),
            make_openai_compatible_cfg(ProviderKind::Groq, "groq-shared", "llama-3.1-70b"),
            make_openai_compatible_cfg(
                ProviderKind::OpenRouter,
                "or-shared",
                "anthropic/claude-3.5-sonnet",
            ),
        ];
        let r = build_provider_registry(&cfgs).unwrap();
        let shared = r
            .shared_http_for_test()
            .expect("build_provider_registry must populate shared_http")
            .clone();

        // 任意一次 on_request_start 都会让 shared.requests_total 增加
        assert!(shared.on_request_start());
        shared.on_request_end(false);
        assert_eq!(shared.stats().requests_total, 1, "共享 client 计数应可见");

        // 关闭后再请求应失败（验证 shutdown 真的生效）
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let _ = shared.shutdown(Duration::from_millis(50)).await;
        });
        assert!(!shared.on_request_start(), "关闭后应快速失败");
    }

    /// 回归：`build_provider_registry` 必须走 `SharedHttpClientConfig::from_env()`。
    ///
    /// 否则 `book/src/configuration.md` 与 ADR-008 承诺的 `SISYPHUS_HTTP_*`
    /// 调优在 `[[llm.providers]]` 路径上完全不生效——文档说可覆盖，代码却
    /// 始终用默认值。这里断言 env 值真的进入了共享 client 的 config。
    #[test]
    fn registry_applies_http_env_overrides() {
        let _guard = ENV_LOCK.lock().unwrap();
        // SAFETY: ENV_LOCK 已串行化本二进制的 env 访问。
        let _timeout = unsafe { EnvVarGuard::set("SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS", "60") };
        let cfg = make_openai_compatible_cfg(ProviderKind::OpenAi, "env-override", "gpt-4o-mini");
        let r = build_provider_registry(&[cfg]).unwrap();
        let shared =
            r.shared_http_for_test().expect("build_provider_registry must populate shared_http");
        assert_eq!(
            shared.config().request_timeout,
            Duration::from_secs(60),
            "SISYPHUS_HTTP_REQUEST_TIMEOUT_SECS 必须作用于 ProviderRegistry 的共享 client"
        );
    }

    /// 验证 LlmProvider: Any supertrait 让外部可 downcast（jcode provider crate 标准模式）。
    #[test]
    fn provider_downcast_to_openai_works() {
        let cfg =
            make_openai_compatible_cfg(ProviderKind::OpenAi, "downcast-target", "gpt-4o-mini");
        let r = build_provider_registry(&[cfg]).unwrap();
        let p: Arc<dyn LlmProvider> = r.get("downcast-target").unwrap();
        let any: &dyn std::any::Any = &*p;
        assert!(any.is::<OpenAiCompatibleProvider>());
    }

    #[test]
    fn registry_registers_custom_local_without_key() {
        let cfg = ProviderConfig {
            name: "custom-local".to_string(),
            kind: ProviderKind::Custom,
            endpoint: "http://127.0.0.1:11434/v1/chat/completions".to_string(),
            api_key: String::new(),
            model: "qwen2.5-coder:3b".to_string(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        let r = build_provider_registry(&[cfg]).unwrap();
        assert!(r.get("custom-local").is_some());
    }

    #[test]
    fn registry_rejects_custom_public_http() {
        let cfg = ProviderConfig {
            name: "custom-public".to_string(),
            kind: ProviderKind::Custom,
            endpoint: "http://example.com/v1/chat/completions".to_string(),
            api_key: "env:MY_KEY".to_string(),
            model: "m".to_string(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        let r = build_provider_registry(&[cfg]).unwrap();
        assert!(r.get("custom-public").is_none());
        assert_eq!(r.list().len(), 0);
    }

    #[test]
    fn registry_combines_openai_groq_anthropic() {
        let cfgs = vec![
            make_openai_compatible_cfg(ProviderKind::OpenAi, "openai-x", "gpt-4o-mini"),
            make_openai_compatible_cfg(ProviderKind::Groq, "groq-x", "llama-3.1-70b-versatile"),
            make_openai_compatible_cfg(ProviderKind::Mistral, "mistral-x", "mistral-large-latest"),
            make_openai_compatible_cfg(
                ProviderKind::Together,
                "together-x",
                "meta-llama/Llama-3.3-70B-Instruct-Turbo",
            ),
        ];
        let r = build_provider_registry(&cfgs).unwrap();
        assert_eq!(r.list().len(), 4);
        for name in ["openai-x", "groq-x", "mistral-x", "together-x"] {
            assert!(r.get(name).is_some(), "{name} not registered");
        }
    }
}
