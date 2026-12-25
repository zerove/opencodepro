use crate::store::{ApplyResult, MfsStore};
use anyhow::Result;
use sisyphus_types::TypesError;
use sisyphus_types::experience::{
    ExperienceBank, ExperienceQuery, ExperienceTuple, bump_local_clock, experience_store_id,
};
use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use sisyphus_tools_llm::EmbeddingClient;

/// 本节点 ID。
///
/// 构造时解析一次（要用于序号恢复），写入时复用，避免两处读环境变量得到
/// 不同结果——一旦不一致，恢复出的序号会被算到错误的 origin 上，等于没恢复。
fn local_node_id() -> String {
    std::env::var("SISYPHUS_CLUSTER_NODE_ID")
        .unwrap_or_else(|_| std::env::var("HOSTNAME").unwrap_or_else(|_| "local-node".to_string()))
}

/// 经验是否满足查询的项目/动作过滤条件。
///
/// 两条检索路径（向量召回与词法回退）必须使用**同一份**判定：过滤规则
/// 复制两份时，一次只改其中一侧就会让同一查询在嵌入可用/降级时返回不同
/// 结果，而这种漂移在测试里通常只覆盖其中一条路径。
///
/// 语义：
/// - 指定 `project_id` 时，有归属的经验必须匹配；无归属（`None`）仍保留
///   ——历史行为如此，未归属的经验不因项目过滤而消失。
/// - 指定 `action_id` 时必须精确相等。
fn matches_query_filters(exp: &ExperienceTuple, query: &ExperienceQuery) -> bool {
    if let Some(ref pid) = query.project_id
        && exp.project_id.is_some()
        && exp.project_id.as_ref() != Some(pid)
    {
        return false;
    }
    if let Some(ref action_id) = query.action_id
        && exp.action_id != *action_id
    {
        return false;
    }
    true
}

/// 词元集合的 Jaccard 相似度：|A∩B| / |A∪B|。
///
/// 伪嵌入降级路径（P2-7）的词法打分基元：小写化后按非
/// 字母数字切分。空集合对空集合定义为 0.0（无信息）。
pub fn jaccard_similarity(a: &str, b: &str) -> f64 {
    let tokenize = |s: &str| -> HashSet<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect()
    };
    let sa = tokenize(a);
    let sb = tokenize(b);
    if sa.is_empty() && sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(&sb).count();
    let union = sa.len() + sb.len() - inter;
    if union == 0 {
        return 0.0;
    }
    inter as f64 / union as f64
}

/// 嵌入检索不可用时的回退原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LexicalFallbackReason {
    /// 嵌入调用失败（网络/配额等瞬时错误）。
    EmbedFailed,
}

impl std::fmt::Display for LexicalFallbackReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmbedFailed => write!(f, "embedding call failed"),
        }
    }
}

/// 嵌入缓存容量（按文本条目数计）。
const EMBEDDING_CACHE_CAPACITY: usize = 64;
/// 嵌入缓存生存时间：只用于消除同一请求/短时间内的重复远程嵌入调用。
const EMBEDDING_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(300);

/// Vector Experience Bank.
pub struct VectorExperienceBank {
    store: Arc<MfsStore>,
    vector_store: Arc<crate::vector_memory::VectorMemoryStore>,
    embedding_client: Arc<dyn EmbeddingClient>,
    /// 文本 → 嵌入向量的短时有界缓存。
    ///
    /// 同一文本在一次执行内会被重复请求：prepare 检索、复杂度分析（两次）、
    /// 反思写入（`record` 为 context_text 生成嵌入）与演进检索。远端 embedding
    /// 有 HTTP 往返，这 5 次调用此前会原样发出 5 个相同请求。
    ///
    /// 等价性前提：`embedding_client` 在 bank 生命周期内固定（桥接启动时构造），
    /// 同文本 → 同向量（Dummy 为哈希确定性；OpenAI `/embeddings` 对固定
    /// model+input 确定性）。缓存只替换“对同一文本再次调用嵌入客户端”，
    /// 不缓存数据库状态——`query_similar` 仍每次重新做向量检索与载入，
    /// 因此 `record` 之后立刻 `query_similar` 能看到新经验。
    embedding_cache: parking_lot::Mutex<lru::LruCache<String, (Vec<f32>, std::time::Instant)>>,
    /// 本地写入的单调序号。
    ///
    /// 必需：调用方（如 `execute_and_record`）每次都传入 `vector_clock` 为空、
    /// `version` 为 0 的新 tuple，`bump_local_clock` 只能从这个空输入自增，
    /// 于是**每一条本地经验都会得到同一个 version 与同一个 vc 计数**。
    /// 后果有二：同秒写入的行主键相同而互相覆盖；`merge_crdt` 的版本裁决
    /// 对本地写入完全失效。序号存在实例上，因此单调递增。
    ///
    /// 跨重启的单调性由 [`VectorExperienceBank::new`] 从存储层恢复：
    /// 不恢复而从 0 重开，重启后的新写入会拿到比历史更小的 `counter`，
    /// `version` 一并回退，远端节点按 CRDT 版本裁决会把这些**新**写入当成
    /// 旧版本丢弃——比主键碰撞更隐蔽，因为它丢的是刚发生的经验。
    local_seq: std::sync::atomic::AtomicU64,
    /// 版本向量摘要缓存（ADR-010 反熵 + 版本向量导出接口）。
    ///
    /// `export_version_vector` / `digest` 在重连补齐、周期性快照等高频调用
    /// 场景下避免每次重复执行 `SELECT id FROM experiences` 全表扫描；写入
    /// （`record_with_id` / `apply_remote`）成功后由调用方侧整体失效。
    digest_cache: std::sync::Mutex<Option<sisyphus_types::experience::ExperienceDigest>>,
}

impl VectorExperienceBank {
    /// Open (or create) a persistent experience bank at the given `db_url`.
    ///
    /// All examples, queries, and outcomes are stored in a single SQLite
    /// database file; passing `sqlite::memory:` gives an ephemeral store
    /// for tests.
    pub async fn new(
        store: Arc<MfsStore>,
        vector_store: Arc<crate::vector_memory::VectorMemoryStore>,
        embedding_client: Arc<dyn EmbeddingClient>,
    ) -> Result<Self> {
        // 把本地序号抬到历史最大值之上，保证重启后写入的 version 不回退。
        // 查不到（空库/旧格式主键）时保持 0，与首次启动行为一致。
        let origin = local_node_id();
        let recovered = store.max_local_counter(&origin).await.unwrap_or_else(|e| {
            // 恢复失败不应阻止启动：退化行为与修复前一致（从 0 开始），
            // 但必须出声，否则会静默地退回到有缺陷的模式。
            tracing::warn!(
                error = %e,
                "failed to recover local experience sequence; falling back to 0",
            );
            0
        });
        if recovered > 0 {
            tracing::info!(
                recovered_seq = recovered,
                "resumed local experience sequence from store",
            );
        }

        Ok(Self {
            store,
            vector_store,
            embedding_client,
            embedding_cache: parking_lot::Mutex::new(lru::LruCache::new(
                std::num::NonZeroUsize::new(EMBEDDING_CACHE_CAPACITY)
                    .unwrap_or(std::num::NonZeroUsize::MIN),
            )),
            local_seq: std::sync::atomic::AtomicU64::new(recovered),
            digest_cache: std::sync::Mutex::new(None),
        })
    }

    /// 获取文本嵌入，命中未过期缓存时避免重复远程调用。
    ///
    /// 错误不缓存（失败后下一次仍会重试并可按原路径降级）。
    async fn embed_text(&self, text: &str) -> Result<Vec<f32>, TypesError> {
        {
            let mut cache = self.embedding_cache.lock();
            if let Some((vec, stored_at)) = cache.peek(text)
                && stored_at.elapsed() < EMBEDDING_CACHE_TTL
            {
                return Ok(vec.clone());
            }
            // 过期条目清掉再走客户端；返回的 guard 到此结束，不跨 await。
            let _ = cache.pop(text);
        }

        let embedding = self
            .embedding_client
            .embed(text)
            .await
            .map_err(|e| TypesError::ExperienceError(format!("embedding failed: {e}")))?;

        let mut cache = self.embedding_cache.lock();
        cache.put(
            text.to_string(),
            (embedding.clone(), std::time::Instant::now()),
        );
        Ok(embedding)
    }

    #[expect(dead_code)]
    const INDEX_KEY: &'static str = "exp:index";

    /// 底层存储句柄（ADR-010 反熵需要直接读主键与批量取载荷）。
    ///
    /// 反熵要回答两个问题：「我有什么」（摘要，主键即可）与「把这些行的
    /// 内容发出去」（需要完整载荷）。这两个都不是 `ExperienceBank` trait 的
    /// 能力，因此这里直接暴露 store；刻意不扩展 trait——它会被其他实现者
    /// 实现，而反熵确实只关心这个落盘实现。
    pub fn store(&self) -> &Arc<MfsStore> {
        &self.store
    }

    /// 导出本地经验库的紧凑摘要（ADR-010 反熵）。
    ///
    /// 返回 (node_id → 最大写入计数)。dial 方把它随 `SyncRequest` 发给对端，
    /// 对端据此算出自己该补发哪些行。
    pub async fn digest(&self) -> Result<sisyphus_types::experience::ExperienceDigest, TypesError> {
        // 版本向量摘要缓存：写入成功后由调用方侧失效，故命中即返回。
        if let Some(digest) = self.cached_digest() {
            return Ok(digest);
        }
        let digest =
            self.store.experience_digest().await.map_err(|e| {
                TypesError::ExperienceError(format!("experience digest failed: {e}"))
            })?;
        if let Ok(mut cache) = self.digest_cache.lock() {
            *cache = Some(digest.clone());
        }
        Ok(digest)
    }

    fn cached_digest(&self) -> Option<sisyphus_types::experience::ExperienceDigest> {
        let Ok(cache) = self.digest_cache.lock() else {
            return None;
        };
        if let Some(digest) = cache.as_ref() {
            return Some(digest.clone());
        }
        None
    }

    /// 让版本向量摘要缓存失效。
    ///
    /// **必须在数据库变更成功后立即调用**，而不是放在写入函数的末尾：
    /// `record_with_id` / `apply_remote` 在落库之后还要写向量索引，那一步
    /// 可能失败并提前返回。若失效放在末尾，失败路径会留下「库里已有新行、
    /// 缓存仍是旧摘要」的状态——本节点于是向对端少报自己持有的经验，
    /// 反熵反复做无用补齐。这是性能缓存唯一会破坏正确性的失败模式。
    fn invalidate_digest_cache(&self) {
        if let Ok(mut cache) = self.digest_cache.lock() {
            *cache = None;
        }
    }

    /// 列出全部经验主键（ADR-010 反熵差量筛选）。
    pub async fn keys(&self) -> Result<Vec<String>, TypesError> {
        self.store
            .experience_keys()
            .await
            .map_err(|e| TypesError::ExperienceError(format!("experience keys failed: {e}")))
    }

    /// 列出严格大于 `cursor` 的经验主键（ADR-012 游标分页的 keyset 扫描）。
    ///
    /// 反熵服务端每页都从游标处继续，而不是把全表键读进内存再切片：
    /// 后者把「每页成本」变成 O(总行数)，翻 P 页就是 O(P × N)。`id` 是
    /// 主键，`WHERE id > ? ORDER BY id LIMIT ?` 走索引区间扫描，单页成本
    /// 与库大小无关。
    pub async fn keys_after(&self, cursor: &str, limit: usize) -> Result<Vec<String>, TypesError> {
        self.store
            .experience_keys_after(cursor, limit)
            .await
            .map_err(|e| TypesError::ExperienceError(format!("experience keys scan failed: {e}")))
    }

    /// 按主键批量读取经验的完整载荷（ADR-010 反熵差量回送）。
    ///
    /// 返回顺序与 `ids` 一致，因此调用方可直接按切片分页。
    pub async fn load_by_keys(
        &self,
        ids: &[String],
    ) -> Result<Vec<(String, ExperienceTuple)>, TypesError> {
        self.store
            .load_experiences_by_keys(ids)
            .await
            .map_err(|e| TypesError::ExperienceError(format!("load experiences failed: {e}")))
    }

    /// Make an experience globally shared: remove its project ownership so that
    /// it becomes visible to queries from any project (multi-workspace knowledge
    /// transfer). The vector index metadata is updated in lockstep.
    pub async fn share_experience(&self, exp_key: &str) -> Result<(), TypesError> {
        self.set_project_ownership(exp_key, None).await
    }

    /// Restore project ownership for a previously shared experience.
    pub async fn unshare_experience(
        &self,
        exp_key: &str,
        project_id: &str,
    ) -> Result<(), TypesError> {
        self.set_project_ownership(exp_key, Some(project_id)).await
    }

    /// List all globally shared experiences.
    pub async fn list_shared(
        &self,
    ) -> Result<Vec<sisyphus_types::experience::ExperienceTuple>, TypesError> {
        self.store
            .list_shared_experiences()
            .await
            .map_err(|e| TypesError::ExperienceError(format!("list shared failed: {e}")))
    }

    /// 应用来自其他节点的经验（TODO 9.1 跨节点同步）。
    ///
    /// 与 [`ExperienceBank::record`] 的区别是这里**不做本地时钟 bump**：
    /// 远程经验携带的是发送节点的 version/vector_clock，合并判定完全交给
    /// [`MfsStore::apply_remote_experience`] 的 `merge_crdt`（LWW-Element-Set +
    /// vector clock）。若改走 `record()`，本地会把远端版本当作自己的新写入，
    /// 并发冲突退化为「最后到达者获胜」，同时丢失 happened-before 信息。
    ///
    /// 合并获胜时补建向量索引：CRDT 落库只写关系表，向量检索依赖本地的
    /// embedding，缺失会让远程经验无法被 `query_similar` 召回。
    /// `remote_key` 是发送方算出的主键（随 ExperienceSync 一同传输）。采用它
    /// 而非本地重算，才能保证同一行在对端与本地是同一个 id。
    pub async fn apply_remote(
        &self,
        exp: &ExperienceTuple,
        remote_key: &str,
    ) -> Result<ApplyResult, TypesError> {
        let key = remote_key.to_string();
        let outcome =
            self.store.apply_remote_experience(exp, &key).await.map_err(|e| {
                TypesError::ExperienceError(format!("apply remote experience: {e}"))
            })?;

        if matches!(outcome, ApplyResult::Applied) {
            // 落库已改变摘要可达集合 → 立刻失效。后续向量索引写入若失败，
            // 也不能把旧摘要留给导出路径（理由见 `invalidate_digest_cache`）。
            self.invalidate_digest_cache();
            let text_embedding = self.embed_text(&exp.context_text).await?;
            let metadata = serde_json::json!({
                "exp_key": key,
                "success": exp.outcome_success,
                "timestamp": exp.timestamp,
                "project_id": exp.project_id,
                "modality": "text",
            });
            self.vector_store
                .store_embedding(&key, text_embedding, metadata)
                .await
                .map_err(|e| TypesError::ExperienceError(format!("vector store failed: {e}")))?;
        }

        Ok(outcome)
    }

    async fn set_project_ownership(
        &self,
        exp_key: &str,
        project_id: Option<&str>,
    ) -> Result<(), TypesError> {
        // 1. Update the canonical record in MfsStore.
        let updated = self
            .store
            .update_experience_project(exp_key, project_id)
            .await
            .map_err(|e| TypesError::ExperienceError(format!("update project failed: {e}")))?;
        if !updated {
            return Err(TypesError::ExperienceError(format!(
                "experience {exp_key} not found"
            )));
        }

        // 2. Keep the vector index metadata in sync (upsert with new project_id).
        let vectors = self
            .vector_store
            .search_by_metadata(serde_json::json!({ "exp_key": exp_key }), 16)
            .await
            .map_err(|e| TypesError::ExperienceError(format!("vector lookup failed: {e}")))?;

        for sv in vectors {
            let mut meta = sv.record.metadata.clone();
            match project_id {
                Some(pid) => meta["project_id"] = serde_json::json!(pid),
                None => meta["project_id"] = serde_json::Value::Null,
            }
            self.vector_store
                .store_embedding(&sv.record.key, sv.record.embedding, meta)
                .await
                .map_err(|e| {
                    TypesError::ExperienceError(format!("vector metadata sync failed: {e}"))
                })?;
        }

        Ok(())
    }
}

impl VectorExperienceBank {
    /// 写入一条本地经验，返回其存储主键。
    ///
    /// 主键必须由这里产生并回传给调用方：跨节点广播需要携带**与本地落库完全
    /// 相同**的主键，否则对端按自己的规则重算会把同一行存成两条。
    pub async fn record_with_id(&self, mut exp: ExperienceTuple) -> Result<String, TypesError> {
        // 0. CRDT (TODO 8.3.2): bump local version + vector_clock
        // 保持向后兼容：调用方未设置 version/vector_clock 时自动 bump。
        let node_id = local_node_id();
        // 本地序号保证单调：仅靠传入时钟自增无法做到（见 local_seq 字段说明）。
        let seq = self.local_seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let (new_vc, new_ver) = bump_local_clock(&exp.vector_clock, exp.version, &node_id);
        exp.vector_clock = new_vc;
        exp.version = new_ver;
        // 本行的来源与写入计数。以本地序号为准，避免 vc 停在 1。
        let origin = node_id.clone();
        let counter = seq;
        let entry = exp.vector_clock.entry(origin.clone()).or_insert(0);
        if *entry < counter {
            *entry = counter;
        }
        if exp.version < counter {
            exp.version = counter;
        }

        // 1. Generate text embedding for the context
        let t0 = std::time::Instant::now();
        let text_embedding = self.embed_text(&exp.context_text).await?;
        let embed_ms = t0.elapsed().as_millis() as u64;
        exp.embedding = Some(text_embedding.clone());

        // 2. Store the full experience object in MfsStore for easy retrieval
        //    主键纳入来源节点与该节点的写入计数：仅用秒级 timestamp 会在
        //    同一秒内的两次写入之间撞主键，导致第二条静默丢失。
        let key = experience_store_id(exp.timestamp, &origin, counter);
        let metadata = serde_json::json!({
            "exp_key": key,
            "success": exp.outcome_success,
            "timestamp": exp.timestamp,
            "project_id": exp.project_id,
            "modality": "text",
        });
        let t1 = std::time::Instant::now();
        let store_fut = async {
            let started = std::time::Instant::now();
            self.store
                .record_experience(&exp, &key)
                .await
                .map_err(|e| TypesError::ExperienceError(format!("store record failed: {e}")))?;
            Ok::<u64, TypesError>(started.elapsed().as_millis() as u64)
        };
        let vector_fut = async {
            let started = std::time::Instant::now();
            self.vector_store
                .store_embedding(&key, text_embedding, metadata)
                .await
                .map_err(|e| TypesError::ExperienceError(format!("vector store failed: {e}")))?;
            Ok::<u64, TypesError>(started.elapsed().as_millis() as u64)
        };
        let (store_res, vector_res) = tokio::join!(store_fut, vector_fut);
        let store_ms = store_res?;
        // 落库已改变摘要可达集合 → 立刻失效。必须放在 `vector_res?` 之前：
        // 向量索引写入失败时经验行已经在库里，若此时提前返回，摘要会停在旧值。
        self.invalidate_digest_cache();
        let vector_ms = vector_res?;
        tracing::debug!(
            embed_ms,
            store_ms,
            vector_ms,
            total_ms = t1.elapsed().as_millis() as u64,
            "experience_bank.record: embed+store+vector"
        );

        // 4. If visual embedding is provided, store it in the vector store as well
        if let Some(ref vis_emb) = exp.visual_embedding {
            let vis_key = format!("vis_{key}");
            let vis_metadata = serde_json::json!({
                "exp_key": key,
                "success": exp.outcome_success,
                "timestamp": exp.timestamp,
                "project_id": exp.project_id,
                "modality": "visual",
            });
            self.vector_store
                .store_embedding(&vis_key, vis_emb.clone(), vis_metadata)
                .await
                .map_err(|e| {
                    TypesError::ExperienceError(format!("visual vector store failed: {e}"))
                })?;
        }

        // 写入成功 → 版本向量摘要缓存已在落库后失效，这里不再重复。
        Ok(key)
    }
}

#[async_trait]
impl ExperienceBank for VectorExperienceBank {
    async fn record(&self, exp: ExperienceTuple) -> Result<(), TypesError> {
        self.record_with_id(exp).await.map(|_| ())
    }

    async fn query_similar(
        &self,
        query: ExperienceQuery,
    ) -> Result<Vec<ExperienceTuple>, TypesError> {
        let mut all_candidates = Vec::new();

        // 1. Text-based Retrieval（嵌入调用失败时词法回退，P2-7）
        let text_results = match self.embed_text(&query.query_text).await {
            Ok(text_query_vec) => {
                let text_top_k = query.limit * 5;
                self.vector_store
                    .search_similar(&text_query_vec, text_top_k)
                    .await
                    .map_err(|e| TypesError::ExperienceError(format!("text search failed: {e}")))?
            },
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "Embedding failed; falling back to lexical (Jaccard) retrieval.                      Results are token-overlap based, not semantic."
                );
                return self.lexical_fallback(&query, LexicalFallbackReason::EmbedFailed).await;
            },
        };

        for sv in text_results {
            all_candidates.push(sv);
        }

        // 2. Visual-based Retrieval
        if let Some(ref vis_query_vec) = query.visual_embedding {
            let vis_top_k = query.limit * 5;
            let vis_results =
                self.vector_store.search_similar(vis_query_vec, vis_top_k).await.map_err(|e| {
                    TypesError::ExperienceError(format!("visual search failed: {e}"))
                })?;

            for sv in vis_results {
                all_candidates.push(sv);
            }
        }

        // 3. De-duplicate and Filter
        let mut seen_keys = std::collections::HashSet::new();

        // Sort candidates by score (this is a simplification, in a real system we'd normalize scores)
        all_candidates
            .sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

        // One round trip for every candidate instead of one per candidate.
        let mut wanted: Vec<String> = Vec::new();
        for sv in &all_candidates {
            if let Some(key) = sv.record.metadata.get("exp_key").and_then(|v| v.as_str())
                && seen_keys.insert(key.to_string())
            {
                wanted.push(key.to_string());
            }
        }

        let loaded = self.load_by_keys(&wanted).await?;
        let by_key: std::collections::HashMap<String, ExperienceTuple> =
            loaded.into_iter().collect();

        let mut experiences = Vec::new();
        for sv in all_candidates {
            let Some(exp_key) = sv.record.metadata.get("exp_key").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(exp) = by_key.get(exp_key) else {
                continue;
            };

            // Project-based filtering:
            if !matches_query_filters(exp, &query) {
                continue;
            }

            experiences.push(exp.clone());
        }

        Ok(experiences.into_iter().take(query.limit).collect())
    }

    async fn export_version_vector(
        &self,
    ) -> Result<sisyphus_types::experience::ExperienceDigest, TypesError> {
        // 复用自身的紧凑摘要导出：dial 方用这个回答「我有什么」，
        // 再随 SyncRequest 发给对端（ADR-010）。
        self.digest().await
    }
}

impl VectorExperienceBank {
    /// 词法回退检索：对最近经验打分融合词法信号（#04 召回优化）。
    ///
    /// 伪嵌入场景下语义向量本就无意义（哈希正弦伪向量），词法信号是
    /// 更诚实的相似度来源。融合分 = 0.6×query 词元覆盖率 + 0.4×Jaccard
    /// （两者皆在 [0,1] 区间）：覆盖率对短查询的主题信号更敏感，
    /// Jaccard 抑制仅命中常见词的长文档。评测基线见
    /// `evals/golden_sop/recall_opt_benchmark.rs`，覆盖率融合的 Recall@5
    /// 与纯 Jaccard 持平、MRR 不降，而等权归一化融合实测为负优化。
    /// 扫描上限防止全表膨胀。
    const LEXICAL_SCAN_LIMIT: usize = 500;

    /// 融合词法分（纯函数，便于评测与单测复用同一口径）。
    pub fn lexical_score(query_text: &str, doc_text: &str) -> f64 {
        if query_text.is_empty() {
            return 0.0;
        }
        let tokenize = |s: &str| -> HashSet<String> {
            s.to_lowercase()
                .split(|c: char| !c.is_alphanumeric())
                .filter(|t| !t.is_empty())
                .map(String::from)
                .collect()
        };
        let qtoks = tokenize(query_text);
        if qtoks.is_empty() {
            return 0.0;
        }
        let dtoks = tokenize(doc_text);
        let coverage = qtoks.intersection(&dtoks).count() as f64 / qtoks.len() as f64;
        0.6 * coverage + 0.4 * jaccard_similarity(query_text, doc_text)
    }

    async fn lexical_fallback(
        &self,
        query: &ExperienceQuery,
        reason: LexicalFallbackReason,
    ) -> Result<Vec<ExperienceTuple>, TypesError> {
        tracing::info!(reason = %reason, scan_limit = Self::LEXICAL_SCAN_LIMIT, "Lexical fallback retrieval engaged");

        let candidates =
            self.store.list_recent_experiences(Self::LEXICAL_SCAN_LIMIT).await.map_err(|e| {
                TypesError::ExperienceError(format!("lexical fallback scan failed: {e}"))
            })?;

        let mut scored: Vec<(f64, ExperienceTuple)> = candidates
            .into_iter()
            .map(|exp| {
                let s = Self::lexical_score(&query.query_text, &exp.context_text);
                (s, exp)
            })
            .filter(|(score, _)| *score > 0.0)
            .collect();

        scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let mut results = Vec::new();
        for (_score, exp) in scored {
            // 项目与动作过滤与主路径共用同一判定，避免两条检索路径语义漂移。
            if !matches_query_filters(&exp, query) {
                continue;
            }
            // 排序已完成；ExperienceTuple 无分数字段，保持接口不变
            results.push(exp);
            if results.len() >= query.limit {
                break;
            }
        }

        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_jaccard_identical() {
        assert!(
            (jaccard_similarity("deploy the service", "deploy the service") - 1.0).abs() < 1e-9
        );
    }

    #[test]
    fn test_jaccard_disjoint() {
        assert_eq!(jaccard_similarity("alpha beta", "gamma delta"), 0.0);
    }

    #[test]
    fn test_jaccard_partial_overlap() {
        // {deploy, service} ∩ {deploy, retry} = {deploy}; union = 3
        let s = jaccard_similarity("Deploy Service", "deploy retry");
        assert!((s - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn test_jaccard_empty_inputs() {
        assert_eq!(jaccard_similarity("", ""), 0.0);
        assert_eq!(jaccard_similarity("", "words here"), 0.0);
    }

    #[test]
    fn test_jaccard_case_and_punct_insensitive() {
        assert!((jaccard_similarity("Hello, World!", "hello world") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn test_lexical_score_coverage_dominates() {
        // 完全覆盖 3 个 query 词元：0.6×1.0 + 0.4×(3/6)=0.8
        let s = VectorExperienceBank::lexical_score(
            "deploy service production",
            "deploy the service to production safely",
        );
        assert!((s - 0.8).abs() < 1e-9, "got {s}");
        // 部分覆盖 1/3：0.6×(1/3) + 0.4×(1/7)=0.2571
        let s2 = VectorExperienceBank::lexical_score(
            "deploy service production",
            "deploy unrelated words here now",
        );
        assert!((s2 - 0.2571428571428571).abs() < 1e-9, "got {s2}");
        assert!(s > s2);
    }

    #[test]
    fn test_lexical_score_empty_query_zero() {
        assert_eq!(VectorExperienceBank::lexical_score("", "anything"), 0.0);
        assert_eq!(VectorExperienceBank::lexical_score("!!!", "anything"), 0.0);
    }
}
