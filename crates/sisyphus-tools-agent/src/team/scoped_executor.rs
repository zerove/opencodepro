//! 请求级工具执行器作用域（M1.2 非 CLI 路径工作区变更注入）。
//!
//! `BuiltinToolExecutor.file_mutation_sink` 在构造期绑定、由所有调用方共享。
//! Bridge 的 `TeamOrchestrator` 是跨请求共享实例，无法把某次请求的
//! `TeamContext` 直接写进共享执行器（并发请求会串扰）。
//!
//! 本模块提供一个轻量 `ToolExecutor` 装饰器：在一次执行范围内包装底层
//! 执行器，把 `file_write` / `file_edit` / `file_edit_all` / `scribe/apply_update`
//! 成功后的 `path`、patch 类工具（`apply_patch`/`patch`）参数中的路径，
//! 以及 shell 类工具（`bash_exec` 等）命令里的写路径（重定向/`rm`/`mv`/
//! `sed -i` 等，见 `sisyphus_tools_core::mutation_paths`）记录到该次执行自己的
//! `TeamContext`，与 CLI 的 `file_mutation_sink` 口径保持一致。

use super::{TeamContext, WorkspaceChange, WorkspaceChangeKind};
use async_trait::async_trait;
use sisyphus_tools_core::mutation_paths::{
    extract_patch_write_paths, extract_shell_write_paths_from_value,
};
use sisyphus_types::{ExecutionMeasurement, ToolExecutor, TypesError};
use std::collections::HashSet;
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

/// 工具名去掉 `builtin:` 前缀（CLI 直接执行器 / Bridge 路由）。
fn tool_name(tool_id: &str) -> &str {
    tool_id.strip_prefix("builtin:").unwrap_or(tool_id)
}

/// 直接带顶层 `path` 参数的文件写入类 builtin 工具。
///
/// 只接受无前缀形式或 `builtin:` 前缀形式，避免把名称碰巧相同的
/// MCP/agent 工具误记成工作区文件变更。
fn is_direct_file_mutation(name: &str) -> bool {
    matches!(
        name,
        "file_write" | "file_edit" | "file_edit_all" | "scribe/apply_update"
    )
}

/// patch 类工具：路径可能来自嵌套对象或 unified diff 文本。
fn is_patch_mutation(name: &str) -> bool {
    matches!(name, "apply_patch" | "patch" | "file_patch")
}

/// shell 类工具：从命令字符串推断写路径。
fn is_shell_tool(name: &str) -> bool {
    matches!(name, "bash_exec" | "bash" | "shell" | "exec" | "sh")
}

fn record_if_mutated(context: &TeamContext, tool_id: &str, args: &[u8], succeeded: bool) {
    if !succeeded {
        return;
    }
    let name = tool_name(tool_id);
    let direct = is_direct_file_mutation(name);
    let patch = is_patch_mutation(name);
    let shell = is_shell_tool(name);
    if !direct && !patch && !shell {
        return;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(args) else {
        return;
    };
    let mut paths: Vec<String> = Vec::new();
    if direct {
        if let Some(path) = value.get("path").and_then(|p| p.as_str()) {
            paths.push(path.to_string());
        }
    }
    if patch {
        paths.extend(extract_patch_write_paths(&value));
    }
    if shell {
        paths.extend(extract_shell_write_paths_from_value(&value));
    }
    let mut seen = HashSet::new();
    for path in paths {
        if !seen.insert(path.clone()) {
            continue;
        }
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
    async fn records_patch_paths_from_nested_json_and_unified_diff() {
        let context = Arc::new(TeamContext::new());
        let executor = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: false }),
            context.clone(),
        );

        let nested = serde_json::to_vec(&json!({"patch": {"path": "src/lib.rs", "diff": "@@"}}))
            .expect("json");
        assert!(executor.execute("builtin:apply_patch", nested, 0).await.is_ok());

        let diff = serde_json::to_vec(&json!({
            "patch": "--- a/src/old.rs\n+++ b/src/new.rs\n@@ -1 +1 @@\n-a\n+b"
        }))
        .expect("json");
        assert!(executor.execute("patch", diff, 0).await.is_ok());

        let changes = source_paths(&context);
        let paths: Vec<&str> = changes.iter().map(|(path, _)| path.as_str()).collect();
        assert!(paths.contains(&"src/lib.rs"), "paths={paths:?}");
        assert!(paths.contains(&"src/old.rs"), "paths={paths:?}");
        assert!(paths.contains(&"src/new.rs"), "paths={paths:?}");
        assert!(changes
            .iter()
            .all(|(_, source)| source.as_deref() == Some("tool:file_mutation_sink")));
    }

    #[tokio::test]
    async fn records_shell_write_paths_only_for_successful_write_commands() {
        let context = Arc::new(TeamContext::new());
        let executor = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: false }),
            context.clone(),
        );

        let write = serde_json::to_vec(&json!({
            "command": "echo hi > src/out.rs && rm -f src/old.rs"
        }))
        .expect("json");
        assert!(executor.execute("builtin:bash_exec", write, 0).await.is_ok());

        let read_only =
            serde_json::to_vec(&json!({"command": "ls -la src && cat src/lib.rs"})).expect("json");
        assert!(executor.execute("bash_exec", read_only, 0).await.is_ok());

        let changes = source_paths(&context);
        let paths: Vec<&str> = changes.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(paths, vec!["src/out.rs", "src/old.rs"]);

        let failing = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: true }),
            context.clone(),
        );
        let write = serde_json::to_vec(&json!({"command": "touch src/never.rs"})).expect("json");
        assert!(failing.execute("builtin:bash_exec", write, 0).await.is_err());
        assert_eq!(
            context.workspace_changes().len(),
            2,
            "失败调用不得记录工作区变更"
        );
    }

    #[tokio::test]
    async fn records_scribe_apply_update_path() {
        let context = Arc::new(TeamContext::new());
        let executor = ContextFileMutationExecutor::new(
            Arc::new(EchoExecutor { fail: false }),
            context.clone(),
        );
        let args =
            serde_json::to_vec(&json!({"path": "docs/guide.md", "content": "x"})).expect("json");
        assert!(executor.execute("builtin:scribe/apply_update", args, 0).await.is_ok());
        let changes = source_paths(&context);
        assert_eq!(
            changes,
            vec![(
                "docs/guide.md".to_string(),
                Some("tool:file_mutation_sink".to_string())
            )]
        );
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
