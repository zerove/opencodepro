use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;

pub(crate) mod app;
pub(crate) mod background;
pub(crate) mod dashboard;
mod dialog;
pub mod enhancements;
mod event;
mod helpers;
mod home;
mod render;
mod sessions;
mod theme;
pub(crate) mod topology;
mod widgets;

pub(crate) use app::{App, DevFocus, LogEntry, Mode, ToastKind, View};
pub use background::dev_checkpoint_dir;
pub use background::load_permissions_with_warning;
pub(crate) use event::handle_event;
pub(crate) use render::ui;

/// 续接结果：会话本体、读回的检查点（如实摘要已格式化）。
pub(crate) struct ContinuedSession {
    pub(crate) session: crate::tools::Session,
    #[allow(dead_code)] // 呈现层与测试需读回的原始检查点（摘要为其派生）
    pub(crate) checkpoint: Option<crate::tools::SessionCheckpoint>,
    pub(crate) summary: String,
}

/// 检查点呈现摘要（纯函数，可测）：有检查点报条数与时间戳，
/// 下标越界/会话不符如实报损坏，无检查点如实报无，不得假装恢复。
pub(crate) fn checkpoint_summary(
    checkpoint: Option<&crate::tools::SessionCheckpoint>,
    message_count: usize,
    session_id: &str,
) -> String {
    match checkpoint {
        None => "检查点：无（尚无已完成回合）".to_string(),
        Some(cp) if cp.session_id != session_id => {
            format!("检查点：损坏（会话不符 {} ≠ {session_id}）", cp.session_id)
        },
        Some(cp) if cp.last_message_idx == 0 || cp.last_message_idx > message_count => {
            format!(
                "检查点：损坏（下标 {} 超出会话消息数 {message_count}）",
                cp.last_message_idx
            )
        },
        Some(cp) => {
            format!(
                "检查点：已保存到第 {} 条 / {}",
                cp.last_message_idx, cp.timestamp
            )
        },
    }
}

/// 可测续接辅助（不依赖终端/App）：按 id 读回会话并加载检查点。
/// 会话不存在返回 Ok(None)；检查点缺失为如实 None，不静默假装恢复。
pub(crate) fn continue_last_session(
    db: &std::path::Path,
    session_id: &str,
) -> Result<Option<ContinuedSession>> {
    let Some(session) = crate::tools::session_get(db, session_id).ok() else {
        return Ok(None);
    };
    let checkpoint = crate::tools::session_load_checkpoint(db, session_id).ok();
    let summary = checkpoint_summary(checkpoint.as_ref(), session.messages.len(), &session.id);
    Ok(Some(ContinuedSession {
        session,
        checkpoint,
        summary,
    }))
}

// ── 公开入口 ────────────────────────────────────────

/// Derive a REST base URL from a gRPC bridge address.
///
/// The configured bridge address already carries a scheme (`http://[::1]:50051`),
/// so prefixing another one yields `http://http://...` and reqwest rejects it.
/// Strip any scheme so callers can concatenate paths directly.
pub(crate) fn rest_base_from(bridge_address: &str) -> String {
    let trimmed = bridge_address
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    if bridge_address.trim_start().starts_with("https://") {
        format!("https://{trimmed}")
    } else {
        format!("http://{trimmed}")
    }
}

/// Run.
pub fn run(data_dir: PathBuf, bridge_address: String, http_address: String) -> Result<()> {
    run_with_options(data_dir, bridge_address, http_address, false)
}

/// Run with startup options.
///
/// `continue_last` 为真时恢复最近会话（列表已按更新时间倒序），
/// 否则保持从主页开始。嵌套调用方可用 `run` 走默认主页行为。
pub fn run_with_options(
    data_dir: PathBuf,
    bridge_address: String,
    http_address: String,
    continue_last: bool,
) -> Result<()> {
    // 确保数据目录存在（与 main.rs:1134 的 CLI 模式一致）
    std::fs::create_dir_all(&data_dir)?;

    let mut terminal = ratatui::init();
    terminal.clear()?;

    crossterm::execute!(std::io::stdout(), crossterm::event::EnableMouseCapture)?;

    // 审计路径与非 TUI 路径（main.rs）统一到 data_dir 下，
    // 避免默认推导路径与 --data-dir 不一致导致查不到审计。
    let (perms, perms_warning) = load_permissions_with_warning(&data_dir);
    let mut app = App::new(data_dir, bridge_address, http_address);
    // 权限规则加载失败（损坏/不可读）时回退已在辅助函数内完成；告警经既有日志
    // 通道呈现（--continue 失败同此先例），不触发 toast 避免遮挡启动画面。
    if let Some(warning) = perms_warning {
        app.add_log(LogEntry::Warn(warning));
    }

    // 注册审批 broker（T2.2）：后台工具执行在 Ask 决策时向 TUI 请求放行。
    crate::approval::register();

    // 加载会话列表（默认从主页开始；--continue/-r 时恢复最近会话）
    let db = app.data_dir.join("sessions.json");
    app.sessions = crate::tools::session_list(&db).unwrap_or_default();
    app.session_dirty = false;
    if continue_last {
        if let Some(recent) = app.sessions.first() {
            let id = recent.id.clone();
            match continue_last_session(&db, &id) {
                Ok(Some(outcome)) => {
                    let summary = outcome.summary.clone();
                    app.set_continued_session(outcome.session, summary.clone());
                    app.add_toast(ToastKind::Info, summary);
                    app.view = View::Session;
                },
                Ok(None) => {},
                Err(e) => {
                    app.add_log(LogEntry::Warn(format!(
                        "续接最近会话失败（检查点未恢复）: {e}"
                    )));
                },
            }
        } else {
            app.add_toast(ToastKind::Info, "检查点：暂无可续接的会话");
            app.add_log(LogEntry::Warn(
                "--continue：会话库为空，无最近会话可恢复".into(),
            ));
        }
    }

    app.load_boulder();

    // 订阅桥接事件流以消除轮询延迟
    if let Some(mut client) = app.bridge_client.clone() {
        if let Ok(rx) = futures::executor::block_on(client.subscribe_events()) {
            app.event_rx = Some(rx);
        }
    }

    // 订阅 bridge SSE 团队冲突/工作区影响事件流（驱动 Dashboard 团队面板）。
    // bridge 不可达时后台任务静默退出，不影响其他 TUI 功能。
    app.team_event_status = "listening".into();
    app.team_event_rx = Some(background::spawn_team_event_stream(app.rest_base.clone()));

    let tick_rate = Duration::from_millis(100);
    let res = run_loop(&mut terminal, &mut app, &perms, tick_rate);

    crossterm::execute!(std::io::stdout(), crossterm::event::DisableMouseCapture)?;
    ratatui::restore();
    res
}

fn run_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    perms: &crate::permission::CliPermission,
    tick_rate: Duration,
) -> Result<()> {
    loop {
        // 处理桥接流中所有待处理事件（#03：有变更时已标脏）
        app.process_events();

        app.boulder_save_tick += 1;
        if app.boulder_save_tick >= 100 {
            app.boulder_save_tick = 0;
            app.save_boulder();
        }

        app.prune_expired_toasts();

        // #03 按需绘制：脏标记为假且无待转圈动画时跳过本帧绘制，
        // 空闲期不再以 10fps 全量重绘（交互延迟不受影响：按键/事件处理后标脏）。
        // 例外：pending_op 存在时 spinner 需要周期刷新（见下方推进逻辑）。
        let spinning = app.is_pending || app.pending_op.is_some();
        if spinning || app.take_dirty() {
            terminal.draw(|f| ui(f, app))?;
        }

        // 有操作挂起时推进 spinner 帧（下一帧因 spinning 必绘）
        if spinning {
            app.pending_spin = app.pending_spin.wrapping_add(1);
        }

        let mut event_received = false;
        let poll_ok = match crossterm::event::poll(tick_rate) {
            Ok(true) => true,
            Ok(false) => false,
            Err(e) => {
                app.add_log(LogEntry::Warn(format!("event::poll failed (IME?): {e}")));
                false
            },
        };
        if poll_ok {
            let event = match crossterm::event::read() {
                Ok(e) => e,
                Err(e) => {
                    app.add_log(LogEntry::Warn(format!("event::read failed (IME?): {e}")));
                    continue;
                },
            };
            event_received = true;
            // #03：终端事件（按键/鼠标/缩放/粘贴）一律标脏——多数处理器只改
            // 字段不走 add_log，靠此处兜底保证下一帧必绘。
            app.mark_dirty();
            match handle_event(event, app, perms) {
                Ok(true) => break,
                Ok(false) => {},
                Err(e) => {
                    app.add_log(LogEntry::Error(format!("handle_event error: {e}")));
                },
            }
        }

        if app.ralph_enabled {
            if event_received {
                app.ralph_idle_cycles = 0;
            } else {
                app.ralph_idle_cycles += 1;
                if app.ralph_idle_cycles >= app::RALPH_IDLE_THRESHOLD {
                    app.ralph_idle_cycles = 0;
                    app.ralph_continue_pending = true;
                }
            }
        }

        if app.ralph_continue_pending {
            app.ralph_continue_pending = false;
            app.session_input = "continue".into();
            app.mark_dirty();
            let fake_event = crossterm::event::Event::Key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::empty(),
            ));
            // 仅在会话中时自动继续
            if app.view == View::Session && handle_event(fake_event, app, perms)? {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
