use super::*;
use crate::tui::app::{RemoteSkillEntry, SelfProgrammingStats};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio;

// ── LogEntry ──────────────────────────────────────────

#[test]
fn test_log_entry_entry_text() {
    let info = LogEntry::Info("hello".into());
    let success = LogEntry::Success("done".into());
    let warn = LogEntry::Warn("caution".into());
    let error = LogEntry::Error("boom".into());
    assert_eq!(info.entry_text(), "hello");
    assert_eq!(success.entry_text(), "done");
    assert_eq!(warn.entry_text(), "caution");
    assert_eq!(error.entry_text(), "boom");
}

// ── App::new ──────────────────────────────────────────

#[tokio::test]
async fn test_app_new_initial_state() {
    let app = App::new(
        PathBuf::from("/tmp/test"),
        "localhost:50051".into(),
        "http://[::1]:8080".into(),
    );
    assert_eq!(app.view, View::Home);
    assert_eq!(app.session_mode, app::Mode::Select);
    assert_eq!(app.log.len(), 1); // welcome message
    assert_eq!(app.scroll, 0);
    assert!(app.history.is_empty());
    assert!(app.history_idx.is_none());
    assert!(!app.exit_requested);
    assert!(app.todo_items.is_empty());
    assert_eq!(app.todo_sel, 0);
    assert!(app.todo_dirty);
    assert!(app.sessions.is_empty());
    assert_eq!(app.session_sel, 0);
    assert!(app.session_dirty);
    assert!(app.session_detail.is_none());
    assert_eq!(app.lsp_language, "rust");
    assert_eq!(app.lsp_server, "rust-analyzer");
    assert!(app.lsp_diagnostics.is_empty());
    assert_eq!(app.lsp_status, "idle");
    assert_eq!(app.sop_status, "disconnected");
    assert!(app.sop_result.is_none());
    assert!(app.roadmap_projection.is_none());
    assert!(app.roadmap_bottlenecks.is_none());
    assert_eq!(app.roadmap_status, "disconnected");
    assert!(!app.ralph_enabled);
    assert_eq!(app.ralph_idle_cycles, 0);
    assert!(!app.ralph_continue_pending);
}

#[tokio::test]
async fn test_app_new_data_dir() {
    let app = App::new(
        PathBuf::from("/my/data"),
        "127.0.0.1:9999".into(),
        "http://[::1]:8080".into(),
    );
    assert_eq!(app.data_dir, PathBuf::from("/my/data"));
    assert_eq!(app.bridge_address, "127.0.0.1:9999");
}

// ── App::add_log ──────────────────────────────────────

#[tokio::test]
async fn test_add_log_appends_and_adjusts_scroll() {
    let mut app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    let initial_scroll = app.scroll;

    app.add_log(LogEntry::Info("test".into()));
    assert_eq!(app.log.len(), 2); // welcome + new
    assert_eq!(app.scroll, initial_scroll + 1);

    app.add_log(LogEntry::Success("done".into()));
    assert_eq!(app.log.len(), 3);
    assert_eq!(app.scroll, 2);
    assert_eq!(app.log[2].entry_text(), "done");
}

// ── render_status ─────────────────────────────────────

#[tokio::test]
async fn test_render_status_shows_opencode_format() {
    let app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    let rendered = render::render_status(&app).to_string();
    assert!(rendered.contains("SESSION") || rendered.contains("HOME"));
    assert!(rendered.contains("Context: 0%"));
    assert!(rendered.contains("unknown"));
}

#[tokio::test]
async fn test_render_status_home_help() {
    let mut app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.view = View::Home;
    let rendered = render::render_status(&app).to_string();
    assert!(rendered.contains("Enter: start session"));
}

#[tokio::test]
async fn test_render_status_session_list_help() {
    let mut app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.view = View::Session;
    let rendered = render::render_status(&app).to_string();
    assert!(rendered.contains("Enter open"));
}

#[tokio::test]
async fn test_render_status_diag_counts() {
    use sisyphus_tools_build::lsp::{LspDiagnostic, LspPosition, LspRange};
    let rng = LspRange {
        start: LspPosition {
            line: 0,
            character: 0,
        },
        end: LspPosition {
            line: 1,
            character: 1,
        },
    };
    let mut app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.lsp_diagnostics = vec![
        LspDiagnostic {
            range: rng.clone(),
            severity: Some(1),
            message: "err".into(),
        },
        LspDiagnostic {
            range: rng.clone(),
            severity: Some(2),
            message: "warn".into(),
        },
        LspDiagnostic {
            range: rng,
            severity: Some(3),
            message: "info".into(),
        },
    ];
    let rendered = render::render_status(&app).to_string();
    assert!(rendered.contains("E1"));
    assert!(rendered.contains("W1"));
    assert!(rendered.contains("I1"));
}

#[tokio::test]
async fn test_context_pct_no_session() {
    let app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    assert_eq!(render::context_pct(&app), 0);
}

#[tokio::test]
async fn test_diag_counts_empty() {
    let app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    assert_eq!(render::diag_counts(&app), (0, 0, 0));
}

// ── 带临时文件的 App 待办 ──────────────────────────

#[tokio::test]
async fn test_refresh_todos_empty() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    // todo_dirty 初始为 true，因此 refresh 会读取文件
    assert!(app.todo_dirty);
    app.refresh_todos();
    assert!(app.todo_items.is_empty());
    assert!(!app.todo_dirty);
}

#[tokio::test]
async fn test_refresh_todos_with_data() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("todos.json");
    // 通过公共 API 播种待办
    crate::tools::todo_add(&db, "write tests", crate::tools::TodoPriority::High).unwrap();

    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.todo_dirty = true;
    app.refresh_todos();
    assert_eq!(app.todo_items.len(), 1);
    assert_eq!(app.todo_items[0].content, "write tests");
    assert_eq!(app.todo_sel, 0);
}

#[tokio::test]
async fn test_toggle_todo_status_cycles() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("todos.json");
    let _item =
        crate::tools::todo_add(&db, "cycle test", crate::tools::TodoPriority::Medium).unwrap();

    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.todo_dirty = true;
    app.refresh_todos();
    assert_eq!(app.todo_items.len(), 1);
    assert!(matches!(
        app.todo_items[0].status,
        crate::tools::TodoStatus::Pending
    ));

    // 待处理 → 进行中
    app.toggle_todo_status();
    app.refresh_todos();
    assert!(matches!(
        app.todo_items[0].status,
        crate::tools::TodoStatus::InProgress
    ));

    // 进行中 → 已完成
    app.toggle_todo_status();
    app.refresh_todos();
    assert!(matches!(
        app.todo_items[0].status,
        crate::tools::TodoStatus::Completed
    ));

    // 已完成 → 待处理
    app.toggle_todo_status();
    app.refresh_todos();
    assert!(matches!(
        app.todo_items[0].status,
        crate::tools::TodoStatus::Pending
    ));
}

#[tokio::test]
async fn test_delete_todo_requires_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("todos.json");
    let _item = crate::tools::todo_add(&db, "delete me", crate::tools::TodoPriority::Low).unwrap();

    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.todo_dirty = true;
    app.refresh_todos();
    assert_eq!(app.todo_items.len(), 1);
    let todo_id = app.todo_items[0].id.clone();

    // 打开 todo 面板，按 d：此时**不得**删除，只应弹出确认框
    app.dialog = Some(dialog::Dialog::Todos);
    press(&mut app, KeyCode::Char('d'));
    assert!(
        matches!(app.dialog, Some(dialog::Dialog::ConfirmDelete(_))),
        "按 d 应进入确认状态而非直接删除"
    );
    app.refresh_todos();
    assert_eq!(app.todo_items.len(), 1, "确认前 todo 不得被删除");

    // 按 n 取消：todo 仍在
    press(&mut app, KeyCode::Char('n'));
    assert!(app.dialog.is_none());
    app.todo_dirty = true;
    app.refresh_todos();
    assert_eq!(app.todo_items.len(), 1, "取消后 todo 不得被删除");
    assert!(app.confirm_delete.is_none());

    // 再次按 d 并按 y：此时才真正删除
    app.dialog = Some(dialog::Dialog::Todos);
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(app.confirm_delete.as_deref(), Some(todo_id.as_str()));
    press(&mut app, KeyCode::Char('y'));
    app.todo_dirty = true;
    app.refresh_todos();
    assert!(app.todo_items.is_empty(), "确认后 todo 应被删除");
}

/// 通过真实按键分发路径发送一次按键
fn press(app: &mut App, code: KeyCode) {
    dialog::handle_dialog_key(KeyEvent::new(code, KeyModifiers::NONE), app);
}

#[tokio::test]
async fn test_delete_workspace_requires_confirmation() {
    let mut app = App::new(
        PathBuf::from("/tmp/nonexistent"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.workspaces = vec![crate::tui::app::WorkspaceEntry {
        id: "ws-1".to_string(),
        name: "my-workspace".to_string(),
        project_id: "proj-1".to_string(),
    }];

    // 按 d 只应进入确认状态，不得直接派发删除后台任务
    app.dialog = Some(dialog::Dialog::WorkspaceList);
    press(&mut app, KeyCode::Char('d'));
    assert!(
        matches!(app.dialog, Some(dialog::Dialog::ConfirmDelete(_))),
        "按 d 应进入确认状态而非直接删除工作区"
    );
    assert_eq!(app.confirm_delete.as_deref(), Some("ws-1"));
    assert!(
        app.pending_op.is_none(),
        "确认前不得派发删除工作区的后台任务"
    );

    // 按 n 取消：不应派发任务
    press(&mut app, KeyCode::Char('n'));
    assert!(app.dialog.is_none());
    assert!(app.pending_op.is_none(), "取消后不得派发删除任务");
}

#[tokio::test]
async fn test_toggle_todo_empty_no_panic() {
    let mut app = App::new(
        PathBuf::from("/tmp/nonexistent"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.todo_dirty = true;
    app.refresh_todos();
    app.toggle_todo_status(); // should not panic when empty
}

// ── 带临时文件的 App 会话 ───────────────────────

#[tokio::test]
async fn test_refresh_sessions_empty() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    assert!(app.session_dirty);
    app.refresh_sessions();
    assert!(app.sessions.is_empty());
    assert!(!app.session_dirty);
}

#[tokio::test]
async fn test_refresh_sessions_with_data() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sessions.json");
    let _session = crate::tools::session_create(&db, "test-session").unwrap();

    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.session_dirty = true;
    app.refresh_sessions();
    assert_eq!(app.sessions.len(), 1);
    assert_eq!(app.sessions[0].name, "test-session");
}

#[tokio::test]
async fn test_select_session_loads_detail() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sessions.json");
    let session = crate::tools::session_create(&db, "detail-test").unwrap();

    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.session_dirty = true;
    app.refresh_sessions();
    assert_eq!(app.sessions.len(), 1);
    assert!(app.session_detail.is_none());

    app.select_session();
    assert!(app.session_detail.is_some());
    let detail = app.session_detail.unwrap();
    assert_eq!(detail.name, "detail-test");
    assert_eq!(detail.id, session.id);
}

#[tokio::test]
async fn test_select_session_empty_noop() {
    let mut app = App::new(
        PathBuf::from("/tmp/nonexistent"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.select_session(); // should not panic when empty
    assert!(app.session_detail.is_none());
}

// ── Cognitive Trace (explainability) ────────────────────

#[test]
fn test_format_cognitive_step_event() {
    let event = sisyphus_types::ExecutionEvent::CognitiveStep {
        step: "Predicting".into(),
        message: "predict node output".into(),
        metrics: Some(sisyphus_types::CognitiveMetrics {
            iteration: 2,
            deviation: 0.35,
            confidence: 0.85,
            progress: 0.5,
            token_cost: 120,
            stability: 0.9,
            info_gain: 0.05,
        }),
    };
    let text = dialog::handlers::format_cognitive_event(&event);
    assert!(text.contains("Step[Predicting]"));
    assert!(text.contains("predict node output"));
    assert!(text.contains("deviation: 0.35"));
    assert!(text.contains("confidence: 0.85"));
    assert!(text.contains("token_cost: 120"));
}

#[test]
fn test_format_micro_reflection_event() {
    let event = sisyphus_types::ExecutionEvent::MicroReflection {
        node_name: "node-1".into(),
        prediction: "expected output".into(),
        actual: "actual output".into(),
        decision: "adjust".into(),
        updates: Some(std::collections::HashMap::from([(
            "temperature".into(),
            serde_json::json!(0.4),
        )])),
        reason: Some("prediction drifted".into()),
    };
    let text = dialog::handlers::format_cognitive_event(&event);
    assert!(text.contains("node-1"));
    assert!(text.contains("prediction: expected output"));
    assert!(text.contains("actual: actual output"));
    assert!(text.contains("decision: adjust"));
    assert!(text.contains("reason: prediction drifted"));
    assert!(text.contains("update temperature: 0.4"));
}

#[test]
fn test_format_tool_call_event() {
    let event = sisyphus_types::ExecutionEvent::ToolCall {
        tool_id: "builtin:file_read".into(),
        phase: "completed".into(),
        duration_ms: Some(12),
        success: Some(true),
        error: None,
    };
    let text = dialog::handlers::format_cognitive_event(&event);
    assert!(text.contains("Tool builtin:file_read: completed"));
    assert!(text.contains("duration: 12ms"));
    assert!(text.contains("success: true"));
}

#[test]
fn test_format_tool_call_failure_event() {
    let event = sisyphus_types::ExecutionEvent::ToolCall {
        tool_id: "builtin:bash_exec".into(),
        phase: "failed".into(),
        duration_ms: Some(30),
        success: Some(false),
        error: Some("permission denied".into()),
    };
    let text = dialog::handlers::format_cognitive_event(&event);
    assert!(text.contains("phase") || text.contains("failed"));
    assert!(text.contains("permission denied"));
}

#[test]
fn test_format_token_usage_event() {
    let event = sisyphus_types::ExecutionEvent::TokenUsage {
        model: Some("gpt-probe".into()),
        prompt_tokens: 10,
        completion_tokens: 20,
        total_tokens: 30,
    };
    let text = dialog::handlers::format_cognitive_event(&event);
    assert!(text.contains("Token usage (gpt-probe)"));
    assert!(text.contains("prompt: 10"));
    assert!(text.contains("completion: 20"));
    assert!(text.contains("total: 30"));
}

#[test]
fn test_cognitive_trace_row_deserialize_from_rest_contract() {
    // 契约测试：与 REST /api/cognitive/trace 返回结构对齐（CognitiveTraceEntry JSON）。
    let json = serde_json::json!({
        "timestamp_ms": 1700000000123_u64,
        "sop_id": "sop-test",
        "event": {
            "CognitiveStep": {
                "step": "Reflecting",
                "message": "reflect on result",
                "metrics": {
                    "iteration": 1,
                    "deviation": 0.1,
                    "confidence": 0.9,
                    "progress": 0.6,
                    "token_cost": 50,
                    "stability": 0.95,
                    "info_gain": 0.02
                }
            }
        }
    });
    let row: background::CognitiveTraceRow =
        serde_json::from_value(json).expect("contract parse failed");
    assert_eq!(row.timestamp_ms, 1700000000123);
    assert_eq!(row.sop_id, "sop-test");
    match row.event {
        sisyphus_types::ExecutionEvent::CognitiveStep { step, metrics, .. } => {
            assert_eq!(step, "Reflecting");
            let m = metrics.expect("metrics present");
            assert_eq!(m.deviation, 0.1);
            assert_eq!(m.confidence, 0.9);
        },
        other => panic!("unexpected event variant: {other:?}"),
    }
}

#[test]
fn test_cognitive_summary_row_deserialize_from_rest_contract() {
    // 契约测试：与 REST /api/cognitive/summary 返回结构对齐（CognitiveTraceSummary JSON）。
    let json = serde_json::json!({
        "total_decisions": 12,
        "step_count": 8,
        "reflection_count": 4,
        "avg_deviation": 0.21,
        "avg_confidence": 0.83,
        "avg_stability": 0.91,
        "avg_info_gain": 0.05,
        "total_token_cost": 430,
        "decision_counts": {"CONTINUE": 3, "ADJUST": 1},
        "first_timestamp_ms": 1700000000000_u64,
        "last_timestamp_ms": 1700000005000_u64
    });
    let summary: background::CognitiveSummaryRow =
        serde_json::from_value(json).expect("summary contract parse failed");
    assert_eq!(summary.total_decisions, 12);
    assert_eq!(summary.step_count, 8);
    assert_eq!(summary.reflection_count, 4);
    assert!((summary.avg_deviation - 0.21).abs() < 1e-9);
    assert!((summary.avg_confidence - 0.83).abs() < 1e-9);
    assert_eq!(summary.total_token_cost, 430);
    assert_eq!(summary.decision_counts.get("ADJUST"), Some(&1));
    assert_eq!(summary.first_timestamp_ms, 1700000000000);
}

/// 契约测试：与 REST `/api/anomaly` 返回结构对齐（bridge 的 AnomalyReport JSON）。
#[test]
fn test_anomaly_row_deserialize_from_rest_contract() {
    let json = serde_json::json!({
        "node_name": "node_a",
        "severity": "high",
        "metric": "duration",
        "observed": 42.0,
        "expected": 10.0,
        "description": "duration deviation",
        "timestamp": 1700000000_u64
    });
    let row: background::AnomalyRow =
        serde_json::from_value(json).expect("anomaly contract parse failed");
    assert_eq!(row.node_name, "node_a");
    assert_eq!(row.severity, "high");
    assert_eq!(row.metric, "duration");
    assert!((row.observed - 42.0).abs() < 1e-9);
    assert!((row.expected - 10.0).abs() < 1e-9);
    assert_eq!(row.timestamp, 1_700_000_000);
}

/// 回归：TUI 的 REST 调用曾拼出 `http://http://[::1]:50051/api/...`。
/// 配置里的 bridge_address 自带 scheme，再加一层前缀 reqwest 直接拒绝解析，
/// 于是健康检查/认知轨迹/技能/工作区全部静默失败。测试用生产默认配置值断言。
#[test]
fn rest_base_never_double_prefixes_scheme() {
    let base = crate::tui::rest_base_from("http://[::1]:8080");
    assert_eq!(base, "http://[::1]:8080");

    let url = format!("{base}/health/deep");
    assert_eq!(url, "http://[::1]:8080/health/deep");
    assert!(!url.contains("http://http://"), "scheme must appear once");
    assert!(reqwest::Url::parse(&url).is_ok(), "URL must parse");
}

/// 回归：REST 基址不得沿用 gRPC 端口。
///
/// TUI 的 REST 调用此前直接复用 `bridge_address`（gRPC，默认 50051），
/// 而 REST 监听在 `http_address`（默认 8080）。修好 scheme 之后仍会打错端口，
/// 所有 REST 功能依旧静默失败。
#[test]
fn rest_base_uses_rest_address_not_grpc_address() {
    let from_grpc = crate::tui::rest_base_from("http://[::1]:50051");
    let from_rest = crate::tui::rest_base_from("http://[::1]:8080");

    assert_ne!(
        from_grpc, from_rest,
        "gRPC and REST addresses must yield different bases"
    );
    assert!(from_rest.contains(":8080"));
    assert!(!from_rest.contains("50051"));
    assert_eq!(
        format!("{from_rest}/health/deep"),
        "http://[::1]:8080/health/deep"
    );
}

#[test]
fn rest_base_accepts_bare_host_port() {
    assert_eq!(
        crate::tui::rest_base_from("127.0.0.1:9999"),
        "http://127.0.0.1:9999"
    );
}

#[test]
fn rest_base_strips_trailing_slash() {
    assert_eq!(
        crate::tui::rest_base_from("http://localhost:8080/"),
        "http://localhost:8080"
    );
}

// ── 自编程统计（仪表盘数据源） ────────────────────────

fn skill(id: &str, author: &str, tags: &[&str]) -> RemoteSkillEntry {
    RemoteSkillEntry {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        author: author.into(),
        version: "0.1.0".into(),
        tags: tags.iter().map(|t| (*t).to_string()).collect(),
    }
}

#[test]
fn sp_stats_empty_list_has_no_quality() {
    let stats = SelfProgrammingStats::from_skills(&[]);
    assert_eq!(stats.self_programmed, 0);
    assert_eq!(stats.average_quality, None);
}

#[test]
fn sp_stats_counts_self_programmed_by_tag() {
    let skills = vec![
        skill("a", "human", &["manual"]),
        skill(
            "b",
            "sisyphus-self-programming",
            &["auto-generated", "self-programming", "quality:80"],
        ),
        skill("c", "someone", &["self-programming", "quality:60"]),
    ];
    let stats = SelfProgrammingStats::from_skills(&skills);
    assert_eq!(stats.self_programmed, 2);
    assert_eq!(stats.average_quality, Some(70));
}

#[test]
fn sp_stats_counts_self_programmed_by_author_when_tag_missing() {
    // register_skill 同时写 author 与 tag；只有 author 时也必须识别
    let skills = vec![skill("b", "sisyphus-self-programming", &["quality:90"])];
    let stats = SelfProgrammingStats::from_skills(&skills);
    assert_eq!(stats.self_programmed, 1);
    assert_eq!(stats.average_quality, Some(90));
}

#[test]
fn sp_stats_ignores_manual_skill_quality_tags() {
    // 非自编程技能即使带 quality 标签也不参与均值
    let skills = vec![
        skill("a", "human", &["quality:100"]),
        skill(
            "b",
            "sisyphus-self-programming",
            &["self-programming", "quality:40"],
        ),
    ];
    let stats = SelfProgrammingStats::from_skills(&skills);
    assert_eq!(stats.self_programmed, 1);
    assert_eq!(stats.average_quality, Some(40));
}

#[test]
fn sp_stats_quality_tag_parsing_rejects_bad_values() {
    assert_eq!(skill("x", "a", &["quality:abc"]).quality_score(), None);
    assert_eq!(skill("x", "a", &["quality:101"]).quality_score(), None);
    assert_eq!(skill("x", "a", &["quality:"]).quality_score(), None);
    assert_eq!(skill("x", "a", &["quality:0"]).quality_score(), Some(0));
    assert_eq!(skill("x", "a", &["quality:100"]).quality_score(), Some(100));
    assert_eq!(skill("x", "a", &["other"]).quality_score(), None);
}

#[test]
fn sp_stats_self_programmed_without_quality_tags_yields_none_average() {
    let skills = vec![skill(
        "b",
        "sisyphus-self-programming",
        &["self-programming"],
    )];
    let stats = SelfProgrammingStats::from_skills(&skills);
    assert_eq!(stats.self_programmed, 1);
    assert_eq!(
        stats.average_quality, None,
        "no quality tags must not fabricate a score"
    );
}

#[test]
fn self_programmed_badge_empty_for_manual_skill() {
    let s = skill("a", "human", &["quality:90"]);
    assert_eq!(crate::tui::widgets::self_programmed_badge(&s), "");
}

#[test]
fn self_programmed_badge_includes_quality_when_present() {
    let s = skill(
        "b",
        "sisyphus-self-programming",
        &["self-programming", "quality:88"],
    );
    assert_eq!(
        crate::tui::widgets::self_programmed_badge(&s),
        " ⚙ auto q88% "
    );
}

#[test]
fn self_programmed_badge_without_quality_tag() {
    let s = skill("b", "sisyphus-self-programming", &["self-programming"]);
    assert_eq!(crate::tui::widgets::self_programmed_badge(&s), " ⚙ auto ");
}

// ── T2.1 MVP：dev 审批与中断（S3 接缝）──────────────────────

/// 构造一个 dev 运行句柄，并返回其审批应答接收端。
fn dev_handle_with_answer() -> (
    crate::tui::background::DevRunHandle,
    tokio::sync::mpsc::UnboundedReceiver<bool>,
) {
    let (answer_tx, answer_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
    let (_result_tx, result_rx) = tokio::sync::oneshot::channel::<crate::tui::background::BgOp>();
    let (_ask_tx, asks) = tokio::sync::mpsc::unbounded_channel::<crate::tui::background::BgOp>();
    (
        crate::tui::background::DevRunHandle {
            result: result_rx,
            asks,
            answer: answer_tx,
            interrupt: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        },
        answer_rx,
    )
}

fn dev_app() -> App {
    let mut app = App::new(
        PathBuf::from("/tmp/opencode/t2_1_dev_app"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.dialog = Some(dialog::Dialog::Dev {
        goal: String::new(),
    });
    app
}

#[tokio::test]
async fn test_dev_ask_y_approves_tool_call() {
    let mut app = dev_app();
    app.dev_status = "running".into();
    app.dev_ask = Some("builtin:bash_exec".into());
    let (handle, mut answer_rx) = dev_handle_with_answer();
    app.pending_dev = Some(handle);

    press(&mut app, KeyCode::Char('y'));

    assert!(app.dev_ask.is_none(), "应答后应清除待审批状态");
    assert_eq!(answer_rx.try_recv().ok(), Some(true), "y 应放行");
}

#[tokio::test]
async fn test_dev_ask_n_denies_tool_call() {
    let mut app = dev_app();
    app.dev_status = "running".into();
    app.dev_ask = Some("builtin:bash_exec".into());
    let (handle, mut answer_rx) = dev_handle_with_answer();
    app.pending_dev = Some(handle);

    press(&mut app, KeyCode::Char('n'));

    assert!(app.dev_ask.is_none(), "应答后应清除待审批状态");
    assert_eq!(answer_rx.try_recv().ok(), Some(false), "n 应拒绝");
}

#[tokio::test]
async fn test_dev_esc_denies_and_interrupts() {
    let mut app = dev_app();
    app.dev_status = "running".into();
    app.dev_ask = Some("builtin:bash_exec".into());
    let (handle, mut answer_rx) = dev_handle_with_answer();
    app.pending_dev = Some(handle);

    press(&mut app, KeyCode::Esc);

    assert_eq!(answer_rx.try_recv().ok(), Some(false), "Esc 应拒绝本次审批");
    assert_eq!(app.dev_status, "idle");
    assert_eq!(app.dev_focus, app::DevFocus::Resume);
    assert!(app.dev_resume, "中断后应提供恢复入口");
}

#[tokio::test]
async fn test_dev_esc_interrupts_running_agent() {
    let mut app = dev_app();
    app.dev_status = "running".into();
    let (handle, _answer_rx) = dev_handle_with_answer();
    app.pending_dev = Some(handle);

    press(&mut app, KeyCode::Esc);

    assert_eq!(app.dev_status, "idle");
    assert_eq!(app.dev_focus, app::DevFocus::Resume);
    assert!(app.dev_resume, "中断后应提供恢复入口");
    // 中断流程先置位中断标志、再释放句柄（见 dev_interrupt）：
    // 句柄释放后用户才能立即启动恢复运行。
    assert!(
        app.pending_dev.is_none(),
        "中断后应释放句柄，用户才能立即启动恢复运行"
    );
}

#[tokio::test]
async fn test_dev_ask_state_set_by_bg_op() {
    let mut app = dev_app();
    app.dev_status = "running".into();
    app.apply_bg_op(crate::tui::background::BgOp::DevAsk {
        tool_id: "builtin:file_write".into(),
    });
    assert_eq!(app.dev_ask.as_deref(), Some("builtin:file_write"));
}

// ── T2.2：TUI 工具调用审批弹窗 ──────────────────────────

#[tokio::test]
async fn test_tool_approval_modal_y_approves() {
    let mut app = App::new(
        PathBuf::from("/tmp/opencode/t2_2_approval"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    let (request, mut wait) = crate::approval::ApprovalRequest::create("exec", "rm -rf /tmp/x");
    app.pending_tool_approval = Some(request);
    app.dialog = Some(dialog::Dialog::ToolApproval);

    press(&mut app, KeyCode::Char('y'));

    assert!(
        app.pending_tool_approval.is_none(),
        "应答后应清空待审批请求"
    );
    assert!(app.dialog.is_none(), "应答后应关闭弹窗");
    assert_eq!(wait.try_recv().ok(), Some(true), "y 应放行");
}

#[tokio::test]
async fn test_tool_approval_modal_n_denies() {
    let mut app = App::new(
        PathBuf::from("/tmp/opencode/t2_2_approval"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    let (request, mut wait) = crate::approval::ApprovalRequest::create("exec", "rm -rf /tmp/x");
    app.pending_tool_approval = Some(request);
    app.dialog = Some(dialog::Dialog::ToolApproval);

    press(&mut app, KeyCode::Char('n'));

    assert!(app.pending_tool_approval.is_none());
    assert_eq!(wait.try_recv().ok(), Some(false), "n 应拒绝");
}

#[tokio::test]
async fn test_tool_approval_request_reaches_app_modal() {
    crate::approval::register();
    let mut app = App::new(
        PathBuf::from("/tmp/opencode/t2_2_approval"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );

    let handle = tokio::spawn(async { crate::approval::request("exec", "ls -la").await });

    // 事件循环轮询：请求到达后应打开审批弹窗
    let mut opened = false;
    for _ in 0..50 {
        app.process_events();
        if app.pending_tool_approval.is_some() {
            opened = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(opened, "broker 请求应被 TUI 接收并弹窗");

    let request = app.pending_tool_approval.take().expect("待审批请求");
    assert_eq!(request.tool, "exec");
    assert_eq!(request.detail, "ls -la");
    request.respond(true);

    assert_eq!(handle.await.expect("任务应结束").ok(), Some(true));
}

#[tokio::test]
async fn test_dev_run_handle_is_released_after_result() {
    // 回归：句柄若不释放，dev 对话框的启动分支（要求 pending_dev 为空）
    // 会被永久挡住 —— 一次运行之后再也启动不了第二次。
    let mut app = dev_app();
    let (handle, _answer_rx) = dev_handle_with_answer();
    app.pending_dev = Some(handle);

    // 结果通道就绪：把 DevResult 放进去
    let (tx, rx) = tokio::sync::oneshot::channel::<crate::tui::background::BgOp>();
    tx.send(crate::tui::background::BgOp::DevResult {
        goal: "g".into(),
        report: "r".into(),
        success: true,
    })
    .ok();

    let mut app2 = dev_app();
    app2.pending_dev = Some(crate::tui::background::DevRunHandle {
        result: rx,
        asks: {
            let (atx, arx) = tokio::sync::mpsc::unbounded_channel();
            let _ = atx;
            arx
        },
        answer: {
            let (atx, _arx) = tokio::sync::mpsc::unbounded_channel();
            atx
        },
        interrupt: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    });
    app2.process_events();
    assert!(
        app2.pending_dev.is_none(),
        "运行结束后应释放句柄，否则无法再次启动 dev 运行"
    );
    assert_eq!(app2.dev_status, "done");
    let _ = app;
}

#[tokio::test]
async fn test_dev_interrupt_releases_handle_for_resume() {
    let mut app = dev_app();
    app.dev_status = "running".into();
    let (handle, _answer_rx) = dev_handle_with_answer();
    app.pending_dev = Some(handle);

    press(&mut app, KeyCode::Esc);

    assert!(
        app.pending_dev.is_none(),
        "中断后应释放句柄，用户才能立即启动恢复运行"
    );
    assert_eq!(app.dev_status, "idle");
    assert!(app.dev_resume);
}

// ── #03 异步渲染：脏标记与消息行数缓存 ──────────────────

fn dirty_test_app(dir: &std::path::Path) -> App {
    App::new(
        dir.to_path_buf(),
        "localhost:50051".into(),
        "http://[::1]:8080".into(),
    )
}

#[tokio::test]
async fn test_dirty_flag_initial_true_and_take_clears() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = dirty_test_app(dir.path());
    assert!(app.needs_redraw, "首帧必须绘制");
    assert!(app.take_dirty());
    assert!(!app.needs_redraw);
    assert!(!app.take_dirty(), "无变更时不应重复触发绘制");
}

#[tokio::test]
async fn test_dirty_flag_set_by_log_and_toast() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = dirty_test_app(dir.path());
    assert!(app.take_dirty());
    app.add_log(LogEntry::Info("x".into()));
    assert!(app.take_dirty(), "add_log 应标脏");
    app.add_toast(app::ToastKind::Info, "hi");
    assert!(app.take_dirty(), "add_toast 应标脏");
    // 无过期条目时 prune 不标脏
    app.prune_expired_toasts();
    assert!(!app.take_dirty(), "无变化的 prune 不应标脏");
}

#[tokio::test]
async fn test_cached_msg_lines_matches_direct_count() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = dirty_test_app(dir.path());
    let plain = "line one\nline two\nline three";
    assert_eq!(
        app.cached_msg_lines(0, plain, false),
        crate::tui::helpers::count_message_lines(plain, false)
    );
    assert!(app.msg_line_cache.contains_key(&0), "首次计算应回填缓存");
    // 同内容同展开态再次命中缓存，值不变
    assert_eq!(app.cached_msg_lines(0, plain, false), 3);
    // 内容变化后哈希不匹配，重新计算
    let changed = "only line";
    assert_eq!(app.cached_msg_lines(0, changed, false), 1);
}

#[tokio::test]
async fn test_set_session_detail_invalidates_cache_on_switch() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = dirty_test_app(dir.path());
    let mk = |id: &str, n: usize| crate::tools::Session {
        id: id.into(),
        name: id.into(),
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
        message_count: n as u64,
        messages: (0..n)
            .map(|_| crate::tools::Message {
                role: "user".into(),
                content: "hello".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                estimated_tokens: 2,
                is_compressed: false,
            })
            .collect(),
        metadata: std::collections::HashMap::new(),
        parent_session_id: None,
        child_session_ids: Vec::new(),
    };
    app.set_session_detail(Some(mk("s1", 1)));
    let _ = app.cached_msg_lines(0, "hello", false);
    assert!(!app.msg_line_cache.is_empty());
    // 切到另一会话：缓存必须失效
    app.set_session_detail(Some(mk("s2", 1)));
    assert!(app.msg_line_cache.is_empty(), "切换会话应清空行数缓存");
    // 同会话追加消息（长度变化）同样失效
    let _ = app.cached_msg_lines(0, "hello", false);
    assert!(!app.msg_line_cache.is_empty());
    app.set_session_detail(Some(mk("s2", 2)));
    assert!(app.msg_line_cache.is_empty(), "消息数变化应清空行数缓存");
}

// ── TUI 续接呈现检查点（--continue）──────────────────────

#[test]
fn checkpoint_continue_presents_saved_after_assistant_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sessions.json");
    let s = crate::tools::session_create(&db, "cp-present").unwrap();
    crate::tools::session_add_message(&db, &s.id, "user", "hello").unwrap();
    crate::tools::session_add_message(&db, &s.id, "assistant", "hi there").unwrap();

    let outcome = continue_last_session(&db, &s.id).unwrap().expect("session must exist");
    let cp = outcome.checkpoint.expect("assistant turn must checkpoint");
    assert_eq!(cp.session_id, s.id);
    assert_eq!(cp.last_message_idx, 2);
    assert!(!cp.timestamp.is_empty());
    assert_eq!(
        outcome.summary,
        format!("检查点：已保存到第 2 条 / {}", cp.timestamp)
    );
    assert_eq!(outcome.session.messages.len(), 2);
}

#[test]
fn checkpoint_continue_presents_none_without_assistant_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sessions.json");
    let s = crate::tools::session_create(&db, "cp-none").unwrap();
    crate::tools::session_add_message(&db, &s.id, "user", "only user").unwrap();

    let outcome = continue_last_session(&db, &s.id).unwrap().expect("session must exist");
    assert!(outcome.checkpoint.is_none());
    assert_eq!(outcome.summary, "检查点：无（尚无已完成回合）");
}

#[tokio::test]
async fn checkpoint_presented_summary_cleared_on_session_change() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sessions.json");
    let s = crate::tools::session_create(&db, "cp-clear").unwrap();
    crate::tools::session_add_message(&db, &s.id, "assistant", "done").unwrap();
    let outcome = continue_last_session(&db, &s.id).unwrap().unwrap();

    let mut app = App::new(
        dir.path().to_path_buf(),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.set_continued_session(outcome.session.clone(), outcome.summary.clone());
    assert_eq!(
        app.session_checkpoint_summary.as_deref(),
        Some(outcome.summary.as_str())
    );
    assert!(app
        .session_checkpoint_summary
        .as_ref()
        .unwrap()
        .starts_with("检查点：已保存到第 1 条"));

    // 切换到另一会话：旧摘要必须清掉，不得残留误导。
    let other = crate::tools::session_create(&db, "other").unwrap();
    app.set_session_detail(Some(other));
    assert!(app.session_checkpoint_summary.is_none());

    // 会话不存在：续接辅助如实返回 None。
    assert!(continue_last_session(&db, &outcome.session.id).is_ok());
    assert!(continue_last_session(&db, "ses_missing_xyz").unwrap().is_none());
}

#[tokio::test]
async fn team_events_update_dashboard_state() {
    let mut app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.apply_bg_op(crate::tui::background::BgOp::TeamConflictDetected(
        crate::tui::background::TeamConflictRow {
            goal_id: "goal-1".into(),
            kind: "write_write".into(),
            key: "src/lib.rs".into(),
            task_ids: vec!["t1".into(), "t2".into()],
        },
    ));
    app.apply_bg_op(crate::tui::background::BgOp::TeamWorkspaceImpact(
        crate::tui::background::TeamImpactRow {
            goal_id: "goal-1".into(),
            batch_index: 2,
            changed_paths: vec!["src/lib.rs".into()],
            affected_task_ids: vec!["t3".into()],
        },
    ));
    assert_eq!(app.team_conflicts.len(), 1);
    assert_eq!(app.team_impacts.len(), 1);
    assert!(app.team_event_status.contains("1 conflicts"));
    assert!(app.team_event_status.contains("1 impacts"));
}

#[tokio::test]
async fn dashboard_renders_team_conflicts_and_impacts() {
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    let mut app = App::new(
        PathBuf::from("/tmp"),
        "addr".into(),
        "http://[::1]:8080".into(),
    );
    app.team_conflicts.push(crate::tui::background::TeamConflictRow {
        goal_id: "goal-1".into(),
        kind: "write_write".into(),
        key: "src/lib.rs".into(),
        task_ids: vec!["t1".into(), "t2".into()],
    });
    app.team_impacts.push(crate::tui::background::TeamImpactRow {
        goal_id: "goal-1".into(),
        batch_index: 2,
        changed_paths: vec!["src/lib.rs".into()],
        affected_task_ids: vec!["t3".into()],
    });
    let mut term = Terminal::new(TestBackend::new(120, 36)).unwrap();
    term.draw(|f| {
        let area = f.area();
        crate::tui::dashboard::render_dashboard(f, area, &app);
    })
    .unwrap();
    let rendered = term.backend().to_string();
    assert!(
        rendered.contains("write_write"),
        "conflict row missing: {rendered}"
    );
    assert!(
        rendered.contains("src/lib.rs"),
        "conflict key missing: {rendered}"
    );
    assert!(
        rendered.contains("batch 2"),
        "impact row missing: {rendered}"
    );
    assert!(
        rendered.contains("Team Conflicts/Impact"),
        "panel title missing: {rendered}"
    );
}
