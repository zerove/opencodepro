use super::rows::{ExperienceRowTuple, row_to_experience_tuple};
use super::*;
use crate::types::WriteOp;
use sqlx::sqlite::SqlitePoolOptions;

#[cfg(test)]
mod core_tests {
    use super::*;
    use sisyphus_types::StateStore;

    #[tokio::test]
    async fn test_cross_project_isolation_vulnerability() {
        // We use :memory: for fast tests.
        let config = sisyphus_types::CacheConfig::default();
        let store = MfsStore::new("sqlite::memory:", &config).await.expect("Failed to init store");

        // Simulation: Project A sets a value
        let project_a = "project_a";
        let project_b = "project_b";
        let key = "user_preference";
        let val_a = serde_json::json!({"theme": "dark"});
        store.set_state_json(project_a, key, val_a.clone()).await.expect("Set A failed");

        // Simulation: Project B sets the SAME key
        let val_b = serde_json::json!({"theme": "light"});
        store.set_state_json(project_b, key, val_b.clone()).await.expect("Set B failed");

        // Verify: Project A still reads its own value, NOT Project B's
        let result = store.get_state_json(project_a, key).await.expect("Get failed");

        assert_eq!(
            result,
            Some(val_a),
            "Isolation failed: Project B overwrote Project A's state"
        );
    }

    /// P0 ⑤ 回归：事务失败不得丢批——失败时 buffer 保留，重试后完整落库。
    /// 旧实现 `buffer.drain(..)` 在循环首处清空，事务中途 `?` 早退会永久
    /// 丢弃批内剩余操作（本测试的 `buffer.len()==3` 断言在旧实现下为 0）。
    #[tokio::test]
    async fn test_flush_batch_retains_buffer_on_failure_then_retry_persists() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("test pool");
        sqlx::query("CREATE TABLE state (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .execute(&pool)
            .await
            .expect("create state");

        let mut buffer = vec![
            WriteOp::Set {
                key: "a".into(),
                value: serde_json::json!(1),
            },
            WriteOp::Set {
                key: "b".into(),
                value: serde_json::json!(2),
            },
            WriteOp::Delete { key: "c".into() },
        ];

        sqlx::query("DROP TABLE state").execute(&pool).await.expect("drop state");
        let failed = MfsStore::flush_batch(&pool, &mut buffer).await;
        assert!(failed.is_err(), "表被删后 flush 应当失败");
        assert_eq!(buffer.len(), 3, "失败后 buffer 必须保留全部操作，不得丢批");

        sqlx::query("CREATE TABLE state (key TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .execute(&pool)
            .await
            .expect("recreate state");
        MfsStore::flush_batch(&pool, &mut buffer).await.expect("retry flush");
        assert!(buffer.is_empty(), "成功提交后 buffer 应清空");

        let keys: Vec<String> = sqlx::query_scalar("SELECT key FROM state ORDER BY key")
            .fetch_all(&pool)
            .await
            .expect("query state");
        assert_eq!(
            keys,
            vec!["a".to_string(), "b".to_string()],
            "重试后数据完整落库"
        );
    }

    // ── CRDT (TODO 8.3.2) 集成测试 ───────────────────────────────────

    /// In-memory test store helper (mod tests 私有副本，避免借用 cognitive_trace_tests::test_store)
    async fn test_store() -> MfsStore {
        MfsStore::new("sqlite::memory:", &sisyphus_types::CacheConfig::default())
            .await
            .expect("Failed to init store")
    }

    /// 构造一个带 version + vector_clock 的 ExperienceTuple 用于测试。
    fn make_exp_with_clock(
        timestamp: u64,
        text: &str,
        project: Option<&str>,
        node_id: &str,
        version: u64,
    ) -> sisyphus_types::experience::ExperienceTuple {
        let mut vc = std::collections::BTreeMap::new();
        vc.insert(node_id.to_string(), version);
        sisyphus_types::experience::ExperienceTuple {
            context_text: text.into(),
            context_hash: format!("hash-{text}"),
            action_id: "act".into(),
            project_id: project.map(|s| s.into()),
            outcome_success: true,
            deviation_score: 0.1,
            cost: 10,
            timestamp,
            embedding: None,
            visual_embedding: None,
            insight: None,
            version,
            vector_clock: vc,
        }
    }

    /// 测试用的主键推导：与生产路径同一函数，避免两处逻辑漂移。
    fn sid(exp: &sisyphus_types::experience::ExperienceTuple) -> String {
        let (origin, counter) =
            sisyphus_types::experience::infer_origin(&exp.vector_clock, "local-node");
        sisyphus_types::experience::experience_store_id(exp.timestamp, &origin, counter)
    }

    // ── row_to_experience_tuple vector_clock 解析直测 ─────────────────
    // 无 tracing subscriber 夹具：坏时钟用例以返回值（空 map、不 panic）
    // 断言，warn 本身仅由代码路径保证，不断言日志内容。

    fn row_tuple_with_vc(vc_json: &str) -> ExperienceRowTuple {
        (
            "ctx".into(),
            "hash".into(),
            Some("act".into()),
            Some("proj".into()),
            true,
            0.1,
            10,
            1_700_000_000_000,
            7,
            vc_json.into(),
        )
    }

    #[test]
    fn test_row_to_experience_tuple_vector_clock_valid_json() {
        let exp = row_to_experience_tuple(row_tuple_with_vc("{\"node-a\":7,\"node-b\":2}"));
        assert_eq!(exp.vector_clock.get("node-a"), Some(&7));
        assert_eq!(exp.vector_clock.get("node-b"), Some(&2));
        assert_eq!(exp.version, 7);
    }

    #[test]
    fn test_row_to_experience_tuple_vector_clock_bad_json_falls_back_empty() {
        let exp = row_to_experience_tuple(row_tuple_with_vc("{not json"));
        assert!(
            exp.vector_clock.is_empty(),
            "坏 JSON 应回退空时钟且不 panic"
        );
    }

    #[test]
    fn test_row_to_experience_tuple_vector_clock_empty_string_falls_back_empty() {
        let exp = row_to_experience_tuple(row_tuple_with_vc(""));
        assert!(
            exp.vector_clock.is_empty(),
            "空字符串应回退空时钟且不 panic"
        );
    }

    /// apply_remote_experience 坏本地时钟分支：同文件已有内存库脚手架
    /// （test_store / make_exp_with_clock），成本可控，故真实构造：先写入
    /// 本地行，再直接 UPDATE 其 vector_clock 为坏 JSON，随后以同一 id
    /// 应用远端。断言不 panic 且按空时钟决策覆盖（Applied、读回远端时钟）。
    /// warn 无 subscriber 夹具，仅代码路径保证，不断言日志。
    #[tokio::test]
    async fn test_crdt_apply_remote_with_bad_local_vector_clock_does_not_panic() {
        let store = test_store().await;
        let local = make_exp_with_clock(
            1_700_000_000_500,
            "old-bad-clock",
            Some("proj-a"),
            "node-a",
            1,
        );
        let id = "exp:bad-clock:1";
        store.record_experience(&local, id).await.expect("record local failed");
        sqlx::query("UPDATE experiences SET vector_clock = ? WHERE id = ?")
            .bind("{not json")
            .bind(id)
            .execute(&store.l2)
            .await
            .expect("corrupt local vector_clock");

        let remote =
            make_exp_with_clock(1_700_000_000_500, "new-text", Some("proj-a"), "node-a", 5);
        let result = store
            .apply_remote_experience(&remote, id)
            .await
            .expect("apply must not fail on bad local clock");
        assert_eq!(result, crate::store::ApplyResult::Applied);

        let got = store.get_experience(id).await.expect("get failed").expect("missing");
        assert_eq!(got.context_text, "new-text");
        assert_eq!(got.vector_clock.get("node-a"), Some(&5));
    }

    /// record_experience + get_experience roundtrip：version + vector_clock 持久化并反序列化
    #[tokio::test]
    async fn test_crdt_record_and_get_roundtrip_preserves_clock() {
        let store = test_store().await;
        let exp = make_exp_with_clock(
            1_700_000_000_100,
            "crdt-roundtrip",
            Some("proj-a"),
            "node-a",
            7,
        );
        store.record_experience(&exp, &sid(&exp)).await.expect("record failed");

        let got = store
            .get_experience("exp:1700000000100:node-a:7")
            .await
            .expect("get failed")
            .expect("missing");

        assert_eq!(got.version, 7);
        assert_eq!(got.vector_clock.get("node-a"), Some(&7));
        assert_eq!(got.context_text, "crdt-roundtrip");
    }

    /// apply_remote_experience INSERT 路径后 get_experience 也能读回正确 clock
    #[tokio::test]
    async fn test_crdt_apply_remote_insert_then_get_preserves_clock() {
        let store = test_store().await;
        let exp = make_exp_with_clock(
            1_700_000_000_200,
            "remote-insert",
            Some("proj-a"),
            "node-b",
            3,
        );
        let result = store.apply_remote_experience(&exp, &sid(&exp)).await.expect("apply failed");
        assert_eq!(result, crate::store::ApplyResult::Applied);

        let got = store.get_experience(&sid(&exp)).await.expect("get failed").expect("missing");

        assert_eq!(got.version, 3);
        assert_eq!(got.vector_clock.get("node-b"), Some(&3));
    }

    /// apply_remote_experience UPDATE 路径后 get_experience 读回新 clock
    #[tokio::test]
    async fn test_crdt_apply_remote_update_then_get_preserves_new_clock() {
        let store = test_store().await;
        // local version 1
        let local = make_exp_with_clock(1_700_000_000_300, "old-text", Some("proj-a"), "node-a", 1);
        store.record_experience(&local, &sid(&local)).await.expect("record local failed");

        // remote version 5 with 2 nodes
        let mut remote_vc = std::collections::BTreeMap::new();
        remote_vc.insert("node-a".to_string(), 3);
        remote_vc.insert("node-b".to_string(), 2);
        let remote = sisyphus_types::experience::ExperienceTuple {
            context_text: "new-text".into(),
            context_hash: "hash-new".into(),
            action_id: "act".into(),
            project_id: Some("proj-a".into()),
            outcome_success: true,
            deviation_score: 0.2,
            cost: 20,
            timestamp: 1_700_000_000_300,
            embedding: None,
            visual_embedding: None,
            insight: None,
            version: 5,
            vector_clock: remote_vc.clone(),
        };
        let result =
            store.apply_remote_experience(&remote, &sid(&remote)).await.expect("apply failed");
        assert_eq!(result, crate::store::ApplyResult::Applied);

        let got = store.get_experience(&sid(&remote)).await.expect("get failed").expect("missing");

        assert_eq!(got.version, 5);
        assert_eq!(got.vector_clock, remote_vc);
        assert_eq!(got.context_text, "new-text");
    }

    /// list_shared_experiences 反序列化 version + vector_clock
    #[tokio::test]
    async fn test_crdt_list_shared_preserves_clock() {
        let store = test_store().await;
        // share via update_experience_project (project_id = None)
        let exp = make_exp_with_clock(1_700_000_000_400, "shared-text", None, "node-x", 11);
        store.record_experience(&exp, &sid(&exp)).await.expect("record failed");

        let shared = store.list_shared_experiences().await.expect("list failed");

        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].version, 11);
        assert_eq!(shared[0].vector_clock.get("node-x"), Some(&11));
        assert_eq!(shared[0].project_id, None);
    }

    /// list_recent_experiences 反序列化 vector_clock（含多节点）
    #[tokio::test]
    async fn test_crdt_list_recent_preserves_multi_node_clock() {
        let store = test_store().await;
        let mut vc = std::collections::BTreeMap::new();
        vc.insert("node-a".to_string(), 5);
        vc.insert("node-b".to_string(), 3);
        let exp = sisyphus_types::experience::ExperienceTuple {
            context_text: "multi-node".into(),
            context_hash: "hash-multi".into(),
            action_id: "act".into(),
            project_id: Some("proj-x".into()),
            outcome_success: true,
            deviation_score: 0.0,
            cost: 0,
            timestamp: 1_700_000_000_500,
            embedding: None,
            visual_embedding: None,
            insight: None,
            version: 8,
            vector_clock: vc.clone(),
        };
        store.record_experience(&exp, &sid(&exp)).await.expect("record failed");

        let recent = store.list_recent_experiences(10).await.expect("list failed");

        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].version, 8);
        assert_eq!(recent[0].vector_clock, vc);
    }

    /// query_experiences（多 id IN 路径）反序列化 vector_clock
    #[tokio::test]
    async fn test_crdt_query_experiences_preserves_clock() {
        let store = test_store().await;
        let exp1 = make_exp_with_clock(1_700_000_000_601, "q1", Some("proj-q"), "node-q", 2);
        let exp2 = make_exp_with_clock(1_700_000_000_602, "q2", Some("proj-q"), "node-q", 4);
        store.record_experience(&exp1, &sid(&exp1)).await.expect("rec 1");
        store.record_experience(&exp2, &sid(&exp2)).await.expect("rec 2");

        let results = store
            .query_experiences(&[sid(&exp1), sid(&exp2)], Some("proj-q"), false)
            .await
            .expect("query failed");

        assert_eq!(results.len(), 2);
        for r in &results {
            assert!(r.version >= 2);
            assert_eq!(r.vector_clock.get("node-q"), Some(&r.version));
        }
    }

    /// 损坏的 vector_clock JSON 应回退到空 map（不 panic）
    #[tokio::test]
    async fn test_crdt_corrupted_vector_clock_falls_back_to_empty() {
        let store = test_store().await;
        // 直接插入合法记录
        let exp = make_exp_with_clock(1_700_000_000_700, "baseline", Some("proj-x"), "node-x", 1);
        store.record_experience(&exp, &sid(&exp)).await.expect("rec failed");

        // 通过 sqlite 直接注入损坏的 vector_clock
        sqlx::query("UPDATE experiences SET vector_clock = ? WHERE id = ?")
            .bind("{not valid json")
            .bind("exp:1700000000700:node-x:1")
            .execute(&store.l2)
            .await
            .expect("corrupt update");

        let got = store
            .get_experience("exp:1700000000700:node-x:1")
            .await
            .expect("get failed")
            .expect("missing");

        // version 仍可读，vector_clock 回退为空
        assert_eq!(got.version, 1);
        assert!(got.vector_clock.is_empty());
    }

    /// 合法行经新签名应正常返回，且可空列 NULL 仍正确解码为 None
    /// （project_id = None 时不得被折叠成 Some("")）。
    #[tokio::test]
    async fn test_load_experiences_by_keys_valid_row_preserved() {
        let store = test_store().await;
        let exp = make_exp_with_clock(1_700_000_000_800, "anti-entropy-ok", None, "node-z", 4);
        let id = sid(&exp);
        store.record_experience(&exp, &id).await.expect("rec failed");

        let got = store
            .load_experiences_by_keys(&[id.clone()])
            .await
            .expect("load valid row must succeed");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, id);
        assert_eq!(got[0].1.context_text, "anti-entropy-ok");
        assert_eq!(got[0].1.project_id, None, "NULL project_id 应解码为 None");
        assert_eq!(got[0].1.action_id, "act");
        assert_eq!(got[0].1.cost, 10);
        assert_eq!(got[0].1.version, 4);
        assert_eq!(got[0].1.vector_clock.get("node-z"), Some(&4));
    }

    /// 类型漂移坏行（cost 存文本）：经 load_experiences_by_keys 应返回 Err，
    /// 且错误链指明列名，不得静默折叠成空经验。
    #[tokio::test]
    async fn test_load_experiences_by_keys_bad_cost_type_propagates_with_column_name() {
        let store = test_store().await;
        let exp = make_exp_with_clock(
            1_700_000_000_900,
            "anti-entropy-bad",
            Some("proj-b"),
            "node-z",
            2,
        );
        let id = sid(&exp);
        store.record_experience(&exp, &id).await.expect("rec failed");

        sqlx::query("UPDATE experiences SET cost = ? WHERE id = ?")
            .bind("not-a-number")
            .bind(&id)
            .execute(&store.l2)
            .await
            .expect("corrupt cost to text");

        let err =
            store.load_experiences_by_keys(&[id]).await.expect_err("坏行应传播错误而非静默降级");
        let chain = format!("{err:?}");
        assert!(chain.contains("cost"), "错误应指明列名 cost，实际: {chain}");
    }

    /// vector_clock 内容坏 JSON 保留既有降级：经 load 仍 Ok 且空时钟（不扩大传播）。
    #[tokio::test]
    async fn test_load_experiences_by_keys_bad_vector_clock_json_still_falls_back() {
        let store = test_store().await;
        let exp = make_exp_with_clock(
            1_700_000_001_000,
            "anti-entropy-vc",
            Some("proj-v"),
            "node-z",
            3,
        );
        let id = sid(&exp);
        store.record_experience(&exp, &id).await.expect("rec failed");

        sqlx::query("UPDATE experiences SET vector_clock = ? WHERE id = ?")
            .bind("{not json")
            .bind(&id)
            .execute(&store.l2)
            .await
            .expect("corrupt vector_clock");

        let got = store.load_experiences_by_keys(&[id]).await.expect("坏时钟 JSON 不应整批失败");
        assert_eq!(got.len(), 1);
        assert!(got[0].1.vector_clock.is_empty(), "坏时钟应回退空时钟");
    }
}

#[cfg(test)]
mod cognitive_trace_tests {
    use super::*;
    use sisyphus_types::ExecutionEvent;

    fn step_event(step: &str) -> ExecutionEvent {
        ExecutionEvent::CognitiveStep {
            step: step.to_string(),
            message: format!("{step} message"),
            metrics: Some(sisyphus_types::CognitiveMetrics {
                iteration: 1,
                deviation: 0.2,
                confidence: 0.8,
                progress: 0.5,
                token_cost: 10,
                stability: 0.9,
                info_gain: 0.1,
            }),
        }
    }

    async fn test_store() -> MfsStore {
        MfsStore::new("sqlite::memory:", &sisyphus_types::CacheConfig::default())
            .await
            .expect("Failed to init store")
    }

    #[tokio::test]
    async fn test_record_and_get_roundtrip() {
        let store = test_store().await;
        let ev = step_event("Predicting");
        store
            .record_cognitive_trace("proj", "sop-a", 1700000000123, &ev)
            .await
            .expect("record failed");

        let rows = store.get_cognitive_traces("proj", None, 10).await.expect("get failed");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].timestamp_ms, 1700000000123);
        assert_eq!(rows[0].sop_id, "sop-a");
        assert!(
            matches!(rows[0].event, ExecutionEvent::CognitiveStep { ref step, .. } if step == "Predicting")
        );
    }

    #[tokio::test]
    async fn test_get_filters_sop_and_orders_newest_first() {
        let store = test_store().await;
        store
            .record_cognitive_trace("proj", "sop-a", 1000, &step_event("StepA1"))
            .await
            .expect("test step");
        store
            .record_cognitive_trace("proj", "sop-a", 2000, &step_event("StepA2"))
            .await
            .expect("test step");
        store
            .record_cognitive_trace("proj", "sop-b", 3000, &step_event("StepB1"))
            .await
            .expect("test step");

        // 全部：新在前
        let all = store.get_cognitive_traces("proj", None, 10).await.expect("test step");
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].sop_id, "sop-b");

        // 按 sop 过滤
        let sop_a = store.get_cognitive_traces("proj", Some("sop-a"), 10).await.expect("test step");
        assert_eq!(sop_a.len(), 2);
        assert!(sop_a.iter().all(|r| r.sop_id == "sop-a"));
        assert_eq!(sop_a[0].timestamp_ms, 2000);
        assert_eq!(sop_a[1].timestamp_ms, 1000);
    }

    #[tokio::test]
    async fn test_get_respects_limit_and_project_isolation() {
        let store = test_store().await;
        for i in 0..5 {
            store
                .record_cognitive_trace("proj", "sop-a", 1000 + i, &step_event(&format!("S{i}")))
                .await
                .expect("test step");
        }
        store
            .record_cognitive_trace("other", "sop-a", 9999, &step_event("OtherProj"))
            .await
            .expect("test step");

        let limited =
            store.get_cognitive_traces("proj", Some("sop-a"), 2).await.expect("test step");
        assert_eq!(limited.len(), 2);
        assert_eq!(limited[0].timestamp_ms, 1004);
        assert_eq!(limited[1].timestamp_ms, 1003);

        // 项目隔离：other 项目仅一条，proj 项目不含它
        let other = store.get_cognitive_traces("other", None, 10).await.expect("test step");
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].timestamp_ms, 9999);
    }

    fn reflect_event(decision: &str) -> ExecutionEvent {
        ExecutionEvent::MicroReflection {
            node_name: "node-a".to_string(),
            prediction: "pred".to_string(),
            actual: "actual".to_string(),
            decision: decision.to_string(),
            updates: None,
            reason: Some("tolerance".to_string()),
        }
    }

    fn step_event_no_metrics(step: &str) -> ExecutionEvent {
        ExecutionEvent::CognitiveStep {
            step: step.to_string(),
            message: format!("{step} message"),
            metrics: None,
        }
    }

    #[tokio::test]
    async fn test_cognitive_trace_summary_aggregates() {
        let store = test_store().await;
        store
            .record_cognitive_trace("proj", "sop-a", 1000, &step_event("Predicting"))
            .await
            .expect("test step");
        store
            .record_cognitive_trace("proj", "sop-a", 2000, &step_event("Reflecting"))
            .await
            .expect("test step");
        store
            .record_cognitive_trace("proj", "sop-a", 3000, &step_event_no_metrics("Critiquing"))
            .await
            .expect("test step");
        store
            .record_cognitive_trace("proj", "sop-b", 4000, &reflect_event("ADJUST"))
            .await
            .expect("test step");
        store
            .record_cognitive_trace("proj", "sop-b", 5000, &reflect_event("continue"))
            .await
            .expect("test step");

        let summary =
            store.cognitive_trace_summary("proj", None, 100).await.expect("summary failed");

        assert_eq!(summary.total_decisions, 5);
        // 3 个 CognitiveStep：2 个带 metrics（均值分母=2），1 个不带。
        assert_eq!(summary.step_count, 3);
        assert_eq!(summary.reflection_count, 2);
        assert!((summary.avg_deviation - 0.2).abs() < 1e-9);
        assert!((summary.avg_confidence - 0.8).abs() < 1e-9);
        assert!((summary.avg_stability - 0.9).abs() < 1e-9);
        assert!((summary.avg_info_gain - 0.1).abs() < 1e-9);
        assert_eq!(summary.total_token_cost, 20);
        // decision 大小写归一化：ADJUST + CONTINUE
        assert_eq!(summary.decision_counts.get("ADJUST"), Some(&1));
        assert_eq!(summary.decision_counts.get("CONTINUE"), Some(&1));
        // 时间窗口：新在前 → last=5000, first=1000
        assert_eq!(summary.first_timestamp_ms, 1000);
        assert_eq!(summary.last_timestamp_ms, 5000);
    }

    #[tokio::test]
    async fn test_cognitive_trace_summary_sop_filter_and_limit() {
        let store = test_store().await;
        for i in 0..4 {
            store
                .record_cognitive_trace("proj", "sop-a", 1000 + i, &step_event(&format!("S{i}")))
                .await
                .expect("test step");
        }
        store
            .record_cognitive_trace("proj", "sop-b", 9999, &reflect_event("PIVOT"))
            .await
            .expect("test step");

        // SOP 过滤：仅 sop-a 的 4 条
        let sop_a =
            store.cognitive_trace_summary("proj", Some("sop-a"), 100).await.expect("test step");
        assert_eq!(sop_a.total_decisions, 4);
        assert_eq!(sop_a.step_count, 4);
        assert_eq!(sop_a.reflection_count, 0);

        // limit：仅聚合最近 2 条（sop-a 的 1003/1002）
        let limited =
            store.cognitive_trace_summary("proj", Some("sop-a"), 2).await.expect("test step");
        assert_eq!(limited.total_decisions, 2);
        assert_eq!(limited.first_timestamp_ms, 1002);
        assert_eq!(limited.last_timestamp_ms, 1003);
    }
}

#[cfg(test)]
mod snapshot_restore_tests {
    use super::*;
    use serde_json::json;
    use sisyphus_types::StateStore;

    async fn mem() -> MfsStore {
        MfsStore::new("sqlite::memory:", &sisyphus_types::CacheConfig::default()).await.unwrap()
    }

    #[tokio::test]
    async fn snapshot_restore_reverts_value_to_snapshot_data() {
        let store = mem().await;
        store.set_state_json("p", "k", json!(1)).await.unwrap();

        let base = store.take_snapshot().await.unwrap();
        assert_eq!(base.data.get("p:k"), Some(&json!(1)));

        store.set_state_json("p", "k", json!(2)).await.unwrap();
        assert_eq!(
            store.get_state_json("p", "k").await.unwrap(),
            Some(json!(2))
        );

        store.restore_snapshot(base).await.unwrap();
        assert_eq!(
            store.get_state_json("p", "k").await.unwrap(),
            Some(json!(1))
        );
    }
}

#[cfg(test)]
mod list_keys_with_prefix_order_tests {
    use super::*;
    use sisyphus_types::StateStore;

    #[tokio::test]
    async fn list_keys_with_prefix_is_ordered_by_key() {
        let store = MfsStore::new("sqlite::memory:", &sisyphus_types::CacheConfig::default())
            .await
            .unwrap();
        store.set_state_json("p", "proposal:c", serde_json::json!(3)).await.unwrap();
        store.set_state_json("p", "proposal:a", serde_json::json!(1)).await.unwrap();
        store.set_state_json("p", "proposal:b", serde_json::json!(2)).await.unwrap();
        store.set_state_json("p", "other", serde_json::json!(9)).await.unwrap();
        store.flush().await.unwrap();

        let keys = store.list_keys_with_prefix(Some("p"), "proposal:").await.unwrap();
        assert_eq!(
            keys,
            vec![
                "proposal:a".to_string(),
                "proposal:b".to_string(),
                "proposal:c".to_string()
            ]
        );
    }
}
