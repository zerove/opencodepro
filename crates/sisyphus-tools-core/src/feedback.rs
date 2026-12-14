//! Feedback collection and querying for agent response correction.
//!
//! ## Sub-modules
//! - [`types`]: Feedback and FeedbackStore.

pub mod types;

pub use types::{Feedback, FeedbackStore};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn unique_temp_dir() -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("sisyphus_feedback_test_{n}"));
        // 清掉上一次运行残留的目录。
        //
        // 计数器只在**单次进程内**递增，跨进程会从 0 重新开始。若上次运行留下
        // `sisyphus_feedback_test_0`，本次运行的第一个测试就会复用它——
        // 而 `test_query_when_base_path_not_exists` 的前提正是"目录不存在"，
        // 于是该断言（及依赖空目录的查询类用例）在高频重复运行下成组失败。
        //
        // 与 `wisdom.rs` 的同名函数保持一致；那里早已有这一步。
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn sample_feedback(
        agent_id: &str,
        request: &str,
        output: &str,
        correction: &str,
        tags: Vec<&str>,
    ) -> Feedback {
        Feedback {
            agent_id: agent_id.to_string(),
            original_request: request.to_string(),
            original_output: output.to_string(),
            corrected_output: correction.to_string(),
            timestamp: 1000,
            tags: tags.into_iter().map(|s| s.to_string()).collect(),
        }
    }

    #[tokio::test]
    async fn test_save_and_load_for_agent() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        let feedback = sample_feedback(
            "agent_a",
            "List files in /tmp",
            "file1, file2",
            "Use ls -la /tmp for details",
            vec!["security"],
        );

        store.save_feedback(feedback).await.expect("save should succeed");

        let loaded = store.load_all_for_agent("agent_a").await.expect("load should succeed");
        assert_eq!(loaded.len(), 1, "should load exactly one feedback");
        assert_eq!(loaded[0].original_request, "List files in /tmp");
        assert!(loaded[0].tags.contains(&"security".to_string()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_load_nonexistent_agent_returns_empty() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        let loaded = store.load_all_for_agent("ghost").await.expect("load should succeed");
        assert!(loaded.is_empty(), "nonexistent agent should return empty");
    }

    #[tokio::test]
    async fn test_get_recent_feedback_returns_latest() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        for i in 0..5 {
            let mut fb = sample_feedback(
                "agent_b",
                &format!("request {}", i),
                "output",
                "correction",
                vec![],
            );
            fb.timestamp = i as i64 * 100;
            store.save_feedback(fb).await.expect("save should succeed");
        }

        let recent =
            store.get_recent_feedback("agent_b", 2).await.expect("get_recent should succeed");
        assert_eq!(recent.len(), 2, "should return only 2 entries");
        assert_eq!(
            recent[0].original_request, "request 4",
            "most recent should be first"
        );
        assert_eq!(
            recent[1].original_request, "request 3",
            "second most recent should be second"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_query_feedback_by_topic() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        store
            .save_feedback(sample_feedback(
                "agent_c",
                "How to parse JSON",
                "use serde",
                "use serde with derive",
                vec!["rust"],
            ))
            .await
            .unwrap();
        store
            .save_feedback(sample_feedback(
                "agent_c",
                "How to read a file",
                "use fs::read",
                "use fs::read_to_string",
                vec!["io"],
            ))
            .await
            .unwrap();
        store
            .save_feedback(sample_feedback(
                "agent_d",
                "JSON serialization",
                "use serde_json",
                "use serde_json::to_string",
                vec!["rust", "json"],
            ))
            .await
            .unwrap();

        let results = store.query_feedback("json", None).await.expect("query should succeed");
        assert_eq!(results.len(), 2, "should find 2 entries matching 'json'");

        let results = store
            .query_feedback("json", Some(vec!["rust".to_string()]))
            .await
            .expect("query with tags should succeed");
        assert_eq!(results.len(), 2, "should find 2 entries matching 'json' with tag 'rust' (both entries 1 and 3 have 'rust' tag)");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_query_feedback_across_agents() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        store
            .save_feedback(sample_feedback(
                "agent_e",
                "Fix memory leak",
                "free memory",
                "use Arc",
                vec!["performance"],
            ))
            .await
            .unwrap();
        store
            .save_feedback(sample_feedback(
                "agent_f",
                "Fix memory issue",
                "check heap",
                "use valgrind",
                vec!["debug"],
            ))
            .await
            .unwrap();
        store
            .save_feedback(sample_feedback(
                "agent_g",
                "Add new feature",
                "implement module",
                "use module system",
                vec!["feature"],
            ))
            .await
            .unwrap();

        let results =
            store.query_feedback("memory", None).await.expect("cross-agent query should succeed");
        assert_eq!(
            results.len(),
            2,
            "should find 2 entries across agents matching 'memory'"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_query_empty_store() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        let results = store
            .query_feedback("anything", None)
            .await
            .expect("query on empty store should succeed");
        assert!(
            results.is_empty(),
            "empty store should return empty results"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_feedback_new_sets_reasonable_timestamp() {
        let feedback = Feedback::new(
            "agent_h".to_string(),
            "test".to_string(),
            "out".to_string(),
            "corr".to_string(),
            vec![],
        );
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
        assert!(feedback.timestamp > 0, "timestamp should be set");
        assert!(
            (feedback.timestamp - now).abs() < 5,
            "timestamp should be close to current time"
        );
    }

    #[tokio::test]
    async fn test_save_creates_directory_automatically() {
        let dir = unique_temp_dir();
        assert!(!dir.exists(), "test dir should not exist yet");
        let store = FeedbackStore::new(&dir);

        let feedback = sample_feedback("agent_i", "request", "output", "correction", vec!["test"]);
        store.save_feedback(feedback).await.expect("save should auto-create directory");

        assert!(dir.exists(), "directory should have been created");
        assert!(dir.join("agent_i.json").exists(), "agent file should exist");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_save_appends_multiple_entries() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        for i in 0..3 {
            let fb = sample_feedback("agent_j", &format!("req_{}", i), "out", "corr", vec![]);
            store.save_feedback(fb).await.expect("save should succeed");
        }

        let all = store.load_all_for_agent("agent_j").await.expect("load should succeed");
        assert_eq!(all.len(), 3, "should have accumulated 3 entries");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_get_recent_returns_all_when_limit_exceeds_count() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        for i in 0..3 {
            let mut fb = sample_feedback("agent_k", &format!("req_{}", i), "out", "corr", vec![]);
            fb.timestamp = i as i64;
            store.save_feedback(fb).await.expect("save should succeed");
        }

        let recent =
            store.get_recent_feedback("agent_k", 99).await.expect("get_recent should succeed");
        assert_eq!(
            recent.len(),
            3,
            "should return all entries when limit > count"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_get_recent_for_nonexistent_agent_returns_empty() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        let recent =
            store.get_recent_feedback("ghost_agent", 5).await.expect("get_recent should succeed");
        assert!(recent.is_empty(), "nonexistent agent should return empty");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_query_no_matches() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        store
            .save_feedback(sample_feedback(
                "agent_l",
                "alpha",
                "beta",
                "gamma",
                vec!["x"],
            ))
            .await
            .unwrap();
        store
            .save_feedback(sample_feedback(
                "agent_l",
                "delta",
                "epsilon",
                "zeta",
                vec!["y"],
            ))
            .await
            .unwrap();

        let results = store.query_feedback("ZZZZ_ZZZZ", None).await.expect("query should succeed");
        assert!(results.is_empty(), "no matches should return empty");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_query_with_tags_no_match() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        store
            .save_feedback(sample_feedback(
                "agent_m",
                "alpha",
                "beta",
                "gamma",
                vec!["rust"],
            ))
            .await
            .unwrap();

        let results = store
            .query_feedback("alpha", Some(vec!["python".to_string()]))
            .await
            .expect("query should succeed");
        assert!(results.is_empty(), "tag mismatch should return empty");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_query_when_base_path_not_exists() {
        let dir = unique_temp_dir();
        assert!(!dir.exists(), "dir should not exist");
        let store = FeedbackStore::new(&dir);

        let results = store
            .query_feedback("anything", None)
            .await
            .expect("query on nonexistent path should succeed");
        assert!(results.is_empty(), "should return empty without error");
        assert!(!dir.exists(), "query should not create the directory");
    }

    #[tokio::test]
    async fn test_feedback_with_empty_tags() {
        let fb = Feedback::new(
            "agent_n".to_string(),
            "req".to_string(),
            "out".to_string(),
            "corr".to_string(),
            vec![],
        );
        assert!(
            fb.tags.is_empty(),
            "empty tags list should be stored as empty"
        );
    }

    #[tokio::test]
    async fn test_save_and_query_multiword_query() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);

        store
            .save_feedback(sample_feedback(
                "agent_o",
                "How to parse JSON in Rust",
                "use serde_json",
                "use serde_json with derive",
                vec!["rust", "json"],
            ))
            .await
            .unwrap();
        store
            .save_feedback(sample_feedback(
                "agent_o",
                "How to read a file",
                "use fs::read_to_string",
                "use fs::read",
                vec!["io"],
            ))
            .await
            .unwrap();

        let results = store.query_feedback("JSON", None).await.expect("query should succeed");
        assert_eq!(results.len(), 1, "should find 1 entry matching 'JSON'");

        let results = store.query_feedback("json", None).await.expect("query should succeed");
        assert_eq!(results.len(), 1, "should be case-insensitive");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 规模探针：已有 n 条时再追加一条的耗时（整文件重写代价），只打印不设阈值。
    /// 默认忽略，仅手动运行（`-- --ignored --nocapture`）观察拐点。
    #[tokio::test]
    #[ignore = "耗时基准，按需手动运行；绝对值随机器而变，不适合 CI 断言"]
    async fn probe_append_scales_with_existing_count() {
        let dir = unique_temp_dir();
        let store = FeedbackStore::new(&dir);
        let mut appended = 0usize;
        for target in [1usize, 10, 50, 200, 1000] {
            for i in appended..target {
                store
                    .save_feedback(sample_feedback(
                        "probe",
                        &format!("req-{i}"),
                        "out",
                        "corr",
                        vec![],
                    ))
                    .await
                    .expect("追加探针反馈必须成功");
            }
            appended = target;
            let started = std::time::Instant::now();
            store
                .save_feedback(sample_feedback("probe", "req-probe", "out", "corr", vec![]))
                .await
                .expect("追加探针反馈必须成功");
            println!(
                "feedback_append_existing={target} elapsed={:?}",
                started.elapsed()
            );
            appended += 1;
            let expected = appended;
            let loaded = store.load_all_for_agent("probe").await.expect("加载必须成功");
            assert_eq!(loaded.len(), expected);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_save_twice_roundtrip_no_tmp_residue() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = FeedbackStore::new(tmp.path());

        store
            .save_feedback(sample_feedback(
                "agent_atomic",
                "req-1",
                "out-1",
                "corr-1",
                vec!["t1"],
            ))
            .await
            .expect("first save");
        store
            .save_feedback(sample_feedback(
                "agent_atomic",
                "req-2",
                "out-2",
                "corr-2",
                vec!["t2"],
            ))
            .await
            .expect("second save");

        let loaded = store.load_all_for_agent("agent_atomic").await.expect("load after two saves");
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].original_request, "req-1");
        assert_eq!(loaded[0].original_output, "out-1");
        assert_eq!(loaded[0].corrected_output, "corr-1");
        assert_eq!(loaded[0].tags, vec!["t1".to_string()]);
        assert_eq!(loaded[1].original_request, "req-2");
        assert_eq!(loaded[1].original_output, "out-2");
        assert_eq!(loaded[1].corrected_output, "corr-2");
        assert_eq!(loaded[1].tags, vec!["t2".to_string()]);

        let mut names: Vec<String> = std::fs::read_dir(tmp.path())
            .expect("read_dir")
            .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec!["agent_atomic.json".to_string()],
            "无临时文件残留"
        );
    }

    #[tokio::test]
    async fn test_save_on_corrupt_file_quarantines_and_succeeds() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = FeedbackStore::new(tmp.path());
        let corrupt = b"{ not valid json";
        std::fs::write(tmp.path().join("agent_corrupt.json"), corrupt).expect("seed corrupt file");

        // 新语义：save 内部 load 隔离损坏文件后以空列表续写，不再报错。
        store
            .save_feedback(sample_feedback(
                "agent_corrupt",
                "req",
                "out",
                "corr",
                vec![],
            ))
            .await
            .expect("损坏隔离后 save 应成功");

        let loaded = store.load_all_for_agent("agent_corrupt").await.expect("load after save");
        assert_eq!(loaded.len(), 1, "隔离后只含新反馈");
        assert_eq!(loaded[0].original_request, "req");

        // .bak 内容即原损坏字节，原路径已是新文件。
        let baks: Vec<PathBuf> = std::fs::read_dir(tmp.path())
            .expect("read_dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("agent_corrupt.corrupt-") && n.ends_with(".bak"))
            })
            .collect();
        assert_eq!(baks.len(), 1, "应有单个隔离备份: {baks:?}");
        assert_eq!(
            std::fs::read(&baks[0]).expect("read bak"),
            corrupt,
            ".bak 即原损坏字节"
        );

        let residue: Vec<String> = std::fs::read_dir(tmp.path())
            .expect("read_dir")
            .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
            .filter(|n| n.contains(".tmp."))
            .collect();
        assert!(residue.is_empty(), "无临时残留: {residue:?}");
    }

    #[tokio::test]
    async fn test_load_and_query_on_corrupt_file_return_empty_and_quarantine() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = FeedbackStore::new(tmp.path());
        let corrupt = b"{ not valid json";
        std::fs::write(tmp.path().join("agent_bad.json"), corrupt).expect("seed corrupt file");

        let loaded = store.load_all_for_agent("agent_bad").await.expect("load 隔离后归空");
        assert!(loaded.is_empty());
        assert!(
            !tmp.path().join("agent_bad.json").exists(),
            "原文件已被隔离改名"
        );

        // get_recent 走 load，隔离后为空；query 不再被单文件损坏阻断。
        let recent = store.get_recent_feedback("agent_bad", 5).await.expect("get_recent");
        assert!(recent.is_empty());
        let queried = store.query_feedback("anything", None).await.expect("query");
        assert!(queried.is_empty());

        // save 可续写。
        store
            .save_feedback(sample_feedback("agent_bad", "req2", "out", "corr", vec![]))
            .await
            .expect("隔离后 save 可续写");
        assert_eq!(
            store.load_all_for_agent("agent_bad").await.expect("load").len(),
            1
        );
        let baks: Vec<_> = std::fs::read_dir(tmp.path())
            .expect("read_dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("bak"))
            .collect();
        assert_eq!(baks.len(), 1);
        assert_eq!(std::fs::read(&baks[0]).expect("read bak"), corrupt);
        let residue: Vec<String> = std::fs::read_dir(tmp.path())
            .expect("read_dir")
            .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
            .filter(|n| n.contains(".tmp."))
            .collect();
        assert!(residue.is_empty(), "无临时残留: {residue:?}");
    }

    // 本 crate 未启用 rt-multi-thread（且 StorageLock 的进程内守卫非 Send）：
    // 用 std 线程各建一个单线程运行时并发 save，避免 spawn 的 Send 约束与 flavor 限制。
    #[test]
    fn test_concurrent_save_same_agent_no_lost_update() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let store = std::sync::Arc::new(FeedbackStore::new(tmp.path()));
        let mut handles = Vec::new();
        for task in 0..4 {
            let store = store.clone();
            handles.push(std::thread::spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("runtime");
                rt.block_on(async {
                    for i in 0..5 {
                        store
                            .save_feedback(sample_feedback(
                                "agent_concurrent",
                                &format!("req-task{task}-{i}"),
                                "out",
                                "corr",
                                vec![],
                            ))
                            .await
                            .expect("concurrent save");
                    }
                });
            }));
        }
        for handle in handles {
            handle.join().expect("writer thread");
        }

        let rt =
            tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let loaded = rt.block_on(store.load_all_for_agent("agent_concurrent")).expect("load all");
        assert_eq!(loaded.len(), 20, "4 任务×5 条并发追加不得丢更新");
        let mut requests: Vec<&str> = loaded.iter().map(|f| f.original_request.as_str()).collect();
        requests.sort_unstable();
        requests.dedup();
        assert_eq!(requests.len(), 20, "不得重复或丢失: {requests:?}");

        let residue: Vec<String> = std::fs::read_dir(tmp.path())
            .expect("read_dir")
            .filter_map(|e| e.ok().and_then(|e| e.file_name().into_string().ok()))
            .filter(|n| n.contains(".tmp.") || n.ends_with(".lock"))
            .collect();
        assert!(residue.is_empty(), "无临时/锁残留: {residue:?}");
    }
}
