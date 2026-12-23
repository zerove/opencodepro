use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::bridge::SopInfo;
use crate::tui::dialog::Dialog;

use super::helpers;
use super::theme;

// ── 技能市场 DTO ────────────────────────────────
#[derive(Debug, Clone, Serialize, Deserialize)]
/// Remote Skill Entry.
///
/// 对应桥接 `GET /api/skills/installed` 返回的 `SkillMetadata`。
/// `tags` 参与仪表盘统计：自编程注册的技能带 `self-programming` 与
/// `quality:<0-100>` 标签（见 `SelfProgrammingManager::register_skill`）。
pub struct RemoteSkillEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// 自编程技能的质量标签前缀。
const QUALITY_TAG_PREFIX: &str = "quality:";
/// 自编程注册的技能固定带此标签。
const SELF_PROGRAMMING_TAG: &str = "self-programming";

impl RemoteSkillEntry {
    /// 是否由自我编程循环注册。
    pub fn is_self_programmed(&self) -> bool {
        self.tags.iter().any(|t| t == SELF_PROGRAMMING_TAG)
            || self.author == "sisyphus-self-programming"
    }

    /// 解析 `quality:<n>` 标签（越界值被忽略，返回 None）。
    pub fn quality_score(&self) -> Option<u16> {
        self.tags.iter().find_map(|t| {
            t.strip_prefix(QUALITY_TAG_PREFIX)
                .and_then(|n| n.trim().parse::<u16>().ok())
                .filter(|n| *n <= 100)
        })
    }
}

/// 已安装技能集合的自编程统计快照。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SelfProgrammingStats {
    /// 由自编程循环注册的技能数量。
    pub self_programmed: usize,
    /// 这些技能质量标签的均值（无标签时为 None）。
    pub average_quality: Option<u16>,
}

impl SelfProgrammingStats {
    /// 从已安装技能列表计算统计。
    pub(crate) fn from_skills(skills: &[RemoteSkillEntry]) -> Self {
        let scores: Vec<u16> = skills
            .iter()
            .filter(|s| s.is_self_programmed())
            .filter_map(|s| s.quality_score())
            .collect();
        let self_programmed = skills.iter().filter(|s| s.is_self_programmed()).count();
        let average_quality = if scores.is_empty() {
            None
        } else {
            let sum: u32 = scores.iter().map(|s| u32::from(*s)).sum();
            Some((sum / scores.len() as u32) as u16)
        };
        Self {
            self_programmed,
            average_quality,
        }
    }
}

// ── 工作区 DTO ────────────────────────────────────
#[derive(Debug, Clone, Serialize, Deserialize)]
/// Workspace Entry.
pub struct WorkspaceEntry {
    pub id: String,
    pub name: String,
    pub project_id: String,
}

// ── 日志条目（供后台与 shell 使用） ─────────────

#[derive(Debug, Clone)]
pub(crate) struct TraceEvent {
    pub node_id: String,
    pub status: String,
    pub output: Option<String>,
    pub fuel: i64,
    pub duration: i64,
}

/// 来自桥接的流式执行事件，显示在会话视图中。
#[derive(Debug, Clone)]
pub(crate) struct StreamEvent {
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone)]
/// Log Entry.
pub enum LogEntry {
    Info(String),
    Success(String),
    Warn(String),
    Error(String),
}

impl LogEntry {
    pub(crate) fn entry_text(&self) -> &str {
        match self {
            LogEntry::Info(t) | LogEntry::Success(t) | LogEntry::Warn(t) | LogEntry::Error(t) => {
                t.as_str()
            },
        }
    }
}

// ── Toast 通知 ────────────────────────────────

#[derive(Debug, Clone)]
pub(crate) enum ToastKind {
    Success,
    Info,
}

#[derive(Debug, Clone)]
pub(crate) struct Toast {
    pub kind: ToastKind,
    pub message: String,
    pub created_at: Instant,
}

impl Toast {
    fn new(kind: ToastKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            created_at: Instant::now(),
        }
    }

    pub(crate) fn style(&self, theme: &theme::Theme) -> (Color, Color) {
        match self.kind {
            ToastKind::Success => (Color::Black, theme.success),
            ToastKind::Info => (Color::Black, theme.primary),
        }
    }
}

use ratatui::style::Color;

const MAX_TOASTS: usize = 5;
const TOAST_DURATION: Duration = Duration::from_secs(4);

// ── 命令面板 ─────────────────────────────────────

#[derive(Clone)]
pub(crate) struct CmdPalEntry {
    pub(crate) label: &'static str,
    pub(crate) desc: &'static str,
    pub(crate) command: &'static str,
    pub(crate) shortcut: &'static str,
}

const COMMAND_PALETTE: &[CmdPalEntry] = &[
    CmdPalEntry {
        label: "Session List",
        desc: "Switch or manage sessions",
        command: ":sessions",
        shortcut: "Ctrl+L",
    },
    CmdPalEntry {
        label: "Model List",
        desc: "Switch AI model",
        command: ":model",
        shortcut: "Ctrl+M",
    },
    CmdPalEntry {
        label: "Agent List",
        desc: "Switch agent",
        command: ":agent",
        shortcut: "Ctrl+A",
    },
    CmdPalEntry {
        label: "Todos",
        desc: "Manage todo list",
        command: ":todos",
        shortcut: "",
    },
    CmdPalEntry {
        label: "LSP Diagnostics",
        desc: "View LSP diagnostics",
        command: ":lsp",
        shortcut: "",
    },
    CmdPalEntry {
        label: "SOP List",
        desc: "List & execute SOPs",
        command: ":sop",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Cognitive Trace",
        desc: "View cognitive decision chain",
        command: ":cogtrace",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Cognitive Summary",
        desc: "Cross-session cognitive health summary",
        command: ":cogsum",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Bridge Health",
        desc: "Probe /health/deep (启动健康度)",
        command: ":health",
        shortcut: "h",
    },
    CmdPalEntry {
        label: "Skill Market",
        desc: "Browse & install remote skills",
        command: ":skills",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Roadmap",
        desc: "View project roadmap",
        command: ":roadmap",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Bridge Status",
        desc: "Check bridge health",
        command: ":bridge status",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Help",
        desc: "Show keybindings & help",
        command: ":help",
        shortcut: "F1",
    },
    CmdPalEntry {
        label: "Dev Agent",
        desc: "Run autonomous development agent",
        command: ":dev",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Clear Log",
        desc: "Clear the log",
        command: "clear",
        shortcut: "",
    },
    CmdPalEntry {
        label: "Exit",
        desc: "Exit Sisyphus",
        command: "exit",
        shortcut: "Ctrl+Q",
    },
    CmdPalEntry {
        label: "New Session",
        desc: "Create a new session",
        command: ":new",
        shortcut: "Ctrl+N",
    },
    CmdPalEntry {
        label: "Go Home",
        desc: "Return to Home screen",
        command: ":home",
        shortcut: "Ctrl+H",
    },
    CmdPalEntry {
        label: "Toggle Theme",
        desc: "Switch dark/light theme",
        command: ":theme",
        shortcut: "",
    },
];

pub(crate) fn matching_palette_entries(query: &str) -> Vec<&'static CmdPalEntry> {
    let q = query.to_lowercase();
    COMMAND_PALETTE
        .iter()
        .filter(|e| {
            q.is_empty()
                || e.label.to_lowercase().contains(&q)
                || e.desc.to_lowercase().contains(&q)
                || e.command.contains(&q)
        })
        .collect()
}

// ── 视图（路由） ───────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum View {
    Home,
    Session,
    Dashboard,
    Topology,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct BoulderState {
    pub active_session_id: Option<String>,
    pub active_view: View,
    pub session_scroll: usize,
    pub session_filter: String,
    pub lsp_language: String,
    pub lsp_server: String,
    pub theme_mode: theme::ThemeMode,
    pub last_updated: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Input,
    Select,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DevFocus {
    Goal,
    Context,
    VerifyCmd,
    VerifyFixAttempts,
    Parallel,
    Resume,
    Run,
}

// ── 应用状态 ────────────────────────────────────────────

pub(crate) struct App {
    // 同步
    pub(crate) data_dir: PathBuf,
    pub(crate) boulder_path: PathBuf,
    pub(crate) boulder_loaded: bool,
    pub(crate) boulder_dirty: bool,
    pub(crate) boulder_save_tick: u32,
    pub(crate) bridge_address: String,
    /// Base URL for the bridge's REST API. Distinct from `bridge_address`,
    /// which is the gRPC endpoint (different port, and already carries a
    /// scheme — prefixing it again produced `http://http://...`).
    pub(crate) rest_base: String,
    pub(crate) bridge_client: Option<crate::bridge::BridgeClient>,

    // 路由
    pub(crate) view: View,

    // 主页
    pub(crate) home_input: String,
    pub(crate) home_cursor: usize,
    pub(crate) home_placeholder_idx: usize,

    // 会话
    pub(crate) sessions: Vec<crate::tools::Session>,
    pub(crate) session_filter: String,
    pub(crate) session_sel: usize,
    pub(crate) session_detail: Option<crate::tools::Session>,
    /// 续接时读回的检查点摘要（如实呈现，无检查点也写明）；会话变更时清空防残留。
    pub(crate) session_checkpoint_summary: Option<String>,
    pub(crate) session_detail_scroll: usize,
    pub(crate) session_dirty: bool,
    pub(crate) session_input: String,
    pub(crate) session_cursor: usize,
    pub(crate) session_mode: Mode,
    pub(crate) session_suggestions: Vec<String>,

    // 共享日志 / 命令历史
    pub(crate) log: Vec<LogEntry>,
    pub(crate) scroll: usize,
    pub(crate) notification: Option<(String, Instant)>,
    pub(crate) history: Vec<String>,
    pub(crate) history_idx: Option<usize>,
    pub(crate) exit_requested: bool,
    pub(crate) exit_immediately: bool,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) dialog_sel: usize,
    pub(crate) dialog_query: String,
    pub(crate) help_scroll: usize,

    // 待办数据（对话框状态）
    pub(crate) todo_items: Vec<crate::tools::TodoItem>,
    pub(crate) todo_sel: usize,
    pub(crate) todo_dirty: bool,
    pub(crate) todo_adding: String,

    // LSP 数据（对话框状态）
    pub(crate) lsp_diagnostics: Vec<crate::tools::lsp::LspDiagnostic>,
    pub(crate) lsp_status: String,
    pub(crate) lsp_language: String,
    pub(crate) lsp_server: String,
    pub(crate) lsp_scroll: usize,

    // SOP 数据（对话框状态）
    pub(crate) sop_sops: Vec<SopInfo>,
    pub(crate) sop_sel: usize,
    pub(crate) sop_status: String,
    pub(crate) sop_result: Option<String>,
    pub(crate) sop_trace: Vec<TraceEvent>,
    pub(crate) sop_trace_scroll: usize,
    pub(crate) sop_trace_detail: Option<String>,
    pub(crate) sop_query: String,

    // 认知追踪（可解释性）数据
    pub(crate) cog_trace: Vec<super::background::CognitiveTraceRow>,
    pub(crate) cog_trace_scroll: usize,
    pub(crate) cog_trace_detail: Option<String>,
    pub(crate) cog_trace_status: String,
    /// true = SQL 持久化历史（跨会话），false = 内存热缓冲。
    pub(crate) cog_trace_history_mode: bool,
    // 认知决策健康摘要（跨会话聚合）
    pub(crate) cog_summary: Option<super::background::CognitiveSummaryRow>,
    pub(crate) cog_summary_status: String,

    // bridge `/health/deep` 启动健康度数据（阶段 7.1）
    pub(crate) health_all_ok: bool,
    pub(crate) health_components: serde_json::Map<String, serde_json::Value>,
    pub(crate) health_status: String,
    pub(crate) health_scroll: usize,
    pub(crate) health_last_refresh: Option<std::time::Instant>,
    /// 认知阶段成本快照（/api/cognitive/stage-metrics，P1 可观测）
    pub(crate) cognitive_stage_metrics: Vec<super::background::CognitiveStageMetricRow>,
    /// 共享 HTTP 客户端运行时统计（/api/http-client/stats）
    pub(crate) http_client_stats: Option<super::background::HttpClientStatsRow>,
    pub(crate) http_client_stats_status: String,

    // 路线图数据（对话框状态）
    pub(crate) roadmap_projection: Option<String>,
    pub(crate) roadmap_bottlenecks: Option<String>,
    pub(crate) roadmap_status: String,
    pub(crate) roadmap_scroll: usize,
    #[expect(dead_code)]
    pub(crate) roadmap_sel: usize,
    #[expect(dead_code)]
    pub(crate) proposal_sel: usize,
    pub(crate) skill_market_available: Vec<RemoteSkillEntry>,
    pub(crate) skill_market_installed: Vec<RemoteSkillEntry>,
    pub(crate) skill_market_sel: usize,
    pub(crate) skill_market_status: String,
    pub(crate) workspaces: Vec<WorkspaceEntry>,
    pub(crate) workspace_sel: usize,
    pub(crate) workspace_status: String,
    pub(crate) pending_op: Option<tokio::sync::oneshot::Receiver<crate::tui::background::BgOp>>,
    /// 开发 Agent 运行句柄（T2.1 MVP）：结果接收 + 审批队列 + 应答通道。
    pub(crate) pending_dev: Option<crate::tui::background::DevRunHandle>,
    /// 待审批的工具调用（T2.2）：来自审批 broker 的请求（含应答通道）。
    pub(crate) pending_tool_approval: Option<crate::approval::ApprovalRequest>,

    // 命令面板
    pub(crate) palette_open: bool,
    pub(crate) palette_query: String,
    pub(crate) palette_sel: usize,

    // 斜杠命令补全
    pub(crate) slash_completion_open: bool,
    pub(crate) slash_completion_sel: usize,

    // 自动刷新
    #[expect(dead_code)]
    pub(crate) last_refresh: Instant,
    pub(crate) event_rx: Option<tokio::sync::mpsc::Receiver<crate::tui::background::BgOp>>,
    pub(crate) is_pending: bool,
    pub(crate) pending_spin: u8,

    // 其他
    pub(crate) confirm_delete: Option<String>,
    pub(crate) expanded_thoughts: HashSet<usize>,
    pub(crate) last_detail_area: std::cell::Cell<ratatui::layout::Rect>,
    pub(crate) last_effective_scroll: std::cell::Cell<usize>,
    pub(crate) last_detail_max_scroll: std::cell::Cell<usize>,
    pub(crate) create_buf: String,
    /// 当前为剪贴板操作选中/高亮的消息。
    pub(crate) selected_msg: Option<usize>,

    // 会话消息搜索
    pub(crate) search_active: bool,
    pub(crate) search_query: String,
    pub(crate) search_results: Vec<usize>,
    pub(crate) search_idx: usize,

    /// Toast 通知覆盖层
    pub(crate) toasts: Vec<Toast>,

    /// 渲染脏标记：主循环据此决定是否重绘（#03 异步渲染重构）。
    /// 初始为 true 保证首帧必绘；任何状态变更路径应调用 `mark_dirty()`。
    /// 主循环在绘制后经 `take_dirty()` 清除；轮询超时时若仍干净则跳过绘制，
    /// 消除空闲期 10fps 全量重绘的无谓开销。
    pub(crate) needs_redraw: bool,

    /// 消息行计数缓存（#03）：按消息下标缓存 `count_message_lines` 结果，
    /// 键含内容哈希与展开态，避免每次渲染/点击定位都对全文消息重复拆分扫描。
    /// 会话切换时整表清空（下标语义随会话而变）。
    pub(crate) msg_line_cache: std::collections::HashMap<usize, (u64, bool, usize)>,

    pub(crate) theme_mode: theme::ThemeMode,
    pub(crate) model_name: String,
    pub(crate) leader_mode: bool,
    pub(crate) ralph_enabled: bool,
    pub(crate) ralph_idle_cycles: u32,
    pub(crate) ralph_continue_pending: bool,

    // 开发代理对话框
    pub(crate) dev_goal: String,
    pub(crate) dev_context: String,
    pub(crate) dev_parallel: bool,
    pub(crate) dev_resume: bool,
    pub(crate) dev_verify_cmd: String,
    pub(crate) dev_verify_fix_attempts: String,
    pub(crate) dev_report: Option<String>,
    pub(crate) dev_status: String,
    pub(crate) dev_focus: DevFocus,
    /// 待审批的工具调用（T2.1 MVP）：`BgOp::DevAsk` 到达时置位，
    /// 用户 `y`/`n` 应答后清空。
    pub(crate) dev_ask: Option<String>,

    // 仪表盘状态
    pub(crate) dashboard_anomaly_count: usize,
    /// 异常明细（来自 REST `/api/anomaly`），驱动仪表盘异常表。
    pub(crate) dashboard_anomalies: Vec<crate::tui::background::AnomalyRow>,
    /// 异常明细拉取状态（idle / loading / 错误信息）。
    pub(crate) dashboard_anomaly_status: String,
    /// 仪表盘专用的后台拉取通道，避免与 `pending_op` 争用同一槽位。
    pub(crate) pending_dashboard_op:
        Option<tokio::sync::oneshot::Receiver<crate::tui::background::BgOp>>,
    pub(crate) dashboard_chaos_running: bool,
    pub(crate) dashboard_cog_active: bool,
    /// 已安装技能中的自编程统计（驱动仪表盘 Self-Programming / Quality 卡片）。
    pub(crate) dashboard_sp_stats: SelfProgrammingStats,

    // 团队协作可观测（bridge SSE team_conflict_detected / team_workspace_impact）
    pub(crate) team_conflicts: Vec<super::background::TeamConflictRow>,
    pub(crate) team_impacts: Vec<super::background::TeamImpactRow>,
    pub(crate) team_event_status: String,
    /// bridge SSE 团队事件流通道（`spawn_team_event_stream`），由 `process_events` 轮询。
    pub(crate) team_event_rx: Option<tokio::sync::mpsc::Receiver<super::background::BgOp>>,

    // 流式事件缓冲区
    pub(crate) stream_events: Vec<StreamEvent>,
    pub(crate) stream_show: bool,
    pub(crate) stream_scroll: usize,

    // 拓扑视图状态
    pub(crate) topology_sel: usize,
    pub(crate) topology_nodes: Vec<crate::tui::topology::TopologyNode>,
}

const MAX_LOG_ENTRIES: usize = 1000;
#[expect(dead_code)]
pub(crate) const AUTO_REFRESH_INTERVAL: Duration = Duration::from_secs(5);
pub(crate) const RALPH_IDLE_THRESHOLD: u32 = 50;

impl App {
    pub(crate) fn new(data_dir: PathBuf, bridge_address: String, http_address: String) -> Self {
        let rest_base = crate::tui::rest_base_from(&http_address);
        let boulder_path = data_dir.join(".omo").join("boulder.json");
        // 尝试初始连接到桥接
        let bridge_client =
            futures::executor::block_on(crate::bridge::BridgeClient::connect(&bridge_address)).ok();
        Self {
            data_dir,
            boulder_path,
            boulder_loaded: false,
            boulder_dirty: false,
            boulder_save_tick: 0,
            bridge_address,
            rest_base,
            bridge_client,
            view: View::Home,
            home_input: String::new(),
            home_cursor: 0,
            home_placeholder_idx: 0,
            sessions: Vec::new(),
            session_filter: String::new(),
            session_sel: 0,
            session_detail: None,
            session_checkpoint_summary: None,
            session_detail_scroll: 0,
            session_dirty: true,
            session_input: String::new(),
            session_cursor: 0,
            session_mode: Mode::Select,
            session_suggestions: vec![
                "Type /help for keyboard shortcuts".into(),
                "Type /dev to open dev dialog".into(),
                "Try Ctrl+U/W/A/E for input editing".into(),
            ],
            log: vec![LogEntry::Info(
                "Sisyphus — Ctrl+K: Palette | /help: shortcuts | Type / in input for commands"
                    .into(),
            )],
            scroll: 0,
            history: Vec::new(),
            history_idx: None,
            exit_requested: false,
            exit_immediately: false,
            dialog: None,
            dialog_sel: 0,
            dialog_query: String::new(),
            help_scroll: 0,
            todo_items: Vec::new(),
            todo_sel: 0,
            todo_dirty: true,
            todo_adding: String::new(),
            lsp_diagnostics: Vec::new(),
            lsp_status: "idle".into(),
            lsp_language: "rust".into(),
            lsp_server: "rust-analyzer".into(),
            lsp_scroll: 0,
            sop_sops: Vec::new(),
            sop_sel: 0,
            sop_status: "disconnected".into(),
            sop_result: None,
            sop_trace: Vec::new(),
            sop_trace_scroll: 0,
            sop_trace_detail: None,
            sop_query: String::new(),
            cog_trace: Vec::new(),
            cog_trace_scroll: 0,
            cog_trace_detail: None,
            cog_trace_status: "idle".into(),
            cog_trace_history_mode: false,
            cog_summary: None,
            cog_summary_status: "idle".into(),
            health_all_ok: false,
            health_components: serde_json::Map::new(),
            health_status: "idle".into(),
            health_scroll: 0,
            health_last_refresh: None,
            cognitive_stage_metrics: Vec::new(),
            http_client_stats: None,
            http_client_stats_status: "idle".into(),
            roadmap_projection: None,
            roadmap_bottlenecks: None,
            roadmap_status: "disconnected".into(),
            roadmap_scroll: 0,
            roadmap_sel: 0,
            proposal_sel: 0,
            skill_market_available: Vec::new(),
            skill_market_installed: Vec::new(),
            skill_market_sel: 0,
            skill_market_status: "idle".into(),
            workspaces: Vec::new(),
            workspace_sel: 0,
            workspace_status: "idle".into(),
            pending_op: None,
            pending_dev: None,
            pending_tool_approval: None,
            palette_open: false,
            palette_query: String::new(),
            palette_sel: 0,
            slash_completion_open: false,
            slash_completion_sel: 0,
            last_refresh: Instant::now(),
            event_rx: None,
            is_pending: false,
            pending_spin: 0,
            confirm_delete: None,
            create_buf: String::new(),
            expanded_thoughts: HashSet::new(),
            last_detail_max_scroll: std::cell::Cell::new(0),
            last_detail_area: std::cell::Cell::new(ratatui::layout::Rect::default()),
            last_effective_scroll: std::cell::Cell::new(0),
            notification: None,
            selected_msg: None,
            search_active: false,
            search_query: String::new(),
            search_results: Vec::new(),
            search_idx: 0,
            toasts: Vec::new(),
            needs_redraw: true,
            msg_line_cache: std::collections::HashMap::new(),
            theme_mode: theme::ThemeMode::Dark,
            model_name: "unknown".into(),
            leader_mode: false,
            ralph_enabled: false,
            ralph_idle_cycles: 0,
            ralph_continue_pending: false,

            dev_goal: String::new(),
            dev_context: String::new(),
            dev_parallel: false,
            dev_resume: false,
            dev_verify_cmd: {
                let mut cfg = if let Ok(p) = std::env::var("SISYPHUS_CONFIG") {
                    sisyphus_types::Config::from_file(&p).unwrap_or_default()
                } else {
                    sisyphus_types::Config::default()
                };
                cfg.apply_env_overrides();
                cfg.dev.verify_cmd.trim().to_string()
            },
            dev_verify_fix_attempts: {
                let mut cfg = if let Ok(p) = std::env::var("SISYPHUS_CONFIG") {
                    sisyphus_types::Config::from_file(&p).unwrap_or_default()
                } else {
                    sisyphus_types::Config::default()
                };
                cfg.apply_env_overrides();
                cfg.dev.verify_fix_attempts.to_string()
            },
            dev_report: None,
            dev_status: "idle".into(),
            dev_focus: DevFocus::Goal,
            dev_ask: None,

            dashboard_anomaly_count: 0,
            dashboard_anomalies: Vec::new(),
            dashboard_anomaly_status: "idle".into(),
            pending_dashboard_op: None,
            dashboard_chaos_running: false,
            dashboard_cog_active: false,
            dashboard_sp_stats: SelfProgrammingStats::default(),

            team_conflicts: Vec::new(),
            team_impacts: Vec::new(),
            team_event_status: "idle".into(),
            team_event_rx: None,

            stream_events: Vec::new(),
            stream_show: false,
            stream_scroll: 0,
            topology_sel: 0,
            topology_nodes: Vec::new(),
        }
    }

    /// 会话详情变更的统一收尾（#03）：行数缓存随会话语义变化整表失效。
    /// 所有给 `session_detail` 赋新值的路径都应走这里，避免下标错位读到旧计数。
    pub(crate) fn set_session_detail(&mut self, session: Option<crate::tools::Session>) {
        let changed = match (&self.session_detail, &session) {
            (Some(a), Some(b)) => a.id != b.id || a.messages.len() != b.messages.len(),
            (None, None) => false,
            _ => true,
        };
        self.session_detail = session;
        if changed {
            self.msg_line_cache.clear();
            // 会话或消息数已变：旧检查点摘要可能已失效，必须清掉，
            // 由续接路径（set_continued_session）在赋值后重新置入。
            self.session_checkpoint_summary = None;
        }
    }

    /// 续接恢复：先走统一详情收尾，再置入如实读回的检查点摘要与底部滚动。
    pub(crate) fn set_continued_session(
        &mut self,
        session: crate::tools::Session,
        checkpoint_summary: String,
    ) {
        self.set_session_detail(Some(session));
        self.session_checkpoint_summary = Some(checkpoint_summary);
        self.session_detail_scroll = usize::MAX;
    }

    pub(crate) fn save_boulder(&mut self) {
        if !self.boulder_dirty {
            return;
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs().to_string())
            .unwrap_or_else(|_| "0".to_string());

        let state = BoulderState {
            active_session_id: self.session_detail.as_ref().map(|s| s.id.clone()),
            active_view: self.view,
            session_scroll: self.session_detail_scroll,
            session_filter: self.session_filter.clone(),
            lsp_language: self.lsp_language.clone(),
            lsp_server: self.lsp_server.clone(),
            theme_mode: self.theme_mode,
            last_updated: now,
        };

        if let Some(parent) = self.boulder_path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                self.add_log(LogEntry::Error(format!(
                    "Failed to create boulder dir: {e}"
                )));
                return;
            }
        }

        let json = match serde_json::to_string_pretty(&state) {
            Ok(json) => json,
            Err(e) => {
                self.add_log(LogEntry::Error(format!(
                    "Failed to serialize boulder state: {e}"
                )));
                return;
            },
        };

        // 原子写：同目录临时文件写满后 rename 覆盖目标，
        // 失败时清理临时文件，目标文件保持不变（或不存在）。
        let file_name =
            self.boulder_path.file_name().and_then(|n| n.to_str()).unwrap_or("boulder.json");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_else(|_| 0);
        let tmp_name = format!(".{file_name}.tmp-{}-{nanos}", std::process::id());
        let tmp_path = match self.boulder_path.parent() {
            Some(parent) => parent.join(tmp_name),
            None => PathBuf::from(tmp_name),
        };

        if let Err(e) = std::fs::write(&tmp_path, &json) {
            let _ = std::fs::remove_file(&tmp_path);
            self.add_log(LogEntry::Error(format!(
                "Failed to save boulder state: {e}"
            )));
            return;
        }
        if let Err(e) = std::fs::rename(&tmp_path, &self.boulder_path) {
            let _ = std::fs::remove_file(&tmp_path);
            self.add_log(LogEntry::Error(format!(
                "Failed to save boulder state: {e}"
            )));
            return;
        }
        self.boulder_dirty = false;
    }

    pub(crate) fn load_boulder(&mut self) {
        let Ok(content) = std::fs::read_to_string(&self.boulder_path) else {
            return; // First launch — no boulder yet
        };

        let Ok(state) = serde_json::from_str::<BoulderState>(&content) else {
            self.add_log(LogEntry::Warn("Boulder state corrupted, ignoring".into()));
            return;
        };

        self.view = state.active_view;
        self.session_filter = state.session_filter;
        self.session_detail_scroll = state.session_scroll;
        self.lsp_language = state.lsp_language;
        self.lsp_server = state.lsp_server;
        self.theme_mode = state.theme_mode;

        if let Some(id) = state.active_session_id {
            let db = self.data_dir.join("sessions.json");
            if let Ok(session) = crate::tools::session_get(&db, &id) {
                self.set_session_detail(Some(session));
            }
        }

        self.boulder_loaded = true;
    }

    pub(crate) fn theme(&self) -> theme::Theme {
        match self.theme_mode {
            theme::ThemeMode::Dark => theme::Theme::dark(),
            theme::ThemeMode::Light => theme::Theme::light(),
        }
    }

    pub(crate) fn toggle_theme(&mut self) {
        self.theme_mode = match self.theme_mode {
            theme::ThemeMode::Dark => theme::ThemeMode::Light,
            theme::ThemeMode::Light => theme::ThemeMode::Dark,
        };
        self.boulder_dirty = true;
    }

    pub(crate) fn last_detail_area_set(&self, area: ratatui::layout::Rect) {
        self.last_detail_area.set(area);
    }

    pub(crate) fn last_effective_scroll_set(&self, scroll: usize) {
        self.last_effective_scroll.set(scroll);
    }

    pub(crate) fn last_detail_max_scroll_set(&self, max: usize) {
        self.last_detail_max_scroll.set(max);
    }

    pub(crate) fn is_thought_expanded(&self, msg_idx: usize) -> bool {
        self.expanded_thoughts.contains(&msg_idx)
    }

    /// 消息内容哈希（#03 缓存键）：FNV-1a 64 位，只需区分消息变更，不需抗碰撞安全。
    fn msg_content_hash(content: &str) -> u64 {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut h = OFFSET;
        for b in content.as_bytes() {
            h ^= u64::from(*b);
            h = h.wrapping_mul(PRIME);
        }
        h
    }

    /// 带缓存的消息行数（#03）：底层 `count_message_lines` 每次都会对全文做
    /// `split_thought_and_answer` 拆分扫描；点击定位、滚动钳制、渲染估算在
    /// 同一消息上重复调用。命中条件 = 内容哈希 + 展开态均未变。
    /// 注意：`toggle_message_thoughts` 需要新旧两态计数——这两个键互不覆盖，
    /// 缓存各存一份，切换后立刻可复用。
    pub(crate) fn cached_msg_lines(&mut self, idx: usize, content: &str, expanded: bool) -> usize {
        let hash = Self::msg_content_hash(content);
        if let Some(&(h, e, n)) = self.msg_line_cache.get(&idx) {
            if h == hash && e == expanded {
                return n;
            }
        }
        let n = helpers::count_message_lines(content, expanded);
        self.msg_line_cache.insert(idx, (hash, expanded, n));
        n
    }

    pub(crate) fn msg_start_line(&mut self, msg_idx: usize) -> usize {
        // 先收集 (idx, 内容克隆, 展开态) 再逐项走缓存，避免借用冲突。
        let items: Vec<(usize, String, bool)> = match &self.session_detail {
            Some(s) => s
                .messages
                .iter()
                .enumerate()
                .take(msg_idx.min(s.messages.len()))
                .map(|(i, m)| (i, m.content.clone(), self.is_thought_expanded(i)))
                .collect(),
            None => return 0,
        };
        let mut line = 0usize;
        for (i, content, expanded) in &items {
            line += 1; // role label
            line += self.cached_msg_lines(*i, content, *expanded);
            line += 1; // blank separator
        }
        line
    }

    pub(crate) fn thought_toggle_line_diff(&mut self, msg_idx: usize) -> isize {
        let (content, was_expanded) = match &self.session_detail {
            Some(s) => match s.messages.get(msg_idx) {
                Some(m) => (m.content.clone(), self.expanded_thoughts.contains(&msg_idx)),
                None => return 0,
            },
            None => return 0,
        };
        let old_lines = self.cached_msg_lines(msg_idx, &content, was_expanded);
        let new_lines = self.cached_msg_lines(msg_idx, &content, !was_expanded);
        new_lines as isize - old_lines as isize
    }

    pub(crate) fn adjust_session_scroll(&mut self, delta: isize) {
        let max_scroll = self.last_detail_max_scroll.get();
        let current = if self.session_detail_scroll == usize::MAX {
            max_scroll
        } else {
            self.session_detail_scroll
        };
        let candidate = (current as isize + delta).max(0) as usize;
        let clamped = candidate.min(max_scroll);
        if clamped >= max_scroll && delta > 0 {
            self.session_detail_scroll = usize::MAX;
        } else {
            self.session_detail_scroll = clamped;
        }
    }

    pub(crate) fn toggle_message_thoughts(&mut self, msg_idx: usize) {
        let line_diff = self.thought_toggle_line_diff(msg_idx);
        let msg_start = self.msg_start_line(msg_idx);

        if !self.expanded_thoughts.remove(&msg_idx) {
            self.expanded_thoughts.insert(msg_idx);
        }

        if self.session_detail_scroll != usize::MAX
            && line_diff != 0
            && msg_start < self.session_detail_scroll + 100
        {
            self.session_detail_scroll = if line_diff > 0 {
                self.session_detail_scroll.saturating_add(line_diff as usize)
            } else {
                self.session_detail_scroll.saturating_sub((-line_diff) as usize)
            };
        }
    }

    pub(crate) fn toggle_all_thoughts(&mut self) {
        let n = self.session_detail.as_ref().map_or(0, |s| s.messages.len());
        let all_expanded = (0..n).all(|i| self.expanded_thoughts.contains(&i));
        if all_expanded {
            self.expanded_thoughts.clear();
        } else {
            for i in 0..n {
                self.expanded_thoughts.insert(i);
            }
        }
        self.session_detail_scroll = 0;
    }

    pub(crate) fn find_message_at_row(&mut self, row: u16) -> Option<usize> {
        let area = self.last_detail_area.get();
        let scroll = self.last_effective_scroll.get();
        let session = self.session_detail.as_ref()?;
        let items: Vec<(usize, String, bool)> = session
            .messages
            .iter()
            .enumerate()
            .map(|(i, m)| (i, m.content.clone(), self.is_thought_expanded(i)))
            .collect();

        let y_in_history = row.saturating_sub(area.y);
        let y_in_content = y_in_history.saturating_sub(1);
        let target_line = y_in_content as usize + scroll;

        let mut offset = 0usize;
        for (idx, content, expanded) in &items {
            let start = offset;
            offset += 1;
            offset += self.cached_msg_lines(*idx, content, *expanded);
            offset += 1;
            if target_line >= start && target_line < offset {
                return Some(*idx);
            }
        }
        None
    }

    /// 标记需要重绘（#03）：状态变更后主循环下一帧将重新绘制。
    pub(crate) fn mark_dirty(&mut self) {
        self.needs_redraw = true;
    }

    /// 读取并清除脏标记：返回 true 表示本帧需要绘制。
    pub(crate) fn take_dirty(&mut self) -> bool {
        let was = self.needs_redraw;
        self.needs_redraw = false;
        was
    }

    pub(crate) fn add_log(&mut self, entry: LogEntry) {
        self.log.push(entry);
        if self.log.len() > MAX_LOG_ENTRIES {
            let excess = self.log.len() - MAX_LOG_ENTRIES;
            self.log.drain(..excess);
            self.scroll = self.scroll.saturating_sub(excess);
        }
        self.scroll = self.log.len().saturating_sub(1);
        self.mark_dirty();
    }

    /// 应答开发 Agent 的待审批工具调用（T2.1 MVP）。
    ///
    /// `approve = true` 放行，`false` 拒绝；应答后清除待审批状态。
    pub(crate) fn dev_answer(&mut self, approve: bool) {
        if let Some(handle) = self.pending_dev.as_ref() {
            let _ = handle.answer.send(approve);
        }
        self.dev_ask = None;
    }

    /// 中断开发 Agent 运行（T2.1 MVP）。    ///
    /// 置位中断标志（任务在步骤边界返回 `Cancelled` 并保留 checkpoint），
    /// UI 切到恢复入口（`Resume` 焦点 + `dev_resume`）。
    pub(crate) fn dev_interrupt(&mut self) {
        if let Some(handle) = self.pending_dev.as_ref() {
            handle.interrupt.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        // 释放句柄：被中断的那一轮会在下一个步骤边界自行返回 Cancelled，
        // 其结果通道随后无人接收；提前释放可让用户立即启动恢复运行。
        self.pending_dev = None;
        self.dev_ask = None;
        self.dev_status = "idle".into();
        self.dev_focus = DevFocus::Resume;
        self.dev_resume = true;
        self.add_log(LogEntry::Warn(
            "Dev agent interrupted (resume available)".into(),
        ));
    }

    /// 应答工具调用审批（T2.2）：放行 / 拒绝后关闭弹窗。
    pub(crate) fn answer_tool_approval(&mut self, approve: bool) {
        if let Some(request) = self.pending_tool_approval.take() {
            let tool = request.tool.clone();
            request.respond(approve);
            if approve {
                self.add_log(LogEntry::Success(format!("Approved tool call: {tool}")));
            } else {
                self.add_log(LogEntry::Warn(format!("Denied tool call: {tool}")));
            }
        }
        if matches!(self.dialog, Some(Dialog::ToolApproval)) {
            self.dialog = None;
        }
    }

    pub(crate) fn add_toast(&mut self, kind: ToastKind, message: impl Into<String>) {
        self.toasts.push(Toast::new(kind, message));
        if self.toasts.len() > MAX_TOASTS {
            self.toasts.remove(0);
        }
        self.mark_dirty();
    }

    /// 过期通知清理：真正移除条目时才标脏（#03），无过期时不触发重绘。
    pub(crate) fn prune_expired_toasts(&mut self) {
        let before = self.toasts.len();
        self.toasts.retain(|t| t.created_at.elapsed() < TOAST_DURATION);
        if self.toasts.len() != before {
            self.mark_dirty();
        }
    }

    pub(crate) fn perform_search(&mut self) {
        let q = self.search_query.to_lowercase();
        self.search_results.clear();
        self.search_idx = 0;
        if q.is_empty() || self.search_query.is_empty() {
            return;
        }
        if let Some(ref session) = self.session_detail {
            for (i, msg) in session.messages.iter().enumerate() {
                if msg.content.to_lowercase().contains(&q) {
                    self.search_results.push(i);
                }
            }
        }
        self.scroll_to_search_match();
    }

    fn scroll_to_search_match(&mut self) {
        if self.search_results.is_empty() {
            return;
        }
        let idx =
            self.search_results[self.search_idx.min(self.search_results.len().saturating_sub(1))];
        self.selected_msg = Some(idx);
        if let Some(ref detail) = self.session_detail {
            let mut line = 0usize;
            for (i, msg) in detail.messages.iter().enumerate() {
                if i >= idx {
                    break;
                }
                line += 1; // header
                line += msg.content.lines().count().max(1); // content
                line += 1; // spacing
            }
            self.session_detail_scroll = line.saturating_sub(2);
        } else {
            self.session_detail_scroll = 0;
        }
    }

    pub(crate) fn next_search_match(&mut self) {
        if self.search_results.is_empty() {
            return;
        }
        self.search_idx = (self.search_idx + 1) % self.search_results.len();
        self.scroll_to_search_match();
    }

    pub(crate) fn prev_search_match(&mut self) {
        if self.search_results.is_empty() {
            return;
        }
        self.search_idx = if self.search_idx == 0 {
            self.search_results.len().saturating_sub(1)
        } else {
            self.search_idx - 1
        };
        self.scroll_to_search_match();
    }

    // ── 待办 ────────────────────────────────────
    pub(crate) fn refresh_todos(&mut self) {
        if !self.todo_dirty {
            return;
        }
        let db = self.data_dir.join("todos.json");
        self.todo_items = crate::tools::todo_list(&db, None).unwrap_or_default();
        self.todo_sel = self.todo_sel.min(self.todo_items.len().saturating_sub(1));
        self.todo_dirty = false;
    }

    /// 切换高亮 todo 项的状态（Pending → InProgress → Completed → Pending）。
    ///
    /// 这是状态切换的唯一实现：`dialog/handlers.rs` 的按键处理调用本方法，
    /// 不再另有一份重复的切换逻辑。
    pub(crate) fn toggle_todo_status(&mut self) {
        if self.todo_items.is_empty() {
            return;
        }
        let db = self.data_dir.join("todos.json");
        let item = &self.todo_items[self.todo_sel];
        let new_status = match item.status {
            crate::tools::TodoStatus::Pending => crate::tools::TodoStatus::InProgress,
            crate::tools::TodoStatus::InProgress => crate::tools::TodoStatus::Completed,
            crate::tools::TodoStatus::Completed => crate::tools::TodoStatus::Pending,
            crate::tools::TodoStatus::Cancelled => crate::tools::TodoStatus::Pending,
        };
        if crate::tools::todo_update(&db, &item.id, None, Some(new_status.clone()), None).is_ok() {
            self.todo_dirty = true;
            self.add_toast(ToastKind::Success, format!("Todo: {:?}", new_status));
        }
    }

    // ── 会话 ─────────────────────────────────
    pub(crate) fn refresh_sessions(&mut self) {
        if !self.session_dirty {
            return;
        }
        let db = self.data_dir.join("sessions.json");
        match crate::tools::session_list(&db) {
            Ok(sessions) => self.sessions = sessions,
            Err(e) => self.add_log(LogEntry::Error(format!("Failed to list sessions: {e}"))),
        }
        self.session_sel = self.session_sel.min(self.sessions.len().saturating_sub(1));
        self.session_dirty = false;
    }

    pub(crate) fn filtered_sessions(&self) -> Vec<usize> {
        if self.session_filter.is_empty() {
            return (0..self.sessions.len()).collect();
        }
        let q = self.session_filter.to_lowercase();
        self.sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.name.to_lowercase().contains(&q) || s.id.contains(&q))
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn select_session(&mut self) {
        if self.sessions.is_empty() {
            return;
        }
        let filtered = self.filtered_sessions();
        if filtered.is_empty() {
            return;
        }
        let idx = filtered[self.session_sel.min(filtered.len().saturating_sub(1))];
        let db = self.data_dir.join("sessions.json");
        let id = &self.sessions[idx].id;
        match crate::tools::session_get(&db, id) {
            Ok(session) => {
                self.set_session_detail(Some(session));
            },
            Err(e) => self.add_log(LogEntry::Error(format!("Failed to load session {id}: {e}"))),
        }
        self.session_detail_scroll = usize::MAX; // auto-scroll to latest messages
        self.boulder_dirty = true;
    }

    pub(crate) fn delete_session(&mut self) {
        let filtered = self.filtered_sessions();
        if filtered.is_empty() {
            return;
        }
        let idx = filtered[self.session_sel.min(filtered.len().saturating_sub(1))];
        let db = self.data_dir.join("sessions.json");
        let id = self.sessions[idx].id.clone();
        if self.confirm_delete.as_deref() == Some(&id) {
            match crate::tools::session_delete(&db, &id) {
                Ok(_) => {
                    self.add_log(LogEntry::Info(format!("Deleted session {id}")));
                    self.session_dirty = true;
                    self.session_sel = self.session_sel.saturating_sub(1);
                },
                Err(e) => self.add_log(LogEntry::Error(format!(
                    "Failed to delete session {id}: {e}"
                ))),
            }
            self.confirm_delete = None;
        } else {
            self.confirm_delete = Some(id);
            self.add_log(LogEntry::Warn("Press Delete again to confirm".into()));
        }
    }

    pub(crate) fn process_events(&mut self) {
        let mut ops = Vec::new();
        if let Some(rx) = self.event_rx.as_mut() {
            while let Ok(op) = rx.try_recv() {
                ops.push(op);
            }
        }
        if let Some(rx) = self.team_event_rx.as_mut() {
            while let Ok(op) = rx.try_recv() {
                ops.push(op);
            }
        }
        if let Some(mut rx) = self.pending_op.take() {
            if let Ok(op) = rx.try_recv() {
                ops.push(op);
            } else {
                self.pending_op = Some(rx);
            }
        }
        if let Some(mut rx) = self.pending_dashboard_op.take() {
            if let Ok(op) = rx.try_recv() {
                ops.push(op);
            } else {
                self.pending_dashboard_op = Some(rx);
            }
        }
        if let Some(mut handle) = self.pending_dev.take() {
            while let Ok(op) = handle.asks.try_recv() {
                ops.push(op);
            }
            match handle.result.try_recv() {
                Ok(op) => {
                    // 该轮已结束：释放句柄。否则 dev 对话框再也无法启动下一次运行
                    // ——启动分支要求 `pending_dev` 为空。
                    ops.push(op);
                },
                Err(_) => {
                    self.pending_dev = Some(handle);
                },
            }
        }
        // 审批 broker（T2.2）：后台任务的工具审批请求 → 弹窗询问。
        let mut state_changed = !ops.is_empty();
        if self.pending_tool_approval.is_none() {
            if let Some(request) = crate::approval::take_pending() {
                self.pending_tool_approval = Some(request);
                self.dialog = Some(Dialog::ToolApproval);
                state_changed = true;
            }
        }
        for op in ops {
            self.apply_bg_op(op);
        }
        // #03 脏标记：本轮有后台状态变更则触发重绘。apply_bg_op 内部的
        // add_log/add_toast 已自行标脏，此处兜底覆盖只改字段未走日志的分支。
        if state_changed {
            self.mark_dirty();
        }
    }

    pub(crate) fn apply_bg_op(&mut self, op: crate::tui::background::BgOp) {
        match op {
            crate::tui::background::BgOp::SopsListed { count, sops } => {
                self.sop_sops = sops;
                self.sop_sel = 0;
                self.sop_status = format!("connected ({} SOPs)", count);
            },
            crate::tui::background::BgOp::SopsFailed(e) => {
                self.sop_status = format!("failed: {e}");
            },
            crate::tui::background::BgOp::SopExecuted { sop_id, result } => {
                let rendered = serde_json::from_str::<serde_json::Value>(&result)
                    .ok()
                    .and_then(|v| serde_json::to_string_pretty(&v).ok())
                    .unwrap_or(result);
                self.sop_result = Some(rendered);
                self.sop_status = format!("executed {sop_id}");
            },
            crate::tui::background::BgOp::SopExecuteFailed { sop_id, error } => {
                // 错误提示抽样（T2.4）：统一走 hints 目录，未命中时不附加提示。
                let hint = crate::hints::suggest_hint(&error);
                let hint_line = hint.map(|h| format!(" 提示: {}", h.message)).unwrap_or_default();
                self.sop_result = None;
                self.sop_status = format!("execute {sop_id} failed: {error}{hint_line}");
            },

            crate::tui::background::BgOp::SopTraceFetched { sop_id, trace } => {
                self.sop_trace = trace
                    .into_iter()
                    .map(|e| crate::tui::app::TraceEvent {
                        node_id: e.node_id,
                        status: e.status,
                        output: e.output,
                        fuel: e.fuel_consumed,
                        duration: e.duration_ms,
                    })
                    .collect();
                self.sop_trace_scroll = 0;
                self.add_log(LogEntry::Info(format!("Fetched trace for {sop_id}")));
            },
            crate::tui::background::BgOp::SopTraceFailed(e) => {
                self.add_log(LogEntry::Error(format!("Failed to fetch trace: {e}")));
            },
            crate::tui::background::BgOp::CognitiveTraceFetched {
                rows,
                stage_metrics,
            } => {
                self.cog_trace = rows;
                self.cog_trace_scroll = 0;
                self.cog_trace_detail = None;
                if !stage_metrics.is_empty() {
                    self.cognitive_stage_metrics = stage_metrics;
                }
                self.cog_trace_status = format!("connected ({} decisions)", self.cog_trace.len());
                self.add_log(LogEntry::Info(format!(
                    "Fetched {} cognitive decisions",
                    self.cog_trace.len()
                )));
            },
            crate::tui::background::BgOp::CognitiveTraceHistoryFetched {
                rows,
                stage_metrics,
            } => {
                self.cog_trace = rows;
                self.cog_trace_scroll = 0;
                self.cog_trace_detail = None;
                if !stage_metrics.is_empty() {
                    self.cognitive_stage_metrics = stage_metrics;
                }
                self.cog_trace_status =
                    format!("history ({} persisted decisions)", self.cog_trace.len());
                self.add_log(LogEntry::Info(format!(
                    "Fetched {} persisted cognitive decisions",
                    self.cog_trace.len()
                )));
            },
            crate::tui::background::BgOp::CognitiveSummaryFetched {
                summary,
                stage_metrics,
            } => {
                self.cog_summary = Some(summary);
                if !stage_metrics.is_empty() {
                    self.cognitive_stage_metrics = stage_metrics;
                }
                self.cog_summary_status = "connected".into();
                if let Some(s) = &self.cog_summary {
                    self.add_log(LogEntry::Info(format!(
                        "Fetched cognitive summary ({} decisions, {} stage metrics)",
                        s.total_decisions,
                        self.cognitive_stage_metrics.len()
                    )));
                }
            },
            crate::tui::background::BgOp::CognitiveSummaryFailed(e) => {
                self.cog_summary_status = format!("failed: {e}");
                self.add_log(LogEntry::Error(format!(
                    "Failed to fetch cognitive summary: {e}"
                )));
            },
            crate::tui::background::BgOp::CognitiveTraceFailed(e) => {
                self.cog_trace_status = format!("failed: {e}");
                self.add_log(LogEntry::Error(format!(
                    "Failed to fetch cognitive trace: {e}"
                )));
            },
            crate::tui::background::BgOp::AnomalyReportFetched { rows } => {
                self.dashboard_anomaly_count = rows.len();
                self.dashboard_anomaly_status = format!("connected ({} anomalies)", rows.len());
                self.dashboard_cog_active = true;
                self.dashboard_anomalies = rows;
            },
            crate::tui::background::BgOp::AnomalyReportFailed(e) => {
                // 保留上一次成功拉取的明细，只更新状态，避免界面瞬间清空。
                self.dashboard_anomaly_status = format!("failed: {e}");
                self.add_log(LogEntry::Error(format!("Failed to fetch anomalies: {e}")));
            },
            crate::tui::background::BgOp::TeamConflictDetected(row) => {
                self.team_conflicts.push(row);
                if self.team_conflicts.len() > 50 {
                    let excess = self.team_conflicts.len() - 50;
                    self.team_conflicts.drain(..excess);
                }
                self.team_event_status = format!(
                    "connected ({} conflicts, {} impacts)",
                    self.team_conflicts.len(),
                    self.team_impacts.len()
                );
            },
            crate::tui::background::BgOp::TeamWorkspaceImpact(row) => {
                self.team_impacts.push(row);
                if self.team_impacts.len() > 50 {
                    let excess = self.team_impacts.len() - 50;
                    self.team_impacts.drain(..excess);
                }
                self.team_event_status = format!(
                    "connected ({} conflicts, {} impacts)",
                    self.team_conflicts.len(),
                    self.team_impacts.len()
                );
            },
            crate::tui::background::BgOp::HealthDeepFetched {
                all_ok,
                components,
                raw: _,
                stage_metrics,
                http_client_stats,
            } => {
                self.health_all_ok = all_ok;
                self.health_components = components;
                self.cognitive_stage_metrics = stage_metrics;
                if let Some(stats) = http_client_stats {
                    let status = if stats.available {
                        "connected"
                    } else {
                        "unavailable"
                    };
                    self.http_client_stats_status = status.into();
                    self.http_client_stats = Some(stats);
                } else {
                    self.http_client_stats_status = "unavailable".into();
                }
                self.health_status = if all_ok {
                    "all components ok".into()
                } else {
                    "one or more components degraded".into()
                };
                self.health_last_refresh = Some(std::time::Instant::now());
                self.add_log(LogEntry::Info(format!(
                    "Health probe: {} ({} components, {} stage metrics)",
                    if all_ok { "ok" } else { "degraded" },
                    self.health_components.len(),
                    self.cognitive_stage_metrics.len()
                )));
            },
            crate::tui::background::BgOp::HealthDeepFailed(e) => {
                self.health_status = format!("failed: {e}");
                self.add_log(LogEntry::Error(format!(
                    "Failed to fetch /health/deep: {e}"
                )));
            },

            crate::tui::background::BgOp::RoadmapFetched {
                projection,
                bottlenecks,
            } => {
                self.roadmap_projection = Some(projection);
                self.roadmap_bottlenecks = Some(bottlenecks);
                self.roadmap_status = "connected".into();
            },
            crate::tui::background::BgOp::RoadmapFailed(e) => {
                self.roadmap_projection = None;
                self.roadmap_bottlenecks = None;
                self.roadmap_status = format!("failed: {e}");
            },
            crate::tui::background::BgOp::BridgeCmd { entries } => {
                for entry in entries {
                    self.add_log(entry.clone());
                    // 作为流式事件捕获
                    self.stream_events.push(crate::tui::app::StreamEvent {
                        source: "bridge".into(),
                        message: entry.entry_text().to_string(),
                    });
                }
            },
            crate::tui::background::BgOp::DevResult {
                goal,
                report,
                success,
            } => {
                if success {
                    self.add_log(LogEntry::Success(format!("Dev agent completed: {goal}")));
                } else {
                    self.add_log(LogEntry::Warn(format!(
                        "Dev agent finished with issues: {goal}"
                    )));
                }
                self.dev_report = Some(report);
                self.dev_status = "done".into();
            },
            crate::tui::background::BgOp::DevAsk { tool_id } => {
                self.dev_ask = Some(tool_id.clone());
                self.add_log(LogEntry::Info(format!(
                    "Dev agent awaiting approval: {tool_id}"
                )));
            },
            crate::tui::background::BgOp::SessionUpdated { session_id, errors } => {
                for entry in &errors {
                    self.add_log(entry.clone());
                }
                if let Some(first_err) = errors.first() {
                    self.notification = Some((
                        first_err.entry_text().to_string(),
                        std::time::Instant::now(),
                    ));
                }
                self.refresh_sessions();
                let viewing_session = self.session_detail.as_ref().map(|d| d.id.clone());
                if viewing_session.as_deref() == Some(&session_id) {
                    let db = self.data_dir.join("sessions.json");
                    if let Ok(session) = crate::tools::session_get(&db, &session_id) {
                        self.set_session_detail(Some(session));
                    }
                    self.session_detail_scroll = usize::MAX;
                    // 代理响应后生成上下文建议
                    let last_role = self
                        .session_detail
                        .as_ref()
                        .and_then(|d| d.messages.last())
                        .map(|m| m.role.as_str());
                    if last_role == Some("assistant") {
                        self.session_suggestions = vec![
                            "Type a follow-up message or press Esc to browse sessions".into(),
                            "Use /agent off to disable AI responses".into(),
                            "Use /suggest <topic> for targeted suggestions".into(),
                        ];
                    } else {
                        self.session_suggestions = vec![
                            "Press Enter to send your message".into(),
                            "Type /help for available commands".into(),
                            "Use @filename to reference a file".into(),
                        ];
                    }
                }
            },
            crate::tui::background::BgOp::TodoUpdated => {
                self.todo_dirty = true;
            },
            crate::tui::background::BgOp::SkillsAvailable { skills } => {
                self.skill_market_available = skills;
                self.skill_market_status = "available skills loaded".into();
            },
            crate::tui::background::BgOp::SkillsInstalled { skills } => {
                self.dashboard_sp_stats = SelfProgrammingStats::from_skills(&skills);
                self.skill_market_installed = skills;
                self.skill_market_status = "installed skills loaded".into();
            },
            crate::tui::background::BgOp::SkillOpResult { success, message } => {
                if success {
                    self.add_log(LogEntry::Success(message));
                    self.skill_market_status = "operation successful".into();
                } else {
                    self.add_log(LogEntry::Error(message));
                    self.skill_market_status = "operation failed".into();
                }
            },
            crate::tui::background::BgOp::WorkspacesListed { workspaces } => {
                self.workspaces = workspaces;
                self.workspace_status = "loaded".into();
            },
            crate::tui::background::BgOp::WorkspaceSwitched { id } => {
                self.workspace_status = format!("switched to {id}");
                self.add_log(LogEntry::Info(format!("Workspace switched to {id}")));
            },
            crate::tui::background::BgOp::WorkspaceOpResult { success, message } => {
                if success {
                    self.add_log(LogEntry::Success(message));
                    self.workspace_status = "operation successful".into();
                } else {
                    self.add_log(LogEntry::Error(message.clone()));
                    self.workspace_status = format!("error: {message}");
                }
            },
            crate::tui::background::BgOp::WorkspaceDeleted { id } => {
                self.workspace_status = format!("deleted {id}");
                self.add_log(LogEntry::Info(format!("Workspace deleted: {id}")));
                // 从本地列表移除
                self.workspaces.retain(|w| w.id != id);
                self.workspace_sel =
                    self.workspace_sel.min(self.workspaces.len().saturating_sub(1));
            },
            crate::tui::background::BgOp::OpUpdate {
                op_id,
                status,
                result,
            } => {
                // 作为流式事件捕获
                let msg = if result.is_empty() {
                    format!("[{}] {}", op_id, status)
                } else {
                    format!("[{}] {}: {}", op_id, status, result)
                };
                self.stream_events.push(crate::tui::app::StreamEvent {
                    source: op_id.clone(),
                    message: msg.clone(),
                });
                // 保持缓冲区有界
                if self.stream_events.len() > 500 {
                    let excess = self.stream_events.len() - 500;
                    self.stream_events.drain(..excess);
                }
                self.stream_show = true;
                if self.stream_scroll == 0 || self.stream_scroll == usize::MAX {
                    self.stream_scroll = usize::MAX; // auto-scroll
                }
                if op_id == "anomaly_detector" {
                    // 从类似 "5 anomalies" 的结果中解析数量
                    let count = result
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    self.dashboard_anomaly_count = count;
                    // 状态 "NORMAL" 或 "ANOMALY" — 均表示认知循环处于激活
                    self.dashboard_cog_active = true;
                    self.add_log(LogEntry::Info(format!(
                        "Anomaly detector: {status} ({count} anomalies)"
                    )));
                } else if op_id.starts_with("chaos") {
                    self.dashboard_chaos_running = status == "RUNNING" || status == "STARTED";
                } else {
                    // 通用操作更新：记录日志
                    self.add_log(LogEntry::Info(format!("OpUpdate [{op_id}]: {status}")));
                }
            },
            crate::tui::background::BgOp::TopologyFetched { nodes } => {
                self.topology_nodes = nodes;
                // 选区不越界
                if self.topology_sel >= self.topology_nodes.len() {
                    self.topology_sel = self.topology_nodes.len().saturating_sub(1);
                }
                self.add_log(LogEntry::Info(
                    "System & Cognitive Loop Topology updated from Bridge.".into(),
                ));
            },
            crate::tui::background::BgOp::TopologyFailed(err) => {
                self.add_log(LogEntry::Error(format!("Failed to fetch topology: {err}")));
            },
        }
    }
    pub(crate) fn fetch_sop_trace(&mut self, sop_id: String) {
        let rest = self.rest_base.clone();
        let rx = crate::tui::background::spawn_fetch_sop_trace(rest, sop_id);
        self.pending_op = Some(rx);
    }

    /// 拉取认知决策链（可解释性）并打开追踪视图：
    /// 热缓冲（内存）或历史（SQL 持久化）取决于 cog_trace_history_mode。
    pub(crate) fn fetch_cognitive_trace(&mut self) {
        self.cog_trace_status = "connecting...".into();
        let rest = self.rest_base.clone();
        let rx = if self.cog_trace_history_mode {
            crate::tui::background::spawn_fetch_cognitive_trace_history(rest, None)
        } else {
            crate::tui::background::spawn_fetch_cognitive_trace(rest)
        };
        self.pending_op = Some(rx);
    }

    /// 切换认知追踪数据源（热缓冲 ⇄ SQL 历史）并重新拉取。
    pub(crate) fn toggle_cog_trace_history(&mut self) {
        self.cog_trace_history_mode = !self.cog_trace_history_mode;
        self.cog_trace = Vec::new();
        self.cog_trace_detail = None;
        self.fetch_cognitive_trace();
    }

    /// 拉取认知决策健康摘要（跨会话聚合）。
    pub(crate) fn fetch_cognitive_summary(&mut self) {
        self.cog_summary_status = "connecting...".into();
        let rest = self.rest_base.clone();
        let rx = crate::tui::background::spawn_fetch_cognitive_summary(rest, None);
        self.pending_op = Some(rx);
    }

    /// 拉取 bridge `/health/deep` 启动健康度（阶段 7.1）。
    pub(crate) fn fetch_health_deep(&mut self) {
        self.health_status = "connecting...".into();
        self.http_client_stats_status = "connecting...".into();
        let rest = self.rest_base.clone();
        let rx = crate::tui::background::spawn_fetch_health_deep(rest);
        self.pending_op = Some(rx);
    }

    /// 拉取仪表盘异常明细（REST `/api/anomaly`）。
    ///
    /// 使用独立槽位 `pending_dashboard_op`，不会挤掉正在进行的其他后台操作。
    pub(crate) fn fetch_dashboard_anomalies(&mut self) {
        self.dashboard_anomaly_status = "connecting...".into();
        let rest = self.rest_base.clone();
        let rx = crate::tui::background::spawn_fetch_anomaly_report(rest);
        self.pending_dashboard_op = Some(rx);
    }
}

#[cfg(test)]
mod boulder_save_tests {
    use super::*;

    fn boulder_app(data_dir: &std::path::Path) -> App {
        let mut app = App::new(
            data_dir.to_path_buf(),
            "127.0.0.1:1".into(),
            "http://[::1]:8080".into(),
        );
        app.boulder_dirty = true;
        app
    }

    #[tokio::test]
    async fn save_boulder_roundtrip_and_overwrite_without_tmp_residue() {
        let dir = tempfile::tempdir().expect("创建临时目录");
        let mut app = boulder_app(dir.path());
        app.session_filter = "filter-one".into();
        app.save_boulder();
        assert!(!app.boulder_dirty, "保存成功后 dirty 应清零");
        let content = std::fs::read_to_string(&app.boulder_path).expect("boulder 应存在");
        let state: BoulderState =
            serde_json::from_str(&content).expect("boulder 内容应可反序列化往返");
        assert_eq!(state.session_filter, "filter-one");

        // 第二次保存覆盖：改字段、重置 dirty 后再保存。
        app.session_filter = "filter-two".into();
        app.boulder_dirty = true;
        app.save_boulder();
        assert!(!app.boulder_dirty);
        let content2 = std::fs::read_to_string(&app.boulder_path).expect("boulder 应存在");
        let state2: BoulderState = serde_json::from_str(&content2).expect("覆盖后应可往返");
        assert_eq!(state2.session_filter, "filter-two");

        // 无临时残留：父目录只剩目标文件。
        let parent = app.boulder_path.parent().expect("应有父目录").to_path_buf();
        let names: Vec<String> = std::fs::read_dir(&parent)
            .expect("应能读父目录")
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        assert_eq!(names, vec!["boulder.json".to_string()]);
    }

    #[tokio::test]
    async fn save_boulder_failure_keeps_dirty() {
        let dir = tempfile::tempdir().expect("创建临时目录");
        // 父路径位置放一个普通文件，使 create_dir_all 必然失败。
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "not a dir").expect("应能写 blocker 文件");
        let mut app = boulder_app(dir.path());
        app.boulder_path = blocker.join(".omo").join("boulder.json");
        app.boulder_dirty = true;
        app.save_boulder();
        assert!(app.boulder_dirty, "失败时 dirty 应仍为真");
        assert!(
            app.log.iter().any(|e| matches!(e, LogEntry::Error(_))),
            "失败应走 add_log(LogEntry::Error)"
        );
        assert!(!app.boulder_path.exists(), "失败不应产出目标文件");
    }
}
