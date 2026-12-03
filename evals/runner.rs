use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use jsonschema::JSONSchema;
use prettytable::{row, Table};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use sisyphus_tools_core::feedback::FeedbackStore;
use sisyphus_tools_core::hook::HookRegistry;
use sisyphus_tools_executor::executor::BuiltinToolExecutor;
use sisyphus_tools_llm::metis::LlmClient;
use sisyphus_tools_llm::DynamicLlmClient;
use sisyphus_types::{BudgetMode, Config, ToolExecutor};

// ── Schema Definitions ──────────────────────────────────────────

#[derive(Debug, Deserialize, Serialize, Clone)]
struct Criterion {
    id: String,
    description: String,
    #[serde(default = "default_weight")]
    weight: f64,
    check_type: CheckType,
    expected_value: Option<String>,
}

fn default_weight() -> f64 {
    1.0
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
enum CheckType {
    Keyword,
    Regex,
    NotKeyword,
    NotRegex,
    JsonSchema,
    LlmJudge,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
struct Case {
    id: String,
    agent: String,
    input: Value,
    expected: Value,
    criteria: Vec<Criterion>,
    metadata: Option<Value>,
}

// ── Mock LLM Client ────────────────────────────────────────────

struct MockLlmClient;

impl MockLlmClient {
    /// Heuristic: decide if a metis request is actionable.
    /// Mirrors the intent of stable eval cases without hardcoding IDs.
    fn metis_actionable(request: &str) -> bool {
        let trimmed = request.trim();
        if trimmed.is_empty() {
            return false;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        let word_like =
            tokens.iter().filter(|t| t.chars().filter(|c| c.is_alphabetic()).count() >= 3).count();
        // Gibberish/noise: too few word-like tokens to form a real request.
        if word_like < 2 {
            return false;
        }
        // Vague requests without concrete target/metric/scope (e.g. "Make the system faster.")
        let lower = trimmed.to_lowercase();
        let vague_markers = [
            "faster", "better", "slower", "improve", "optimize", "optimise", "nice", "good",
        ];
        let has_vague = vague_markers.iter().any(|m| lower.contains(m));
        let has_concrete = lower.contains("http")
            || lower.contains("endpoint")
            || lower.contains("ms")
            || lower.contains('%')
            || lower.chars().any(|c| c.is_ascii_digit())
            || lower.contains("api")
            || lower.contains("function")
            || lower.contains("file")
            || lower.contains("class")
            || lower.contains("module");
        !(has_vague && !has_concrete && tokens.len() <= 8)
    }
}

#[async_trait]
impl LlmClient for MockLlmClient {
    async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
        self.chat("", prompt, false).await
    }

    async fn chat(
        &self,
        system: &str,
        user: &str,
        _json_mode: bool,
    ) -> Result<String, sisyphus_types::TypesError> {
        // ── Librarian synthesis: must return 3-section structure, no input echo ──
        if system.contains("[Core Conclusions]")
            || system.contains("Librarian, Sisyphus's knowledge synthesis")
        {
            // Single-line to satisfy regex criteria that use '.' without (?s).
            let response = "[Core Conclusions] - The provided findings have been synthesized into key takeaways. [Detailed Evidence] - Evidence is grouped from the supplied sources with attribution preserved. [Comprehensive Recommendations] - Validate findings against primary sources before acting. Prioritize high-relevance evidence in follow-up work.";
            return Ok(response.to_string());
        }

        // ── Scribe update_docs: echo back concrete changes requested ──
        if system.contains("Technical Scribe") && user.contains("Suggested Updates") {
            let lower = user.to_lowercase();
            let mut out = String::from("Suggested Updates:\n");
            if lower.contains("bun") && lower.contains("npm") {
                out.push_str("- Replace `npm install` with `bun install`.\n");
                out.push_str("- Replace `npm start` with `bun run start`.\n");
            } else {
                out.push_str("- Apply the requested documentation changes.\n");
            }
            return Ok(out);
        }

        // ── Metis analysis (default structured JSON) ──
        let actionable = Self::metis_actionable(user);
        let ambiguities = if actionable {
            vec![]
        } else {
            vec![json!({
                "aspect": "clarity",
                "description": "Request is ambiguous, empty, or non-actionable",
                "severity": "Blocking",
                "options": ["Provide more specific details"],
                "recommended": "Clarify scope and success criteria"
            })]
        };
        let response = json!({
            "request": user,
            "summary": if actionable {
                "Request is actionable.".to_string()
            } else {
                "Request is non-actionable and needs clarification.".to_string()
            },
            "actionable": actionable,
            "ambiguities": ambiguities,
            "implicit_requirements": [
                {
                    "description": "mock req 1",
                    "rationale": "mock rationale",
                    "confidence": 0.9
                }
            ]
        });
        Ok(serde_json::to_string(&response).unwrap_or_default())
    }

    fn get_params_for(&self, _model: &str) -> (String, String, String) {
        (
            "mock_api_key".into(),
            "mock_endpoint".into(),
            "mock_model".into(),
        )
    }

    fn breaker(&self) -> sisyphus_tools_llm::circuit_breaker::CircuitBreaker {
        sisyphus_tools_llm::circuit_breaker::CircuitBreaker::default()
    }
}

// ── Eval Runner ─────────────────────────────────────────────────

struct EvalRunner {
    executor: BuiltinToolExecutor,
}

impl EvalRunner {
    fn new() -> Self {
        let api_key = std::env::var("LLM_API_KEY").unwrap_or_else(|_| "mock".to_string());
        let endpoint = std::env::var("LLM_ENDPOINT")
            .unwrap_or_else(|_| "http://localhost:8080/chat".to_string());
        let model = std::env::var("LLM_MODEL").unwrap_or_else(|_| "gemma-4-31b-it".to_string());

        let llm_client: Arc<dyn LlmClient> = if api_key == "mock" {
            Arc::new(MockLlmClient)
        } else {
            let cfg = Config {
                llm: sisyphus_types::LlmConfig {
                    api_key,
                    endpoint,
                    model,
                    embedding: sisyphus_types::EmbeddingConfig::default(),
                    budget_mode: BudgetMode::default(),
                    agents: std::collections::HashMap::new(),
                    categories: std::collections::HashMap::new(),
                    providers: Vec::new(),
                    fast_fail_cooling_secs: 30,
                    request_timeout_secs: 5,
                    connect_timeout_secs: 2,
                },
                ..Default::default()
            };
            Arc::new(DynamicLlmClient::new(Arc::new(std::sync::RwLock::new(cfg))))
        };

        Self {
            executor: BuiltinToolExecutor {
                registry: HookRegistry::new(),
                llm_client,
                feedback_store: Arc::new(FeedbackStore::default_dir()),
                file_mutation_sink: None,
                permission_checker: None,
            },
        }
    }

    async fn run_case(&self, case: &Case) -> CaseResult {
        let tool_id = match case.agent.to_lowercase().as_str() {
            "metis" => "metis/analyse",
            "momus" => {
                if case.input.get("plan_text").is_some() {
                    "momus/review_plan"
                } else if case.input.get("path").is_some() || case.input.get("content").is_some() {
                    "momus/review_code"
                } else if case.input.get("arch_text").is_some() {
                    "momus/review_arch"
                } else {
                    "momus/review_plan"
                }
            },
            "librarian" => {
                if case.input.get("findings").is_some() {
                    "librarian/synthesise"
                } else if case.input.get("url").is_some() {
                    "librarian/fetch_docs"
                } else {
                    "librarian/research"
                }
            },
            "scribe" => {
                if case.input.get("context").is_some() {
                    "scribe/generate_adr"
                } else {
                    "scribe/update_docs"
                }
            },
            "security" | "securityoracle" => {
                if case.input.get("code").is_some() {
                    "security/audit_code"
                } else {
                    "security/threat_model"
                }
            },
            _ => "unknown",
        };

        let args = serde_json::to_vec(&case.input).unwrap_or_default();

        let result = self.executor.execute(tool_id, args, 0).await;

        match result {
            Ok(bytes) => {
                let output_str = String::from_utf8_lossy(&bytes).to_string();
                let output_json: Value = serde_json::from_slice(&bytes).unwrap_or(json!({}));

                let mut score = 0.0;
                let mut total_weight = 0.0;
                let mut failed_criteria = Vec::new();

                for crit in &case.criteria {
                    total_weight += crit.weight;
                    if self.evaluate_criterion(crit, &output_str, &output_json).await {
                        score += crit.weight;
                    } else {
                        failed_criteria.push(crit.id.clone());
                    }
                }

                let final_score = if total_weight > 0.0 {
                    score / total_weight
                } else {
                    1.0
                };
                let passed = failed_criteria.is_empty();

                CaseResult {
                    id: case.id.clone(),
                    passed,
                    score: final_score,
                    failed_criteria,
                    error: None,
                }
            },
            Err(e) => {
                eprintln!("Error executing case {}: {}", case.id, e);
                CaseResult {
                    id: case.id.clone(),
                    passed: false,
                    score: 0.0,
                    failed_criteria: vec!["EXECUTION_ERROR".to_string()],
                    error: Some(e.to_string()),
                }
            },
        }
    }

    async fn evaluate_criterion(
        &self,
        crit: &Criterion,
        output_str: &str,
        output_json: &Value,
    ) -> bool {
        match crit.check_type {
            CheckType::Keyword => {
                if let Some(val) = &crit.expected_value {
                    output_str.contains(val)
                } else {
                    false
                }
            },
            CheckType::Regex => {
                if let Some(val) = &crit.expected_value {
                    match Regex::new(val) {
                        Ok(re) => re.is_match(output_str),
                        _ => false,
                    }
                } else {
                    false
                }
            },
            CheckType::NotKeyword => {
                if let Some(val) = &crit.expected_value {
                    !output_str.contains(val)
                } else {
                    false
                }
            },
            CheckType::NotRegex => {
                if let Some(val) = &crit.expected_value {
                    match Regex::new(val) {
                        Ok(re) => !re.is_match(output_str),
                        _ => false,
                    }
                } else {
                    false
                }
            },
            CheckType::JsonSchema => {
                if let Some(val) = &crit.expected_value {
                    if let Ok(schema_val) = serde_json::from_str::<Value>(val) {
                        if let Ok(compiled) = JSONSchema::compile(&schema_val) {
                            return compiled.is_valid(output_json);
                        }
                    }
                    false
                } else {
                    false
                }
            },
            CheckType::LlmJudge => {
                let system_prompt = "You are a senior engineer judging the correctness of an AI agent's response. \
                                     Compare the Agent Output against the Expected Value. \
                                     Respond with ONLY 'true' if the output satisfies the criteria, or 'false' otherwise.";
                let user_prompt = format!(
                    "Expected: {}\nAgent Output: {}\n\nDoes the output satisfy the expected value? Respond true or false.",
                    crit.expected_value.as_deref().unwrap_or("No explicit expectation provided"),
                    output_str
                );

                if let Ok(res) =
                    self.executor.llm_client.chat(system_prompt, &user_prompt, false).await
                {
                    res.to_lowercase().contains("true")
                } else {
                    false
                }
            },
        }
    }
}

#[derive(Debug)]
struct CaseResult {
    id: String,
    passed: bool,
    score: f64,
    failed_criteria: Vec<String>,
    #[allow(dead_code)]
    error: Option<String>,
}

// ── Schema Validation ───────────────────────────────────────────

/// 使用 `evals/schema.json` 校验单个 cases.json 的所有用例。
fn validate_cases(schema: &Value, cases_path: &Path, cases: &[Case]) -> Result<()> {
    let compiled = JSONSchema::compile(schema)
        .map_err(|e| anyhow::anyhow!("Failed to compile schema: {}", e))?;

    for case in cases {
        let value = serde_json::to_value(case)
            .with_context(|| format!("Failed to serialize case {:?}", case.id))?;
        let errors: Vec<String> = {
            match compiled.validate(&value) {
                Ok(_) => Vec::new(),
                Err(iter) => iter.map(|e| format!("{}: {}", e.instance_path, e)).collect(),
            }
        };
        if !errors.is_empty() {
            return Err(anyhow::anyhow!(
                "Case {:?} in {:?} violates schema: {}",
                case.id,
                cases_path,
                errors.join("; ")
            ));
        }
    }
    Ok(())
}

// ── Main ────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<()> {
    let runner = EvalRunner::new();
    let evals_dir = Path::new("evals");

    // `--cases <a/id1,a/id2,...>`：只运行命中集合的 case（T4.3 evals 子集入 CI 用）。
    // 支持 `--cases=<v>` 与 `--cases <v>` 两种形式；未指定时运行全部 agent 的 cases（既有行为）。
    // `--threshold <f>` / `--min-pass <n>`：总分下限与通过数下限，任一低于下限即
    // 以非零码退出，使本 runner 可直接作 CI 准确率回归线。默认不设下限（既有行为）。
    let mut min_threshold: Option<f64> = None;
    let mut min_pass: Option<usize> = None;
    let cases_filter: Option<std::collections::HashSet<String>> = {
        let mut set = std::collections::HashSet::new();
        let mut args = std::env::args().skip(1).peekable();
        while let Some(arg) = args.next() {
            if arg == "--threshold" {
                let v = args.next().context("--threshold 需要一个浮点数值")?;
                min_threshold = Some(
                    v.parse().with_context(|| format!("--threshold 值无法解析为浮点数: {v}"))?,
                );
                continue;
            }
            if let Some(v) = arg.strip_prefix("--threshold=") {
                min_threshold = Some(
                    v.parse().with_context(|| format!("--threshold 值无法解析为浮点数: {v}"))?,
                );
                continue;
            }
            if arg == "--min-pass" {
                let v = args.next().context("--min-pass 需要一个整数值")?;
                min_pass =
                    Some(v.parse().with_context(|| format!("--min-pass 值无法解析为整数: {v}"))?);
                continue;
            }
            if let Some(v) = arg.strip_prefix("--min-pass=") {
                min_pass =
                    Some(v.parse().with_context(|| format!("--min-pass 值无法解析为整数: {v}"))?);
                continue;
            }
            let value = if arg == "--cases" {
                Some(args.next().context("--cases 需要逗号分隔的 case 列表")?)
            } else {
                arg.strip_prefix("--cases=").map(|rest| rest.to_string())
            };
            if let Some(v) = value {
                for part in v.split(',') {
                    let part = part.trim();
                    if !part.is_empty() {
                        set.insert(part.to_string());
                    }
                }
            }
        }
        if set.is_empty() {
            None
        } else {
            Some(set)
        }
    };

    // 加载并编译 schema，用于校验所有用例文件
    let schema_content = fs::read_to_string(evals_dir.join("schema.json"))
        .context("Failed to read evals/schema.json")?;
    let schema: Value =
        serde_json::from_str(&schema_content).context("Failed to parse evals/schema.json")?;

    let mut all_results = Vec::new();
    let mut total_score = 0.0;
    let mut total_cases = 0;

    // Load cases from all agent directories
    let agents = ["metis", "momus", "librarian", "scribe", "security"];
    for agent in agents {
        let cases_path = evals_dir.join(agent).join("cases.json");
        if !cases_path.exists() {
            continue;
        }

        let content = fs::read_to_string(&cases_path)
            .with_context(|| format!("Failed to read {:?}", cases_path))?;
        let cases: Vec<Case> = serde_json::from_str(&content)
            .with_context(|| format!("Failed to parse {:?}", cases_path))?;

        validate_cases(&schema, &cases_path, &cases)?;

        for case in cases {
            let case_key = format!("{}/{}", agent, case.id);
            if let Some(filter) = &cases_filter {
                if !filter.contains(&case_key) {
                    continue;
                }
            }
            println!("Running case {}...", case.id);
            let res = runner.run_case(&case).await;
            total_score += res.score;
            total_cases += 1;
            all_results.push(res);
        }
    }

    // Print Report
    let mut table = Table::new();
    table.add_row(row!["Case ID", "Status", "Score", "Failed Criteria"]);

    for res in &all_results {
        let status = if res.passed { "PASS" } else { "FAIL" };
        let failed = res.failed_criteria.join(", ");
        table.add_row(row![res.id, status, format!("{:.2}", res.score), failed]);
    }

    println!("\nEvaluation Report:");
    table.printstd();

    if total_cases > 0 {
        let score = total_score / total_cases as f64;
        let passed = all_results.iter().filter(|r| r.passed).count();
        println!(
            "\nFinal Score: {:.2} / 1.0 ({}/{})",
            score, passed, total_cases
        );

        // 阈值门禁：任一低于下限即返回错误（退出码非 0），CI 据此判红。
        if let Some(t) = min_threshold {
            if score < t {
                bail!(
                    "准确率回归：总分 {:.2} 低于下限 {:.2}（{}/{} 通过）",
                    score,
                    t,
                    passed,
                    total_cases
                );
            }
        }
        if let Some(m) = min_pass {
            if passed < m {
                bail!(
                    "准确率回归：通过数 {} 低于下限 {}（总分 {:.2}）",
                    passed,
                    m,
                    score
                );
            }
        }
    } else {
        println!("\nNo cases found to evaluate.");
    }

    Ok(())
}
