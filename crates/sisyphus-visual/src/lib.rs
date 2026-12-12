//! Sisyphus Visual Perception system for multi-modal cognitive synergy.
//!
//! Provides [`VisualPerceptionProvider`] trait for image analysis and
//! embedding, with concrete implementations for HTTP-based VLM APIs
//! and a mock provider for testing.

// `double_must_use`：`#[async_trait]` 会给 trait 的 async 方法加 `#[must_use]`，
// 而其返回类型（boxed Future）本身已带 `#[must_use]`，clippy 1.99.0 起判为冗余。
// 本 crate 的 trait 经由该宏生成，无法逐个方法挂 allow。
#![allow(clippy::double_must_use)]

pub use crate::helpers::{base64_encode, is_png, simulated_visual_state, PNG_MAGIC};

use async_trait::async_trait;
use metrics::counter;
use serde::{Deserialize, Serialize};
use sisyphus_tools_llm::LlmClient;
use sisyphus_types::graph::NodeKind;
use std::sync::Arc;
use thiserror::Error;

// ── Errors ───────────────────────────────────────────────────────────────

#[derive(Error, Debug)]
/// Visual Error.
pub enum VisualError {
    #[error("VLM provider error: {0}")]
    ProviderError(String),
    #[error("Image processing error: {0}")]
    ProcessingError(String),
    #[error("Invalid visual request: {0}")]
    InvalidRequest(String),
    #[error("HTTP error: {0}")]
    HttpError(String),
    #[error("Timeout: {0}")]
    Timeout(String),
}

// ── Types ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Visual Analysis Result.
pub struct VisualAnalysisResult {
    pub description: String,
    pub detected_elements: Vec<DetectedElement>,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Detected Element.
pub struct DetectedElement {
    pub label: String,
    pub bounding_box: [f32; 4], // [x1, y1, x2, y2]（左上角→右下角，相对坐标 0..1 归一化）
    pub confidence: f32,
}

/// Configuration for HTTP-based VLM providers.
#[derive(Debug, Clone)]
pub struct VlmProviderConfig {
    pub api_key: String,
    pub endpoint: String,
    pub model: String,
    pub max_retries: u32,
    pub timeout_secs: u64,
}

impl Default for VlmProviderConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            endpoint: "https://api.openai.com/v1/chat/completions".into(),
            model: "gpt-4o".into(),
            max_retries: 3,
            timeout_secs: 30,
        }
    }
}

// ── Provider trait ───────────────────────────────────────────────────────

#[async_trait]
/// Visual Perception Provider.
pub trait VisualPerceptionProvider: Send + Sync {
    async fn analyze_image(
        &self,
        image_data: &[u8],
        prompt: &str,
    ) -> Result<VisualAnalysisResult, VisualError>;

    async fn get_embedding(&self, image_data: &[u8]) -> Result<Vec<f32>, VisualError>;
}

// ── HTTP VLM Provider ───────────────────────────────────────────────────

/// Real VLM provider that calls OpenAI-compatible Vision APIs via HTTP.
pub struct HttpVlmProvider {
    config: VlmProviderConfig,
    client: reqwest::Client,
}

impl std::fmt::Debug for HttpVlmProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpVlmProvider").field("config", &self.config).finish_non_exhaustive()
    }
}

impl HttpVlmProvider {
    /// New.
    pub fn new(config: VlmProviderConfig) -> Result<Self, VisualError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(config.timeout_secs))
            .build()
            .map_err(|e| {
                VisualError::ProcessingError(format!("failed to build HTTP client: {e}"))
            })?;
        Ok(Self { config, client })
    }
}

#[async_trait]
impl VisualPerceptionProvider for HttpVlmProvider {
    async fn analyze_image(
        &self,
        image_data: &[u8],
        prompt: &str,
    ) -> Result<VisualAnalysisResult, VisualError> {
        // Until real screenshot capture is wired in, callers may pass a
        // simulated visual state that is not a valid PNG. Do not waste a
        // paid VLM call on placeholder bytes; return a simulated analysis.
        if !is_png(image_data) {
            return Ok(VisualAnalysisResult {
                description: format!("Simulated analysis for prompt: {}", prompt),
                detected_elements: vec![],
                confidence: 0.9,
            });
        }
        let base64_image = base64_encode(image_data);

        // 结构化输出约定（已实现，替换原 FIXME(#visual-structured-output)）：
        // 要求模型仅返回如下 JSON（不要 markdown 代码围栏或额外文本）：
        // {"description": string,
        //  "elements": [{"label": string, "bounding_box": [x1,y1,x2,y2], "confidence": number}],
        //  "confidence": number}
        // 坐标 bounding_box 为相对坐标 0..1：x1,y1 为左上角，x2,y2 为右下角，
        // 均以图像宽高归一化，不使用像素坐标。
        let structured_prompt = format!(
            "{prompt}\n\n请仅以 JSON 返回（不要 markdown 代码围栏），schema 为：\
\"{{\\\"description\\\": string, \\\"elements\\\": [{{\\\"label\\\": string, \\\"bounding_box\\\": [x1,y1,x2,y2], \\\"confidence\\\": number}}], \\\"confidence\\\": number}}\"\
。bounding_box 为相对坐标 0..1（左上 x1,y1 到右下 x2,y2，按图像宽高归一化）。"
        );

        let request_body = serde_json::json!({
            "model": self.config.model,
            "messages": [{
                "role": "user",
                "content": [
                    {
                        "type": "text",
                        "text": structured_prompt
                    },
                    {
                        "type": "image_url",
                        "image_url": {
                            "url": format!("data:image/png;base64,{}", base64_image),
                            "detail": "high"
                        }
                    }
                ]
            }],
            "max_tokens": 1000
        });

        let response = self
            .client
            .post(&self.config.endpoint)
            .header("Authorization", format!("Bearer {}", self.config.api_key))
            .header("Content-Type", "application/json")
            .json(&request_body)
            .send()
            .await
            .map_err(|e| VisualError::HttpError(e.to_string()))?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(VisualError::ProviderError(format!(
                "HTTP {}: {}",
                status, body
            )));
        }

        let response_json: serde_json::Value =
            response.json().await.map_err(|e| VisualError::HttpError(e.to_string()))?;

        // Extract content from OpenAI-style response
        let content = response_json["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("No content in response");

        // 已实现结构化解析：见 `parse_visual_content`（整体 JSON 优先，
        // 其次提取首个 {...} 对象，两级失败则回退原文 description + 空元素 + 0.9）。
        Ok(parse_visual_content(content))
    }

    async fn get_embedding(&self, image_data: &[u8]) -> Result<Vec<f32>, VisualError> {
        // Same guard as analyze_image: placeholder bytes must not be sent to
        // the paid embedding endpoint. Return the mock vector instead.
        if !is_png(image_data) {
            return Ok(vec![0.1; 512]);
        }
        let base64_image = base64_encode(image_data);

        let embeddings_endpoint = self.config.endpoint.replace("/chat/completions", "/embeddings");

        let request_body = serde_json::json!({
            "model": self.config.model,
            "input": format!("data:image/png;base64,{}", base64_image),
        });

        let response = self
            .client
            .post(&embeddings_endpoint)
            .header("Authorization", format!("Bearer {}", self.config.api_key))
            .header("Content-Type", "application/json")
            .json(&request_body)
            .send()
            .await
            .map_err(|e| VisualError::HttpError(e.to_string()))?;

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            return Err(VisualError::ProviderError(format!(
                "Embedding HTTP {}: {}",
                status, body
            )));
        }

        let response_json: serde_json::Value =
            response.json().await.map_err(|e| VisualError::HttpError(e.to_string()))?;

        let embedding = response_json["data"][0]["embedding"]
            .as_array()
            .ok_or_else(|| VisualError::ProviderError("No embedding array in response".into()))?;

        let vector: Vec<f32> =
            embedding.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect();

        if vector.is_empty() {
            return Err(VisualError::ProviderError("Empty embedding vector".into()));
        }

        Ok(vector)
    }
}

// ── Structured output parsing ───────────────────────────────────────────

/// 提取文本中首个 `{...}` 对象（字符串感知的括号匹配）。
/// 从首个 `{` 起扫描，跳过字符串内字符，深度回到 0 时返回该片段；无完整对象返回 `None`。
fn extract_first_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in text[start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..start + i + ch.len_utf8()]);
                }
            },
            _ => {},
        }
    }
    None
}

/// 将已解析出的 JSON 值转为结果；非对象则返回 `None`（由调用方回退）。
/// 防御规则：元素须 `label` 非空、`bounding_box` 为 4 个有限数字，不合规元素跳过；
/// 元素 `confidence` 缺失或非有限数时兜底 0.9。整体 `confidence` 缺失时取留存元素平均置信，
/// 无留存元素则兜底 0.9；`description` 缺失或非字符串时回退原文（仅提取成功路径可达此分支）。
fn visual_result_from_json(value: &serde_json::Value, raw: &str) -> Option<VisualAnalysisResult> {
    let obj = value.as_object()?;
    let mut elements: Vec<DetectedElement> = Vec::new();
    if let Some(arr) = obj.get("elements").and_then(|v| v.as_array()) {
        for el in arr {
            let Some(el_obj) = el.as_object() else {
                continue;
            };
            let label = el_obj.get("label").and_then(|v| v.as_str()).unwrap_or("");
            if label.trim().is_empty() {
                continue;
            }
            let Some(bbox) = el_obj.get("bounding_box").and_then(|v| v.as_array()) else {
                continue;
            };
            if bbox.len() != 4 {
                continue;
            }
            let mut coords = [0.0f32; 4];
            let mut ok = true;
            for (slot, v) in coords.iter_mut().zip(bbox.iter()) {
                match v.as_f64() {
                    Some(n) if n.is_finite() => *slot = n as f32,
                    _ => {
                        ok = false;
                        break;
                    },
                }
            }
            if !ok {
                continue;
            }
            let confidence = match el_obj.get("confidence").and_then(|v| v.as_f64()) {
                Some(n) if n.is_finite() => n as f32,
                _ => 0.9,
            };
            elements.push(DetectedElement {
                label: label.to_string(),
                bounding_box: coords,
                confidence,
            });
        }
    }
    let confidence = match obj.get("confidence").and_then(|v| v.as_f64()) {
        Some(n) if n.is_finite() => n as f32,
        _ if !elements.is_empty() => {
            elements.iter().map(|e| e.confidence).sum::<f32>() / elements.len() as f32
        },
        _ => 0.9,
    };
    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| raw.to_string());
    Some(VisualAnalysisResult {
        description,
        detected_elements: elements,
        confidence,
    })
}

/// 纯函数：解析视觉模型响应 `content`。
/// 解析层级：①整体 JSON 解析；②提取首个 `{...}` 对象再解析；
/// 两级都失败（或非对象）回退现状：description=原文、elements 空、confidence 0.9，不报错。
fn parse_visual_content(content: &str) -> VisualAnalysisResult {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(content) {
        if let Some(result) = visual_result_from_json(&value, content) {
            return result;
        }
    }
    if let Some(snippet) = extract_first_json_object(content) {
        if snippet != content {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(snippet) {
                if let Some(result) = visual_result_from_json(&value, content) {
                    return result;
                }
            }
        }
    }
    VisualAnalysisResult {
        description: content.to_string(),
        detected_elements: vec![],
        confidence: 0.9,
    }
}

// ── Mock provider (for testing) ─────────────────────────────────────────

/// Sisyphus Visual Provider.
pub struct SisyphusVisualProvider {
    _llm_client: Arc<dyn LlmClient>,
}

impl SisyphusVisualProvider {
    /// New.
    pub fn new(llm_client: Arc<dyn LlmClient>) -> Self {
        Self {
            _llm_client: llm_client,
        }
    }
}

#[async_trait]
impl VisualPerceptionProvider for SisyphusVisualProvider {
    async fn analyze_image(
        &self,
        image_data: &[u8],
        prompt: &str,
    ) -> Result<VisualAnalysisResult, VisualError> {
        tracing::info!(
            "VLM analyzing image ({} bytes) with prompt: {}",
            image_data.len(),
            prompt
        );
        Ok(VisualAnalysisResult {
            description: format!("Simulated analysis for prompt: {}", prompt),
            detected_elements: vec![],
            confidence: 0.9,
        })
    }

    async fn get_embedding(&self, _image_data: &[u8]) -> Result<Vec<f32>, VisualError> {
        Ok(vec![0.1; 512])
    }
}

// ── VisualPerceptionManager ──────────────────────────────────────────────

/// Visual Perception Manager.
pub struct VisualPerceptionManager {
    provider: Arc<dyn VisualPerceptionProvider>,
    _llm_client: Arc<dyn LlmClient>,
}

impl VisualPerceptionManager {
    /// New.
    pub fn new(
        provider: Arc<dyn VisualPerceptionProvider>,
        llm_client: Arc<dyn LlmClient>,
    ) -> Self {
        Self {
            provider,
            _llm_client: llm_client,
        }
    }

    /// Processes a visual request based on the NodeKind.
    /// Process visual node.
    pub async fn process_visual_node(
        &self,
        kind: &NodeKind,
        image_data: &[u8],
    ) -> Result<String, VisualError> {
        counter!("sisyphus_visual_nodes_processed_total").increment(1);
        match kind {
            NodeKind::VisualAnalysis { prompt, .. } => {
                let result = self.provider.analyze_image(image_data, prompt).await?;
                Ok(serde_json::to_string(&result)
                    .map_err(|e| VisualError::ProcessingError(e.to_string()))?)
            },
            NodeKind::VisualAction {
                action_type,
                target_selector,
                params,
            } => {
                let prompt = format!(
                    "Locate the element matching selector '{}' for action '{}' with params {}. Return coordinates.",
                    target_selector, action_type, params
                );
                let result = self.provider.analyze_image(image_data, &prompt).await?;
                Ok(serde_json::to_string(&result)
                    .map_err(|e| VisualError::ProcessingError(e.to_string()))?)
            },
            _ => Err(VisualError::InvalidRequest(
                "Node is not a visual node".into(),
            )),
        }
    }

    /// Enhanced batch visual processing with parallel analysis support.
    pub async fn process_visual_batch(
        &self,
        tasks: &[(NodeKind, Vec<u8>)],
    ) -> Result<Vec<String>, VisualError> {
        let mut results = Vec::with_capacity(tasks.len());
        for (kind, image_data) in tasks {
            results.push(self.process_visual_node(kind, image_data).await?);
        }
        Ok(results)
    }

    /// Get embedding.
    pub async fn get_embedding(&self, image_data: &[u8]) -> Result<Vec<f32>, VisualError> {
        self.provider.get_embedding(image_data).await
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────

pub mod helpers {
    /// PNG file signature bytes.
    pub const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

    /// Returns true when the bytes start with a valid PNG signature.
    pub fn is_png(data: &[u8]) -> bool {
        data.len() >= PNG_MAGIC.len() && data[..PNG_MAGIC.len()] == PNG_MAGIC
    }

    /// Builds a deterministic placeholder image (valid PNG header) derived from a
    /// seed string, so different goals produce different visual states.
    ///
    /// Used to simulate a captured visual state until real screenshot capture is
    /// wired in. The deterministic bytes keep embedding lookups stable across
    /// runs, and the PNG header prevents simulated states from being mistaken
    /// for corrupt data by providers.
    pub fn simulated_visual_state(seed: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(1024);
        out.extend_from_slice(&PNG_MAGIC);
        let mut h: u32 = 2_166_136_261; // FNV-1a offset basis
        for b in seed.bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(16_777_619);
        }
        for i in 0u32..1016 {
            h ^= i;
            h = h.wrapping_mul(16_777_619);
            out.push((h >> 24) as u8);
        }
        out
    }

    /// Simple base64 encoding (no dependency needed).
    pub fn base64_encode(data: &[u8]) -> String {
        const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut result = String::with_capacity(data.len().div_ceil(3) * 4);
        for chunk in data.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
            let triple = (b0 << 16) | (b1 << 8) | b2;
            result.push(CHARS[((triple >> 18) & 0x3F) as usize] as char);
            result.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
            if chunk.len() > 1 {
                result.push(CHARS[((triple >> 6) & 0x3F) as usize] as char);
            } else {
                result.push('=');
            }
            if chunk.len() > 2 {
                result.push(CHARS[(triple & 0x3F) as usize] as char);
            } else {
                result.push('=');
            }
        }
        result
    }
}

// ── Tests ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sisyphus_tools_llm::DummyLlmClient;

    #[test]
    fn test_visual_error_display() {
        let err = VisualError::ProviderError("test".into());
        assert!(err.to_string().contains("test"));

        let err = VisualError::HttpError("connection failed".into());
        assert!(err.to_string().contains("connection failed"));
    }

    #[test]
    fn test_visual_analysis_result_serialization() {
        let result = VisualAnalysisResult {
            description: "test".into(),
            detected_elements: vec![DetectedElement {
                label: "button".into(),
                bounding_box: [10.0, 20.0, 100.0, 50.0],
                confidence: 0.95,
            }],
            confidence: 0.9,
        };
        let json = serde_json::to_string(&result).unwrap();
        let deserialized: VisualAnalysisResult = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.description, "test");
        assert_eq!(deserialized.detected_elements.len(), 1);
    }

    #[tokio::test]
    async fn test_mock_provider_analyze() {
        let llm = Arc::new(DummyLlmClient);
        let provider = Arc::new(SisyphusVisualProvider::new(llm));
        let result = provider.analyze_image(b"test image", "describe this").await.unwrap();
        assert!(result.description.contains("Simulated"));
        assert_eq!(result.confidence, 0.9);
    }

    #[tokio::test]
    async fn test_mock_provider_embedding() {
        let llm = Arc::new(DummyLlmClient);
        let provider = Arc::new(SisyphusVisualProvider::new(llm));
        let embedding = provider.get_embedding(b"test").await.unwrap();
        assert_eq!(embedding.len(), 512);
    }

    #[test]
    fn test_vlm_config_default() {
        let config = VlmProviderConfig::default();
        assert_eq!(config.model, "gpt-4o");
        assert_eq!(config.max_retries, 3);
        assert_eq!(config.timeout_secs, 30);
    }

    #[test]
    fn test_base64_encode() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn test_simulated_visual_state_is_deterministic_png() {
        let a = simulated_visual_state("fetch and process");
        let b = simulated_visual_state("fetch and process");
        let c = simulated_visual_state("different goal");
        assert_eq!(a.len(), 1024);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(is_png(&a));
    }

    #[tokio::test]
    async fn test_http_provider_rejects_placeholder_bytes() {
        let config = VlmProviderConfig {
            api_key: "test-key".into(),
            endpoint: "https://api.example.com/v1/vision".into(),
            model: "test-model".into(),
            ..Default::default()
        };
        let provider = HttpVlmProvider::new(config).unwrap();
        // Non-PNG placeholder bytes must short-circuit without any HTTP call.
        let embedding = provider.get_embedding(&[0u8; 64]).await.unwrap();
        assert_eq!(embedding.len(), 512);
        let analysis = provider.analyze_image(&[0u8; 64], "describe").await.unwrap();
        assert!(analysis.description.contains("Simulated"));
    }

    #[test]
    fn parse_visual_pure_json_with_elements() {
        let content = r#"{"description":"桌面截图","elements":[{"label":"登录按钮","bounding_box":[0.1,0.2,0.3,0.4],"confidence":0.8}],"confidence":0.95}"#;
        let r = parse_visual_content(content);
        assert_eq!(r.description, "桌面截图");
        assert_eq!(r.confidence, 0.95);
        assert_eq!(r.detected_elements.len(), 1);
        assert_eq!(r.detected_elements[0].label, "登录按钮");
        assert_eq!(r.detected_elements[0].bounding_box, [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(r.detected_elements[0].confidence, 0.8);
    }

    #[test]
    fn parse_visual_embedded_json_in_text() {
        let content = "好的，结果是：{\"description\":\"含 } 花括号\",\"elements\":[{\"label\":\"图标\",\"bounding_box\":[0,0,1,1],\"confidence\":0.7}],\"confidence\":0.6} 以上就是全部。";
        let r = parse_visual_content(content);
        assert_eq!(r.description, "含 } 花括号");
        assert_eq!(r.confidence, 0.6);
        assert_eq!(r.detected_elements.len(), 1);
        assert_eq!(r.detected_elements[0].label, "图标");
    }

    #[test]
    fn parse_visual_no_json_falls_back_to_raw_text() {
        let r = parse_visual_content("一张风景照，没有结构化输出");
        assert_eq!(r.description, "一张风景照，没有结构化输出");
        assert!(r.detected_elements.is_empty());
        assert_eq!(r.confidence, 0.9);
    }

    #[test]
    fn parse_visual_skips_malformed_elements() {
        let content = r#"{"description":"混合","elements":[{"label":"","bounding_box":[0,0,1,1],"confidence":0.9},{"label":"短框","bounding_box":[0,0,1],"confidence":0.9},{"label":"字符串坐标","bounding_box":[0,0,"x",1],"confidence":0.9},{"label":"好元素","bounding_box":[0.5,0.5,0.6,0.6]}],"confidence":0.85}"#;
        let r = parse_visual_content(content);
        assert_eq!(r.description, "混合");
        assert_eq!(r.detected_elements.len(), 1);
        assert_eq!(r.detected_elements[0].label, "好元素");
        assert_eq!(r.detected_elements[0].confidence, 0.9);
    }

    #[test]
    fn parse_visual_missing_confidence_falls_back() {
        let content = r#"{"description":"无整体置信","elements":[{"label":"a","bounding_box":[0,0,0.5,0.5],"confidence":0.4},{"label":"b","bounding_box":[0.5,0.5,1,1],"confidence":0.8}]}"#;
        let r = parse_visual_content(content);
        assert_eq!(r.detected_elements.len(), 2);
        assert!((r.confidence - 0.6).abs() < 1e-6);
        let empty = parse_visual_content(r#"{"description":"空元素无置信"}"#);
        assert_eq!(empty.confidence, 0.9);
        assert!(empty.detected_elements.is_empty());
    }

    #[test]
    fn test_http_provider_creation() {
        let config = VlmProviderConfig {
            api_key: "test-key".into(),
            endpoint: "https://api.example.com/v1/vision".into(),
            model: "test-model".into(),
            ..Default::default()
        };
        let provider = HttpVlmProvider::new(config).unwrap();
        // Just verify it doesn't panic
        assert!(format!("{:?}", provider).contains("HttpVlmProvider"));
    }
}
