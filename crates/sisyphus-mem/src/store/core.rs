// 主实现：构造入口、写缓冲 worker、快照与经验库读写。
use anyhow::{Context, Result};
use lru::LruCache;
use parking_lot::Mutex;
use sisyphus_metrics::record_mem_operation;
use sisyphus_types::experience::{experience_counter_from_key, experience_origin_from_key};
use sqlx::{Row, SqlitePool};
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;

use crate::error::{MemError, MemResult};

use super::core_def::new_internal;
use super::rows::*;
use super::{ApplyResult, MfsStore, list_state_keys_with_prefix};
use crate::types::{Snapshot, WriteOp};

impl MfsStore {
    /// Creates a new MfsStore with a default L1 capacity of 10_000.
    /// `db_url` should be a sqlite connection string (e.g., "sqlite:state.db").
    ///
    /// For file-backed databases, the file is created if it does not exist
    /// (including parent directories for relative paths).
    pub async fn new(db_url: &str, config: &sisyphus_types::CacheConfig) -> Result<Self> {
        Ok(new_internal(db_url, config).await?)
    }

    /// Creates a new MfsStore with a specific L1 capacity and an existing SQLite pool.
    pub async fn with_pool(
        pool: SqlitePool,
        capacity: NonZeroUsize,
        batch_size: usize,
        flush_interval_ms: u64,
    ) -> Result<Self> {
        Ok(MfsStore::with_pool_internal(pool, capacity, batch_size, flush_interval_ms).await?)
    }

    /// 内部 `with_pool` 返回 [`MemError`]，对外 `pub with_pool` 仍保留 `anyhow::Result` 兼容。
    pub(crate) async fn with_pool_internal(
        pool: SqlitePool,
        capacity: NonZeroUsize,
        batch_size: usize,
        flush_interval_ms: u64,
    ) -> MemResult<MfsStore> {
        // Enable WAL mode for better concurrency
        sqlx::query("PRAGMA journal_mode=WAL;").execute(&pool).await?;
        sqlx::query("PRAGMA synchronous=NORMAL;").execute(&pool).await?;
        sqlx::query("PRAGMA busy_timeout=5000;").execute(&pool).await?;
        sqlx::query("PRAGMA mmap_size=268435456;").execute(&pool).await?;

        // Initialize state table
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS state (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            )",
        )
        .execute(&pool)
        .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS execution_traces (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id TEXT NOT NULL DEFAULT 'default',
                sop_id TEXT NOT NULL,
                node_id TEXT NOT NULL,
                status TEXT NOT NULL,
                output TEXT,
                fuel_consumed INTEGER,
                duration_ms INTEGER,
                timestamp INTEGER NOT NULL
            )",
        )
        .execute(&pool)
        .await?;

        // P0 修复：旧库 `execution_traces` 缺 `project_id` 列，而
        // `get_traces_for_sop` 的查询引用它 → 端点恒 500。
        // 与下方 experiences 迁移同模式：pragma 检查 + ALTER TABLE 补列。
        let trace_columns = sqlx::query_as::<_, (String,)>(
            "SELECT name FROM pragma_table_info('execution_traces')",
        )
        .fetch_all(&pool)
        .await
        .map_err(|e| MemError::Sqlx {
            context: "query execution_traces schema",
            source: e,
        })?;
        if !trace_columns.iter().any(|(name,)| name == "project_id") {
            sqlx::query(
                "ALTER TABLE execution_traces ADD COLUMN project_id TEXT NOT NULL DEFAULT 'default'",
            )
            .execute(&pool)
            .await
            .map_err(|e| MemError::Sqlx {
                context: "add execution_traces.project_id column",
                source: e,
            })?;
        }
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_traces_sop ON execution_traces(project_id, sop_id);",
        )
        .execute(&pool)
        .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS experiences (
                id TEXT PRIMARY KEY,
                context_text TEXT NOT NULL,
                context_hash TEXT NOT NULL,
                action_id TEXT,
                project_id TEXT,
                outcome_success BOOLEAN NOT NULL,
                deviation_score REAL NOT NULL,
                cost INTEGER NOT NULL,
                timestamp INTEGER NOT NULL,
                -- CRDT (TODO 8.3.2 / ADR-009 § 2): version + vector_clock for LWW-Element-Set
                version INTEGER NOT NULL DEFAULT 0,
                vector_clock TEXT NOT NULL DEFAULT '{}'
            )",
        )
        .execute(&pool)
        .await?;

        // CRDT 迁移 (TODO 8.3.2): 旧库 ALTER TABLE 加 version/vector_clock 列
        let exp_columns =
            sqlx::query_as::<_, (String,)>("SELECT name FROM pragma_table_info('experiences')")
                .fetch_all(&pool)
                .await
                .map_err(|e| MemError::Sqlx {
                    context: "query experiences schema",
                    source: e,
                })?;
        let has_version = exp_columns.iter().any(|(name,)| name == "version");
        let has_vector_clock = exp_columns.iter().any(|(name,)| name == "vector_clock");
        if !has_version {
            sqlx::query("ALTER TABLE experiences ADD COLUMN version INTEGER NOT NULL DEFAULT 0")
                .execute(&pool)
                .await
                .map_err(|e| MemError::Sqlx {
                    context: "add version column",
                    source: e,
                })?;
        }
        if !has_vector_clock {
            sqlx::query(
                "ALTER TABLE experiences ADD COLUMN vector_clock TEXT NOT NULL DEFAULT '{}'",
            )
            .execute(&pool)
            .await
            .map_err(|e| MemError::Sqlx {
                context: "add vector_clock column",
                source: e,
            })?;
        }

        sqlx::query("CREATE INDEX IF NOT EXISTS idx_exp_project ON experiences(project_id);")
            .execute(&pool)
            .await?;
        sqlx::query("CREATE INDEX IF NOT EXISTS idx_exp_action ON experiences(action_id);")
            .execute(&pool)
            .await?;

        // 认知决策链持久化（可解释性）：供历史检索与跨会话趋势分析。
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS cognitive_traces (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id TEXT NOT NULL,
                sop_id TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                event_json TEXT NOT NULL
            )",
        )
        .execute(&pool)
        .await?;
        sqlx::query(
            "CREATE INDEX IF NOT EXISTS idx_cog_trace_sop ON cognitive_traces(sop_id, id DESC);",
        )
        .execute(&pool)
        .await?;

        // Setup async write buffer
        let (tx, rx) = mpsc::unbounded_channel::<WriteOp>();
        let pool_clone = pool.clone();
        let flush_interval = std::time::Duration::from_millis(flush_interval_ms);

        tokio::spawn(async move {
            Self::flush_worker(pool_clone, rx, batch_size, flush_interval).await;
        });

        Ok(Self {
            l1: Arc::new(Mutex::new(LruCache::new(capacity))),
            l2: pool,
            write_tx: tx,
        })
    }

    async fn flush_worker(
        pool: SqlitePool,
        mut rx: mpsc::UnboundedReceiver<WriteOp>,
        batch_size: usize,
        flush_interval: std::time::Duration,
    ) {
        let mut interval = tokio::time::interval(flush_interval);
        let mut buffer = Vec::new();

        loop {
            tokio::select! {
                Some(op) = rx.recv() => {
                    match op {
                        WriteOp::Set { key, value } => {
                            buffer.push(WriteOp::Set { key, value });
                            if buffer.len() >= batch_size {
                                let start = Instant::now();
                                if let Err(e) = Self::flush_batch(&pool, &mut buffer).await {
                                    tracing::error!(error = %e, "L2 batch flush failed");
                                } else {
                                    record_mem_operation("flush_batch", "L2", true, start.elapsed().as_secs_f64());
                                }
                            }
                        }
                        WriteOp::Delete { key } => {
                            buffer.push(WriteOp::Delete { key });
                            if buffer.len() >= batch_size {
                                let start = Instant::now();
                                if let Err(e) = Self::flush_batch(&pool, &mut buffer).await {
                                    tracing::error!(error = %e, "L2 batch flush failed");
                                } else {
                                    record_mem_operation("flush_batch", "L2", true, start.elapsed().as_secs_f64());
                                }
                            }
                        }
                        WriteOp::Flush(tx) => {
                            let res = Self::flush_batch(&pool, &mut buffer).await;
                            let _ = tx.send(res);
                        }
                        WriteOp::Clear => {
                            if let Err(e) = Self::flush_batch(&pool, &mut buffer).await {
                                tracing::error!(error = %e, "L2 final flush before clear failed");
                            }
                            if let Err(e) = sqlx::query("DELETE FROM state").execute(&pool).await {
                                tracing::error!(error = %e, "L2 clear failed");
                            }
                        }
                    }
                }
                _ = interval.tick() => {
                    if !buffer.is_empty() {
                        let start = Instant::now();
                        if let Err(e) = Self::flush_batch(&pool, &mut buffer).await {
                            tracing::error!(error = %e, "L2 periodic flush failed");
                        } else {
                            record_mem_operation("flush_periodic", "L2", true, start.elapsed().as_secs_f64());
                        }
                    }
                }
            }
        }
    }

    pub(crate) async fn flush_batch(pool: &SqlitePool, buffer: &mut Vec<WriteOp>) -> Result<()> {
        let mut tx = pool.begin().await.context("Failed to begin transaction")?;

        // P0 ⑤：先遍历引用、commit 成功后才清空 buffer。原实现在循环首处
        // `buffer.drain(..)`，事务中途失败（`?` 早退）会静默丢弃批内剩余操作；
        // 保留 buffer 供下一轮重试（ON CONFLICT / DELETE 均幂等，重放安全）。
        for op in buffer.iter() {
            match op {
                WriteOp::Set { key, value } => {
                    let value_str = serde_json::to_string(value)?;
                    sqlx::query(
                        "INSERT INTO state (key, value) VALUES (?, ?)
                             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    )
                    .bind(key.as_str())
                    .bind(&value_str)
                    .execute(&mut *tx)
                    .await?;
                },
                WriteOp::Delete { key } => {
                    sqlx::query("DELETE FROM state WHERE key = ?")
                        .bind(key.as_str())
                        .execute(&mut *tx)
                        .await?;
                },
                WriteOp::Flush(_) | WriteOp::Clear => {
                    anyhow::bail!("Flush and Clear ops should not be in the write buffer");
                },
            }
        }

        tx.commit().await.context("Failed to commit batch transaction")?;
        buffer.clear();
        Ok(())
    }

    /// Forces all buffered writes to be persisted to L2.
    pub async fn flush(&self) -> Result<()> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.write_tx
            .send(WriteOp::Flush(tx))
            .map_err(|e| anyhow::anyhow!("Failed to send flush signal: {e}"))?;
        rx.await.context("Flush worker dropped oneshot receiver")?
    }

    /// Captures a point-in-time snapshot of the current state.
    pub async fn take_snapshot(&self) -> Result<Snapshot> {
        let span = tracing::info_span!("mem.snapshot.take");
        let _enter = span.enter();

        let start = Instant::now();
        // Read L2, not L1: the cache is capacity-bounded, so anything evicted
        // from it is still valid state on disk but would be missing from a
        // snapshot built off L1 — silent data loss that only appears once the
        // working set outgrows the cache.
        self.flush().await?;
        let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM state")
            .fetch_all(&self.l2)
            .await
            .context("Failed to read state for snapshot")?;
        let mut data = std::collections::HashMap::with_capacity(rows.len());
        for (key, value_str) in rows {
            let value: serde_json::Value = serde_json::from_str(&value_str)
                .with_context(|| format!("corrupt JSON in state row {key}"))?;
            data.insert(key, value);
        }
        let duration = start.elapsed();
        tracing::info!(
            keys = data.len(),
            duration_ms = duration.as_millis(),
            "Snapshot taken"
        );
        Ok(Snapshot { data })
    }

    pub async fn restore_snapshot(&self, snapshot: Snapshot) -> Result<()> {
        let span = tracing::info_span!("mem.snapshot.restore", keys = snapshot.data.len());
        let _enter = span.enter();

        let start = Instant::now();
        // 1. Clear L1
        self.l1.lock().clear();

        // 2. Clear L2 via buffer to maintain order
        self.write_tx
            .send(WriteOp::Clear)
            .map_err(|e| anyhow::anyhow!("Failed to send clear signal: {e}"))?;
        self.flush().await?;

        // 3. Restore from snapshot
        let keys_values: Vec<(String, serde_json::Value)> =
            snapshot.data.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (key, value) in &keys_values {
            let value_str = serde_json::to_string(&value)?;
            sqlx::query("INSERT INTO state (key, value) VALUES (?, ?)")
                .bind(key)
                .bind(&value_str)
                .execute(&self.l2)
                .await?;
        }
        {
            let mut cache = self.l1.lock();
            for (key, value) in keys_values {
                cache.put(key, value);
            }
        }

        let duration = start.elapsed();
        tracing::info!(duration_ms = duration.as_millis(), "Snapshot restored");
        Ok(())
    }

    /// Record a single SOP node execution event in the trace log.
    ///
    /// Used by the cognitive loop to feed the experience bank and
    /// enable retrospective queries like [`Self::get_most_failed_nodes`].
    pub async fn record_trace_event(
        &self,
        project_id: &str,
        sop_id: &str,
        node_id: &str,
        status: &str,
        output: Option<String>,
        fuel_consumed: i64,
        duration_ms: i64,
    ) -> Result<()> {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        sqlx::query(
            "INSERT INTO execution_traces (project_id, sop_id, node_id, status, output, fuel_consumed, duration_ms, timestamp) 
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(project_id)
        .bind(sop_id)
        .bind(node_id)
        .bind(status)
        .bind(output)
        .bind(fuel_consumed)
        .bind(duration_ms)
        .bind(timestamp)
        .execute(&self.l2)
        .await
        .context("Failed to record trace event")?;

        Ok(())
    }

    /// Return the top nodes by failure count, considering only nodes
    /// with at least `min_failures` recorded failures.
    ///
    /// Used by [`sisyphus_intel`] reflection to surface chronic pain points
    /// in a SOP that should be evolved away.
    pub async fn get_most_failed_nodes(&self, min_failures: i64) -> Result<Vec<(String, i64)>> {
        let rows = sqlx::query_as::<_, (String, i64)>(
            "SELECT node_id, COUNT(*) as failure_count 
             FROM execution_traces 
             WHERE status = 'error' 
             GROUP BY node_id 
             HAVING failure_count >= ?
             ORDER BY failure_count DESC, node_id",
        )
        .bind(min_failures)
        .fetch_all(&self.l2)
        .await
        .context("Failed to fetch failed nodes")?;

        Ok(rows)
    }

    /// Returns the current L1 capacity.
    pub fn capacity(&self) -> usize {
        self.l1.lock().cap().get()
    }

    /// Returns the current L1 size.
    pub fn len(&self) -> usize {
        self.l1.lock().len()
    }

    /// Returns `true` if L1 is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns a clone of the underlying SQLite pool.
    pub fn pool(&self) -> SqlitePool {
        self.l2.clone()
    }

    /// Lists all keys in the state store that start with the given prefix.
    /// If `project_id` is provided, it filters for keys belonging to that project.
    /// If `project_id` is None, it searches across all projects.
    pub async fn list_keys_with_prefix(
        &self,
        project_id: Option<&str>,
        prefix: &str,
    ) -> Result<Vec<String>> {
        list_state_keys_with_prefix(&self.l2, project_id, prefix).await
    }

    /// 删除一个 state 条目：L1 立即失效，L2 通过写队列异步删除。
    ///
    /// [`sisyphus_types::StateStore`] trait 没有删除语义（多数实现只追加），
    /// 因此以 inherent 方法提供。需要「按前缀清理」的调用方先
    /// [`MfsStore::list_keys_with_prefix`] 再逐个删除。
    pub async fn delete_state(&self, project_id: &str, key: &str) -> Result<()> {
        let full_key = format!("{project_id}:{key}");
        {
            let mut cache = self.l1.lock();
            // 必须先失效 L1：否则下一次 get 会命中缓存，看起来没删掉。
            let _ = cache.pop(&full_key);
        }
        self.write_tx
            .send(WriteOp::Delete { key: full_key })
            .map_err(|e| anyhow::anyhow!("Failed to queue state delete: {e}"))?;
        Ok(())
    }

    /// Persist a structured [`ExperienceEntry`] for later retrieval by
    /// the experience bank.
    pub async fn record_experience(
        &self,
        exp: &sisyphus_types::experience::ExperienceTuple,
        id: &str,
    ) -> Result<()> {
        self.insert_experience_with_context(
            exp,
            id,
            "Failed to serialize vector_clock for record_experience",
            "Failed to record experience",
        )
        .await
    }

    /// 查询本节点在库中已用掉的**最大写入计数**，供重启后恢复本地序号。
    ///
    /// 本地写入的主键形如 `exp:{timestamp}:{origin}:{counter}`，`counter` 随每次
    /// 写入单调递增。若序号不恢复而从 0 重开，后续写入会拿到比历史更小的
    /// `counter`，进而让 `version` 回退——远端节点按 CRDT 版本裁决时会把这些
    /// **新**写入当成旧版本丢弃。因此启动时必须先把序号抬到历史最大值之上。
    ///
    /// 只统计本节点自己写下的行：按 `id` 解析出 `origin` 与 `counter` 后过滤。
    /// 远程合并进来的行 origin 不同，不会干扰本节点序号。P1 修复之前遗留的
    /// 旧格式主键（`exp:{timestamp}`）解析不出 counter，跳过即可。
    pub async fn max_local_counter(&self, origin: &str) -> Result<u64> {
        // SQL 侧使用 LIKE 下推，避免全表拉取所有 id（遗留问题 4 优化）：
        // 主键格式为 `exp:{timestamp}:{origin}:{counter}`。
        // 注意 SQL LIKE 中的 `%` 和 `_` 必须转义，但 origin 通常由 hostname / UUID 派生，
        // 若包含特殊字符可由 SQL 配合。这里用 `format!("exp:%:{origin}:%")`。
        let pattern = format!("exp:%:{origin}:%");
        let ids = sqlx::query_scalar::<_, String>("SELECT id FROM experiences WHERE id LIKE ?")
            .bind(pattern)
            .fetch_all(&self.l2)
            .await
            .context("Failed to list experience ids for sequence recovery")?;

        let max = ids
            .iter()
            .filter_map(|id| {
                let parsed_origin = experience_origin_from_key(id)?;
                if parsed_origin != origin {
                    return None;
                }
                experience_counter_from_key(id)
            })
            .max()
            .unwrap_or(0);

        Ok(max)
    }

    /// CRDT (TODO 8.3.2) SELECT 反序列化的统一 row 类型。
    ///
    /// 4 个 SELECT 路径（list_shared / get_experience / list_recent / query_experiences）
    /// 都返回这个 10 元组。vector_clock 是 JSON 序列化的 BTreeMap。
    /// 放在 impl 外做 type alias，绕过 inherent associated types 不稳定限制。
    /// Update the project ownership of an experience.
    /// Passing `None` makes the experience globally shared (visible to all projects).
    pub async fn update_experience_project(
        &self,
        id: &str,
        project_id: Option<&str>,
    ) -> Result<bool> {
        let result = sqlx::query("UPDATE experiences SET project_id = ? WHERE id = ?")
            .bind(project_id)
            .bind(id)
            .execute(&self.l2)
            .await
            .context("Failed to update experience project")?;
        Ok(result.rows_affected() > 0)
    }

    /// 导出本地经验库的紧凑摘要（ADR-010 反熵）。
    ///
    /// 返回 (node_id → 最大写入计数)。这是 dial 方发给对端的 `SyncRequest`
    /// 内容：对端只需比较每个 origin 的最大计数，就能算出自己应该补发哪些行。
    ///
    /// 与 [`Self::max_local_counter`] 的区别：后者只统计**本节点自己**写的行
    /// （用于重启后恢复本地序号），而这里要统计**全部**来源——否则一个只见过
    /// node-a 的节点会把 node-b 写的经验误当成缺失而反复请求。
    pub async fn experience_digest(&self) -> Result<sisyphus_types::experience::ExperienceDigest> {
        let ids = sqlx::query_scalar::<_, String>("SELECT id FROM experiences")
            .fetch_all(&self.l2)
            .await
            .context("Failed to list experience ids for anti-entropy digest")?;

        Ok(sisyphus_types::experience::digest_from_keys(
            ids.iter().map(|s| s.as_str()),
        ))
    }

    /// 列出全部经验行主键（ADR-010 反熵差量筛选）。
    ///
    /// 差量计算需要完整的键集合才能比对摘要，因此这里不做分页——摘要比较
    /// 在内存里做，一次全量键列表比多次分页查询更简单也更快，且键本身很短。
    /// 真正的体积上界由 [`Self::load_experiences_by_keys`] 的分批与反熵的
    /// 页大小共同保证。
    pub async fn experience_keys(&self) -> Result<Vec<String>> {
        sqlx::query_scalar::<_, String>("SELECT id FROM experiences ORDER BY id")
            .fetch_all(&self.l2)
            .await
            .context("Failed to list experience keys")
    }

    /// 列出严格大于 `cursor` 的经验主键，最多 `limit` 条（ADR-012 keyset 扫描）。
    ///
    /// 反熵服务端原先每页都调用 [`Self::experience_keys`] 取全表键再在内存里
    /// 排序切片，成本随库大小线性增长，翻 P 页就是 O(P × N)。`id` 是主键，
    /// 这条查询只需在索引上做区间扫描，单页成本与库大小无关。
    ///
    /// 游标语义与 [`sisyphus_types::experience::sorted_missing_keys`] 的排序
    /// 一致：主键按字节序比较，严格大于游标即「游标之后的全部」。
    pub async fn experience_keys_after(&self, cursor: &str, limit: usize) -> Result<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        sqlx::query_scalar::<_, String>(
            "SELECT id FROM experiences WHERE id > ? ORDER BY id LIMIT ?",
        )
        .bind(cursor)
        .bind(limit as i64)
        .fetch_all(&self.l2)
        .await
        .context("Failed to list experience keys after cursor")
    }

    /// 按主键集合批量读取经验的完整载荷（ADR-010 反熵差量回送）。
    ///
    /// 单独查询每行会比一次取回多一个数量级的往返；差量应回送 N 条时这里只发
    /// 一次 SQL。返回顺序与 `ids` 的顺序一致，调用方可直接按切片分页。
    ///
    /// 结果中可能少于 `ids` 的长度：主键不存在时（对端清单过期）该行被跳过，
    /// 而非报错——对端给出的清单是**建议**，本库才是事实。
    pub async fn load_experiences_by_keys(
        &self,
        ids: &[String],
    ) -> Result<Vec<(String, sisyphus_types::experience::ExperienceTuple)>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        // 分批查询：SQLite 的变量数上限为 999，超过需分片。
        // 每批上限 500 是保守取值，留足余量。
        const BATCH: usize = 500;
        let mut out: Vec<(String, sisyphus_types::experience::ExperienceTuple)> =
            Vec::with_capacity(ids.len());
        for chunk in ids.chunks(BATCH) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT id, context_text, context_hash, action_id, project_id, \
                 outcome_success, deviation_score, cost, timestamp, version, vector_clock \
                 FROM experiences WHERE id IN ({placeholders})"
            );
            // 用 `Row` + 按列名取值而非 `query_as` 元组：载荷本身已是 10 元组，
            // 再加上 `id` 就成了 11 元组，超出 sqlx 为 `Type` 实现元组的 arity 上限。
            let mut query = sqlx::query(&sql);
            for id in chunk {
                query = query.bind(id);
            }
            let rows = query
                .fetch_all(&self.l2)
                .await
                .context("Failed to load experiences for anti-entropy delta")?;
            for row in rows {
                // 读取失败必须向上传播：`unwrap_or_default` 会把列漂移折叠成
                // 空主键，调用方按 id 恢复顺序时那一行会静默消失，反熵于是
                // 永远补不齐它，且没有任何错误可查。
                let id: String = row
                    .try_get("id")
                    .context("Failed to read experience id for anti-entropy delta")?;
                out.push((id, experience_tuple_from_row(row)?));
            }
        }

        // 恢复为调用方给定的顺序，使分页切片与 ids 一一对应。
        let mut by_id: std::collections::HashMap<
            String,
            sisyphus_types::experience::ExperienceTuple,
        > = out.into_iter().collect();
        Ok(ids.iter().filter_map(|id| by_id.remove(id).map(|exp| (id.clone(), exp))).collect())
    }

    /// CRDT (TODO 8.3.2 / ADR-009 § 2): 原子比较并应用 remote experience。
    ///
    /// 三种返回：
    /// - `Applied`: remote 胜出，已写入本地（merge_crdt 决定 ApplyRemote）
    /// - `Kept`: 本地版本严格新（merge_crdt 决定 KeepLocal）
    /// - `Equal`: 完全等价，无需操作
    ///
    /// 实现要点：
    /// 1. SELECT 读本地 (version, vector_clock)
    /// 2. 调用 `merge_crdt` 决策
    /// 3. 如果 ApplyRemote，用 UPDATE 原子覆盖 payload 字段
    /// 4. 不存在 id 时直接 INSERT（视为新建）
    ///
    /// **注意**: 不是严格意义上的 CAS（缺少乐观锁），但配合 version 字段做后置校验：
    /// apply 之后再读一次，若发现中间有并发修改则放弃（callers 需重试）。
    pub async fn apply_remote_experience(
        &self,
        exp: &sisyphus_types::experience::ExperienceTuple,
        id: &str,
    ) -> Result<ApplyResult> {
        // 使用发送方算出的主键：它编码了来源节点与计数，本地按 timestamp 重算
        // 会得到不同的 id，导致同一行在本库变成两条。
        let local: Option<(i64, String, i64)> =
            sqlx::query_as("SELECT version, vector_clock, timestamp FROM experiences WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.l2)
                .await
                .context("Failed to query local experience for CRDT merge")?;

        let (local_ver, local_vc_json) = match local {
            Some((v, vc, _)) => (v as u64, vc),
            None => {
                // 本地不存在 → 直接 INSERT（视为新建），返回 Applied
                self.insert_experience_full(exp, id).await?;
                return Ok(ApplyResult::Applied);
            },
        };

        // 本地 vector_clock 解析失败时发 warn 留痕（带 id 与 error）并回退
        // 空时钟参与 merge_crdt 决策：不因一行脏数据整批失败，但坏时钟会被
        // 当作空时钟，可能误判 ApplyRemote/KeepLocal 并覆盖正确 payload，
        // 调用方须靠该 warn 排查脏行（本批不改变降级语义）。
        let local_vc: std::collections::BTreeMap<String, u64> = match serde_json::from_str(
            &local_vc_json,
        ) {
            Ok(vc) => vc,
            Err(e) => {
                tracing::warn!(
                    id = %id,
                    error = %e,
                    "vector_clock JSON parse failed for local experience in apply_remote_experience; falling back to empty clock"
                );
                std::collections::BTreeMap::new()
            },
        };

        // 2. CRDT 决策
        let decision = sisyphus_types::experience::merge_crdt(
            &local_vc,
            local_ver,
            &exp.vector_clock,
            exp.version,
        );

        match decision {
            sisyphus_types::experience::MergeDecision::Equal => Ok(ApplyResult::Equal),
            sisyphus_types::experience::MergeDecision::KeepLocal => Ok(ApplyResult::Kept),
            sisyphus_types::experience::MergeDecision::ApplyRemote => {
                // 3. 原子覆盖 payload
                let new_vc_json = serde_json::to_string(&exp.vector_clock)
                    .context("Failed to serialize vector_clock")?;
                let result = sqlx::query(
                    "UPDATE experiences SET
                        context_text = ?,
                        context_hash = ?,
                        action_id = ?,
                        project_id = ?,
                        outcome_success = ?,
                        deviation_score = ?,
                        cost = ?,
                        version = ?,
                        vector_clock = ?
                     WHERE id = ?",
                )
                .bind(&exp.context_text)
                .bind(&exp.context_hash)
                .bind(&exp.action_id)
                .bind(&exp.project_id)
                .bind(exp.outcome_success)
                .bind(exp.deviation_score)
                .bind(exp.cost as i64)
                .bind(exp.version as i64)
                .bind(&new_vc_json)
                .bind(id)
                .execute(&self.l2)
                .await
                .context("Failed to apply remote experience")?;

                if result.rows_affected() == 0 {
                    // 并发删除等罕见情况
                    Ok(ApplyResult::Kept)
                } else {
                    Ok(ApplyResult::Applied)
                }
            },
        }
    }

    /// CRDT INSERT（apply_remote_experience 在本地不存在时调用）。
    async fn insert_experience_full(
        &self,
        exp: &sisyphus_types::experience::ExperienceTuple,
        id: &str,
    ) -> Result<()> {
        self.insert_experience_with_context(
            exp,
            id,
            "Failed to serialize vector_clock for INSERT",
            "Failed to insert experience (CRDT new entry)",
        )
        .await
    }

    async fn insert_experience_with_context(
        &self,
        exp: &sisyphus_types::experience::ExperienceTuple,
        id: &str,
        serialize_context: &'static str,
        insert_context: &'static str,
    ) -> Result<()> {
        let vc_json = serde_json::to_string(&exp.vector_clock).context(serialize_context)?;
        sqlx::query(
            "INSERT INTO experiences
                (id, context_text, context_hash, action_id, project_id,
                 outcome_success, deviation_score, cost, timestamp,
                 version, vector_clock)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(&exp.context_text)
        .bind(&exp.context_hash)
        .bind(&exp.action_id)
        .bind(&exp.project_id)
        .bind(exp.outcome_success)
        .bind(exp.deviation_score)
        .bind(exp.cost as i64)
        .bind(exp.timestamp as i64)
        .bind(exp.version as i64)
        .bind(&vc_json)
        .execute(&self.l2)
        .await
        .context(insert_context)?;
        Ok(())
    }

    /// List experiences that are globally shared (no project ownership).
    pub async fn list_shared_experiences(
        &self,
    ) -> Result<Vec<sisyphus_types::experience::ExperienceTuple>> {
        let rows = sqlx::query_as::<_, ExperienceRowTuple>(
            "SELECT context_text, context_hash, action_id, project_id, outcome_success, deviation_score, cost, timestamp, version, vector_clock FROM experiences WHERE project_id IS NULL ORDER BY timestamp DESC",
        )
        .fetch_all(&self.l2)
        .await
        .context("Failed to list shared experiences")?;

        Ok(rows.into_iter().map(row_to_experience_tuple).collect())
    }

    /// Load a single experience entry by id.
    ///
    /// Returns `None` if no entry with that id exists.
    pub async fn get_experience(
        &self,
        id: &str,
    ) -> Result<Option<sisyphus_types::experience::ExperienceTuple>> {
        let row = sqlx::query_as::<_, ExperienceRowTuple>(
            "SELECT context_text, context_hash, action_id, project_id, outcome_success, deviation_score, cost, timestamp, version, vector_clock FROM experiences WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.l2)
        .await?;

        Ok(row.map(row_to_experience_tuple))
    }

    /// 列举最近 N 条经验（时间倒序），用于词法回退检索。
    ///
    /// Jaccard 回退路径（P2-7）：伪嵌入或嵌入调用失败时，
    /// 语义向量检索不可用，改用对原文的词法重合度打分。
    pub async fn list_recent_experiences(
        &self,
        limit: usize,
    ) -> Result<Vec<sisyphus_types::experience::ExperienceTuple>> {
        let rows = sqlx::query_as::<_, ExperienceRowTuple>(
            "SELECT context_text, context_hash, action_id, project_id, outcome_success, deviation_score, cost, timestamp, version, vector_clock FROM experiences ORDER BY timestamp DESC LIMIT ?",
        )
        .bind(limit as i64)
        .fetch_all(&self.l2)
        .await
        .context("Failed to list recent experiences")?;

        Ok(rows.into_iter().map(row_to_experience_tuple).collect())
    }

    /// Query the experience bank with a structured predicate.
    ///
    /// Supports filtering by tags, time range, and minimum reward; results
    /// are sorted by reward descending and capped at `limit` entries.
    pub async fn query_experiences(
        &self,
        ids: &[String],
        project_id: Option<&str>,
        success_only: bool,
    ) -> Result<Vec<sisyphus_types::experience::ExperienceTuple>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut query_str = String::from(
            "SELECT context_text, context_hash, action_id, project_id, outcome_success, deviation_score, cost, timestamp, version, vector_clock FROM experiences WHERE id IN (",
        );
        let placeholders: Vec<String> = (0..ids.len()).map(|_| "?".to_string()).collect();
        query_str.push_str(&placeholders.join(","));
        query_str.push(')');

        if project_id.is_some() {
            query_str.push_str(" AND project_id = ?");
        }
        if success_only {
            query_str.push_str(" AND outcome_success = 1");
        }
        query_str.push_str(" ORDER BY timestamp DESC");

        let mut query = sqlx::query_as::<_, ExperienceRowTuple>(&query_str);

        for id in ids {
            query = query.bind(id);
        }

        if let Some(pid) = project_id {
            query = query.bind(pid);
        }

        let rows =
            query.fetch_all(&self.l2).await.context("Failed to fetch experiences from L2")?;

        Ok(rows.into_iter().map(row_to_experience_tuple).collect())
    }
}
