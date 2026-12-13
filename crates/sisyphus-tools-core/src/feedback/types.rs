//! Shared types for the Feedback module.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::fs;

use crate::ToolResult;

/// Feedback entry for an agent's response correction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Feedback {
    pub agent_id: String,
    pub original_request: String,
    pub original_output: String,
    pub corrected_output: String,
    pub timestamp: i64,
    pub tags: Vec<String>,
}

impl Feedback {
    /// New.
    pub fn new(
        agent_id: String,
        original_request: String,
        original_output: String,
        corrected_output: String,
        tags: Vec<String>,
    ) -> Self {
        Self {
            agent_id,
            original_request,
            original_output,
            corrected_output,
            timestamp: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
                as i64,
            tags,
        }
    }
}

/// Persistent store for feedback entries, one JSON file per agent.
pub struct FeedbackStore {
    base_path: PathBuf,
}

impl FeedbackStore {
    /// Open (or create) a feedback store at `path`.
    pub fn new<P: AsRef<Path>>(path: P) -> Self {
        Self {
            base_path: path.as_ref().to_path_buf(),
        }
    }

    /// Default dir.
    pub fn default_dir() -> Self {
        Self::new(".omo/feedback")
    }

    fn get_file_path(&self, agent_id: &str) -> PathBuf {
        self.base_path.join(format!("{agent_id}.json"))
    }

    /// Save feedback.
    pub async fn save_feedback(&self, feedback: Feedback) -> ToolResult<()> {
        if !self.base_path.exists() {
            fs::create_dir_all(&self.base_path).await?;
        }

        let path = self.get_file_path(&feedback.agent_id);

        let mut feedbacks = self.load_all_for_agent(&feedback.agent_id).await?;
        feedbacks.push(feedback);

        let json = serde_json::to_string_pretty(&feedbacks).map_err(std::io::Error::other)?;

        atomic_write(&path, json).await?;
        Ok(())
    }

    /// Load all for agent.
    pub async fn load_all_for_agent(&self, agent_id: &str) -> ToolResult<Vec<Feedback>> {
        let path = self.get_file_path(agent_id);
        if !path.exists() {
            return Ok(Vec::new());
        }

        let content = fs::read_to_string(&path).await?;
        let feedbacks: Vec<Feedback> = match serde_json::from_str(&content) {
            Ok(v) => v,
            Err(e) => {
                quarantine_corrupt_file(&path, agent_id, &e.to_string()).await;
                return Ok(Vec::new());
            },
        };

        Ok(feedbacks)
    }

    /// Get recent feedback.
    pub async fn get_recent_feedback(
        &self,
        agent_id: &str,
        limit: usize,
    ) -> ToolResult<Vec<Feedback>> {
        let mut feedbacks = self.load_all_for_agent(agent_id).await?;

        // Sort by timestamp descending
        feedbacks.sort_by_key(|a| std::cmp::Reverse(a.timestamp));

        let result = feedbacks.into_iter().take(limit).collect();
        Ok(result)
    }

    /// Query feedback.
    pub async fn query_feedback(
        &self,
        query: &str,
        tags: Option<Vec<String>>,
    ) -> ToolResult<Vec<Feedback>> {
        if !self.base_path.exists() {
            return Ok(Vec::new());
        }

        let mut all_feedbacks = Vec::new();
        let mut entries = fs::read_dir(&self.base_path).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("json") {
                let content = fs::read_to_string(&path).await?;
                let feedbacks: Vec<Feedback> = match serde_json::from_str(&content) {
                    Ok(v) => v,
                    Err(e) => {
                        let agent_id =
                            path.file_stem().and_then(|s| s.to_str()).unwrap_or("unknown");
                        quarantine_corrupt_file(&path, agent_id, &e.to_string()).await;
                        continue;
                    },
                };
                all_feedbacks.extend(feedbacks);
            }
        }

        let query_lower = query.to_lowercase();
        let filtered = all_feedbacks
            .into_iter()
            .filter(|f| {
                let matches_query = f.original_request.to_lowercase().contains(&query_lower)
                    || f.original_output.to_lowercase().contains(&query_lower)
                    || f.corrected_output.to_lowercase().contains(&query_lower);

                let matches_tags = if let Some(ref required_tags) = tags {
                    required_tags.iter().all(|t| f.tags.contains(t))
                } else {
                    true
                };

                matches_query && matches_tags
            })
            .collect();

        Ok(filtered)
    }
}

/// 损坏文件隔离：同目录改名为 `<agent_id>.corrupt-<pid>-<纳秒>.bak`。
/// rename 失败仅 warn（标准错误输出）不阻断，调用方按空反馈继续。
async fn quarantine_corrupt_file(path: &Path, agent_id: &str, error: &str) {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let nanos =
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let bak = parent.join(format!(
        "{agent_id}.corrupt-{}-{nanos}.bak",
        std::process::id()
    ));
    match fs::rename(path, &bak).await {
        Ok(()) => eprintln!(
            "warn: feedback file for agent {agent_id} is corrupt: {error}; quarantined to {}",
            bak.display()
        ),
        Err(e) => eprintln!(
            "warn: feedback file for agent {agent_id} is corrupt: {error}; quarantine rename to {} failed: {e}",
            bak.display()
        ),
    }
}

/// 原子写：同目录临时文件写满后 rename 覆盖目标，失败清理临时文件。
///
/// Windows 上目标被占用时 rename 可能失败（占用 / 已存在），降级为直写目标
/// （与旧行为一致，不比改造前更差）。父目录须已存在（保持 `save_feedback`
/// 现行为：调用方先建父目录）。
async fn atomic_write<P: AsRef<Path>, C: AsRef<[u8]>>(path: P, contents: C) -> std::io::Result<()> {
    let path = path.as_ref();
    let contents = contents.as_ref();
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("feedback.json");
    let nanos =
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}-{nanos}", std::process::id()));

    let write_result = async {
        fs::write(&tmp_path, contents).await?;
        match fs::rename(&tmp_path, path).await {
            Ok(()) => Ok(()),
            Err(rename_err) if cfg!(target_os = "windows") => {
                let _ = fs::remove_file(&tmp_path).await;
                fs::write(path, contents).await.map_err(|_| rename_err)
            },
            Err(e) => Err(e),
        }
    }
    .await;

    if write_result.is_err() {
        let _ = fs::remove_file(&tmp_path).await;
    }
    write_result
}
