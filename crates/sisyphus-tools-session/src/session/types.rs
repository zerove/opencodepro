//! Shared types for the session system.

use serde::{Deserialize, Serialize};
use sisyphus_tools_core::{ToolError, ToolResult};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

// 统一实现见 `sisyphus_types::time`；这里 re-export 保持既有调用路径。
pub use sisyphus_types::time::now_iso;

/// A single message in a session.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub role: String,
    pub content: String,
    pub created_at: String,
    pub estimated_tokens: u64,
    pub is_compressed: bool,
}

/// A conversation session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: u64,
    pub messages: Vec<Message>,
    pub metadata: HashMap<String, String>,
    /// Parent session ID for hierarchical (sub-agent) sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_session_id: Option<String>,
    /// Child session IDs spawned from this session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub child_session_ids: Vec<String>,
}

/// On-disk persistence for sessions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SessionStore {
    pub(super) sessions: HashMap<String, Session>,
    pub(super) next_seq: u64,
}

impl SessionStore {
    pub(super) fn empty() -> Self {
        Self {
            sessions: HashMap::new(),
            next_seq: 1,
        }
    }

    /// 宽松加载（只读路径用）：文件不存在安静返回空库；读失败/解析失败
    /// 发 `tracing::warn!`（含 path 与 error）后兜底返回空库，与
    /// `TodoStore::load_or_empty` 同口径。
    ///
    /// 损坏回空是**兜底而非正常语义**：只适用于 `session_list`/`session_get`
    /// 等只读呈现，避免静默退化把「文件损坏」伪装成「数据被清空」。
    /// 写路径（load 后紧跟 save）禁用本函数，改走 [`Self::load_strict`]：
    /// 否则损坏文件会被空库加新数据覆盖、历史无迹可循（决策 B）。
    pub(super) fn load_or_empty(path: &Path) -> Self {
        match Self::load_strict(path) {
            Ok(store) => store,
            Err(e) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %e,
                    "session store load failed; falling back to empty store (read-only fallback; write paths use load_strict)"
                );
                Self::empty()
            },
        }
    }

    /// 严格加载（写路径用）：文件不存在（如首次创建）返回空库；读失败
    /// 返回 `ToolError::Io`、解析失败返回 `ToolError::TodoError`（含 path
    /// 与原因），拒绝在损坏基础上继续 save 覆盖原文件。
    pub(super) fn load_strict(path: &Path) -> ToolResult<Self> {
        match fs::read_to_string(path) {
            Ok(content) => serde_json::from_str(&content).map_err(|e| {
                ToolError::TodoError(format!(
                    "session store corrupted, refusing to overwrite: {}: {e}",
                    path.display()
                ))
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::empty()),
            Err(e) => Err(ToolError::Io(e)),
        }
    }

    pub(super) fn save(&self, path: &Path) -> ToolResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(ToolError::Io)?;
        }
        let content = serde_json::to_string_pretty(self)
            .map_err(|e| ToolError::TodoError(format!("serialize failed: {e}")))?;
        fs::write(path, content).map_err(ToolError::Io)
    }
}

/// Checkpoint for session interrupt recovery.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCheckpoint {
    pub session_id: String,
    pub last_message_idx: usize,
    pub timestamp: String,
    pub metadata: HashMap<String, String>,
}

/// Strategy for session compression.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CompressStrategy {
    /// Compress if total token count exceeds the given threshold.
    Threshold(u64),
}

impl Default for CompressStrategy {
    fn default() -> Self {
        Self::Threshold(32000)
    }
}

// ── Private helpers ───────────────────────────────────────────────────────

/// Simple heuristic for token estimation: 1 token ≈ 4 characters.
pub(super) fn estimate_tokens(text: &str) -> u64 {
    (text.len() as u64).div_ceil(4)
}

pub(super) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_or_empty_missing_file_returns_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sessions.json");
        let store = SessionStore::load_or_empty(&path);
        assert!(store.sessions.is_empty());
        assert_eq!(store.next_seq, 1);
        // 严格加载对不存在文件同样回空（首次创建语义）。
        let strict = SessionStore::load_strict(&path).expect("strict missing");
        assert!(strict.sessions.is_empty());
    }

    #[test]
    fn load_or_empty_corrupt_returns_empty_and_strict_errs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sessions.json");
        fs::write(&path, "{not json").expect("write corrupt");
        let store = SessionStore::load_or_empty(&path);
        assert!(store.sessions.is_empty());
        assert!(SessionStore::load_strict(&path).is_err());
    }

    #[test]
    fn store_roundtrip_preserves_data() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sessions.json");
        let mut store = SessionStore::empty();
        store.next_seq = 2;
        store.sessions.insert(
            "ses_1".to_string(),
            Session {
                id: "ses_1".to_string(),
                name: "alpha".to_string(),
                created_at: "t0".to_string(),
                updated_at: "t1".to_string(),
                message_count: 0,
                messages: Vec::new(),
                metadata: HashMap::new(),
                parent_session_id: None,
                child_session_ids: Vec::new(),
            },
        );
        store.save(&path).expect("save");
        let loaded = SessionStore::load_or_empty(&path);
        assert_eq!(loaded.next_seq, 2);
        assert_eq!(loaded.sessions.get("ses_1").expect("ses_1").name, "alpha");
        let strict = SessionStore::load_strict(&path).expect("strict ok");
        assert_eq!(strict.sessions.len(), 1);
    }
}
