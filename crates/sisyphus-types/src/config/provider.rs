use serde::{Deserialize, Serialize};

/// Supported LLM provider kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderKind {
    /// OpenAI-compatible API.
    #[serde(rename = "openai")]
    OpenAi,
    /// Google Generative AI (Gemini).
    #[serde(rename = "google")]
    Google,
    /// Anthropic Claude.
    #[serde(rename = "anthropic")]
    Anthropic,
    /// Groq (OpenAI-compatible, ultra-low latency).
    #[serde(rename = "groq")]
    Groq,
    /// Cohere (custom API).
    #[serde(rename = "cohere")]
    Cohere,
    /// Mistral AI (OpenAI-compatible).
    #[serde(rename = "mistral")]
    Mistral,
    /// Together AI (OpenAI-compatible, open models).
    #[serde(rename = "together")]
    Together,
    /// OpenRouter (OpenAI-compatible, multi-model aggregator).
    /// 透传 OpenAI 协议；自动注入 OpenRouter 推荐的
    /// `HTTP-Referer` 与 `X-Title` headers。
    #[serde(rename = "openrouter")]
    OpenRouter,
    /// 自定义 OpenAI 兼容端点（自建网关、聚合站、私有部署等）。
    /// 与 `openai` 的区别只有语义：`openai` 表示官方端点，
    /// `custom` 表示 endpoint 由用户自备，后端共用同一客户端。
    #[serde(rename = "custom", alias = "compat")]
    Custom,
}

/// Configuration for a single LLM provider instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// Human-readable name (e.g. "google-gemini-2", "anthropic-claude-sonnet")
    pub name: String,
    /// Provider kind
    pub kind: ProviderKind,
    /// API endpoint URL
    pub endpoint: String,
    /// API key (prefixed with `env:` to read from environment)
    pub api_key: String,
    /// Model name to use
    pub model: String,
    /// Optional base URL for provider-specific endpoints
    #[serde(default)]
    pub base_url: Option<String>,
    /// Priority in fallback chain (lower = tried first)
    #[serde(default = "default_provider_priority")]
    pub priority: u32,
    /// Whether this provider is active
    #[serde(default = "default_provider_enabled")]
    pub enabled: bool,
    /// Max tokens for responses
    #[serde(default)]
    pub max_tokens: Option<u32>,
    /// Temperature for generation
    #[serde(default)]
    pub temperature: Option<f64>,
    /// 额外请求头（键为 header 名，值为明文值或 `env:VAR` 引用）。
    /// 典型用途：自定义网关的 `x-api-key`、区域路由头、追踪头。
    #[serde(default)]
    pub headers: std::collections::HashMap<String, String>,
}

fn default_provider_priority() -> u32 {
    10
}
fn default_provider_enabled() -> bool {
    true
}

impl ProviderKind {
    /// Canonical lowercase name of the provider (e.g. `"openai"`, `"anthropic"`).
    ///
    /// Stable for serialization; **do not** use the variant name (which may be
    /// `OpenAI` in Rust but `"openai"` on the wire).
    pub fn as_str(&self) -> &'static str {
        match self {
            ProviderKind::OpenAi => "openai",
            ProviderKind::Google => "google",
            ProviderKind::Anthropic => "anthropic",
            ProviderKind::Groq => "groq",
            ProviderKind::Cohere => "cohere",
            ProviderKind::Mistral => "mistral",
            ProviderKind::Together => "together",
            ProviderKind::OpenRouter => "openrouter",
            ProviderKind::Custom => "custom",
        }
    }

    /// 默认 API endpoint（OpenAI 兼容时直接复用 `OpenAiCompatibleProvider`）。
    pub fn default_endpoint(&self) -> Option<&'static str> {
        match self {
            ProviderKind::OpenAi => Some("https://api.openai.com/v1/chat/completions"),
            ProviderKind::Google => None,    // 自定义协议
            ProviderKind::Anthropic => None, // 自定义协议
            ProviderKind::Groq => Some("https://api.groq.com/openai/v1/chat/completions"),
            ProviderKind::Cohere => None, // 自定义协议
            ProviderKind::Mistral => Some("https://api.mistral.ai/v1/chat/completions"),
            ProviderKind::Together => Some("https://api.together.xyz/v1/chat/completions"),
            ProviderKind::OpenRouter => Some("https://openrouter.ai/api/v1/chat/completions"),
            ProviderKind::Custom => None, // 用户自备端点，无通用默认
        }
    }

    /// 推荐默认模型。OpenAI 兼容 provider 共享 `OpenAiCompatibleProvider` 客户端。
    pub fn default_model(&self) -> &'static str {
        match self {
            ProviderKind::OpenAi => "gpt-4o-mini",
            ProviderKind::Google => "gemini-1.5-flash",
            ProviderKind::Anthropic => "claude-3-5-sonnet-20241022",
            ProviderKind::Groq => "llama-3.1-70b-versatile",
            ProviderKind::Cohere => "command-r-plus",
            ProviderKind::Mistral => "mistral-large-latest",
            ProviderKind::Together => "meta-llama/Llama-3.3-70B-Instruct-Turbo",
            ProviderKind::OpenRouter => "anthropic/claude-3.5-sonnet",
            ProviderKind::Custom => "",
        }
    }

    /// 是否可真正发送大模型请求。
    ///
    /// 与「能否构造」不同：Cohere 尚未实现请求路径，注册表构造会
    /// 明确报错，故返回 `false`；配置面据此拒绝把它当可用端点展示。
    pub fn is_implemented(&self) -> bool {
        !matches!(self, ProviderKind::Cohere)
    }

    /// 是否可直接复用 `OpenAiCompatibleProvider`（无需新建 provider 文件）。
    pub fn is_openai_compatible(&self) -> bool {
        matches!(
            self,
            ProviderKind::OpenAi
                | ProviderKind::Groq
                | ProviderKind::Mistral
                | ProviderKind::Together
                | ProviderKind::OpenRouter
                | ProviderKind::Custom
        )
    }
}

impl std::str::FromStr for ProviderKind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "openai" | "open-ai" => Ok(ProviderKind::OpenAi),
            "google" | "gemini" => Ok(ProviderKind::Google),
            "anthropic" | "claude" => Ok(ProviderKind::Anthropic),
            "groq" => Ok(ProviderKind::Groq),
            "cohere" => Ok(ProviderKind::Cohere),
            "mistral" => Ok(ProviderKind::Mistral),
            "together" | "together-ai" => Ok(ProviderKind::Together),
            "openrouter" | "open-router" => Ok(ProviderKind::OpenRouter),
            "custom" | "compat" => Ok(ProviderKind::Custom),
            _ => Err(format!("unknown provider: {s}")),
        }
    }
}

impl std::fmt::Display for ProviderKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl ProviderConfig {
    /// Resolve the API key: if prefixed with `env:`, read from environment.
    pub fn resolve_api_key(&self) -> String {
        if let Some(env_var) = self.api_key.strip_prefix("env:") {
            std::env::var(env_var).unwrap_or_else(|_| String::new())
        } else {
            self.api_key.clone()
        }
    }

    /// `env:` 引用后的变量名是否合法（大写字母、数字、下划线）。
    ///非法名视为配置错误而非静默空密钥。
    pub fn api_key_env_var(&self) -> Option<&str> {
        self.api_key.strip_prefix("env:")
    }

    /// 是否需要密钥：自定义端点指向本地回环时可免密钥
    /// （本地模型服务通常不校验），其余情况需要。
    pub fn requires_api_key(&self) -> bool {
        if !self.api_key.trim().is_empty() {
            return true;
        }
        !endpoint_is_local(&self.endpoint)
    }

    /// 解析某个请求头值：若以 `env:` 开头则从环境变量读取（复用主密钥的引用语义），
    /// 否则原样返回。这样密钥类头不必明文落盘。
    pub fn resolve_header_value(&self, value: &str) -> String {
        if let Some(env_var) = value.strip_prefix("env:") {
            std::env::var(env_var).unwrap_or_default()
        } else {
            value.to_string()
        }
    }

    /// 校验端点与密钥引用，返回可执行的错误说明。
    ///
    /// 规则（借鉴 Jcode 的基址规范化）：
    /// - endpoint 必须是 http/https 且带主机名；
    /// - 公网主机禁用明文 http（密钥会裸奔），本地/私有网段允许；
    /// - `env:` 引用的变量名必须合法。
    pub fn validate(&self) -> Result<(), String> {
        validate_endpoint(&self.endpoint)?;
        if let Some(var) = self.api_key_env_var() {
            if !is_safe_env_key_name(var) {
                return Err(format!(
                    "api_key 引用的环境变量名非法：'{var}'（仅允许大写字母、数字与下划线）"
                ));
            }
        }
        for (key, value) in &self.headers {
            if key.trim().is_empty() {
                return Err("headers 的键不能为空".to_string());
            }
            if let Some(var) = value.strip_prefix("env:") {
                if !is_safe_env_key_name(var) {
                    return Err(format!(
                        "请求头 '{key}' 引用的环境变量名非法：'{var}'（仅允许大写字母、数字与下划线）"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// 环境变量名是否安全：非空且仅大写字母、数字、下划线。
pub fn is_safe_env_key_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// endpoint 是否指向本地回环或私有网段主机。
pub fn endpoint_is_local(endpoint: &str) -> bool {
    endpoint_host(endpoint).is_some_and(|h| is_local_host(&h))
}

fn endpoint_host(endpoint: &str) -> Option<String> {
    let rest = endpoint.split("://").nth(1)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let hostport = authority.rsplit('@').next()?;
    let host = if let Some(v6) = hostport.strip_prefix('[') {
        v6.split(']').next()?
    } else {
        hostport.split(':').next()?
    };
    let host = host.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn is_local_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    if lower == "localhost" || lower.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                let raw = u32::from(v4);
                let is_carrier_grade_nat = (raw & 0xffc0_0000) == 0x6440_0000;
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || is_carrier_grade_nat
            },
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unique_local()
                    || v6.is_unicast_link_local()
                    || v6.is_unspecified()
            },
        };
    }
    false
}

/// 规范化并校验端点：仅允许 http/https；公网主机禁用明文 http。
pub fn validate_endpoint(endpoint: &str) -> Result<(), String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return Err("endpoint 为空".to_string());
    }
    let (scheme, _rest) =
        trimmed.split_once("://").ok_or_else(|| format!("endpoint 缺少 scheme：'{endpoint}'"))?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(format!(
            "endpoint scheme 不支持：'{scheme}'（仅 http/https）"
        ));
    }
    let host =
        endpoint_host(trimmed).ok_or_else(|| format!("endpoint 缺少主机名：'{endpoint}'"))?;
    if scheme == "http" && !is_local_host(&host) {
        return Err(format!(
            "公网端点禁用明文 http（密钥会以明文发送）：'{endpoint}'；请改用 https，或本地服务"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env_guard::lock_test_env;

    #[test]
    fn kind_round_trip_through_str() {
        for k in [
            ProviderKind::OpenAi,
            ProviderKind::Google,
            ProviderKind::Anthropic,
            ProviderKind::Groq,
            ProviderKind::Cohere,
            ProviderKind::Mistral,
            ProviderKind::Together,
            ProviderKind::OpenRouter,
            ProviderKind::Custom,
        ] {
            let s = k.as_str();
            let parsed: ProviderKind = s.parse().expect("parse");
            assert_eq!(parsed, k);
        }
    }

    #[test]
    fn kind_aliases_resolve() {
        assert_eq!(
            "open-ai".parse::<ProviderKind>().unwrap(),
            ProviderKind::OpenAi
        );
        assert_eq!(
            "claude".parse::<ProviderKind>().unwrap(),
            ProviderKind::Anthropic
        );
        assert_eq!(
            "gemini".parse::<ProviderKind>().unwrap(),
            ProviderKind::Google
        );
        assert_eq!(
            "together-ai".parse::<ProviderKind>().unwrap(),
            ProviderKind::Together
        );
        assert_eq!(
            "openrouter".parse::<ProviderKind>().unwrap(),
            ProviderKind::OpenRouter
        );
        assert_eq!(
            "open-router".parse::<ProviderKind>().unwrap(),
            ProviderKind::OpenRouter
        );
        assert_eq!(
            "custom".parse::<ProviderKind>().unwrap(),
            ProviderKind::Custom
        );
        assert_eq!(
            "compat".parse::<ProviderKind>().unwrap(),
            ProviderKind::Custom
        );
        assert!("unknown-provider".parse::<ProviderKind>().is_err());
    }

    #[test]
    fn openai_compatible_classification() {
        assert!(ProviderKind::OpenAi.is_openai_compatible());
        assert!(ProviderKind::Groq.is_openai_compatible());
        assert!(ProviderKind::Mistral.is_openai_compatible());
        assert!(ProviderKind::Together.is_openai_compatible());
        assert!(ProviderKind::OpenRouter.is_openai_compatible());
        assert!(ProviderKind::Custom.is_openai_compatible());
        assert!(!ProviderKind::Google.is_openai_compatible());
        assert!(!ProviderKind::Anthropic.is_openai_compatible());
        assert!(!ProviderKind::Cohere.is_openai_compatible());
    }

    #[test]
    fn default_endpoints_only_for_openai_compatible() {
        assert!(ProviderKind::OpenAi.default_endpoint().is_some());
        assert!(ProviderKind::Groq.default_endpoint().is_some());
        assert!(ProviderKind::Mistral.default_endpoint().is_some());
        assert!(ProviderKind::Together.default_endpoint().is_some());
        assert!(ProviderKind::OpenRouter.default_endpoint().is_some());
        assert!(ProviderKind::Google.default_endpoint().is_none());
        assert!(ProviderKind::Anthropic.default_endpoint().is_none());
        assert!(ProviderKind::Cohere.default_endpoint().is_none());
        assert!(ProviderKind::Custom.default_endpoint().is_none());
    }

    #[test]
    fn custom_kind_implemented_and_no_default_model() {
        assert!(ProviderKind::Custom.is_implemented());
        assert!(ProviderKind::Custom.default_model().is_empty());
        assert!(!ProviderKind::Cohere.is_implemented());
    }

    #[test]
    fn default_model_always_defined() {
        for k in [
            ProviderKind::OpenAi,
            ProviderKind::Google,
            ProviderKind::Anthropic,
            ProviderKind::Groq,
            ProviderKind::Cohere,
            ProviderKind::Mistral,
            ProviderKind::Together,
        ] {
            assert!(!k.default_model().is_empty());
        }
    }

    #[test]
    fn validate_rejects_public_http_and_accepts_local() {
        let mut cfg = ProviderConfig {
            name: "t".into(),
            kind: ProviderKind::Custom,
            endpoint: "http://example.com/v1/chat/completions".into(),
            api_key: "env:MY_KEY".into(),
            model: "m".into(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        assert!(cfg.validate().is_err());
        cfg.endpoint = "http://127.0.0.1:11434/v1/chat/completions".into();
        assert!(cfg.validate().is_ok());
        cfg.endpoint = "https://example.com/v1/chat/completions".into();
        assert!(cfg.validate().is_ok());
        cfg.api_key = "env:bad-key".into();
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn requires_api_key_local_custom_without_key() {
        let cfg = ProviderConfig {
            name: "local".into(),
            kind: ProviderKind::Custom,
            endpoint: "http://localhost:8000/v1/chat/completions".into(),
            api_key: String::new(),
            model: "m".into(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        assert!(!cfg.requires_api_key());
        assert!(endpoint_is_local(&cfg.endpoint));
        assert!(!endpoint_is_local("https://api.example.com/v1"));
        assert!(validate_endpoint("ftp://example.com/v1").is_err());
    }

    #[test]
    fn resolve_header_value_env_and_literal() {
        let _env_lock = lock_test_env();
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名为测试专用名。
        let _guard =
            unsafe { crate::env_guard::EnvVarGuard::set("SISYPHUS_TEST_HEADER_KEY", "hdr-secret") };
        let cfg = ProviderConfig {
            name: "t".into(),
            kind: ProviderKind::Custom,
            endpoint: "https://example.com/v1".into(),
            api_key: String::new(),
            model: "m".into(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        assert_eq!(
            cfg.resolve_header_value("env:SISYPHUS_TEST_HEADER_KEY"),
            "hdr-secret"
        );
        assert_eq!(cfg.resolve_header_value("plain"), "plain");
        assert_eq!(
            cfg.resolve_header_value("env:SISYPHUS_TEST_UNSET_VAR_XYZ"),
            ""
        );
    }

    #[test]
    fn validate_rejects_bad_header_env_ref() {
        let mut cfg = ProviderConfig {
            name: "t".into(),
            kind: ProviderKind::Custom,
            endpoint: "https://example.com/v1".into(),
            api_key: String::new(),
            model: "m".into(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: [("x-api-key".to_string(), "env:bad-key".to_string())].into_iter().collect(),
        };
        assert!(cfg.validate().is_err());
        cfg.headers.insert("x-api-key".to_string(), "env:GOOD_KEY1".to_string());
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn resolve_api_key_direct() {
        let cfg = ProviderConfig {
            name: "test".into(),
            kind: ProviderKind::OpenAi,
            endpoint: "https://api.openai.com/v1/chat/completions".into(),
            api_key: "sk-12345".into(),
            model: "gpt-4o-mini".into(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        assert_eq!(cfg.resolve_api_key(), "sk-12345");
    }

    #[test]
    fn resolve_api_key_from_env() {
        let _env_lock = lock_test_env();
        // 用守卫而非裸 set_var：断言失败时变量会被自动恢复，
        // 不会永久残留给同二进制的其他测试。
        // SAFETY: lock_test_env() 已串行化同二进制的环境变量测试；变量名带 SISYPHUS_TEST_ 前缀。
        let _guard =
            unsafe { crate::env_guard::EnvVarGuard::set("SISYPHUS_TEST_KEY", "from-env-12345") };
        let cfg = ProviderConfig {
            name: "test".into(),
            kind: ProviderKind::Groq,
            endpoint: "https://api.groq.com/openai/v1/chat/completions".into(),
            api_key: "env:SISYPHUS_TEST_KEY".into(),
            model: "llama-3.1-70b-versatile".into(),
            base_url: None,
            priority: 10,
            enabled: true,
            max_tokens: None,
            temperature: None,
            headers: std::collections::HashMap::new(),
        };
        assert_eq!(cfg.resolve_api_key(), "from-env-12345");
    }
}
