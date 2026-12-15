//! 处理函数单元测试：接线、SSE 转发器、认知映射 payload 与健康检查纯函数。

// ---------------------------------------------------------------------------
// 单元测试：health_deep_assess 纯函数（无需完整桥接服务）
// ---------------------------------------------------------------------------

mod wiring_tests {
    use super::super::wire_execution_events;
    use crate::http::sse_replay::SsePublisher;
    use sisyphus_types::ExecutionEvent;

    /// 核心回归测试：接线必须产生一个**活的**转发器，
    /// 内核通过返回的 sender 发送的事件必须真的到达 SSE 订阅者。
    ///
    /// 这正是旧实现失败的地方 —— 它只返回 sender 而丢弃 receiver，
    /// 内核 send 立即 Err。此测试若退回旧写法必然失败。
    #[tokio::test]
    async fn wired_sender_delivers_events_to_sse() {
        for (label, event_tx_param) in [("未传", None), ("显式 true", Some(true))] {
            let publisher = SsePublisher::new(16, 16);
            let mut sse_rx = publisher.subscribe();
            let (kern_tx, handle) =
                wire_execution_events(publisher, event_tx_param, "sop-w".to_string(), None);

            let kern_tx = kern_tx.expect(
                "event_tx 未传或为 true 时必须返回内核 sender —— \
                 旧实现虽返回 sender 但丢弃 receiver，事件无处可去",
            );
            kern_tx
                .send(ExecutionEvent::NodeStarted {
                    node_name: "n".to_string(),
                })
                .expect("返回的 sender 必须仍然有效（receiver 不得被丢弃）");

            let got = sse_rx.recv().await.expect("SSE 订阅者应收到事件");
            assert_eq!(got.event_type(), "node_started", "case: {label}");
            assert_eq!(got.sop_id(), Some("sop-w"), "case: {label}");

            drop(kern_tx);
            let handle = handle.expect("转发器句柄");
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("转发器应退出")
                .expect("不得 panic");
        }
    }

    /// 显式 `event_tx: false` 是调用方明确不要，必须完全不建转发器。
    #[tokio::test]
    async fn explicit_false_disables_forwarding() {
        let publisher = SsePublisher::new(16, 16);
        let (kern_tx, handle) =
            wire_execution_events(publisher, Some(false), "sop-off".to_string(), None);

        assert!(kern_tx.is_none(), "event_tx=false 时不应创建内核 sender");
        assert!(handle.is_none(), "event_tx=false 时不应创建转发器");
    }

    /// 转发器句柄必须被 await（而非被丢弃/abort），否则执行末尾的事件会丢。
    /// 本测试确认：sender 释放后，转发器在有限时间内自行结束 —— 这是
    /// handler 里 `handle.await` 能够正常返回的前提。
    #[tokio::test]
    async fn forwarder_handle_resolves_after_sender_dropped() {
        let publisher = SsePublisher::new(16, 16);
        let mut sse_rx = publisher.subscribe();
        let (kern_tx, handle) = wire_execution_events(publisher, None, "sop-q".to_string(), None);
        let kern_tx = kern_tx.expect("应有 sender");

        kern_tx
            .send(ExecutionEvent::ExecutionComplete {
                result: sisyphus_types::NodeOutput::from(serde_json::json!("done")),
            })
            .expect("sender 应有效");

        // 末尾事件必须已经送达，handle 才可能结束
        let _ = sse_rx.recv().await.expect("应收到 execution_complete");

        let handle = handle.expect("转发器句柄");
        drop(kern_tx);
        tokio::time::timeout(std::time::Duration::from_secs(5), handle)
            .await
            .expect("sender 释放后转发器必须自行退出，否则 handler 的 await 会挂起")
            .expect("不得 panic");
    }
}

mod sse_forwarder_tests {
    use super::super::spawn_sse_event_forwarder;
    use crate::http::sse_handlers::{matches_filters, SseFilters};
    use crate::http::sse_replay::SsePublisher;
    use sisyphus_types::ExecutionEvent;
    use tokio::sync::mpsc;

    /// 端到端验证转发器：内核 mpsc 里的 ExecutionEvent 必须真的到达
    /// SSE 广播订阅者。旧实现丢弃 receiver，此链路完全不存在。
    #[tokio::test]
    async fn execution_events_reach_sse_subscribers() {
        let publisher = SsePublisher::new(32, 32);
        let mut sse_rx = publisher.subscribe();
        let (kern_tx, kern_rx) = mpsc::unbounded_channel::<ExecutionEvent>();

        let handle = spawn_sse_event_forwarder(publisher, kern_rx, "sop-live".to_string(), None);

        // 模拟内核在执行过程中推送的典型事件序列
        kern_tx
            .send(ExecutionEvent::NodeStarted {
                node_name: "fetch".to_string(),
            })
            .expect("转发器应仍在运行");
        kern_tx
            .send(ExecutionEvent::NodeCompleted {
                node_name: "fetch".to_string(),
                output: sisyphus_types::NodeOutput::from(serde_json::json!("rows")),
                fuel_consumed: 5,
                duration_ms: 50,
            })
            .expect("转发器应仍在运行");
        kern_tx
            .send(ExecutionEvent::ExecutionComplete {
                result: sisyphus_types::NodeOutput::from(serde_json::json!("all done")),
            })
            .expect("转发器应仍在运行");

        // 顺序与数量都必须保真
        let first = sse_rx.recv().await.expect("应收到 node_started");
        let second = sse_rx.recv().await.expect("应收到 node_completed");
        let third = sse_rx.recv().await.expect("应收到 execution_complete");

        assert_eq!(first.event_type(), "node_started");
        assert_eq!(second.event_type(), "node_completed");
        assert_eq!(third.event_type(), "execution_complete");

        // 每个事件都必须归属正确 sop，否则无法按 sop 订阅
        for ev in [&first, &second, &third] {
            assert_eq!(ev.sop_id(), Some("sop-live"));
            assert!(matches_filters(
                ev,
                &SseFilters {
                    sop_id: Some("sop-live".to_string()),
                    ..Default::default()
                }
            ));
            assert!(!matches_filters(
                ev,
                &SseFilters {
                    sop_id: Some("other-sop".to_string()),
                    ..Default::default()
                }
            ));
        }

        // 关闭 sender 后转发器应自行退出（不能泄漏 task）
        drop(kern_tx);
        tokio::time::timeout(std::time::Duration::from_secs(5), handle)
            .await
            .expect("转发器应在 channel 关闭后退出，不得挂起")
            .expect("转发器 task 不应 panic");
    }

    /// 无 SSE 订阅者时，转发器必须安静地丢弃事件而不是让内核执行失败。
    #[tokio::test]
    async fn forwarder_survives_absent_subscribers() {
        // 无人订阅：发布器创建时内部接收端即被丢弃。
        let publisher = SsePublisher::new(8, 8);

        let (kern_tx, kern_rx) = mpsc::unbounded_channel::<ExecutionEvent>();
        let handle = spawn_sse_event_forwarder(publisher, kern_rx, "sop-x".to_string(), None);

        for _ in 0..20 {
            kern_tx
                .send(ExecutionEvent::NodeStarted {
                    node_name: "n".to_string(),
                })
                .expect("发送不应因无订阅者而中断");
        }
        drop(kern_tx);

        tokio::time::timeout(std::time::Duration::from_secs(5), handle)
            .await
            .expect("无订阅者时也应正常退出")
            .expect("不得 panic");
    }

    /// 转发器必须把缓冲区里已排队的事件全部推完才退出。
    /// 若实现为「收到即 abort」，执行末尾的完成事件会在客户端侧丢失。
    #[tokio::test]
    async fn forwarder_drains_buffered_events_before_exit() {
        let publisher = SsePublisher::new(64, 64);
        let mut sse_rx = publisher.subscribe();
        let (kern_tx, kern_rx) = mpsc::unbounded_channel::<ExecutionEvent>();

        // 先灌满缓冲，再启动转发器 —— 事件必须一条不落地送达
        for _ in 0..10 {
            kern_tx
                .send(ExecutionEvent::NodeStarted {
                    node_name: "n".to_string(),
                })
                .expect("转发器未启动，channel 仍有容量");
        }
        let handle = spawn_sse_event_forwarder(publisher, kern_rx, "sop-drain".to_string(), None);
        drop(kern_tx);

        let mut received = 0;
        while let Ok(_ev) = sse_rx.try_recv() {
            received += 1;
        }
        // 等转发器退出后再数，确保不是"还没推完"
        tokio::time::timeout(std::time::Duration::from_secs(5), handle)
            .await
            .expect("应退出")
            .expect("不得 panic");

        let mut total = received;
        while sse_rx.try_recv().is_ok() {
            total += 1;
        }
        assert_eq!(
            total, 10,
            "已排队的 10 个事件必须全部送达，实际只收到 {total} 个"
        );
    }
}

mod cognitive_map_payload_tests {
    /// `stream_cognitive_map_handler` 在无活跃映射时推送 `absent` 事件。
    /// sop_id 来自 URL 路径，构造 payload 时必须保证输出恒为合法 JSON。
    fn absent_payload(sop_id: &str) -> String {
        serde_json::json!({
            "sop_id": sop_id,
            "message": "No active cognitive map",
        })
        .to_string()
    }

    #[test]
    fn absent_payload_is_valid_json_for_hostile_sop_ids() {
        // 这些字符都能出现在 URL 路径中。用 format! 拼接会产出非法 JSON，
        // 客户端 JSON.parse 抛异常；webui 的 catch 是空的，表现为静默失败。
        for hostile in ["normal", "a\"b", "x\\y", "a\nb", "{\"evil\":1}", "中文项目"] {
            let raw = absent_payload(hostile);
            let parsed: serde_json::Value = serde_json::from_str(&raw)
                .unwrap_or_else(|e| panic!("sop_id={hostile:?} 产出非法 JSON {raw:?}: {e}"));

            // 不只是「能解析」——值必须原样往返，不能被截断或改写
            assert_eq!(
                parsed["sop_id"], hostile,
                "sop_id={hostile:?} 未原样往返，实际 {raw:?}"
            );
            assert_eq!(parsed["message"], "No active cognitive map");
        }
    }

    /// 回归防护：确认 format! 拼接确实会产生非法 JSON。
    /// 若本测试失败，说明该反例已不成立，可移除。
    #[test]
    fn format_string_concatenation_would_produce_invalid_json() {
        let hostile = "a\"b";
        let broken = format!(r#"{{"sop_id":"{hostile}","message":"No active cognitive map"}}"#);
        assert!(
            serde_json::from_str::<serde_json::Value>(&broken).is_err(),
            "format! 拼接本应产生非法 JSON，若现在合法说明反例需重新选择"
        );
    }
}

mod execution_event_tx_tests {
    use sisyphus_types::ExecutionEvent;
    use tokio::sync::mpsc;

    /// 当前 `execute_goal_handler` / `execute_composite_handler` 的写法：
    /// 只取 `unbounded_channel()` 的 sender，receiver 立即被丢弃。
    /// 本测试固定该行为的语义后果，作为接线前的诊断基线。
    #[test]
    fn dropping_receiver_silently_swallows_execution_events() {
        let tx = mpsc::unbounded_channel::<ExecutionEvent>().0;

        // receiver 已随 tuple 丢弃，send 返回 Err —— 事件被静默吞掉，
        // 调用方无法察觉，且不会 panic 或记录日志。
        let res = tx.send(ExecutionEvent::NodeStarted {
            node_name: "fetch".to_string(),
        });
        assert!(
            res.is_err(),
            "丢弃 receiver 后 send 必须失败，否则事件流向不明"
        );

        // 后续事件同样静默失败，说明这是稳定的丢失而非偶发
        assert!(tx
            .send(ExecutionEvent::NodeCompleted {
                node_name: "fetch".to_string(),
                output: sisyphus_types::NodeOutput::from(serde_json::json!("ok")),
                fuel_consumed: 0,
                duration_ms: 1,
            })
            .is_err());
    }

    /// 保留 receiver 时事件可被消费 —— 与上一测试对照，说明缺陷在丢弃而非发送端。
    #[tokio::test]
    async fn retained_receiver_receives_execution_events() {
        let (tx, mut rx) = mpsc::unbounded_channel::<ExecutionEvent>();
        tx.send(ExecutionEvent::NodeStarted {
            node_name: "fetch".to_string(),
        })
        .expect("receiver 存活时 send 应成功");

        let got = rx.recv().await.expect("应收到事件");
        match got {
            ExecutionEvent::NodeStarted { node_name } => assert_eq!(node_name, "fetch"),
            other => panic!("期望 NodeStarted，实际: {other:?}"),
        }
    }
}

mod health_deep_tests {
    use super::super::health_deep_assess;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// 每次测试分配一个唯一子目录，避免与并行测试冲突。
    /// 测试结束后用 best-effort 方式清理临时文件。
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn unique_tmp_dir() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("sisyphus_health_deep_test_{pid}_{n}"));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn cleanup(dir: &std::path::Path) {
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn session_db_file_present_is_ok() {
        let dir = unique_tmp_dir();
        let db = dir.join("sessions.db");
        std::fs::write(&db, b"").unwrap();
        let (all_ok, components) = health_deep_assess(&db, true, None);
        assert!(all_ok);
        assert_eq!(components["session_db"]["status"], "ok");
        assert_eq!(components["shared_http"]["status"], "ok");
        assert_eq!(components["kernel"]["status"], "ok");
        cleanup(&dir);
    }

    #[test]
    fn session_db_parent_exists_is_ok() {
        // DB 未创建但父目录存在 → ok（首次启动场景）
        let dir = unique_tmp_dir();
        let (all_ok, components) = health_deep_assess(&dir.join("nonexistent.db"), true, None);
        assert!(all_ok);
        assert_eq!(components["session_db"]["status"], "ok");
        cleanup(&dir);
    }

    #[test]
    fn session_db_path_nonexistent_parent_is_degraded() {
        // 父目录不存在 → degraded
        let db = PathBuf::from("/this/path/should/never/exist/abc/sessions.db");
        let (all_ok, components) = health_deep_assess(&db, true, None);
        assert!(!all_ok);
        assert_eq!(components["session_db"]["status"], "degraded");
    }

    #[test]
    fn shared_http_absent_does_not_count_as_degraded() {
        // CLI/dev 模式无 LLM 客户端：absent 不触发 degraded
        let dir = unique_tmp_dir();
        let db = dir.join("sessions.db");
        std::fs::write(&db, b"").unwrap();
        let (all_ok, components) = health_deep_assess(&db, false, None);
        assert!(all_ok, "absent shared_http must not degrade overall status");
        assert_eq!(components["shared_http"]["status"], "absent");
        cleanup(&dir);
    }
    #[test]
    fn components_map_has_three_required_keys() {
        let (all_ok, components) = health_deep_assess(
            std::path::Path::new("/tmp/should_work/db.sqlite"),
            false,
            None,
        );
        // 父目录 /tmp/should_work/ 不存在 → degraded，但仍应包含三个组件键
        assert!(!all_ok);
        assert!(components.contains_key("session_db"));
        assert!(components.contains_key("shared_http"));
        assert!(components.contains_key("kernel"));
    }

    // ── Token budget 集成（阶段 7.1 增强）──────────────────────
    // 纯函数 health_deep_assess 的 token_budget 行为：
    //   - exhausted → degraded（即使 cap 充足）
    //   - usage / cap ≥ 0.9 → degraded
    //   - usage / cap < 0.9 且未耗尽 → ok
    //   - cap = None（unbounded tracker）→ ok
    //   - token_budget = None → 不添加该组件键

    use sisyphus_intel::token_budget::{TokenBudgetSnapshot, TokenBudgetTracker};

    fn snap(usage: u64, cap: Option<u64>, exhausted: bool) -> TokenBudgetSnapshot {
        TokenBudgetSnapshot {
            usage,
            cap,
            exhausted,
        }
    }

    #[test]
    fn token_budget_unbounded_is_ok() {
        let s = snap(50_000, None, false);
        let (all_ok, components) =
            health_deep_assess(std::path::Path::new("/tmp/x.db"), true, Some(&s));
        assert!(all_ok);
        assert_eq!(components["token_budget"]["status"], "ok");
        assert_eq!(components["token_budget"]["usage"], 50_000);
        assert!(components["token_budget"]["cap"].is_null());
    }

    #[test]
    fn token_budget_low_usage_is_ok() {
        // 50% 使用率
        let s = snap(500, Some(1000), false);
        let (all_ok, components) =
            health_deep_assess(std::path::Path::new("/tmp/x.db"), true, Some(&s));
        assert!(all_ok);
        assert_eq!(components["token_budget"]["status"], "ok");
    }

    #[test]
    fn token_budget_high_usage_is_degraded() {
        // 95% 使用率（≥ 90% 阈值）
        let s = snap(950, Some(1000), false);
        let (all_ok, components) =
            health_deep_assess(std::path::Path::new("/tmp/x.db"), true, Some(&s));
        assert!(!all_ok);
        assert_eq!(components["token_budget"]["status"], "degraded");
    }

    #[test]
    fn token_budget_exhausted_is_degraded() {
        // 即使 cap 充足、usage < 90%，exhausted=true 也要 degraded
        let s = snap(500, Some(1000), true);
        let (all_ok, components) =
            health_deep_assess(std::path::Path::new("/tmp/x.db"), true, Some(&s));
        assert!(!all_ok);
        assert_eq!(components["token_budget"]["status"], "degraded");
    }

    #[test]
    fn token_budget_absent_when_none() {
        // token_budget = None → 不添加到 components map
        let (_, components) = health_deep_assess(std::path::Path::new("/tmp/x.db"), true, None);
        assert!(!components.contains_key("token_budget"));
    }

    #[test]
    fn token_budget_tracker_snapshot_integration() {
        // 端到端：从 TokenBudgetTracker 取 snapshot 喂入 health_deep_assess
        let tracker = TokenBudgetTracker::new(1000, 0.0);
        tracker.record(950); // 95% → 应为 degraded
        let s = tracker.snapshot();
        assert!(s.cap.is_some());
        assert!(!s.exhausted);
        let (all_ok, components) =
            health_deep_assess(std::path::Path::new("/tmp/x.db"), true, Some(&s));
        assert!(!all_ok);
        assert_eq!(components["token_budget"]["usage"], 950);
    }
}

// ---------------------------------------------------------------------------
// /health/deep 契约固定件（跨 crate）
// ---------------------------------------------------------------------------

mod health_deep_contract_tests {
    use super::super::health_deep_assess;

    fn fixture_path(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../sisyphus-types/test-fixtures")
            .join(name)
    }

    fn load(name: &str) -> serde_json::Value {
        let path = fixture_path(name);
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read fixture {}: {e}", path.display()));
        serde_json::from_str(&raw).expect("fixture must be valid JSON")
    }

    /// 固定件里的组件名就是本 crate 必须产出的组件名。
    ///
    /// 固定件放在 `sisyphus-types/test-fixtures`，TUI 侧的
    /// `parse_health_deep_response` 测试读同一份文件。两侧任一改动形状而
    /// 忘记另一侧，两个 crate 的测试都会同时变红——这正是过去 TUI 读错
    /// `all_ok` 字段时没有任何测试拦下来的原因。
    #[test]
    fn emitted_components_match_the_shared_fixture() {
        let ok = load("health_deep_ok.json");
        let expected: Vec<String> = ok["components"]
            .as_object()
            .expect("fixture components must be an object")
            .keys()
            .cloned()
            .collect();

        let dir =
            std::env::temp_dir().join(format!("sisyphus-health-contract-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        // A real file inside an existing parent => session_db is ok.
        let db = dir.join("sessions.db");
        std::fs::write(&db, b"").expect("write db");

        let (all_ok, components) = health_deep_assess(&db, false, None);
        let mut emitted: Vec<String> = components.keys().cloned().collect();
        emitted.sort();
        let mut want = expected.clone();
        want.sort();

        // `token_budget` is the one optional component: the lightweight path
        // passes no snapshot, so it is legitimately absent here.
        let optional = ["token_budget"];
        let mut emitted_required: Vec<String> =
            emitted.iter().filter(|c| !optional.contains(&c.as_str())).cloned().collect();
        let mut want_required: Vec<String> =
            want.iter().filter(|c| !optional.contains(&c.as_str())).cloned().collect();
        emitted_required.sort();
        want_required.sort();

        assert_eq!(
            emitted_required, want_required,
            "the components this handler emits have drifted from the shared \
             fixture. Both this crate and sisyphus-cli parse that fixture, so a \
             one-sided change would silently break the TUI health panel."
        );
        assert!(all_ok, "a healthy session db must not degrade the verdict");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
