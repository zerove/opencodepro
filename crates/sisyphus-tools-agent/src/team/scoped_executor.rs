//! 请求级工具执行器作用域（M1.2 非 CLI 路径工作区变更注入）。
//!
//! `BuiltinToolExecutor.file_mutation_sink` 在构造期绑定、由所有调用方共享。
//! Bridge 的 `TeamOrchestrator` 是跨请求共享实例，无法把某次请求的
//! `TeamContext` 直接写进共享执行器（并发请求会串扰）。
//!
//! 本模块提供一个轻量 `ToolExecutor` 装饰器：在一次执行范围内包装底层
//! 执行器，把 `file_write` / `file_edit` / `file_edit_all`（以及
//! `builtin:` 前缀形式）成功后的 `path` 记录到该次执行自己的
//! `TeamContext`，与 CLI 的 `file_mutation_sink` 口径保持一致。

use super::{TeamContext, WorkspaceChange, WorkspaceChangeKind};
use async_trait::async_trait;
use sisyphus_types::{ExecutionMeasurement, ToolExecutor, TypesError};
use std::sync::Arc;

/// 包装共享执行器，把文件变更成功事件定向记录到单个 `TeamContext`。
pub(super) struct ContextFileMutationExecutor {
    inner: Arc<dyn ToolExecutor>,
    context: Arc<TeamContext>,
}

impl ContextFileMutationExecutor {
    pub(super) fn new(inner: Arc<dyn ToolExecutor>, context: Arc<TeamContext>) -> Self {
        Self { inner, context }
    }
}

/// 从工具参数 JSON 提取 `path` 字段；缺失/非字符串/解析失败时返回 `None`。
fn extract_path_arg(args: &[u8]) -> Option<String> {
    let value = serde_json::from_slice::<serde_json::Value>(args).ok()?;
    value.get("path").and_then(|p| p.as_str()).map(str::to_string)
}

/// 判断工具 ID 是否指向文件写入类 builtin 工具。
///
/// 只接受无前缀形式（CLI 直接执行器）或 `builtin:` 前缀形式（Bridge 路由），
/// 避免把名称碰巧相同的 MCP/agent 工具误记成工作区文件变更。
fn is_file_mutation_tool(tool_id: &str) -> bool {
    let name = tool_id.strip_prefix("builtin:").unwrap_or(tool_id);
    matches!(name, "file_write" | "file_edit" | "file_edit_all")
}

fn record_if_mutated(context: &TeamContext, tool_id: &str, args: &[u8], succeeded: bool) {
    if !succeeded || !is_file_mutation_tool(tool_id) {
        return;
    }
    if let Some(path) = extract_path_arg(args) {
        context.record_workspace_change(
            WorkspaceChange::new(path, WorkspaceChangeKind::Modified)
                .with_source("tool:file_mutation_sink"),
        );
    }
}

#[async_trait]
impl ToolExecutor for ContextFileMutationExecutor {
    async fn execute(
        &self,
        tool_id: &str,
        args: Vec<u8>,
        fuel_limit: u64,
    ) -> Result<Vec<u8>, TypesError> {
        let result = self.inner.execute(tool_id, args.clone(), fuel_limit).await;
        record_if_mutated(&self.context, tool_id, &args, result.is_ok());
        result
    }

    async fn execute_measured(
        &self,
        tool_id: &str,
        args: Vec<u8>,
        fuel_limit: u64,
    ) -> Result<(Vec<u8>, Option<ExecutionMeasurement>), TypesError> {
        let result = self.inner.execute_measured(tool_id, args.clone(), fuel_limit).await;
        record_if_mutated(&self.context, tool_id, &args, result.is_ok());
        result
    }

    async fn list_tools(&self) -> Result<Vec<sisyphus_types::ToolMetadata>, TypesError> {
        self.inner.list_tools().await
    }

    fn as_cache_invalidatable(&self) -> Option<&dyn sisyphus_types::CacheInvalidatable> {
        self.inner.as_cache_invalidatable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct EchoExecutor {
        fail: bool,
    }

    #[async_trait]
    impl ToolExecutor for EchoExecutor {
        async fn execute(
            &self,
            _tool_id: &str,
            _args: Vec<u8>,
            _fuel_limit: u64,
        ) -> Result<Vec<u8>, TypesError> {
            if self.fail {
                Err(TypesError::InternalError("scripted failure".into()))
            } else {
                Ok(br#"{"ok":true}"#.to_vec())
            }
        }
    }

    fn source_paths(context: &TeamContext) -> Vec<(String, Option<String>)> {
        context.workspace_changes().into_iter().map(|c| (c.path, c.source)).collect()
    }

    #[tokio::test]
    async fn records_prefixed_and_unprefixed_file_mutations() {
        let context = Arc::new(TeamContext::new());
        let executor = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: false }),
            context.clone(),
        );

        let args = serde_json::to_vec(&json!({"path": "src/a.rs"})).expect("json");
        assert!(executor.execute("builtin:file_write", args.clone(), 0).await.is_ok());
        assert!(executor.execute("file_edit", args.clone(), 0).await.is_ok());
        assert!(executor.execute("builtin:file_edit_all", args.clone(), 0).await.is_ok());

        // 非文件变更工具不应记录。
        assert!(executor.execute("builtin:file_read", args, 0).await.is_ok());

        let changes = source_paths(&context);
        assert_eq!(changes.len(), 3);
        assert!(changes.iter().all(|(path, _)| path == "src/a.rs"));
        assert!(changes
            .iter()
            .all(|(_, source)| source.as_deref() == Some("tool:file_mutation_sink")));
    }

    #[tokio::test]
    async fn does_not_record_failed_tool_calls() {
        let context = Arc::new(TeamContext::new());
        let executor = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: true }),
            context.clone(),
        );

        let args = serde_json::to_vec(&json!({"path": "src/a.rs"})).expect("json");
        assert!(executor.execute("builtin:file_write", args, 0).await.is_err());
        assert!(
            context.workspace_changes().is_empty(),
            "失败调用不得记录工作区变更"
        );
    }

    #[tokio::test]
    async fn does_not_record_lookalike_tools_or_missing_path() {
        let context = Arc::new(TeamContext::new());
        let executor = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: false }),
            context.clone(),
        );

        let args = serde_json::to_vec(&json!({"path": "src/a.rs"})).expect("json");
        // MCP 工具即使名字以 file_write 结尾也不应被当作 builtin 文件变更。
        assert!(executor.execute("mcp:fs:file_write", args.clone(), 0).await.is_ok());
        // 缺少 path 参数时不记录（无 panic）。
        let no_path = serde_json::to_vec(&json!({"content": "x"})).expect("json");
        assert!(executor.execute("builtin:file_write", no_path, 0).await.is_ok());
        // 非 JSON 参数不记录。
        assert!(executor.execute("file_write", b"not-json".to_vec(), 0).await.is_ok());

        assert!(context.workspace_changes().is_empty());
    }

    #[tokio::test]
    async fn records_on_execute_measured_path() {
        let context = Arc::new(TeamContext::new());
        let executor = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: false }),
            context.clone(),
        );

        let args = serde_json::to_vec(&json!({"path": "src/measured.rs"})).expect("json");
        assert!(executor.execute_measured("builtin:file_edit", args, 0).await.is_ok());
        let changes = source_paths(&context);
        assert_eq!(
            changes,
            vec![(
                "src/measured.rs".to_string(),
                Some("tool:file_mutation_sink".to_string())
            )]
        );
    }
}
