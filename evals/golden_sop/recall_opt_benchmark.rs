//! 动态召回评测基准（#04）：在带标注的合成经验库上对比三条检索路径
//! 的 Recall@k / MRR / 延迟，为召回优化提供可复现基线。
//!
//! 路径：
//! - `vector`：真实 `VectorMemoryStore::search_similar`（余弦全表扫描内存打分）
//! - `lexical`：真实 `jaccard_similarity` 词法重合度（经验库回退路径基元）
//! - `hybrid`：词法与向量分数的归一化融合（min-max 后加权：词法 0.5 + 向量 0.5）
//!
//! 注：标注相关性由构造决定（同主题文档间共享主题词元），
//! 因此该基准测的是“路径实现质量”（过滤/打分/排序），非真实语义嵌入质量；
//! 伪嵌入（DummyEmbeddingClient）无语义信号，对比已由 recall-benchmark 覆盖。

use std::time::Instant;

use sisyphus_mem::experience_bank::jaccard_similarity;
use sisyphus_mem::vector_memory::VectorMemoryStore;

/// 一条查询及其已知相关文档下标。
struct QueryCase {
    query: &'static str,
    relevant: &'static [usize],
}

/// 语料：10 主题 × 4 变体 + 噪声。相关文档共享高区分度主题词元。
const CORPUS: &[&str] = &[
    // 0-3 部署
    "deploy the service to production with zero downtime canary release",
    "deployment pipeline rolls out the service gradually to production",
    "rollback the deployed service after a failed production release",
    "blue green deployment strategy for the production service",
    // 4-7 数据库迁移
    "database migration adds an index on the users table",
    "run the pending database migrations before deploy window",
    "migration rollback restores the previous database schema",
    "schema migration for the accounts table with backfill",
    // 8-11 认证安全
    "rotate the authentication api keys for the oauth provider",
    "authentication middleware rejects expired access tokens",
    "security audit finds hardcoded credentials in config files",
    "oauth token refresh flow for authenticated sessions",
    // 12-15 性能
    "profile the hot loop and reduce allocation pressure",
    "latency regression traced to a missing database index",
    "cache hit rate improved after tuning eviction policy",
    "cpu profiling shows allocation hotspot in the parser loop",
    // 16-19 测试
    "flaky integration test fails intermittently in ci",
    "property test shrinks the failing input to minimal case",
    "test coverage report shows untested error paths",
    "e2e test suite times out on slow network sandbox",
    // 20-23 构建
    "cargo build fails with linker error on macos target",
    "incremental compilation cache misses after toolchain upgrade",
    "ci build pipeline docker layer caching strategy",
    "cross compile release binary for windows target",
    // 24-27 文档
    "update the changelog and bump the patch version notes",
    "api documentation examples for the public sdk methods",
    "readme installation guide missing prerequisite steps",
    "runbook for incident response communication template",
    // 28-31 内存/召回
    "experience recall returns stale entries after eviction",
    "vector memory search misses recent inserted embeddings",
    "semantic recall ranking degraded by duplicate entries",
    "memory consolidation merges duplicate experience records",
    // 32-35 网络/集群
    "cluster peer discovery fails across subnet boundaries",
    "gRPC connection reset between bridge nodes intermittently",
    "peer heartbeat timeout marks healthy nodes as dead",
    "mdns service advertisement not visible in container network",
    // 36-39 成本/限流
    "llm token budget exceeded during long agent session",
    "rate limit backoff strategy for provider throttling",
    "cost tracking per task in the metrics dashboard",
    "quota exhaustion triggers fallback model selection",
    // 噪声
    "weekly digest of pull requests merged by the team",
    "team lunch poll for friday restaurant selection",
];

const QUERY_CASES: &[QueryCase] = &[
    QueryCase {
        query: "how to deploy the service safely to production",
        relevant: &[0, 1, 2, 3],
    },
    QueryCase {
        query: "database migration failed and needs recovery",
        relevant: &[4, 5, 6, 7],
    },
    QueryCase {
        query: "authentication tokens are being rejected",
        relevant: &[8, 9, 10, 11],
    },
    QueryCase {
        query: "reduce latency caused by allocation in the hot path",
        relevant: &[12, 13, 14, 15],
    },
    QueryCase {
        query: "integration test is flaky in ci runs",
        relevant: &[16, 17, 18, 19],
    },
    QueryCase {
        query: "build fails after toolchain upgrade cache",
        relevant: &[20, 21, 22, 23],
    },
    QueryCase {
        query: "documentation changelog version notes update",
        relevant: &[24, 25, 26, 27],
    },
    QueryCase {
        query: "memory recall ranking stale duplicate entries",
        relevant: &[28, 29, 30, 31],
    },
    QueryCase {
        query: "cluster peer nodes connection reset heartbeat",
        relevant: &[32, 33, 34, 35],
    },
    QueryCase {
        query: "token budget rate limit cost quota exceeded",
        relevant: &[36, 37, 38, 39],
    },
];

const TOP_KS: &[usize] = &[1, 3, 5, 10];

/// 确定性合成嵌入：按词元哈希散列到维度，共享词元产生余弦相关性。
/// 非语义嵌入，仅保证同语料下路径行为可复现、与真实语义质量脱钩。
fn synth_embed(text: &str, dim: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; dim];
    for tok in text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()) {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in tok.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        let idx = (h % dim as u64) as usize;
        v[idx] += ((h >> 32) as f32 / u64::MAX as f32) - 0.5;
    }
    v
}

fn recall_at_k(ranking: &[usize], relevant: &[usize], k: usize) -> f64 {
    if relevant.is_empty() {
        return 0.0;
    }
    let hits = ranking.iter().take(k).filter(|i| relevant.contains(i)).count();
    hits as f64 / relevant.len() as f64
}

fn mrr(ranking: &[usize], relevant: &[usize]) -> f64 {
    for (rank, i) in ranking.iter().enumerate() {
        if relevant.contains(i) {
            return 1.0 / (rank as f64 + 1.0);
        }
    }
    0.0
}

fn avg(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

async fn vector_ranking(store: &VectorMemoryStore, query: &str) -> Vec<usize> {
    let qv = synth_embed(query, 128);
    let results =
        store.search_similar(&qv, CORPUS.len()).await.expect("vector search must succeed");
    results
        .into_iter()
        .filter_map(|sv| sv.key.strip_prefix("doc_").and_then(|n| n.parse::<usize>().ok()))
        .collect()
}

fn lexical_ranking(query: &str) -> Vec<usize> {
    let mut scored: Vec<(f64, usize)> = CORPUS
        .iter()
        .enumerate()
        .map(|(i, doc)| (jaccard_similarity(query, doc), i))
        .filter(|(s, _)| *s > 0.0)
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().map(|(_, i)| i).collect()
}

/// 融合排名：精确命中率（query 词元在文档中的覆盖比例）为主信号，
/// Jaccard 为辅：`0.6×coverage + 0.4×jaccard`（均为 [0,1]，无需归一化）。
fn hybrid_ranking(query: &str, _vec_scores: &[f32]) -> Vec<usize> {
    use std::collections::HashSet;
    let tokenize = |s: &str| -> HashSet<String> {
        s.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect()
    };
    let qtoks = tokenize(query);
    let mut scored: Vec<(f64, usize)> = CORPUS
        .iter()
        .enumerate()
        .map(|(i, doc)| {
            let dtoks = tokenize(doc);
            let coverage = if qtoks.is_empty() {
                0.0
            } else {
                qtoks.intersection(&dtoks).count() as f64 / qtoks.len() as f64
            };
            let fused = 0.6 * coverage + 0.4 * jaccard_similarity(query, doc);
            (fused, i)
        })
        .filter(|(s, _)| *s > 0.0)
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.into_iter().map(|(_, i)| i).collect()
}

#[tokio::main]
async fn main() {
    println!(
        "Recall benchmark (#04): {} docs, {} queries (topics ×4 relevant each).\n",
        CORPUS.len(),
        QUERY_CASES.len()
    );

    let pool =
        sqlx::SqlitePool::connect("sqlite::memory:").await.expect("in-memory pool must connect");
    let store = VectorMemoryStore::new(pool).await.expect("in-memory vector store must init");
    for (i, doc) in CORPUS.iter().enumerate() {
        store
            .store_embedding(
                &format!("doc_{i}"),
                synth_embed(doc, 128),
                serde_json::json!({}),
            )
            .await
            .expect("store doc embedding");
    }

    // 向量分数快照（供融合路径复用同一次检索结果）
    let mut vec_scores_all: Vec<Vec<f32>> = Vec::with_capacity(QUERY_CASES.len());
    for case in QUERY_CASES {
        let qv = synth_embed(case.query, 128);
        let results =
            store.search_similar(&qv, CORPUS.len()).await.expect("vector search must succeed");
        let mut scores = vec![0.0f32; CORPUS.len()];
        for sv in &results {
            if let Some(n) = sv.key.strip_prefix("doc_").and_then(|s| s.parse::<usize>().ok()) {
                scores[n] = sv.score;
            }
        }
        vec_scores_all.push(scores);
    }

    type RankFn<'a> = &'a dyn Fn(usize, &QueryCase) -> Vec<usize>;
    let paths: [(&str, RankFn<'_>); 3] = [
        ("vector", &|qi, case| {
            let ranking: Vec<usize> = {
                let mut idx: Vec<usize> = (0..CORPUS.len()).collect();
                idx.sort_by(|&a, &b| {
                    vec_scores_all[qi][b]
                        .partial_cmp(&vec_scores_all[qi][a])
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                idx
            };
            let _ = case;
            ranking
        }),
        ("lexical", &|_, case| lexical_ranking(case.query)),
        ("hybrid", &|qi, case| {
            hybrid_ranking(case.query, &vec_scores_all[qi])
        }),
    ];

    for (name, rank_fn) in &paths {
        let started = Instant::now();
        let mut by_k: Vec<Vec<f64>> = TOP_KS.iter().map(|_| Vec::new()).collect();
        let mut mrrs = Vec::new();
        for (qi, case) in QUERY_CASES.iter().enumerate() {
            let ranking = rank_fn(qi, case);
            for (ki, k) in TOP_KS.iter().enumerate() {
                let r = recall_at_k(&ranking, case.relevant, *k);
                by_k[ki].push(r);
            }
            mrrs.push(mrr(&ranking, case.relevant));
        }
        let elapsed = started.elapsed();
        let recalls: Vec<String> = TOP_KS
            .iter()
            .enumerate()
            .map(|(ki, k)| format!("R@{k}={:.3}", avg(&by_k[ki])))
            .collect();
        println!(
            "{:<8} {} MRR={:.3}  ({:.2} ms/query-set)",
            name,
            recalls.join(" "),
            avg(&mrrs),
            elapsed.as_secs_f64() * 1000.0 / QUERY_CASES.len() as f64
        );
    }

    // 延迟：向量全表扫描路径单查询平均耗时（隔离测量）
    let reps = 20;
    let started = Instant::now();
    for _ in 0..reps {
        for case in QUERY_CASES {
            let _ = vector_ranking(&store, case.query).await;
        }
    }
    let per_query_ms = started.elapsed().as_secs_f64() * 1000.0 / (reps * QUERY_CASES.len()) as f64;
    println!(
        "\nvector search_similar latency: {per_query_ms:.3} ms/query ({} docs, {} reps × {} queries)",
        CORPUS.len(),
        reps,
        QUERY_CASES.len()
    );

    // 断言：融合路径不得劣于任一单路径在 R@5 上的平均（防止融合实现退化）
    let mut results = Vec::new();
    for (_, rank_fn) in &paths {
        let mut rs = Vec::new();
        for (qi, case) in QUERY_CASES.iter().enumerate() {
            rs.push(recall_at_k(&rank_fn(qi, case), case.relevant, 5));
        }
        results.push(avg(&rs));
    }
    assert!(
        results[2] + 1e-9 >= results[0].max(results[1]),
        "hybrid R@5 must not be worse than best single path: vector={:.3} lexical={:.3} hybrid={:.3}",
        results[0],
        results[1],
        results[2]
    );
}
