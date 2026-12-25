//! 嵌入缓存回归：同一文本在一次执行内会被多处检索/写入重复请求。
//!
//! 单请求实测（mock embedding，每次请求 5 次嵌入请求）：prepare 检索、
//! 复杂度分析 ×2、反思写入、演进检索都使用同一 `context_text`。
//! 缓存只折叠“同文本 → 同向量”的重复嵌入，不缓存数据库检索结果。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use sisyphus_mem::experience_bank::VectorExperienceBank;
use sisyphus_mem::store::MfsStore;
use sisyphus_mem::vector_memory::VectorMemoryStore;
use sisyphus_tools_llm::EmbeddingClient;
use sisyphus_types::TypesError;
use sisyphus_types::experience::{ExperienceBank, ExperienceQuery, ExperienceTuple};

struct CountingEmbedder {
    calls: AtomicUsize,
    fail_next: AtomicBool,
}

impl CountingEmbedder {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            fail_next: AtomicBool::new(false),
        })
    }
}

#[async_trait]
impl EmbeddingClient for CountingEmbedder {
    async fn embed(&self, text: &str) -> Result<Vec<f32>, TypesError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_next.swap(false, Ordering::SeqCst) {
            return Err(TypesError::InternalError("embed boom".into()));
        }
        // 确定性向量：同文本同向量（与生产嵌入实现的前提一致）。
        Ok(vec![text.len() as f32, 1.0, 0.5])
    }
}

async fn bank_with(embedder: Arc<CountingEmbedder>) -> VectorExperienceBank {
    let cache = sisyphus_types::CacheConfig::default();
    let store = Arc::new(MfsStore::new("sqlite::memory:", &cache).await.expect("状态库"));
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.expect("向量池");
    let vectors = Arc::new(VectorMemoryStore::new(pool).await.expect("向量库"));
    VectorExperienceBank::new(store, vectors, embedder).await.expect("经验库")
}

fn query(text: &str) -> ExperienceQuery {
    ExperienceQuery {
        query_text: text.into(),
        context_hash: format!("hash-{text}"),
        action_id: None,
        project_id: None,
        visual_embedding: None,
        limit: 5,
    }
}

fn experience(text: &str) -> ExperienceTuple {
    ExperienceTuple {
        context_text: text.into(),
        context_hash: format!("hash-{text}"),
        action_id: "action".into(),
        project_id: None,
        outcome_success: true,
        deviation_score: 0.0,
        cost: 0,
        timestamp: 1_700_000_000,
        embedding: None,
        visual_embedding: None,
        insight: None,
        version: 0,
        vector_clock: Default::default(),
    }
}

#[tokio::test]
async fn repeated_text_reuses_embedding_but_replays_vector_search() {
    let embedder = CountingEmbedder::new();
    let bank = bank_with(embedder.clone()).await;

    assert!(bank.query_similar(query("same goal")).await.expect("第一次检索").is_empty());
    assert!(bank.query_similar(query("same goal")).await.expect("第二次检索").is_empty());
    assert_eq!(
        embedder.calls.load(Ordering::SeqCst),
        1,
        "同文本的第二次检索不应再次嵌入"
    );

    bank.record(experience("same goal")).await.expect("记录经验");
    assert_eq!(
        embedder.calls.load(Ordering::SeqCst),
        1,
        "record 不应重新嵌入同一文本"
    );

    let found = bank.query_similar(query("same goal")).await.expect("记录后检索");
    assert_eq!(found.len(), 1, "嵌入缓存不得缓存检索结果");
    assert_eq!(found[0].context_text, "same goal");
    assert_eq!(embedder.calls.load(Ordering::SeqCst), 1);

    // 向量检索本身没有相似度阈值，这里只锁定“不同文本必须重新嵌入”。
    let _ = bank.query_similar(query("other goal")).await.expect("新文本检索");
    assert_eq!(
        embedder.calls.load(Ordering::SeqCst),
        2,
        "不同文本必须重新嵌入"
    );
}

#[tokio::test]
async fn embedding_failure_is_not_cached() {
    let embedder = CountingEmbedder::new();
    let bank = bank_with(embedder.clone()).await;

    embedder.fail_next.store(true, Ordering::SeqCst);
    let fallback = bank.query_similar(query("flaky")).await.expect("失败应走词法降级");
    assert!(fallback.is_empty());
    assert_eq!(embedder.calls.load(Ordering::SeqCst), 1);

    let retry = bank.query_similar(query("flaky")).await.expect("重试应走嵌入路径");
    assert!(retry.is_empty());
    assert_eq!(embedder.calls.load(Ordering::SeqCst), 2, "失败不得写入缓存");
}
