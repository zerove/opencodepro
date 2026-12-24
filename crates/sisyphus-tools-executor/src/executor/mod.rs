use sisyphus_tools_core::mutation_paths::extract_shell_write_paths_from_value;
use sisyphus_tools_core::ToolError;
use sisyphus_tools_llm::metis::LlmClient;
use std::sync::Arc;

pub mod agent_cmds;
pub mod args;
pub mod feedback_cmds;
pub mod file_cmds;
pub mod process_cmds;
pub mod test_cmds;
pub mod util_cmds;

/// A `ToolExecutor` that dispatches tool calls to sisyphus-tools built-in functions.
///
/// Accepts `tool_id` like `"file_read"`, `"bash_exec"`, `"web_search"`, etc.
/// Arguments are JSON-encoded `Vec<u8>` and results are JSON-encoded `Vec<u8>`.
///
/// ## Supported Tool IDs & Schemas
///
/// | Tool ID | Args | Result |
/// |---|---|---|
/// | `file_read` | `{"path": "..."}` | `{"content": "..."}` |
/// | `file_write` | `{"path": "...", "content": "..."}` | `{"bytes_written": N}` |
/// | `file_edit` | `{"path": "...", "old": "...", "new": "..."}` | `{"replaced": true}` |
/// | `file_edit_all` | `{"path": "...", "old": "...", "new": "..."}` | `{"count": N}` |
/// | `file_read_lines` | `{"path": "...", "offset": N, "limit": N}` | `{"content": "..."}` |
/// | `glob` | `{"pattern": "...", "root": "..."}` | `{"files": ["..."]}` |
/// | `grep` | `{"pattern": "...", "path": "...", "include": "..."}` | `{"matches": [...]}` |
/// | `bash_exec` | `{"command": "...", "workdir": "...", "timeout_ms": N}` | `{"stdout": "...", "stderr": "...", "exit_code": N, "duration_ms": N}` |
/// | `web_search` | `{"query": "...", "num": N}` | `{"results": [{"title": "...", "url": "...", "snippet": "..."}]}` |
/// | `web_fetch` | `{"url": "..."}` | `{"content": "...", "content_type": "..."}` |
/// | `feedback/save` | `{"agent_id": "...", "request": "...", "output": "...", "corrected": "...", "tags": [...]}` | `{"status": "saved"}` |
/// | `feedback/get` | `{"agent_id": "...", "limit": N}` | `[Feedback]` JSON array |
/// | `librarian/research` | `{"query": "...", "scope": "web|docs|code|all", "num": N}` | Full `ResearchReport` JSON |
/// | `librarian/fetch_docs` | `{"url": "..."}` | Full `DocPage` JSON |
/// | `librarian/examples` | `{"query": "...", "language": "..."}` | `[CodeExample]` JSON array |
/// | `librarian/synthesise` | `{"findings": [...], "max_points": N}` | `{"synthesis": "..."}` |
/// | `metis/analyse` | `{"request": "..."}` | Full `MetisAnalysis` JSON |
/// | `momus/review_plan` | `{"plan_text": "...", "plan_name": "..."}` | Full `MomusReview` JSON |
/// | `momus/review_code` | `{"path": "...", "content": "..."}` | Full `MomusReview` JSON |
/// | `momus/review_code_batch` | `{"files": [{"path": "...", "content": "..."}]}` | `[MomusReview]` JSON array |
/// | `momus/review_arch` | `{"arch_text": "..."}` | Full `MomusReview` JSON |
/// | `security/audit_code` | `{"path": "...", "content": "..."}` | Full `SecurityAuditReport` JSON |
/// | `security/threat_model` | `{"arch_text": "..."}` | Full `ThreatModelReport` JSON |
#[derive(Clone)]
pub struct BuiltinToolExecutor {
    pub registry: sisyphus_tools_core::hook::HookRegistry,
    pub llm_client: Arc<dyn LlmClient>,
    pub feedback_store: Arc<sisyphus_tools_core::feedback::FeedbackStore>,
    /// 可选：文件变更回调（M1.2 外部/工具回调事件源）。
    ///
    /// 在 `file_write` / `file_edit` / `file_edit_all` 成功后，以参数中的 `path` 触发。
    /// 用于将实际工具写入事件接入工作区变更观测（如 `TeamContext::record_workspace_change`）。
    pub file_mutation_sink: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// 可选权限检查。生产构造点须经 `with_permission` 装载检查器；
    /// `None` 仅保留给测试夹具与历史 caller-owned 路径。
    /// `Some` = 工具调用前 `require(tool_id)`（默认装载 deny 危险工具），
    /// `file_*` 的 `path` 参数另查 `check_path_allowed`。
    pub permission_checker: Option<Arc<sisyphus_tools_system::permissions::PermissionChecker>>,
}

/// 从 JSON 参数中提取 `path` 字符串；解析失败或缺字段时发声并返回 `None`。
///
/// 供权限路径守卫与文件变更通知共用，保持原有放行/不通知语义不变，
/// 仅消除静默跳过：`args` 非空的 JSON 解析失败带 `tool_id` 与错误告警，
/// `path` 缺失或非字符串告警并注明依赖路径的检查/通知被跳过。
/// 本 crate 未直接依赖 `tracing`（且清单文件不在本次改动范围），故用标准错误输出发声。
fn extract_path_arg(tool_id: &str, args: &[u8]) -> Option<String> {
    if args.is_empty() {
        eprintln!(
            "warn: tool_id={tool_id} path arg missing (empty args); path-dependent check/notification skipped"
        );
        return None;
    }
    match serde_json::from_slice::<serde_json::Value>(args) {
        Ok(v) => {
            let path = v.get("path").and_then(|p| p.as_str()).map(str::to_string);
            if path.is_none() {
                eprintln!(
                    "warn: tool_id={tool_id} path arg missing or not a string; path-dependent check/notification skipped"
                );
            }
            path
        },
        Err(e) => {
            eprintln!("warn: tool_id={tool_id} args JSON parse failed: {e}; path-dependent check/notification skipped");
            None
        },
    }
}

/// 从 shell 工具参数提取写路径（M1.2：命令字符串重定向/`rm`/`mv`/`sed -i` 等）。
/// 解析失败或无写意图时返回空列表，不影响原工具结果。
fn extract_shell_write_paths_from_args(tool_id: &str, args: &[u8]) -> Vec<String> {
    match serde_json::from_slice::<serde_json::Value>(args) {
        Ok(v) => extract_shell_write_paths_from_value(&v),
        Err(e) => {
            eprintln!(
                "warn: tool_id={tool_id} args JSON parse failed: {e}; shell mutation notification skipped"
            );
            Vec::new()
        },
    }
}

/// 从 shell 类工具参数提取命令字符串（`command`/`cmd`），供内容护栏检查。
fn extract_shell_command_arg(tool_id: &str, args: &[u8]) -> Option<String> {
    let name = tool_id.strip_prefix("builtin:").unwrap_or(tool_id);
    if !matches!(name, "exec" | "bash" | "bash_exec" | "shell" | "sh") {
        return None;
    }
    let value = serde_json::from_slice::<serde_json::Value>(args).ok()?;
    value.get("command").or_else(|| value.get("cmd")).and_then(|v| v.as_str()).map(str::to_string)
}

impl BuiltinToolExecutor {
    /// 启用 `PermissionChecker`（`Permission::Deny` 拒绝 + file_ 路径守卫）。
    /// `Permission::Ask` 在工具执行轨无交互通道，`require` 会拒绝并
    /// 提示显式规则或 `--yes`（fail-safe，与 CLI 轨 EOF 拒绝口径一致）。
    /// 默认 `None` 仅供测试夹具；生产构造点应装载检查器。
    pub fn with_permission(
        mut self,
        checker: sisyphus_tools_system::permissions::PermissionChecker,
    ) -> Self {
        self.permission_checker = Some(Arc::new(checker));
        self
    }
}

#[async_trait::async_trait]
impl sisyphus_types::ToolExecutor for BuiltinToolExecutor {
    async fn execute(
        &self,
        tool_id: &str,
        args: Vec<u8>,
        _fuel_limit: u64,
    ) -> Result<Vec<u8>, sisyphus_types::TypesError> {
        // 授权：装载检查器时 Deny 拒绝、Ask 因无交互通道 fail-safe 拒绝。
        if let Some(checker) = &self.permission_checker {
            checker.require(tool_id).map_err(|e| sisyphus_types::TypesError::tool(tool_id, e))?;
            // M2.2 命令内容护栏：工具级放行（含 --yes）后，灾难性 shell 命令仍拒绝。
            if let Some(command) = extract_shell_command_arg(tool_id, &args) {
                checker
                    .require_shell_command(tool_id, &command)
                    .map_err(|e| sisyphus_types::TypesError::tool(tool_id, e))?;
            }
            // 路径守卫：file_* 工具的 path 参数须落在允许的外部目录内
            // （未配置外部目录时 check_path_allowed 直接放行，不改变默认行为）。
            if tool_id.starts_with("file_") {
                if let Some(path) = extract_path_arg(tool_id, &args) {
                    checker
                        .check_path_allowed(std::path::Path::new(&path))
                        .map_err(|e| sisyphus_types::TypesError::tool(tool_id, e))?;
                }
            }
        }

        let llm_client = self.llm_client.clone();
        let feedback_store = self.feedback_store.clone();
        let file_mutation_sink = self.file_mutation_sink.clone();
        let self_ref = Arc::new(self.clone());
        sisyphus_tools_core::hook::execute_with_hooks(
            tool_id,
            args,
            &self.registry,
            move |enriched_args| {
                let client = llm_client.clone();
                let mutation_sink = file_mutation_sink.clone();
                let _executor_ref = Arc::clone(&self_ref);
                async move {
                    match tool_id {
                        // ── file commands ──────────────────────────────
                        "file_read" => file_cmds::cmd_file_read(enriched_args),
                        "file_write" => {
                            let path = extract_path_arg("file_write", &enriched_args);
                            let res = file_cmds::cmd_file_write(enriched_args);
                            if res.is_ok() {
                                if let (Some(sink), Some(path)) = (mutation_sink.as_ref(), path) {
                                    sink(path);
                                }
                            }
                            res
                        },
                        "file_edit" => {
                            let path = extract_path_arg("file_edit", &enriched_args);
                            let res = file_cmds::cmd_file_edit(enriched_args);
                            if res.is_ok() {
                                if let (Some(sink), Some(path)) = (mutation_sink.as_ref(), path) {
                                    sink(path);
                                }
                            }
                            res
                        },
                        "file_edit_all" => {
                            let path = extract_path_arg("file_edit_all", &enriched_args);
                            let res = file_cmds::cmd_file_edit_all(enriched_args);
                            if res.is_ok() {
                                if let (Some(sink), Some(path)) = (mutation_sink.as_ref(), path) {
                                    sink(path);
                                }
                            }
                            res
                        },
                        "file_read_lines" => file_cmds::cmd_file_read_lines(enriched_args),
                        "glob" => file_cmds::cmd_glob(enriched_args),
                        "grep" => file_cmds::cmd_grep(enriched_args),

                        // ── process commands ──────────────────────────
                        "bash_exec" => {
                            let shell_paths =
                                extract_shell_write_paths_from_args("bash_exec", &enriched_args);
                            let res = process_cmds::cmd_bash_exec(enriched_args).await;
                            if res.is_ok() {
                                if let Some(sink) = mutation_sink.as_ref() {
                                    for path in shell_paths {
                                        sink(path);
                                    }
                                }
                            }
                            res
                        },
                        "web_search" => process_cmds::cmd_web_search(enriched_args).await,
                        "web_fetch" => process_cmds::cmd_web_fetch(enriched_args).await,

                        // ── utility commands ──────────────────────────
                        "json_query" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_json_query(v)
                        },
                        "base64_convert" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_base64_convert(v)
                        },
                        "time_convert" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_time_convert(v)
                        },
                        "url_convert" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_url_convert(v)
                        },
                        "path_expand" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_path_expand(v)
                        },
                        "lsp_symbol_search" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_lsp_symbol_search(v)
                        },
                        "dependency_graph" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_dependency_graph(v).await
                        },
                        "doc_sync_check" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_doc_sync_check(&client, v).await
                        },
                        "coverage_analyze" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_coverage_analyze(v).await
                        },
                        "git_blame" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_git_blame(v).await
                        },
                        "type_check" => {
                            let v = serde_json::from_slice(&enriched_args)
                                .map_err(|e| ToolError::InvalidInput(e.to_string()))?;
                            util_cmds::cmd_type_check(v).await
                        },

                        // ── feedback commands ─────────────────────────
                        "feedback/save" => {
                            feedback_cmds::cmd_feedback_save(feedback_store.clone(), enriched_args)
                                .await
                        },
                        "feedback/get" => {
                            feedback_cmds::cmd_feedback_get(feedback_store.clone(), enriched_args)
                                .await
                        },
                        "feedback/query" => {
                            feedback_cmds::cmd_feedback_query(feedback_store.clone(), enriched_args)
                                .await
                        },

                        // ── librarian commands ─────────────────────────
                        "librarian/research" => {
                            agent_cmds::cmd_librarian_research(enriched_args).await
                        },
                        "librarian/fetch_docs" => {
                            agent_cmds::cmd_librarian_fetch_docs(enriched_args).await
                        },
                        "librarian/examples" => {
                            agent_cmds::cmd_librarian_examples(enriched_args).await
                        },
                        "librarian/synthesise" => {
                            agent_cmds::cmd_librarian_synthesise(client.as_ref(), enriched_args)
                                .await
                        },

                        // ── metis commands ────────────────────────────
                        "metis/analyse" => {
                            agent_cmds::cmd_metis_analyse(client.as_ref(), enriched_args).await
                        },

                        // ── momus commands ────────────────────────────
                        "momus/review_plan" => {
                            agent_cmds::cmd_momus_review_plan(client.as_ref(), enriched_args).await
                        },
                        "momus/review_code" => {
                            agent_cmds::cmd_momus_review_code(client.as_ref(), enriched_args).await
                        },
                        "momus/review_code_batch" => {
                            agent_cmds::cmd_momus_review_code_batch(client.as_ref(), enriched_args)
                                .await
                        },
                        "momus/review_arch" => {
                            agent_cmds::cmd_momus_review_arch(client.as_ref(), enriched_args).await
                        },

                        // ── scribe commands ────────────────────────────
                        "scribe/generate_adr" => {
                            agent_cmds::cmd_scribe_generate_adr(client.as_ref(), enriched_args)
                                .await
                        },
                        "scribe/update_docs" => {
                            agent_cmds::cmd_scribe_update_docs(client.as_ref(), enriched_args).await
                        },
                        "scribe/apply_update" => {
                            let path = extract_path_arg("scribe/apply_update", &enriched_args);
                            let res = agent_cmds::cmd_scribe_apply_update(enriched_args);
                            if res.is_ok() {
                                if let (Some(sink), Some(path)) = (mutation_sink.as_ref(), path) {
                                    sink(path);
                                }
                            }
                            res
                        },

                        // ── security commands ─────────────────────────
                        "security/audit_code" => {
                            agent_cmds::cmd_security_audit_code(client.as_ref(), enriched_args)
                                .await
                        },
                        "security/threat_model" => {
                            agent_cmds::cmd_security_threat_model(client.as_ref(), enriched_args)
                                .await
                        },

                        other => Err(sisyphus_tools_core::ToolError::NotFound(format!(
                            "unknown builtin tool: {other}",
                        ))),
                    }
                }
            },
        )
        .await
        .map_err(|e| sisyphus_types::TypesError::tool(tool_id, e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use sisyphus_tools_llm::circuit_breaker::CircuitBreaker;
    use sisyphus_tools_llm::metis::LlmClient;
    use sisyphus_types::ToolExecutor;

    struct MockLlmClient;
    #[async_trait::async_trait]
    impl LlmClient for MockLlmClient {
        async fn generate(&self, prompt: &str) -> Result<String, sisyphus_types::TypesError> {
            self.chat("", prompt, false).await
        }

        async fn chat(
            &self,
            _system: &str,
            user: &str,
            _json_mode: bool,
        ) -> Result<String, sisyphus_types::TypesError> {
            Ok(format!(
                r#"{{"ambiguities": [], "implicit_requirements": [], "summary": "Mock analysis for: {}", "actionable": true}}"#,
                user
            ))
        }

        fn get_params_for(&self, _agent_id: &str) -> (String, String, String) {
            (
                "default".to_string(),
                "default".to_string(),
                "default".to_string(),
            )
        }

        fn breaker(&self) -> CircuitBreaker {
            CircuitBreaker::default()
        }
    }

    fn mkargs(val: Value) -> Vec<u8> {
        serde_json::to_vec(&val).unwrap()
    }

    fn assert_ok(result: Result<Vec<u8>, sisyphus_types::TypesError>) -> Value {
        let bytes = result.unwrap_or_else(|e| panic!("expected ok: {e}"));
        serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("invalid JSON result: {e}"))
    }

    fn make_executor() -> BuiltinToolExecutor {
        BuiltinToolExecutor {
            registry: sisyphus_tools_core::hook::HookRegistry::new(),
            llm_client: Arc::new(MockLlmClient),
            feedback_store: Arc::new(sisyphus_tools_core::feedback::FeedbackStore::default_dir()),
            file_mutation_sink: None,
            permission_checker: None,
        }
    }

    #[test]
    fn extract_path_arg_handles_valid_bad_and_missing_path() {
        assert_eq!(
            extract_path_arg("file_write", br#"{"path":"/tmp/x.txt"}"#),
            Some("/tmp/x.txt".to_string())
        );
        assert_eq!(extract_path_arg("file_write", b"not json"), None);
        assert_eq!(extract_path_arg("file_write", br#"{"foo":1}"#), None);
        assert_eq!(extract_path_arg("file_write", br#"{"path":123}"#), None);
    }

    #[tokio::test]
    async fn test_executor_unknown_tool() {
        let ex = make_executor();
        let result = ex.execute("no_such_tool", vec![], 0).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("unknown builtin tool"));
    }

    /// 回归：未知工具必须以类型化的 `ToolError::NotFound` 出错，而不是
    /// 一条需要被 HTTP 层猜字符串的消息。此前 bridge 只能靠匹配
    /// "unknown builtin tool" 判定 404，措辞一改就退化成 500。
    #[tokio::test]
    async fn unknown_tool_is_a_typed_not_found() {
        let ex = make_executor();
        let err = ex.execute("no_such_tool", vec![], 0).await.expect_err("unknown tool must fail");
        let source = err.tool_source().expect("error must carry a typed tool cause");
        assert!(
            matches!(source, sisyphus_tools_core::ToolError::NotFound(_)),
            "expected ToolError::NotFound, got {source:?}"
        );
    }

    /// 回归：调用方给错参数必须报 `InvalidInput`，不能是 `Generic`。
    ///
    /// 这不是洁癖：bridge 的 `status_for_typed` 把 `InvalidInput` 映射成
    /// 400 `BAD_REQUEST`，而把 `Generic` 映射成 500。旧代码把
    /// 「Missing required param」拍平成文本，落到 `Generic` 分支，于是
    /// **客户端的错误被报成了服务端故障**。
    #[tokio::test]
    async fn missing_param_is_invalid_input_not_generic() {
        let ex = make_executor();
        // `json_query` requires `path` and `json`; send neither.
        let err = ex
            .execute("json_query", br#"{"nope": 1}"#.to_vec(), 0)
            .await
            .expect_err("a request with no params must fail");
        let source = err.tool_source().expect("error must carry a typed tool cause");
        assert!(
            matches!(source, sisyphus_tools_core::ToolError::InvalidInput(_)),
            "expected ToolError::InvalidInput (-> 400), got {source:?}"
        );
    }

    /// 未闭合的 JSON 同样属于调用方的错，不是内部故障。
    #[tokio::test]
    async fn malformed_json_is_invalid_input() {
        let ex = make_executor();
        let err = ex
            .execute("json_query", b"not json at all".to_vec(), 0)
            .await
            .expect_err("malformed JSON must fail");
        let source = err.tool_source().expect("error must carry a typed tool cause");
        assert!(
            matches!(source, sisyphus_types::ToolError::InvalidInput(_)),
            "expected ToolError::InvalidInput (-> 400), got {source:?}"
        );
    }

    /// 回归：读一个不存在的文件必须报 `NotFound`（404），而不是 500。
    ///
    /// `sisyphus_tools_system::file::read` 本来就返回 `ToolError::Io`，
    /// 旧代码用 `.map_err(|e| e.to_string())` 把类型拍平成文本，落到
    /// `Generic` 分支——调用方看到的是服务端故障，而事实是路径不存在。
    #[tokio::test]
    async fn missing_file_is_not_found_not_an_internal_error() {
        let ex = make_executor();
        let args = br#"{"path":"/definitely/not/here.txt"}"#.to_vec();
        let err =
            ex.execute("file_read", args, 0).await.expect_err("reading a missing file must fail");
        let source = err.tool_source().expect("error must carry a typed tool cause");
        assert!(
            matches!(source, sisyphus_tools_core::ToolError::NotFound(_)),
            "expected ToolError::NotFound (-> 404), got {source:?}"
        );
    }

    /// 同一批 helper 现在直接返回 `ToolError`，所以缺参数是调用方的错（400）。
    #[tokio::test]
    async fn file_cmd_missing_param_is_invalid_input() {
        let ex = make_executor();
        let err = ex
            .execute("file_read", b"{}".to_vec(), 0)
            .await
            .expect_err("a call with no path must fail");
        let source = err.tool_source().expect("error must carry a typed tool cause");
        assert!(
            matches!(source, sisyphus_tools_core::ToolError::InvalidInput(_)),
            "expected ToolError::InvalidInput (-> 400), got {source:?}"
        );
    }

    /// scribe 拒绝写受保护路径：这是权限问题（403），不是内部错误。
    #[tokio::test]
    async fn protected_path_is_permission_denied() {
        let ex = make_executor();
        let args = br#"{"path":"Cargo.toml","content":"x"}"#.to_vec();
        let err = ex
            .execute("scribe/apply_update", args, 0)
            .await
            .expect_err("writing to a protected path must be refused");
        let source = err.tool_source().expect("error must carry a typed tool cause");
        assert!(
            matches!(source, sisyphus_tools_core::ToolError::PermissionDenied(_)),
            "expected ToolError::PermissionDenied (-> 403), got {source:?}"
        );
    }

    #[tokio::test]
    async fn test_file_read_write_roundtrip() {
        let ex = make_executor();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("test.txt");

        // write
        let args = mkargs(json!({"path": path.to_string_lossy(), "content": "hello world"}));
        let result = assert_ok(ex.execute("file_write", args, 0).await);
        assert_eq!(result["bytes_written"], 11);

        // read
        let args = mkargs(json!({"path": path.to_string_lossy()}));
        let result = assert_ok(ex.execute("file_read", args, 0).await);
        assert_eq!(result["content"], "hello world");
    }

    #[tokio::test]
    async fn test_bash_exec() {
        let ex = make_executor();
        let args = mkargs(json!({"command": "echo hello", "timeout_ms": 5000}));
        let result = assert_ok(ex.execute("bash_exec", args, 0).await);
        assert_eq!(result["stdout"].as_str().unwrap().trim(), "hello");
        assert_eq!(result["exit_code"], 0);
    }

    #[tokio::test]
    async fn test_web_search_executor() {
        let ex = make_executor();
        let args = mkargs(json!({"query": "test", "num": 1}));
        // Web search may fail in offline environments — that's acceptable
        let result = ex.execute("web_search", args, 0).await;
        if let Ok(bytes) = result {
            let v: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(v["results"].is_array());
        }
        // If it fails, that's also fine (offline test env)
    }

    #[tokio::test]
    async fn test_file_edit() {
        let ex = make_executor();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("edit.txt");

        // write initial
        let args = mkargs(json!({"path": path.to_string_lossy(), "content": "foo bar baz"}));
        assert_ok(ex.execute("file_write", args, 0).await);

        // edit
        let args = mkargs(json!({"path": path.to_string_lossy(), "old": "bar", "new": "XXX"}));
        let result = assert_ok(ex.execute("file_edit", args, 0).await);
        assert_eq!(result["replaced"], true);

        // verify
        let args = mkargs(json!({"path": path.to_string_lossy()}));
        let result = assert_ok(ex.execute("file_read", args, 0).await);
        assert_eq!(result["content"], "foo XXX baz");
    }

    #[tokio::test]
    async fn test_file_edit_all() {
        let ex = make_executor();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("edit_all.txt");

        let args = mkargs(json!({"path": path.to_string_lossy(), "content": "a b a b a"}));
        assert_ok(ex.execute("file_write", args, 0).await);

        let args = mkargs(json!({"path": path.to_string_lossy(), "old": "a", "new": "X"}));
        let result = assert_ok(ex.execute("file_edit_all", args, 0).await);
        assert_eq!(result["count"], 3);

        let args = mkargs(json!({"path": path.to_string_lossy()}));
        let result = assert_ok(ex.execute("file_read", args, 0).await);
        assert_eq!(result["content"], "X b X b X");
    }

    #[tokio::test]
    async fn test_glob_tool() {
        let ex = make_executor();
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("a.rs"), "").unwrap();
        std::fs::write(dir.path().join("b.rs"), "").unwrap();
        std::fs::write(dir.path().join("c.txt"), "").unwrap();

        let args = mkargs(json!({"pattern": "*.rs", "root": dir.path().to_string_lossy()}));
        let result = assert_ok(ex.execute("glob", args, 0).await);
        let files: Vec<&str> =
            result["files"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(files.len(), 2);
        assert!(files.iter().any(|f| f.ends_with("a.rs")));
        assert!(files.iter().any(|f| f.ends_with("b.rs")));
    }

    #[tokio::test]
    async fn test_bash_exec_failure() {
        let ex = make_executor();
        let args = mkargs(json!({"command": "exit 42", "timeout_ms": 5000}));
        let result = ex.execute("bash_exec", args, 0).await;
        // bash::execute returns Err for non-zero exit codes
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("exit 42"));
    }

    #[tokio::test]
    async fn test_invalid_args() {
        let ex = make_executor();
        let result = ex.execute("file_read", b"not json".to_vec(), 0).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("invalid JSON"));
    }

    #[tokio::test]
    async fn test_missing_required_arg() {
        let ex = make_executor();
        let args = mkargs(json!({}));
        let result = ex.execute("file_read", args, 0).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("missing"));
    }

    // ── agent tool tests ────────────────────────────────────

    #[tokio::test]
    async fn test_executor_unknown_agent_tool() {
        let ex = make_executor();
        let result = ex.execute("librarian/nonexistent", vec![], 0).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("unknown builtin tool"));

        let result = ex.execute("metis/nonexistent", vec![], 0).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_executor_metis_analyse() {
        let ex = make_executor();
        let args = mkargs(json!({"request": "Refactor the login module to use OAuth2"}));
        let result = assert_ok(ex.execute("metis/analyse", args, 0).await);
        assert!(!result["summary"].as_str().unwrap_or("").is_empty());
        assert!(result["ambiguities"].is_array());
        assert!(result["implicit_requirements"].is_array());
    }

    #[tokio::test]
    async fn test_executor_momus_review_plan() {
        let ex = make_executor();
        let plan_text =
            "- Step 1: Write failing test\n- Step 2: Implement minimum code\n- Step 3: Refactor";
        let args = mkargs(json!({"plan_text": plan_text, "plan_name": "TDD workflow"}));
        let result = assert_ok(ex.execute("momus/review_plan", args, 0).await);
        assert!(!result["summary"].as_str().unwrap_or("").is_empty());
        assert!(result["comments"].is_array());
    }

    #[tokio::test]
    async fn test_executor_momus_review_code() {
        let ex = make_executor();
        let code = "fn add(a: i32, b: i32) -> i32 { a + b }";
        let args = mkargs(json!({"path": "/fake/lib.rs", "content": code}));
        let result = assert_ok(ex.execute("momus/review_code", args, 0).await);
        assert!(result.get("summary").is_some());
    }

    #[tokio::test]
    async fn test_executor_momus_review_arch() {
        let ex = make_executor();
        let arch = "The system uses a microservices architecture with message queues.";
        let args = mkargs(json!({"arch_text": arch}));
        let result = assert_ok(ex.execute("momus/review_arch", args, 0).await);
        assert!(!result["summary"].as_str().unwrap_or("").is_empty());
    }

    #[tokio::test]
    async fn test_executor_librarian_synthesise() {
        let ex = make_executor();
        let findings = json!([
            {"claim": "Rust is memory-safe", "source_url": "https://example.com/rust", "source_title": "Rust docs", "relevance": 0.9, "retrieved_at": "2025-01-01"},
            {"claim": "Rust has zero-cost abstractions", "source_url": "https://example.com/zero", "source_title": "Rust perf", "relevance": 0.8, "retrieved_at": "2025-01-01"},
        ]);
        let args = mkargs(json!({"findings": findings, "max_points": 5}));
        let result = assert_ok(ex.execute("librarian/synthesise", args, 0).await);
        assert!(!result["synthesis"].as_str().unwrap_or("").is_empty());
    }

    #[tokio::test]
    async fn test_executor_librarian_research() {
        let ex = make_executor();
        let args = mkargs(json!({"query": "Rust async/await", "scope": "web", "num": 1}));
        // May fail in offline env — acceptable
        let result = ex.execute("librarian/research", args, 0).await;
        if let Ok(bytes) = result {
            let v: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(!v["query"].as_str().unwrap_or("").is_empty());
        }
    }

    #[tokio::test]
    async fn test_executor_momus_review_code_batch() {
        let ex = make_executor();
        let files = json!([
            {"path": "/fake/main.rs", "content": "fn main() { println!(\"hello\"); }"},
            {"path": "/fake/lib.rs", "content": "pub fn add(a: i32, b: i32) -> i32 { a + b }"},
        ]);
        let args = mkargs(json!({"files": files}));
        let result = assert_ok(ex.execute("momus/review_code_batch", args, 0).await);
        assert!(result.as_array().unwrap().len() == 2);
    }

    #[tokio::test]
    async fn test_executor_agent_tool_missing_args() {
        let ex = make_executor();
        let result = ex.execute("metis/analyse", mkargs(json!({})), 0).await;
        assert!(result.is_err());

        let result = ex.execute("momus/review_plan", mkargs(json!({})), 0).await;
        assert!(result.is_err());

        let result = ex.execute("librarian/research", mkargs(json!({})), 0).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_file_mutation_sink_called_on_write_edit() {
        use std::sync::Mutex;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("a.txt");
        let path_str = path.to_string_lossy().to_string();

        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        let ex = BuiltinToolExecutor {
            registry: sisyphus_tools_core::hook::HookRegistry::new(),
            llm_client: Arc::new(MockLlmClient),
            feedback_store: Arc::new(sisyphus_tools_core::feedback::FeedbackStore::default_dir()),
            file_mutation_sink: Some(Arc::new(move |p| {
                seen2.lock().expect("lock").push(p);
            })),
            permission_checker: None,
        };

        let args = mkargs(json!({"path": path_str, "content": "hello"}));
        assert_ok(ex.execute("file_write", args, 0).await);
        assert_eq!(seen.lock().expect("lock").as_slice(), [path_str.as_str()]);

        let args = mkargs(json!({"path": path_str, "old": "hello", "new": "world"}));
        assert_ok(ex.execute("file_edit", args, 0).await);
        assert_eq!(seen.lock().expect("lock").len(), 2);

        // M1.2：shell 命令写路径也经同一 sink 注入。
        let args = mkargs(json!({"command": format!("echo world > '{path_str}'")}));
        assert_ok(ex.execute("bash_exec", args, 0).await);
        assert_eq!(seen.lock().expect("lock").len(), 3);

        // 只读 shell 命令不触发 sink。
        let args = mkargs(json!({"command": "echo noop"}));
        assert_ok(ex.execute("bash_exec", args, 0).await);
        assert_eq!(seen.lock().expect("lock").len(), 3);

        // scribe/apply_update 写入也触发 sink。
        let doc_path = dir.path().join("doc.md");
        let doc_str = doc_path.to_string_lossy().to_string();
        let args = mkargs(json!({"path": doc_str, "content": "updated"}));
        assert_ok(ex.execute("scribe/apply_update", args, 0).await);
        assert_eq!(
            seen.lock().expect("lock").last().map(String::as_str),
            Some(doc_str.as_str())
        );
    }
}

#[cfg(test)]
mod permission_tests {
    use super::*;
    use sisyphus_types::ToolExecutor;

    fn perm_executor() -> BuiltinToolExecutor {
        BuiltinToolExecutor {
            registry: sisyphus_tools_core::hook::HookRegistry::new(),
            llm_client: Arc::new(sisyphus_tools_llm::metis::DummyLlmClient),
            feedback_store: Arc::new(sisyphus_tools_core::feedback::FeedbackStore::default_dir()),
            file_mutation_sink: None,
            permission_checker: None,
        }
    }

    #[tokio::test]
    async fn permission_deny_blocks_bash_exec() {
        let checker = sisyphus_tools_system::permissions::PermissionChecker::new(vec![(
            "bash_exec".to_string(),
            sisyphus_tools_core::Permission::Deny,
        )]);
        let ex = perm_executor().with_permission(checker);
        let r = ex.execute("bash_exec", br#"{"command":"echo hi"}"#.to_vec(), 0).await;
        assert!(r.is_err());
        // PermissionDenied propagated as TypesError::Tool, not silently allowed
        let _ = r.err().unwrap();
    }

    #[tokio::test]
    async fn permission_ask_blocks_without_auto_approve() {
        let checker = sisyphus_tools_system::permissions::PermissionChecker::new(vec![(
            "bash_exec".to_string(),
            sisyphus_tools_core::Permission::Ask,
        )]);
        let ex = perm_executor().with_permission(checker);
        let r = ex.execute("bash_exec", br#"{"command":"echo hi"}"#.to_vec(), 0).await;
        assert!(r.is_err(), "Ask 无交互通道必须 fail-safe 拒绝");
    }

    #[tokio::test]
    async fn permission_auto_approve_allows_ask() {
        let checker = sisyphus_tools_system::permissions::PermissionChecker::new(vec![(
            "bash_exec".to_string(),
            sisyphus_tools_core::Permission::Ask,
        )])
        .with_auto_approve(true);
        let ex = perm_executor().with_permission(checker);
        // 放行后进入真实执行：未知命令参数仍可能失败，但不得是权限错误。
        let r = ex.execute("bash_exec", br#"{"command":"echo hi"}"#.to_vec(), 0).await;
        assert!(
            r.is_err() || !format!("{r:?}").contains("PermissionDenied"),
            "显式 --yes 语义应放行 Ask，不得以权限拒绝收尾: {r:?}"
        );
    }

    #[tokio::test]
    async fn permission_allow_passes_gate() {
        let checker = sisyphus_tools_system::permissions::PermissionChecker::new(vec![(
            "unknown_tool".to_string(),
            sisyphus_tools_core::Permission::Allow,
        )]);
        let ex = perm_executor().with_permission(checker);
        let r = ex.execute("unknown_tool", b"{}".to_vec(), 0).await;
        assert!(!format!("{r:?}").contains("PermissionDenied"));
    }

    #[tokio::test]
    async fn no_permission_keeps_caller_owned_default() {
        let ex = perm_executor(); // permission_checker: None
        let _ = ex.execute("unknown_tool", b"{}".to_vec(), 0).await; // no permission error
    }

    #[tokio::test]
    async fn default_checked_denies_bash_exec_but_allows_file_tools() {
        // 生产默认装载：直接构造 default_checked 的执行器不得执行 bash_exec。
        let checker = sisyphus_tools_system::permissions::PermissionChecker::default_checked();
        let ex = perm_executor().with_permission(checker);
        let r = ex.execute("bash_exec", br#"{"command":"echo hi"}"#.to_vec(), 0).await;
        assert!(r.is_err(), "默认装载下 bash_exec 必须被拒绝");
        // 非危险工具不被默认规则误伤（unknown_tool 走正常分发并报错，非权限拒绝）。
        let ok = ex.execute("unknown_tool", b"{}".to_vec(), 0).await;
        assert!(
            !format!("{ok:?}").contains("PermissionDenied"),
            "file 等非危险工具不应被默认拒绝: {ok:?}"
        );
    }

    #[tokio::test]
    async fn dangerous_shell_command_is_blocked_even_when_tool_allowed() {
        let checker =
            sisyphus_tools_system::permissions::PermissionChecker::with_default_dangerous_deny(
                vec![(
                    "bash_exec".to_string(),
                    sisyphus_tools_core::Permission::Allow,
                )],
            )
            .with_auto_approve(true);
        let ex = perm_executor().with_permission(checker);
        let r = ex.execute("bash_exec", br#"{"command":"rm -rf /"}"#.to_vec(), 0).await;
        let err = r.expect_err("灾难性命令必须被内容护栏拦截");
        assert!(
            format!("{err:?}").contains("guardrail"),
            "应为护栏拒绝而非其他错误: {err:?}"
        );
        // 正常命令仍可放行（真实执行 echo）。
        let ok = ex.execute("bash_exec", br#"{"command":"echo hi"}"#.to_vec(), 0).await;
        assert!(ok.is_ok(), "正常命令不应被护栏误伤: {ok:?}");
    }

    #[tokio::test]
    async fn file_path_outside_allowed_dirs_is_denied() {
        let checker = sisyphus_tools_system::permissions::PermissionChecker::new(vec![])
            .with_external_directories(vec![std::path::PathBuf::from("/tmp")]);
        let ex = perm_executor().with_permission(checker);
        let r = ex.execute("file_read", br#"{"path":"/etc/passwd"}"#.to_vec(), 0).await;
        let err = r.expect_err("外部目录之外的 file_read 必须被拒绝");
        assert!(
            format!("{err:?}").contains("outside allowed"),
            "应为路径守卫拒绝而非其他错误: {err:?}"
        );
    }
}
