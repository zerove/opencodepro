//! Sisyphus Knowledge Management system for cognitive asset sedimentation.
//!
//! Provides [`KnowledgeGraph`] for in-memory graph-based asset storage and
//! [`AssetManager`] for async CRUD, persistence, and intelligent retrieval.

use metrics::counter;
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::EdgeRef;
use serde::{Deserialize, Serialize};
pub use sisyphus_types::asset::{AssetKind, AssetRelation, CognitiveAsset, RelationType};
use sisyphus_types::tools::ToolSpec;
use std::collections::HashMap;
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::RwLock;

// ── Errors ───────────────────────────────────────────────────────────────

#[derive(Error, Debug)]
/// Knowledge Error.
pub enum KnowledgeError {
    #[error("Asset not found: {0}")]
    AssetNotFound(String),
    #[error("Asset already exists: {0}")]
    AssetAlreadyExists(String),
    #[error("Storage error: {0}")]
    StorageError(String),
    #[error("Internal error: {0}")]
    Internal(String),
}

// ── Persistence snapshot ─────────────────────────────────────────────────

/// Serializable snapshot of the entire knowledge graph for disk persistence.
#[derive(Serialize, Deserialize)]
pub struct KnowledgeSnapshot {
    assets: Vec<CognitiveAsset>,
    relations: Vec<AssetRelation>,
}

// ── KnowledgeGraph ───────────────────────────────────────────────────────

/// Knowledge Graph.
pub struct KnowledgeGraph {
    graph: DiGraph<String, RelationType>,
    node_map: HashMap<String, NodeIndex>,
    assets: HashMap<String, CognitiveAsset>,
}

impl Default for KnowledgeGraph {
    fn default() -> Self {
        Self::new()
    }
}

impl KnowledgeGraph {
    /// Create an empty in-memory [`KnowledgeGraph`] (no assets, no relations).
    pub fn new() -> Self {
        Self {
            graph: DiGraph::new(),
            node_map: HashMap::new(),
            assets: HashMap::new(),
        }
    }

    /// Insert `asset` into the graph.
    ///
    /// # Errors
    /// Returns [`KnowledgeError::AssetAlreadyExists`] if an asset with the same ID already exists.
    pub fn add_asset(&mut self, asset: CognitiveAsset) -> Result<(), KnowledgeError> {
        let id = asset.id.clone();
        if self.assets.contains_key(&id) {
            return Err(KnowledgeError::AssetAlreadyExists(id));
        }
        let node_idx = self.graph.add_node(id.clone());
        self.node_map.insert(id.clone(), node_idx);
        self.assets.insert(id, asset);
        Ok(())
    }

    /// Add a directed `rel` from `from_id` to `to_id`.
    ///
    /// # Errors
    /// Returns [`KnowledgeError::AssetNotFound`] if either endpoint is not in the graph.
    pub fn add_relation(&mut self, rel: AssetRelation) -> Result<(), KnowledgeError> {
        let from_idx = self
            .node_map
            .get(&rel.from_id)
            .ok_or_else(|| KnowledgeError::AssetNotFound(rel.from_id.clone()))?;
        let to_idx = self
            .node_map
            .get(&rel.to_id)
            .ok_or_else(|| KnowledgeError::AssetNotFound(rel.to_id.clone()))?;

        self.graph.add_edge(*from_idx, *to_idx, rel.relation_type);
        Ok(())
    }

    /// Look up an asset by `id`. Returns `None` if no such asset exists.
    pub fn get_asset(&self, id: &str) -> Option<&CognitiveAsset> {
        self.assets.get(id)
    }

    /// Return all assets of a given `kind` (Tool / SOP / Insight / Constraint).
    pub fn find_assets_by_kind(&self, kind: AssetKind) -> Vec<&CognitiveAsset> {
        self.assets
            .values()
            .filter(|a| std::mem::discriminant(&a.kind) == std::mem::discriminant(&kind))
            .collect()
    }

    /// Return outgoing neighbors of `id` connected by an edge of type `rel_type`.
    ///
    /// Returns an empty `Vec` if the asset does not exist or has no outgoing
    /// edges of that type.
    pub fn get_related_assets(&self, id: &str, rel_type: RelationType) -> Vec<&CognitiveAsset> {
        let Some(node_idx) = self.node_map.get(id) else {
            return vec![];
        };

        self.graph
            .edges(*node_idx)
            .filter(|e| std::mem::discriminant(e.weight()) == std::mem::discriminant(&rel_type))
            .filter_map(|e| {
                let target_id = &self.graph[e.target()];
                self.assets.get(target_id)
            })
            .collect()
    }

    /// Serialize the graph to a JSON-serializable snapshot.
    pub fn to_snapshot(&self) -> KnowledgeSnapshot {
        let assets: Vec<CognitiveAsset> = self.assets.values().cloned().collect();

        // Reconstruct relations from the petgraph
        let mut relations = Vec::new();
        for edge in self.graph.edge_indices() {
            if let Some((from_idx, to_idx)) = self.graph.edge_endpoints(edge) {
                let from_id = self.graph[from_idx].clone();
                let to_id = self.graph[to_idx].clone();
                let rel_type = self.graph[edge].clone();
                relations.push(AssetRelation {
                    from_id,
                    to_id,
                    relation_type: rel_type,
                    weight: 1.0, // default weight
                });
            }
        }

        KnowledgeSnapshot { assets, relations }
    }

    /// Reconstruct from a snapshot.
    pub fn from_snapshot(snapshot: KnowledgeSnapshot) -> Self {
        let mut graph = KnowledgeGraph::new();
        for asset in snapshot.assets {
            // 快照是持久化产物，重复 id 意味着落盘数据已损；保留首次出现的
            // 资产并忽略后续重复项，不中断载入（与下方 relation 的容错一致）。
            let _ = graph.add_asset(asset);
        }
        for rel in snapshot.relations {
            let _ = graph.add_relation(rel); // ignore missing refs in snapshot
        }
        graph
    }

    /// Return the number of assets currently in the graph.
    pub fn asset_count(&self) -> usize {
        self.assets.len()
    }

    /// Return the total number of relations (edges) in the graph.
    pub fn relation_count(&self) -> usize {
        self.graph.edge_count()
    }
}

// ── AssetManager ─────────────────────────────────────────────────────────

/// Asset Manager.
pub struct AssetManager {
    graph: Arc<RwLock<KnowledgeGraph>>,
    storage_path: std::path::PathBuf,
    /// 图内容版本号：每次 mutation 递增，用于跳过无变更的全量落盘。
    version: std::sync::atomic::AtomicU64,
    /// 上次成功落盘时的版本号。
    persisted_version: std::sync::atomic::AtomicU64,
}

impl AssetManager {
    /// Create an [`AssetManager`] backed by an in-memory graph persisted to `storage_path`.
    ///
    /// Call [`Self::load`] to populate the graph from disk on startup,
    /// and [`Self::save`] periodically to persist changes.
    pub fn new(storage_path: std::path::PathBuf) -> Self {
        Self {
            graph: Arc::new(RwLock::new(KnowledgeGraph::new())),
            storage_path,
            version: std::sync::atomic::AtomicU64::new(0),
            persisted_version: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// 启动带有后台防抖自动落盘的 AssetManager 任务（例如每隔 5 秒检查一次 dirty 并静默落盘）。
    pub fn spawn_auto_save_loop(
        self: Arc<Self>,
        interval: std::time::Duration,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            loop {
                ticker.tick().await;
                if self.is_dirty() {
                    if let Err(e) = self.save_if_dirty().await {
                        tracing::warn!(error = %e, "Background auto-save failed");
                    }
                }
            }
        })
    }

    /// 当前图内容版本号；每次 mutation 递增。
    pub fn version(&self) -> u64 {
        self.version.load(std::sync::atomic::Ordering::Acquire)
    }

    /// 是否存在尚未落盘的变更。
    pub fn is_dirty(&self) -> bool {
        self.version() != self.persisted_version.load(std::sync::atomic::Ordering::Acquire)
    }

    /// 仅在存在未落盘变更时写盘；无变更时零 IO 直接返回。
    pub async fn save_if_dirty(&self) -> Result<(), KnowledgeError> {
        if self.is_dirty() {
            self.save().await?;
        }
        Ok(())
    }

    /// 标记图内容已变更。
    fn mark_dirty(&self) {
        self.version.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }

    /// Persist the knowledge graph to disk as JSON.
    ///
    /// 写入策略：
    /// - 版本号未变（无 mutation）时直接返回，不产生任何文件 IO。
    /// - 否则先写同目录临时文件，`sync_all` 后 `rename` 原子替换目标路径。
    ///   直接覆盖目标文件会在崩溃/断电时留下截断 JSON，下次 [`Self::load`]
    ///   只能报 `StorageError`（见 `test_load_corrupted_file` 固化的行为）。
    /// - 序列化用紧凑格式：pretty 打印的体积与耗时在数千资产量级都明显更高，
    ///   而持久化产物不需要人类可读的缩进。
    pub async fn save(&self) -> Result<(), KnowledgeError> {
        let target_version = self.version();
        if target_version == self.persisted_version.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(());
        }

        let graph = self.graph.read().await;
        let snapshot = graph.to_snapshot();
        drop(graph);

        let json = serde_json::to_vec(&snapshot).map_err(|e| {
            KnowledgeError::StorageError(format!(
                "failed to serialize knowledge graph for storage at {}: {}",
                self.storage_path.display(),
                e
            ))
        })?;

        // Ensure parent directory exists
        if let Some(parent) = self.storage_path.parent() {
            // tokio::fs 而非 std::fs：这两个方法在 async 上下文里被调用，
            // 同步文件 I/O 会阻塞 runtime worker 线程（大图快照的写入尤其明显）。
            tokio::fs::create_dir_all(parent).await.map_err(|e| {
                KnowledgeError::StorageError(format!(
                    "failed to create parent directory for storage at {}: {}",
                    self.storage_path.display(),
                    e
                ))
            })?;
        }

        // 临时文件名带 pid 与版本号：并发实例与同一实例的重复 save 不会互踩。
        let tmp_path = self.storage_path.with_extension(format!(
            "tmp-{}-{}.json",
            std::process::id(),
            target_version
        ));

        {
            use tokio::io::AsyncWriteExt;
            let mut file = tokio::fs::File::create(&tmp_path).await.map_err(|e| {
                KnowledgeError::StorageError(format!(
                    "failed to create temporary storage file at {} (for {}): {}",
                    tmp_path.display(),
                    self.storage_path.display(),
                    e
                ))
            })?;
            file.write_all(&json).await.map_err(|e| {
                KnowledgeError::StorageError(format!(
                    "failed to write temporary storage file at {} (for {}): {}",
                    tmp_path.display(),
                    self.storage_path.display(),
                    e
                ))
            })?;
            // 先 sync 再 rename：否则掉电后 rename 可能先落盘而数据未落盘。
            file.sync_all().await.map_err(|e| {
                KnowledgeError::StorageError(format!(
                    "failed to sync temporary storage file at {} (for {}): {}",
                    tmp_path.display(),
                    self.storage_path.display(),
                    e
                ))
            })?;
        }

        tokio::fs::rename(&tmp_path, &self.storage_path).await.map_err(|e| {
            KnowledgeError::StorageError(format!(
                "failed to replace storage at {} from temporary file {}: {}",
                self.storage_path.display(),
                tmp_path.display(),
                e
            ))
        })?;

        // 只在落盘成功后推进已落盘版本；失败时保持 dirty 以便重试。
        self.persisted_version.store(target_version, std::sync::atomic::Ordering::Release);
        tracing::debug!(path = %self.storage_path.display(), version = target_version, "Knowledge graph successfully persisted");

        Ok(())
    }

    /// Load the knowledge graph from disk.
    ///
    /// # Errors
    /// - 文件不存在时返回 `Ok` 并保留空图（首次启动语义不变）。
    /// - 文件存在但探测存在性、读取或 JSON 解析失败时，返回带完整
    ///   `storage_path`（display）与原始错误的 [`KnowledgeError::StorageError`]
    ///   上抛；真实损坏不会被空图吞没，调用方能据此定位具体文件排查。
    pub async fn load(&self) -> Result<(), KnowledgeError> {
        match tokio::fs::try_exists(&self.storage_path).await {
            Ok(false) => return Ok(()), // no file yet, start fresh
            Ok(true) => {},
            Err(e) => {
                return Err(KnowledgeError::StorageError(format!(
                    "failed to probe knowledge storage at {}: {}",
                    self.storage_path.display(),
                    e
                )));
            },
        }

        let json = tokio::fs::read_to_string(&self.storage_path).await.map_err(|e| {
            KnowledgeError::StorageError(format!(
                "failed to read knowledge storage at {}: {}",
                self.storage_path.display(),
                e
            ))
        })?;

        let snapshot: KnowledgeSnapshot = serde_json::from_str(&json).map_err(|e| {
            KnowledgeError::StorageError(format!(
                "failed to parse knowledge storage at {}: {}",
                self.storage_path.display(),
                e
            ))
        })?;

        let mut graph = self.graph.write().await;
        *graph = KnowledgeGraph::from_snapshot(snapshot);
        drop(graph);

        // load 成功代表当前内存状态已与磁盘对齐，重置 dirty 标记。
        let loaded_version = self.version();
        self.persisted_version.store(loaded_version, std::sync::atomic::Ordering::Release);

        Ok(())
    }

    /// Persist a single asset under `id`, derived from the `AssetContent` variant.
    ///
    /// The asset's `kind` is inferred from the content variant; `confidence`
    /// is currently recorded but not used for ranking.
    pub async fn save_asset(
        &self,
        id: &str,
        name: String,
        content: sisyphus_types::asset::AssetContent,
        _confidence: f32,
    ) -> Result<(), KnowledgeError> {
        let (kind, description) = match &content {
            sisyphus_types::asset::AssetContent::Tool(_) => {
                (AssetKind::Tool, "Sedimented tool".into())
            },
            sisyphus_types::asset::AssetContent::SOP(_) => {
                (AssetKind::SOP, "Sedimented SOP".into())
            },
            sisyphus_types::asset::AssetContent::Insight(i) => {
                (AssetKind::Insight, i.observation.clone())
            },
            sisyphus_types::asset::AssetContent::Constraint(c) => {
                (AssetKind::Constraint, c.description.clone())
            },
        };
        let asset = CognitiveAsset {
            id: id.to_string(),
            kind,
            name,
            description,
            content,
            metadata: std::collections::HashMap::new(),
            version: 1,
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        };

        let mut graph = self.graph.write().await;
        graph.add_asset(asset)?;
        drop(graph);

        self.mark_dirty();
        Ok(())
    }

    /// "Sediment" a tool: register a new asset of kind `Tool` backed by a WASM module.
    ///
    /// Returns the new asset id, which is also used to look up the WASM path
    /// from asset metadata at load time.
    pub async fn sediment_tool(
        &self,
        spec: ToolSpec,
        wasm_path: std::path::PathBuf,
    ) -> Result<String, KnowledgeError> {
        let id = format!("asset_tool_{}", uuid::Uuid::new_v4());
        let name = spec.tool_id.clone();
        let content = sisyphus_types::asset::AssetContent::Tool(spec);

        self.save_asset(&id, name, content, 1.0).await?;

        // Store wasm_path in metadata on next save
        let mut graph = self.graph.write().await;
        if let Some(asset) = graph.assets.get_mut(&id) {
            asset.metadata.insert("wasm_path".into(), wasm_path.to_string_lossy().to_string());
            drop(graph);
            self.mark_dirty();
        }

        Ok(id)
    }

    /// Load a single asset by `id`.
    ///
    /// # Errors
    /// Returns [`KnowledgeError::AssetNotFound`] if the asset is not registered.
    pub async fn get_asset(&self, id: &str) -> Result<CognitiveAsset, KnowledgeError> {
        let graph = self.graph.read().await;
        let result = graph
            .get_asset(id)
            .cloned()
            .ok_or_else(|| KnowledgeError::AssetNotFound(id.to_string()));
        counter!("sisyphus_knowledge_operations_total", "op" => "get_asset",
            "found" => if result.is_ok() { "true" } else { "false" }
        )
        .increment(1);
        result
    }

    /// Search for assets matching a goal string.
    ///
    /// Uses case-insensitive substring matching across name, description,
    /// and content fields.  Returns results sorted by relevance (matches
    /// in name rank higher than matches in description, etc.).
    pub async fn query_tools_for_goal(&self, goal: &str) -> Vec<CognitiveAsset> {
        let graph = self.graph.read().await;
        let goal_lower = goal.to_lowercase();

        let mut scored: Vec<(i32, CognitiveAsset)> = graph
            .assets
            .values()
            .filter_map(|a| {
                let name_lower = a.name.to_lowercase();
                let desc_lower = a.description.to_lowercase();

                let name_match = name_lower.contains(&goal_lower);
                let desc_match = desc_lower.contains(&goal_lower);

                if !name_match && !desc_match {
                    return None;
                }

                // Score: name match = 10, description match = 5
                let score = if name_match { 10 } else { 0 } + if desc_match { 5 } else { 0 };

                Some((score, a.clone()))
            })
            .collect();

        scored.sort_by_key(|b| std::cmp::Reverse(b.0));
        scored.into_iter().map(|(_, a)| a).collect()
    }

    /// Use LLM to find the best matching asset for a goal.
    pub async fn find_best_asset(
        &self,
        goal: &str,
        llm_client: Arc<dyn sisyphus_tools_llm::LlmClient>,
    ) -> Result<Option<CognitiveAsset>, KnowledgeError> {
        let graph = self.graph.read().await;
        let candidates: Vec<&CognitiveAsset> = graph.assets.values().collect();

        if candidates.is_empty() {
            return Ok(None);
        }

        let mut candidate_descriptions = Vec::new();
        for (i, asset) in candidates.iter().enumerate() {
            candidate_descriptions.push(format!("{}: {} - {}", i, asset.name, asset.description));
        }

        let prompt = format!(
            "You are a Knowledge Retrieval Agent. Given the goal: '{}', \n\
            which of the following cognitive assets is the best match for a hot-start?\n\n\
            Candidates:\n{}\n\n\
            Return only the index of the best candidate, or 'NONE' if no asset is relevant.",
            goal,
            candidate_descriptions.join("\n")
        );

        let response = llm_client
            .chat("You are a Knowledge Retrieval Agent.", &prompt, false)
            .await
            .map_err(|e| KnowledgeError::Internal(e.to_string()))?;

        if let Ok(idx) = response.trim().parse::<usize>() {
            if let Some(asset) = candidates.get(idx) {
                return Ok(Some((*asset).clone()));
            }
        }

        Ok(None)
    }

    /// Return the current number of assets in the persisted graph.
    pub async fn asset_count(&self) -> usize {
        let graph = self.graph.read().await;
        graph.asset_count()
    }
}

// ── Tests ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use sisyphus_types::asset::{AssetContent, InsightData};

    fn make_test_asset(id: &str, name: &str, description: &str) -> CognitiveAsset {
        CognitiveAsset {
            id: id.to_string(),
            kind: AssetKind::Insight,
            name: name.to_string(),
            description: description.to_string(),
            content: AssetContent::Insight(InsightData {
                observation: "test observation".into(),
                reasoning: "test reasoning".into(),
                evidence_ids: vec![],
                confidence: 0.9,
            }),
            metadata: HashMap::new(),
            version: 1,
            created_at: 1000,
        }
    }

    #[test]
    fn test_knowledge_graph_add_and_get() {
        let mut graph = KnowledgeGraph::new();
        let asset = make_test_asset("a1", "Test Asset", "A test");
        graph.add_asset(asset);
        assert!(graph.get_asset("a1").is_some());
        assert_eq!(graph.asset_count(), 1);
    }

    #[test]
    fn test_knowledge_graph_find_by_kind() {
        let mut graph = KnowledgeGraph::new();
        graph.add_asset(make_test_asset("a1", "Insight 1", "desc"));
        graph.add_asset(make_test_asset("a2", "Insight 2", "desc"));
        let insights = graph.find_assets_by_kind(AssetKind::Insight);
        assert_eq!(insights.len(), 2);
    }

    #[test]
    fn test_knowledge_graph_relation() {
        let mut graph = KnowledgeGraph::new();
        graph.add_asset(make_test_asset("a1", "A", "desc"));
        graph.add_asset(make_test_asset("a2", "B", "desc"));
        let rel = AssetRelation {
            from_id: "a1".into(),
            to_id: "a2".into(),
            relation_type: RelationType::Solves,
            weight: 1.0,
        };
        assert!(graph.add_relation(rel).is_ok());
        assert_eq!(graph.relation_count(), 1);
    }

    #[test]
    fn test_knowledge_graph_relation_missing_asset() {
        let mut graph = KnowledgeGraph::new();
        graph.add_asset(make_test_asset("a1", "A", "desc"));
        let rel = AssetRelation {
            from_id: "a1".into(),
            to_id: "missing".into(),
            relation_type: RelationType::Solves,
            weight: 1.0,
        };
        assert!(graph.add_relation(rel).is_err());
    }

    #[test]
    fn test_snapshot_roundtrip() {
        let mut graph = KnowledgeGraph::new();
        graph.add_asset(make_test_asset("a1", "Asset 1", "Description one"));
        graph.add_asset(make_test_asset("a2", "Asset 2", "Description two"));
        let rel = AssetRelation {
            from_id: "a1".into(),
            to_id: "a2".into(),
            relation_type: RelationType::Requires,
            weight: 0.8,
        };
        graph.add_relation(rel).unwrap();

        let snapshot = graph.to_snapshot();
        let restored = KnowledgeGraph::from_snapshot(snapshot);
        assert_eq!(restored.asset_count(), 2);
        assert_eq!(restored.relation_count(), 1);
        assert!(restored.get_asset("a1").is_some());
        assert!(restored.get_asset("a2").is_some());
    }

    #[tokio::test]
    async fn test_asset_manager_save_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("knowledge.json");

        // Save
        let manager = AssetManager::new(path.clone());
        manager
            .save_asset(
                "a1",
                "Test".into(),
                AssetContent::Insight(InsightData {
                    observation: "obs".into(),
                    reasoning: "reason".into(),
                    evidence_ids: vec![],
                    confidence: 0.9,
                }),
                1.0,
            )
            .await
            .unwrap();
        manager.save().await.unwrap();
        assert!(path.exists());

        // Load into a fresh manager
        let manager2 = AssetManager::new(path);
        manager2.load().await.unwrap();
        assert_eq!(manager2.asset_count().await, 1);
        let asset = manager2.get_asset("a1").await.unwrap();
        assert_eq!(asset.name, "Test");
    }

    #[tokio::test]
    async fn test_query_tools_for_goal() {
        let dir = tempfile::tempdir().unwrap();
        let manager = AssetManager::new(dir.path().join("q.json"));

        // Add assets with different names/descriptions
        manager
            .save_asset(
                "a1",
                "File Reader".into(),
                AssetContent::Insight(InsightData {
                    observation: "Reads files from disk".into(),
                    reasoning: "".into(),
                    evidence_ids: vec![],
                    confidence: 1.0,
                }),
                1.0,
            )
            .await
            .unwrap();

        manager
            .save_asset(
                "a2",
                "Git Operations".into(),
                AssetContent::Insight(InsightData {
                    observation: "Performs git commands".into(),
                    reasoning: "".into(),
                    evidence_ids: vec![],
                    confidence: 1.0,
                }),
                1.0,
            )
            .await
            .unwrap();

        manager
            .save_asset(
                "a3",
                "Database Query".into(),
                AssetContent::Insight(InsightData {
                    observation: "Reads from database".into(),
                    reasoning: "".into(),
                    evidence_ids: vec![],
                    confidence: 1.0,
                }),
                1.0,
            )
            .await
            .unwrap();

        // Search for "read" — should match a1 (name) and a3 (description)
        let results = manager.query_tools_for_goal("read").await;
        assert!(results.len() >= 2);
        // a1 should rank higher (name match)
        assert_eq!(results[0].id, "a1");
    }

    #[tokio::test]
    async fn test_query_case_insensitive() {
        let dir = tempfile::tempdir().unwrap();
        let manager = AssetManager::new(dir.path().join("qi.json"));

        manager
            .save_asset(
                "a1",
                "MyTool".into(),
                AssetContent::Insight(InsightData {
                    observation: "A tool".into(),
                    reasoning: "".into(),
                    evidence_ids: vec![],
                    confidence: 1.0,
                }),
                1.0,
            )
            .await
            .unwrap();

        let results = manager.query_tools_for_goal("mytool").await;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "a1");
    }

    #[tokio::test]
    async fn test_load_nonexistent_file() {
        let manager =
            AssetManager::new(std::path::PathBuf::from("/tmp/nonexistent_test_file.json"));
        assert!(manager.load().await.is_ok());
        assert_eq!(manager.asset_count().await, 0);
    }

    #[test]
    fn test_get_asset_nonexistent() {
        let graph = KnowledgeGraph::new();
        assert!(graph.get_asset("missing").is_none());
    }

    #[test]
    fn test_find_assets_by_kind_empty() {
        let graph = KnowledgeGraph::new();
        assert!(graph.find_assets_by_kind(AssetKind::Insight).is_empty());
    }

    #[test]
    fn test_find_assets_by_kind_wrong_kind() {
        let mut graph = KnowledgeGraph::new();
        graph.add_asset(make_test_asset("a1", "Insight only", "desc"));
        let tools = graph.find_assets_by_kind(AssetKind::Tool);
        assert!(tools.is_empty());
    }

    #[test]
    fn test_get_related_assets_no_edges() {
        let mut graph = KnowledgeGraph::new();
        graph.add_asset(make_test_asset("a1", "A", "desc"));
        let related = graph.get_related_assets("a1", RelationType::Solves);
        assert!(related.is_empty());
    }

    #[test]
    fn test_get_related_assets_wrong_relation_type() {
        let mut graph = KnowledgeGraph::new();
        graph.add_asset(make_test_asset("a1", "A", "desc"));
        graph.add_asset(make_test_asset("a2", "B", "desc"));
        graph
            .add_relation(AssetRelation {
                from_id: "a1".into(),
                to_id: "a2".into(),
                relation_type: RelationType::Solves,
                weight: 1.0,
            })
            .unwrap();
        let related = graph.get_related_assets("a1", RelationType::Requires);
        assert!(related.is_empty());
    }

    #[test]
    fn test_get_related_assets_nonexistent_id() {
        let graph = KnowledgeGraph::new();
        let related = graph.get_related_assets("ghost", RelationType::Solves);
        assert!(related.is_empty());
    }

    #[test]
    fn test_add_relation_both_missing() {
        let mut graph = KnowledgeGraph::new();
        let rel = AssetRelation {
            from_id: "missing_from".into(),
            to_id: "missing_to".into(),
            relation_type: RelationType::Solves,
            weight: 1.0,
        };
        let err = graph.add_relation(rel).unwrap_err();
        match err {
            KnowledgeError::AssetNotFound(id) => assert_eq!(id, "missing_from"),
            _ => panic!("expected AssetNotFound"),
        }
    }

    #[test]
    fn test_snapshot_empty_roundtrip() {
        let graph = KnowledgeGraph::new();
        let snapshot = graph.to_snapshot();
        let restored = KnowledgeGraph::from_snapshot(snapshot);
        assert_eq!(restored.asset_count(), 0);
        assert_eq!(restored.relation_count(), 0);
    }

    #[tokio::test]
    async fn test_query_no_match() {
        let dir = tempfile::tempdir().unwrap();
        let manager = AssetManager::new(dir.path().join("q.json"));
        manager
            .save_asset(
                "a1",
                "Git Ops".into(),
                AssetContent::Insight(InsightData {
                    observation: "does git".into(),
                    reasoning: "".into(),
                    evidence_ids: vec![],
                    confidence: 1.0,
                }),
                1.0,
            )
            .await
            .unwrap();
        let results = manager.query_tools_for_goal("unrelated_xyz").await;
        assert!(results.is_empty());
    }

    #[tokio::test]
    async fn test_query_empty_manager() {
        let dir = tempfile::tempdir().unwrap();
        let manager = AssetManager::new(dir.path().join("empty.json"));
        let results = manager.query_tools_for_goal("anything").await;
        assert!(results.is_empty());
    }

    #[tokio::test]
    async fn test_load_corrupted_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.json");
        std::fs::write(&path, "{not valid json!!!").unwrap();
        let manager = AssetManager::new(path.clone());
        let err = manager.load().await.unwrap_err();
        match err {
            KnowledgeError::StorageError(msg) => {
                assert!(
                    msg.contains(&path.display().to_string()),
                    "corrupted-file StorageError must contain storage_path {}, got: {}",
                    path.display(),
                    msg
                );
            },
            _ => panic!("expected StorageError"),
        }
    }

    #[tokio::test]
    async fn test_load_missing_file_ok_empty_graph() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.json");
        let manager = AssetManager::new(path);
        manager.load().await.unwrap();
        assert_eq!(manager.asset_count().await, 0);
    }

    #[tokio::test]
    async fn test_load_directory_path_errors_with_path() {
        let dir = tempfile::tempdir().unwrap();
        // storage_path 直接指向目录：探测存在性成功，但读取必然失败。
        let path = dir.path().to_path_buf();
        let manager = AssetManager::new(path.clone());
        let err = manager.load().await.unwrap_err();
        match err {
            KnowledgeError::StorageError(msg) => {
                assert!(
                    msg.contains(&path.display().to_string()),
                    "directory-path StorageError must contain storage_path {}, got: {}",
                    path.display(),
                    msg
                );
            },
            _ => panic!("expected StorageError"),
        }
    }
}
