use serde::{Deserialize, Serialize};
use sisyphus_tools_core::{ToolError, ToolResult};
use sisyphus_types::time::now_iso;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Todo Item.
pub struct TodoItem {
    pub id: String,
    pub content: String,
    pub status: TodoStatus,
    pub priority: TodoPriority,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Todo Status.
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Todo Priority.
pub enum TodoPriority {
    Low,
    Medium,
    High,
}

impl std::fmt::Display for TodoStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TodoStatus::Pending => write!(f, "pending"),
            TodoStatus::InProgress => write!(f, "in_progress"),
            TodoStatus::Completed => write!(f, "completed"),
            TodoStatus::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::str::FromStr for TodoStatus {
    type Err = ToolError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(TodoStatus::Pending),
            "in_progress" => Ok(TodoStatus::InProgress),
            "completed" => Ok(TodoStatus::Completed),
            "cancelled" => Ok(TodoStatus::Cancelled),
            _ => Err(ToolError::TodoError(format!("invalid status: {s}"))),
        }
    }
}

impl std::fmt::Display for TodoPriority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TodoPriority::Low => write!(f, "low"),
            TodoPriority::Medium => write!(f, "medium"),
            TodoPriority::High => write!(f, "high"),
        }
    }
}

impl std::str::FromStr for TodoPriority {
    type Err = ToolError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "low" => Ok(TodoPriority::Low),
            "medium" => Ok(TodoPriority::Medium),
            "high" => Ok(TodoPriority::High),
            _ => Err(ToolError::TodoError(format!("invalid priority: {s}"))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TodoStore {
    items: HashMap<String, TodoItem>,
    next_seq: u64,
}

impl TodoStore {
    fn empty() -> Self {
        Self {
            items: HashMap::new(),
            next_seq: 1,
        }
    }

    fn load_strict(path: &Path) -> ToolResult<Self> {
        match fs::read_to_string(path) {
            Ok(content) => serde_json::from_str(&content).map_err(|e| {
                ToolError::TodoError(format!(
                    "todo store corrupted, refusing to overwrite: {}: {e}",
                    path.display()
                ))
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::empty()),
            Err(e) => Err(ToolError::Io(e)),
        }
    }

    fn load_or_empty(path: &Path) -> Self {
        // 只读路径兜底：保留空结构回退（签名不返回 Result），但留下明确日志，
        // 不静默伪装成「数据被清空」。写路径必须走 load_strict 拒绝覆盖。
        match Self::load_strict(path) {
            Ok(store) => store,
            Err(e) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "todo store load failed; falling back to empty store"
                );
                Self::empty()
            },
        }
    }

    fn save(&self, path: &Path) -> ToolResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(ToolError::Io)?;
        }
        let content = serde_json::to_string_pretty(self)
            .map_err(|e| ToolError::TodoError(format!("serialize failed: {e}")))?;
        // 原子写：避免并发读看到半截 JSON（解析失败会被 load_or_empty 静默当成空列表）
        crate::atomic_write::write_atomic(path, content.as_bytes()).map_err(ToolError::Io)
    }
}

/// Todo add.
pub fn todo_add(path: &Path, content: &str, priority: TodoPriority) -> ToolResult<TodoItem> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = TodoStore::load_strict(path)?;
    let id = format!("todo-{:x}", NEXT_ID.fetch_add(1, Ordering::SeqCst));
    let now = now_iso();
    let item = TodoItem {
        id: id.clone(),
        content: content.to_string(),
        status: TodoStatus::Pending,
        priority,
        created_at: now.clone(),
        updated_at: now,
    };
    store.items.insert(id.clone(), item.clone());
    store.save(path)?;
    Ok(item)
}

/// Todo list.
pub fn todo_list(path: &Path, status_filter: Option<TodoStatus>) -> ToolResult<Vec<TodoItem>> {
    let store = TodoStore::load_or_empty(path);
    let mut items: Vec<_> = store.items.into_values().collect();
    if let Some(ref status) = status_filter {
        items.retain(|i| i.status.to_string() == status.to_string());
    }
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(items)
}

/// Todo update.
pub fn todo_update(
    path: &Path,
    id: &str,
    content: Option<&str>,
    status: Option<TodoStatus>,
    priority: Option<TodoPriority>,
) -> ToolResult<TodoItem> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = TodoStore::load_strict(path)?;
    let item = store
        .items
        .get_mut(id)
        .ok_or_else(|| ToolError::TodoError(format!("todo not found: {id}")))?;

    if let Some(c) = content {
        item.content = c.to_string();
    }
    if let Some(s) = status {
        item.status = s;
    }
    if let Some(p) = priority {
        item.priority = p;
    }
    item.updated_at = now_iso();
    let result = item.clone();
    store.save(path)?;
    Ok(result)
}

/// Todo delete.
pub fn todo_delete(path: &Path, id: &str) -> ToolResult<()> {
    let _lock = crate::atomic_write::StorageLock::acquire_default(path)?;
    let mut store = TodoStore::load_strict(path)?;
    if store.items.remove(id).is_none() {
        return Err(ToolError::TodoError(format!("todo not found: {id}")));
    }
    store.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn fresh_db() -> (TempDir, std::path::PathBuf) {
        let dir = TempDir::new().expect("create temp dir");
        let path = dir.path().join("todos.json");
        (dir, path)
    }

    #[test]
    fn test_todo_add_and_list() {
        let (_d, path) = fresh_db();
        let item = todo_add(&path, "test task", TodoPriority::High).unwrap();
        assert_eq!(item.content, "test task");
        assert!(matches!(item.status, TodoStatus::Pending));
        assert_eq!(item.priority.to_string(), "high");

        let items = todo_list(&path, None).unwrap();
        assert_eq!(items.len(), 1);
    }

    #[test]
    fn test_todo_add_low_priority() {
        let (_d, path) = fresh_db();
        let item = todo_add(&path, "low task", TodoPriority::Low).unwrap();
        assert_eq!(item.priority.to_string(), "low");
    }

    #[test]
    fn test_todo_list_filter_by_status() {
        let (_d, path) = fresh_db();
        todo_add(&path, "task 1", TodoPriority::Medium).unwrap();
        let item2 = todo_add(&path, "task 2", TodoPriority::Medium).unwrap();
        todo_update(&path, &item2.id, None, Some(TodoStatus::Completed), None).unwrap();

        let pending = todo_list(&path, Some(TodoStatus::Pending)).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].content, "task 1");

        let completed = todo_list(&path, Some(TodoStatus::Completed)).unwrap();
        assert_eq!(completed.len(), 1);
        assert_eq!(completed[0].content, "task 2");
    }

    #[test]
    fn test_todo_list_empty_db() {
        let (_d, path) = fresh_db();
        let items = todo_list(&path, None).unwrap();
        assert!(items.is_empty());
    }

    #[test]
    fn test_todo_update_content_and_status() {
        let (_d, path) = fresh_db();
        let item = todo_add(&path, "old content", TodoPriority::Low).unwrap();

        let updated = todo_update(
            &path,
            &item.id,
            Some("new content"),
            Some(TodoStatus::InProgress),
            None,
        )
        .unwrap();
        assert_eq!(updated.content, "new content");
        assert!(matches!(updated.status, TodoStatus::InProgress));

        // Verify persistence
        let items = todo_list(&path, None).unwrap();
        let found = items.iter().find(|i| i.id == item.id).unwrap();
        assert_eq!(found.content, "new content");
    }

    #[test]
    fn test_todo_update_not_found() {
        let (_d, path) = fresh_db();
        let result = todo_update(&path, "nonexistent", None, None, None);
        assert!(matches!(result.unwrap_err(), ToolError::TodoError(_)));
    }

    #[test]
    fn test_todo_delete() {
        let (_d, path) = fresh_db();
        let item = todo_add(&path, "delete me", TodoPriority::Medium).unwrap();
        todo_delete(&path, &item.id).unwrap();
        let items = todo_list(&path, None).unwrap();
        assert!(items.is_empty());
    }

    #[test]
    fn test_todo_delete_not_found() {
        let (_d, path) = fresh_db();
        let result = todo_delete(&path, "ghost");
        assert!(matches!(result.unwrap_err(), ToolError::TodoError(_)));
    }

    #[test]
    fn test_todo_status_display_and_parse() {
        assert_eq!(TodoStatus::Pending.to_string(), "pending");
        assert_eq!(TodoStatus::InProgress.to_string(), "in_progress");
        assert_eq!(TodoStatus::Completed.to_string(), "completed");
        assert_eq!(TodoStatus::Cancelled.to_string(), "cancelled");

        assert!(matches!(
            "pending".parse::<TodoStatus>().unwrap(),
            TodoStatus::Pending
        ));
        assert!("invalid".parse::<TodoStatus>().is_err());
    }

    #[test]
    fn test_todo_priority_display_and_parse() {
        assert_eq!(TodoPriority::Low.to_string(), "low");
        assert_eq!(TodoPriority::Medium.to_string(), "medium");
        assert_eq!(TodoPriority::High.to_string(), "high");

        assert!(matches!(
            "high".parse::<TodoPriority>().unwrap(),
            TodoPriority::High
        ));
        assert!("urgent".parse::<TodoPriority>().is_err());
    }

    #[test]
    fn test_todo_update_priority() {
        let (_d, path) = fresh_db();
        let item = todo_add(&path, "task", TodoPriority::Low).unwrap();
        let updated = todo_update(&path, &item.id, None, None, Some(TodoPriority::High)).unwrap();
        assert_eq!(updated.priority.to_string(), "high");
    }

    #[test]
    fn test_todo_list_multiple_items() {
        let (_d, path) = fresh_db();
        let _a = todo_add(&path, "first", TodoPriority::Low).unwrap();
        let _b = todo_add(&path, "second", TodoPriority::Medium).unwrap();
        let _c = todo_add(&path, "third", TodoPriority::High).unwrap();
        let items = todo_list(&path, None).unwrap();
        assert_eq!(items.len(), 3);
        // Verify all IDs are unique
        let mut ids: Vec<_> = items.iter().map(|i| i.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }

    #[test]
    fn test_todo_serde_roundtrip() {
        let item = TodoItem {
            id: "test-1".into(),
            content: "payload".into(),
            status: TodoStatus::InProgress,
            priority: TodoPriority::Medium,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-06-01T00:00:00.000Z".into(),
        };
        let json = serde_json::to_string(&item).unwrap();
        let back: TodoItem = serde_json::from_str(&json).unwrap();
        assert_eq!(back.id, "test-1");
        assert_eq!(back.content, "payload");
        assert!(matches!(back.status, TodoStatus::InProgress));
    }

    #[test]
    fn test_load_strict_missing_file_returns_empty() {
        let (_d, path) = fresh_db();
        assert!(!path.exists());
        let store = TodoStore::load_strict(&path).unwrap();
        assert!(store.items.is_empty());
        assert_eq!(store.next_seq, 1);
        // load_or_empty 对缺失同样回空（只读路径兼容）
        assert!(TodoStore::load_or_empty(&path).items.is_empty());
    }

    #[test]
    fn test_load_strict_corrupted_returns_err_and_fallback_empty() {
        let (_d, path) = fresh_db();
        fs::write(&path, "not json {{{").unwrap();
        let err = TodoStore::load_strict(&path).unwrap_err();
        match &err {
            ToolError::TodoError(msg) => {
                assert!(msg.contains("refusing to overwrite"), "unexpected: {msg}");
                assert!(
                    msg.contains(&path.display().to_string()),
                    "path missing: {msg}"
                );
            },
            other => panic!("expected TodoError, got {other:?}"),
        }
        // 只读兜底不 panic、回空
        assert!(TodoStore::load_or_empty(&path).items.is_empty());
        assert!(todo_list(&path, None).unwrap().is_empty());
    }

    #[test]
    fn test_load_strict_roundtrip_preserves_items() {
        let (_d, path) = fresh_db();
        let item = todo_add(&path, "persist me", TodoPriority::Medium).unwrap();
        let store = TodoStore::load_strict(&path).unwrap();
        assert_eq!(store.items.len(), 1);
        assert_eq!(store.items[&item.id].content, "persist me");
        let again = TodoStore::load_strict(&path).unwrap();
        assert_eq!(again.items.len(), 1);
    }

    #[test]
    fn test_write_path_rejects_corrupted_store_without_overwriting() {
        let (_d, path) = fresh_db();
        let corrupted = "corrupted-not-json";
        fs::write(&path, corrupted).unwrap();
        // todo_add 是写路径（三条同口径，此处抽样一条断言不覆盖）
        match todo_add(&path, "must not overwrite", TodoPriority::Low) {
            Err(ToolError::TodoError(msg)) => {
                assert!(msg.contains("refusing to overwrite"), "unexpected: {msg}")
            },
            other => panic!("expected TodoError refusal, got {other:?}"),
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), corrupted);
        // todo_update / todo_delete 同走 load_strict，亦拒绝且不覆盖
        assert!(matches!(
            todo_update(&path, "any", None, None, None).unwrap_err(),
            ToolError::TodoError(_)
        ));
        assert!(matches!(
            todo_delete(&path, "any").unwrap_err(),
            ToolError::TodoError(_)
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), corrupted);
    }

    #[test]
    fn test_concurrent_todo_add_no_lost_updates() {
        let (_d, path) = fresh_db();
        std::thread::scope(|scope| {
            for t in 0..2 {
                let path_ref = &path;
                scope.spawn(move || {
                    for i in 0..20 {
                        todo_add(
                            path_ref,
                            &format!("thread-{t}-item-{i}"),
                            TodoPriority::Medium,
                        )
                        .expect("concurrent todo_add");
                    }
                });
            }
        });
        let items = todo_list(&path, None).unwrap();
        assert_eq!(items.len(), 40, "并发写入不得丢更新");
        let mut ids: Vec<_> = items.iter().map(|i| i.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 40, "id 全唯一");
        let lock_path = crate::atomic_write::StorageLock::lock_path_for(&path);
        assert_eq!(
            lock_path.file_name().unwrap().to_string_lossy(),
            "todos.json.lock"
        );
        assert!(
            !lock_path.exists(),
            "todos.json.lock 不应残留: {lock_path:?}"
        );
    }

    #[test]
    fn test_now_iso_format() {
        let ts = now_iso();
        // ISO 8601 basic check: YYYY-MM-DDTHH:MM:SS.sssZ
        assert!(ts.len() >= 24, "timestamp too short: {ts}");
        assert!(ts.ends_with('Z'), "should end with Z: {ts}");
        assert_eq!(&ts[4..5], "-", "expected dash at pos 4: {ts}");
        assert_eq!(&ts[7..8], "-", "expected dash at pos 7: {ts}");
        assert_eq!(&ts[10..11], "T", "expected T at pos 10: {ts}");
    }
}
