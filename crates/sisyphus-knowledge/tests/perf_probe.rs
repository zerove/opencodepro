//! 知识库实现层性能探针（手动触发，不进入默认测试集）。
//!
//! 目的：为「是否需要引入向量检索 / 换存储后端」这类架构决策提供实测数字，
//! 而不是仅凭静态阅读代码推断瓶颈。
//!
//! 运行方式（release 才有参考意义）：
//! ```text
//! cargo test -p sisyphus-knowledge --release --test perf_probe -- --ignored --nocapture
//! ```

use hnsw_rs::hnsw::Hnsw;
use hnsw_rs::prelude::*;
use sisyphus_knowledge::{AssetManager, KnowledgeGraph};
use sisyphus_types::asset::{AssetContent, AssetKind, CognitiveAsset, InsightData};
use std::time::Instant;

// 模拟 Embedding 维度：使用 OpenAI text-embedding-3-small 的维度 1536
const DIM: usize = 1536;

/// 构造一个描述字段足够长的 Insight 资产，贴近真实认知资产的文本体量。
fn make_asset(idx: usize) -> CognitiveAsset {
    let id = format!("asset_{idx}");
    CognitiveAsset {
        id: id.clone(),
        kind: AssetKind::Insight,
        name: format!("Insight {idx}"),
        description: format!(
            "observation about subsystem {idx} and its interaction with the engine"
        ),
        content: AssetContent::Insight(InsightData {
            observation: format!("subsystem {idx} behaves correctly under load"),
            reasoning: "derived from repeated execution traces".into(),
            evidence_ids: vec![format!("ev_{idx}")],
            confidence: 0.8,
        }),
        metadata: Default::default(),
        version: 1,
        created_at: 0,
    }
}

fn bench_add_asset(n: usize) {
    let mut graph = KnowledgeGraph::new();
    let started = Instant::now();
    for i in 0..n {
        graph.add_asset(make_asset(i)).expect("unique id must insert");
    }
    println!(
        "add_asset      n={n:<6} total={:?}  per_op={:?}",
        started.elapsed(),
        started.elapsed() / n as u32
    );
}

fn bench_query(n: usize) {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("knowledge.json");
    let mgr = AssetManager::new(path);

    rt.block_on(async {
        for i in 0..n {
            mgr.save_asset(
                &format!("asset_{i}"),
                format!("Insight {i}"),
                make_asset(i).content,
                1.0,
            )
            .await
            .expect("insert");
        }

        // 命中场景：查询串在 name/description 里存在。
        let started = Instant::now();
        let hits = mgr.query_tools_for_goal("subsystem").await;
        println!(
            "query(hit)     n={n:<6} total={:?}  matched={}",
            started.elapsed(),
            hits.len()
        );

        // 未命中场景：最坏情况，必须扫完全表。
        let started = Instant::now();
        let misses = mgr.query_tools_for_goal("zzz_no_such_token").await;
        println!(
            "query(miss)    n={n:<6} total={:?}  matched={}",
            started.elapsed(),
            misses.len()
        );

        // 全量快照落盘：当前实现每次 save() 都重写整个文件。
        let started = Instant::now();
        mgr.save().await.expect("save");
        println!("save(full)     n={n:<6} total={:?}", started.elapsed());
    });
}

/// 基于 HNSW 的语义原型
fn bench_hnsw_prototype(n: usize) {
    // 1. 模拟 Embedding 转化：实际应用时这里是 Embedding 模型调用
    let mut data = Vec::with_capacity(n);
    for _ in 0..n {
        let vec: Vec<f32> = (0..DIM).map(|_| rand::random::<f32>()).collect();
        data.push(vec);
    }

    // 2. 构建 HNSW 索引
    let started = Instant::now();
    let hnsw = Hnsw::new(
        16,        // max_nb_connection
        n,         // max_elements
        16,        // max_layer
        40,        // ef_construction
        DistL2 {}, // distance
    );

    for i in 0..n {
        hnsw.insert((&data[i], i));
    }
    println!(
        "hnsw_build     n={n:<6} total={:?}  per_op={:?}",
        started.elapsed(),
        started.elapsed() / n as u32
    );

    // 3. 查询测试
    let started = Instant::now();
    let query_vec: Vec<f32> = (0..DIM).map(|_| rand::random::<f32>()).collect();
    let search_result = hnsw.search(&query_vec, 5, 16); // Top 5
    println!(
        "hnsw_query     n={n:<6} total={:?}  found={}",
        started.elapsed(),
        search_result.len()
    );
}

#[test]
#[ignore = "耗时基准，按需手动运行；绝对值随机器而变，不适合 CI 断言"]
fn knowledge_perf_probe() {
    println!("\n=== sisyphus-knowledge 实现层性能探针 ===");
    for n in [100usize, 1_000, 5_000] {
        bench_add_asset(n);
    }
    for n in [100usize, 1_000, 5_000] {
        bench_query(n);
    }
    for n in [100usize, 1_000, 5_000] {
        bench_hnsw_prototype(n);
    }
    println!("=== 探针结束 ===\n");
}
