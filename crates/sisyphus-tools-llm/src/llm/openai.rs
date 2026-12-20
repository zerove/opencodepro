//! A production-ready OpenAI-compatible LLM client.
//!
//! 两个客户端都通过 [`SharedHttpClient`] 发起请求：超时上限、连接池、TLS 与统计
//! 统一受 `SISYPHUS_HTTP_*` 控制；`new_with_http` 允许上层注入已有共享实例
//! （与默认端点 / provider 共用连接池与关闭生命周期）。

use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

use crate::http_client::{RequestGuard, SharedHttpClient, SharedHttpClientConfig};
use crate::metis::LlmClient;

/// 旧版 `OpenAiLlmClient` 的默认单次请求超时；实际值再与共享 client 的传输上限取小。
const OPENAI_LLM_TIMEOUT: Duration = Duration::from_secs(60);
/// `OpenAiEmbeddingClient` 的默认单次请求超时；实际值再与共享 client 的传输上限取小。
const OPENAI_EMBEDDING_TIMEOUT: Duration = Duration::from_secs(30);

fn env_shared_http() -> Result<Arc<SharedHttpClient>, sisyphus_types::TypesError> {
    SharedHttpClient::new(SharedHttpClientConfig::from_env()).map(Arc::new).map_err(|e| {
        sisyphus_types::TypesError::InternalError(format!(
            "Failed to build shared HTTP client: {e}"
        ))
    })
}

fn capped_timeout(default_timeout: Duration, http: &SharedHttpClient) -> Duration {
    default_timeout.min(http.config().request_timeout)
}

/// A production-ready LLM client compatible with OpenAI-style APIs (e.g., vLLM, Ollama).
pub struct OpenAiLlmClient {
    pub api_key: String,
    pub endpoint: String,
    pub model: String,
    http: Arc<SharedHttpClient>,
}

impl OpenAiLlmClient {
    /// New.
    pub fn new(
        api_key: String,
        endpoint: String,
        model: String,
    ) -> Result<Self, sisyphus_types::TypesError> {
        Ok(Self::new_with_http(
            api_key,
            endpoint,
            model,
            env_shared_http()?,
        ))
    }

    /// 使用调用方提供的共享 HTTP 客户端（连接池 / 统计 / shutdown 与其他 LLM 流量共用）。
    pub fn new_with_http(
        api_key: String,
        endpoint: String,
        model: String,
        http: Arc<SharedHttpClient>,
    ) -> Self {
        Self {
            api_key,
            endpoint,
            model,
            http,
        }
    }
}

#[async_trait]
impl LlmClient for OpenAiLlmClient {
    async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
        self.chat("", prompt, false).await
    }

    async fn chat(
        &self,
        system: &str,
        user: &str,
        json_mode: bool,
    ) -> Result<String, sisyphus_types::TypesError> {
        let messages = vec![
            json!({ "role": "system", "content": system }),
            json!({ "role": "user", "content": user }),
        ];

        let mut body = json!({
            "model": self.model,
            "messages": messages,
            "temperature": 0.1,
        });

        if json_mode {
            body["response_format"] = json!({ "type": "json_object" });
        }

        let request_timeout = capped_timeout(OPENAI_LLM_TIMEOUT, &self.http);
        if !self.http.on_request_start() {
            return Err(sisyphus_types::TypesError::InternalError(format!(
                "shared HTTP client is closed; refusing LLM request for {}",
                self.model
            )));
        }
        let mut req_guard = RequestGuard::new(Arc::clone(&self.http));

        let res = match tokio::time::timeout(
            request_timeout,
            self.http
                .http()
                .post(&self.endpoint)
                .timeout(request_timeout)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .json(&body)
                .send(),
        )
        .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                req_guard.mark_errored();
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "HTTP request failed: {e}"
                )));
            },
            Err(_) => {
                req_guard.mark_errored();
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "HTTP request timed out after {}s for {}",
                    request_timeout.as_secs(),
                    self.model
                )));
            },
        };

        let status = res.status();
        let response_json: Value = match res.json().await {
            Ok(v) => v,
            Err(e) => {
                req_guard.mark_errored();
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "Failed to parse response JSON: {e}"
                )));
            },
        };

        if !status.is_success() {
            req_guard.mark_errored();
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

        match response_json["choices"][0]["message"]["content"]
            .as_str()
            .map(std::string::ToString::to_string)
        {
            Some(content) => {
                drop(req_guard);
                Ok(content)
            },
            None => {
                req_guard.mark_errored();
                Err(sisyphus_types::TypesError::InternalError(
                    "LLM response missing content field".into(),
                ))
            },
        }
    }

    fn get_params_for(&self, _agent_id: &str) -> (String, String, String) {
        (
            self.api_key.clone(),
            self.endpoint.clone(),
            self.model.clone(),
        )
    }

    fn breaker(&self) -> crate::circuit_breaker::CircuitBreaker {
        crate::circuit_breaker::CircuitBreaker::default()
    }
}

/// Open Ai Embedding Client.
pub struct OpenAiEmbeddingClient {
    pub api_key: String,
    pub endpoint: String,
    pub model: String,
    http: Arc<SharedHttpClient>,
}

impl OpenAiEmbeddingClient {
    /// New.
    pub fn new(
        api_key: String,
        endpoint: String,
        model: String,
    ) -> Result<Self, sisyphus_types::TypesError> {
        Ok(Self::new_with_http(
            api_key,
            endpoint,
            model,
            env_shared_http()?,
        ))
    }

    /// 使用调用方提供的共享 HTTP 客户端（默认端点在桥接中与 LLM 流量共用同一连接池）。
    pub fn new_with_http(
        api_key: String,
        endpoint: String,
        model: String,
        http: Arc<SharedHttpClient>,
    ) -> Self {
        Self {
            api_key,
            endpoint,
            model,
            http,
        }
    }
}

#[async_trait]
impl crate::llm::EmbeddingClient for OpenAiEmbeddingClient {
    async fn embed(&self, text: &str) -> Result<Vec<f32>, sisyphus_types::TypesError> {
        let body = json!({
            "input": text,
            "model": self.model,
        });

        let request_timeout = capped_timeout(OPENAI_EMBEDDING_TIMEOUT, &self.http);
        if !self.http.on_request_start() {
            return Err(sisyphus_types::TypesError::InternalError(
                "shared HTTP client is closed; refusing embedding request".into(),
            ));
        }
        let mut req_guard = RequestGuard::new(Arc::clone(&self.http));

        let res = match tokio::time::timeout(
            request_timeout,
            self.http
                .http()
                .post(format!(
                    "{}/embeddings",
                    self.endpoint.trim_end_matches('/')
                ))
                .timeout(request_timeout)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .json(&body)
                .send(),
        )
        .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                req_guard.mark_errored();
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "HTTP request failed: {e}"
                )));
            },
            Err(_) => {
                req_guard.mark_errored();
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "HTTP request timed out after {}s for embedding model {}",
                    request_timeout.as_secs(),
                    self.model
                )));
            },
        };

        let status = res.status();
        let response_json: Value = match res.json().await {
            Ok(v) => v,
            Err(e) => {
                req_guard.mark_errored();
                return Err(sisyphus_types::TypesError::InternalError(format!(
                    "Failed to parse response JSON: {e}"
                )));
            },
        };

        if !status.is_success() {
            req_guard.mark_errored();
            let error_msg = response_json["error"]["message"].as_str().unwrap_or("unknown error");
            return Err(sisyphus_types::TypesError::InternalError(format!(
                "Embedding API error ({}): {}",
                status.as_u16(),
                error_msg
            )));
        }

        let Some(embedding_values) = response_json["data"][0]["embedding"].as_array() else {
            req_guard.mark_errored();
            return Err(sisyphus_types::TypesError::InternalError(
                "Embedding response missing data[0].embedding array".into(),
            ));
        };
        let embedding =
            embedding_values.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect();
        drop(req_guard);
        Ok(embedding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::EmbeddingClient;

    fn mock_server_once(status: &'static str, body: &'static str) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
        let addr = listener.local_addr().expect("读取本地地址");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let resp = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                // 写完后短暂持有 socket，避免 FIN 与客户端读 body 竞争。
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        format!("http://{addr}/v1")
    }

    fn test_shared() -> Arc<SharedHttpClient> {
        Arc::new(SharedHttpClient::new(SharedHttpClientConfig::default()).expect("构造共享 client"))
    }

    #[test]
    fn per_call_timeout_is_capped_by_shared_ceiling() {
        let shared = Arc::new(
            SharedHttpClient::new(SharedHttpClientConfig {
                request_timeout: Duration::from_secs(2),
                ..Default::default()
            })
            .expect("构造共享 client"),
        );
        assert_eq!(
            capped_timeout(OPENAI_LLM_TIMEOUT, &shared),
            Duration::from_secs(2)
        );
        assert_eq!(
            capped_timeout(OPENAI_EMBEDDING_TIMEOUT, &shared),
            Duration::from_secs(2)
        );

        let wide_open = test_shared();
        assert_eq!(
            capped_timeout(OPENAI_LLM_TIMEOUT, &wide_open),
            Duration::from_secs(60)
        );
        assert_eq!(
            capped_timeout(OPENAI_EMBEDDING_TIMEOUT, &wide_open),
            Duration::from_secs(30)
        );
    }

    #[tokio::test]
    async fn embedding_request_counts_on_shared_http_client() {
        let endpoint = mock_server_once("200 OK", r#"{"data":[{"embedding":[0.25,0.5]}]}"#);
        let shared = test_shared();
        let client = OpenAiEmbeddingClient::new_with_http(
            "key".into(),
            endpoint,
            "text-embedding-3-small".into(),
            shared.clone(),
        );

        let embedding = client.embed("hello").await.expect("embedding 应成功");
        assert_eq!(embedding, vec![0.25_f32, 0.5_f32]);

        let stats = shared.stats();
        assert_eq!(stats.requests_total, 1);
        assert_eq!(stats.errors_total, 0);
        assert_eq!(stats.in_flight, 0);
    }

    #[tokio::test]
    async fn embedding_error_counts_on_shared_http_client() {
        let endpoint = mock_server_once("401 Unauthorized", r#"{"error":{"message":"bad key"}}"#);
        let shared = test_shared();
        let client = OpenAiEmbeddingClient::new_with_http(
            "bad".into(),
            endpoint,
            "text-embedding-3-small".into(),
            shared.clone(),
        );

        let err = client.embed("hello").await.expect_err("401 应失败");
        assert!(
            err.to_string().contains("Embedding API error (401)"),
            "err={err}"
        );

        let stats = shared.stats();
        assert_eq!(stats.requests_total, 1);
        assert_eq!(stats.errors_total, 1, "错误响应应计入共享统计");
        assert_eq!(stats.in_flight, 0, "错误路径必须回收 in-flight");
    }

    #[tokio::test]
    async fn closed_shared_client_rejects_embedding_fast() {
        let shared = test_shared();
        shared.shutdown(Duration::from_millis(50)).await.expect("shutdown");
        let client = OpenAiEmbeddingClient::new_with_http(
            "key".into(),
            "http://127.0.0.1:1/v1".into(),
            "m".into(),
            shared.clone(),
        );

        let err = client.embed("hello").await.expect_err("关闭后应快速失败");
        assert!(err.to_string().contains("closed"), "err={err}");
        assert_eq!(shared.stats().requests_total, 0, "关闭后不得发起请求");
    }

    #[tokio::test]
    async fn legacy_llm_chat_counts_on_shared_http_client() {
        let endpoint =
            mock_server_once("200 OK", r#"{"choices":[{"message":{"content":"pong"}}]}"#);
        let shared = test_shared();
        let client = OpenAiLlmClient::new_with_http(
            "key".into(),
            endpoint,
            "gpt-4o-mini".into(),
            shared.clone(),
        );

        let out = client.chat("", "ping", false).await.expect("chat 应成功");
        assert_eq!(out, "pong");
        let stats = shared.stats();
        assert_eq!(stats.requests_total, 1);
        assert_eq!(stats.errors_total, 0);
        assert_eq!(stats.in_flight, 0);
    }

    #[tokio::test]
    async fn embedding_and_default_llm_share_dynamic_client_http_stats() {
        use crate::llm::DynamicLlmClient;
        use crate::metis::LlmClient;
        use sisyphus_types::Config;
        use std::sync::RwLock;

        let chat_base = mock_server_once("200 OK", r#"{"choices":[{"message":{"content":"ok"}}]}"#);
        let embedding_base = mock_server_once("200 OK", r#"{"data":[{"embedding":[1.0]}]}"#);
        let mut cfg = Config::default();
        cfg.llm.endpoint = format!("{chat_base}/chat/completions");
        cfg.llm.api_key = "key".into();
        cfg.llm.model = "m".into();
        let dynamic = DynamicLlmClient::new(Arc::new(RwLock::new(cfg)));
        let shared = dynamic.shared_http().expect("DynamicLlmClient 应暴露共享 client");
        let embed = OpenAiEmbeddingClient::new_with_http(
            "key".into(),
            embedding_base,
            "embedding-model".into(),
            shared,
        );

        assert_eq!(
            dynamic.chat("", "hi", false).await.expect("chat 应成功"),
            "ok"
        );
        assert_eq!(
            embed.embed("hello").await.expect("embed 应成功"),
            vec![1.0_f32]
        );

        let stats = dynamic.http_stats().expect("统计来自共享 client");
        assert_eq!(
            stats.requests_total, 2,
            "默认端点与 embedding 必须计入同一共享 HTTP 客户端"
        );
        assert_eq!(stats.errors_total, 0);
        assert_eq!(stats.in_flight, 0);
    }
}
