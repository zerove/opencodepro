use std::path::PathBuf;

use crate::bridge::{BridgeClient, SopInfo};
use crate::tui::app::{RemoteSkillEntry, WorkspaceEntry};

// ── 后台操作类型 ──────────────────────────

#[derive(Debug, Clone, serde::Deserialize)]
/// Sop Trace Event.
pub struct SopTraceEvent {
    pub node_id: String,
    pub status: String,
    pub output: Option<String>,
    pub fuel_consumed: i64,
    pub duration_ms: i64,
}

/// REST 认知追踪条目（与 `sisyphus-core::execution_manager::CognitiveTraceEntry` 对齐）。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct CognitiveTraceRow {
    pub timestamp_ms: u128,
    pub sop_id: String,
    pub event: sisyphus_types::ExecutionEvent,
}

/// REST 异常观测条目（与 `sisyphus-bridge` 的 `/api/anomaly` 响应对齐）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct AnomalyRow {
    pub node_name: String,
    pub severity: String,
    pub metric: String,
    pub observed: f64,
    pub expected: f64,
    pub description: String,
    pub timestamp: u64,
}

/// Bridge SSE `team_conflict_detected` 事件（并行写/读写冲突）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamConflictRow {
    pub goal_id: String,
    pub kind: String,
    pub key: String,
    pub task_ids: Vec<String>,
}

/// Bridge SSE `team_workspace_impact` 事件（工作区变更影响评估）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamImpactRow {
    pub goal_id: String,
    pub batch_index: usize,
    pub changed_paths: Vec<String>,
    pub affected_task_ids: Vec<String>,
}

/// REST 认知阶段成本快照（与 `/api/cognitive/stage-metrics` 对齐）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct CognitiveStageMetricRow {
    pub stage: String,
    pub count: u64,
    pub duration_seconds_total: f64,
    pub tokens_total: u64,
}

/// REST 共享 HTTP 客户端统计（与 `/api/http-client/stats` 对齐）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct HttpClientStatsRow {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub requests_total: u64,
    #[serde(default)]
    pub errors_total: u64,
    #[serde(default)]
    pub in_flight: u64,
    #[serde(default)]
    pub shutdowns_total: u64,
    #[serde(default)]
    pub uptime_seconds: u64,
}

/// REST 认知决策健康摘要（与 `sisyphus_types::CognitiveTraceSummary` 对齐）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct CognitiveSummaryRow {
    pub total_decisions: u64,
    pub step_count: u64,
    pub reflection_count: u64,
    pub avg_deviation: f64,
    pub avg_confidence: f64,
    pub avg_stability: f64,
    pub avg_info_gain: f64,
    pub total_token_cost: u64,
    pub decision_counts: std::collections::HashMap<String, u64>,
    pub first_timestamp_ms: u128,
    pub last_timestamp_ms: u128,
}

#[derive(Debug)]
/// Bg Op.
pub enum BgOp {
    SopsListed {
        count: usize,
        sops: Vec<SopInfo>,
    },
    SopsFailed(String),
    SopExecuted {
        sop_id: String,
        result: String,
    },
    SopExecuteFailed {
        sop_id: String,
        error: String,
    },
    SopTraceFetched {
        sop_id: String,
        trace: Vec<SopTraceEvent>,
    },
    SopTraceFailed(String),
    /// 认知决策链（可解释性）拉取结果。
    CognitiveTraceFetched {
        rows: Vec<CognitiveTraceRow>,
        stage_metrics: Vec<CognitiveStageMetricRow>,
    },
    /// 认知决策历史（SQL 持久化）拉取结果。
    CognitiveTraceHistoryFetched {
        rows: Vec<CognitiveTraceRow>,
        stage_metrics: Vec<CognitiveStageMetricRow>,
    },
    /// 认知决策健康摘要（跨会话聚合）拉取结果。
    CognitiveSummaryFetched {
        summary: CognitiveSummaryRow,
        stage_metrics: Vec<CognitiveStageMetricRow>,
    },
    CognitiveSummaryFailed(String),
    CognitiveTraceFailed(String),
    /// 仪表盘异常明细（REST `/api/anomaly`）拉取结果。
    AnomalyReportFetched {
        rows: Vec<AnomalyRow>,
    },
    AnomalyReportFailed(String),
    /// 来自 bridge SSE 的并行冲突事件。
    TeamConflictDetected(TeamConflictRow),
    /// 来自 bridge SSE 的工作区影响事件。
    TeamWorkspaceImpact(TeamImpactRow),
    TopologyFetched {
        nodes: Vec<crate::tui::topology::TopologyNode>,
    },
    TopologyFailed(String),
    RoadmapFetched {
        projection: String,
        bottlenecks: String,
    },
    RoadmapFailed(String),
    BridgeCmd {
        entries: Vec<super::LogEntry>,
    },
    SessionUpdated {
        session_id: String,
        errors: Vec<super::LogEntry>,
    },
    TodoUpdated,
    DevResult {
        goal: String,
        report: String,
        success: bool,
    },
    /// 开发 Agent 等待用户审批的工具调用（T2.1 MVP）。
    DevAsk {
        tool_id: String,
    },
    SkillsAvailable {
        skills: Vec<RemoteSkillEntry>,
    },
    SkillsInstalled {
        skills: Vec<RemoteSkillEntry>,
    },
    SkillOpResult {
        success: bool,
        message: String,
    },
    WorkspacesListed {
        workspaces: Vec<WorkspaceEntry>,
    },
    WorkspaceSwitched {
        id: String,
    },
    WorkspaceOpResult {
        success: bool,
        message: String,
    },
    /// 删除工作区的结果。
    WorkspaceDeleted {
        id: String,
    },
    /// 来自桥接的通用操作状态更新（例如 anomaly_detector、chaos_engine）。
    OpUpdate {
        op_id: String,
        status: String,
        result: String,
    },
    /// bridge `/health/deep` 拉取结果。
    HealthDeepFetched {
        /// 整体 ok 标志（与 HTTP 200/207 一致）
        all_ok: bool,
        /// 组件级状态 map
        components: serde_json::Map<String, serde_json::Value>,
        /// 原始 JSON（便于渲染全部字段）
        raw: serde_json::Value,
        /// 认知阶段成本快照（可选，接口不存在时为空）
        stage_metrics: Vec<CognitiveStageMetricRow>,
        /// 共享 HTTP 客户端运行时统计（可选，接口不存在时为 None）
        http_client_stats: Option<HttpClientStatsRow>,
    },
    HealthDeepFailed(String),
}

// ── 后台生成器 ─────────────────────────────────

/// Spawn list sops.
pub fn spawn_list_sops(
    client: Option<crate::bridge::BridgeClient>,
    bridge_address: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let result = async {
            let mut client = match client {
                Some(c) => c,
                None => BridgeClient::connect(&bridge_address)
                    .await
                    .map_err(|e| format!("connect: {e}"))?,
            };
            let sops = client.list_sops().await.map_err(|e| format!("list: {e}"))?;
            let count = sops.len();
            Ok((count, sops))
        }
        .await;
        let _ = tx.send(match result {
            Ok((count, sops)) => BgOp::SopsListed { count, sops },
            Err(e) => BgOp::SopsFailed(e),
        });
    });
    rx
}

/// 启动在桥接上执行 SOP 的后台任务。
pub fn spawn_execute_sop(
    client: Option<crate::bridge::BridgeClient>,
    bridge_address: String,
    sop_id: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let result = async {
            let mut client = match client {
                Some(c) => c,
                None => BridgeClient::connect(&bridge_address)
                    .await
                    .map_err(|e| format!("connect: {e}"))?,
            };
            client.execute_sop(&sop_id).await.map_err(|e| format!("execute: {e}"))
        }
        .await;
        let _ = tx.send(match result {
            Ok(result) => BgOp::SopExecuted { sop_id, result },
            Err(e) => BgOp::SopExecuteFailed { sop_id, error: e },
        });
    });
    rx
}

/// 启动获取路线图数据（预测 + 瓶颈）的后台任务。
pub fn spawn_fetch_roadmap(
    client: Option<crate::bridge::BridgeClient>,
    bridge_address: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let result = async {
            let mut client = match client {
                Some(c) => c,
                None => BridgeClient::connect(&bridge_address)
                    .await
                    .map_err(|e| format!("connect: {e}"))?,
            };
            let projection = client
                .execute_tool("strategic:project_costs", "")
                .await
                .map_err(|e| format!("projection: {e}"))?;
            let bottlenecks = client
                .execute_tool("strategic:bottlenecks", "")
                .await
                .map_err(|e| format!("bottleneck: {e}"))?;
            Ok((projection.result_json, bottlenecks.result_json))
        }
        .await;
        let _ = tx.send(match result {
            Ok((projection, bottlenecks)) => BgOp::RoadmapFetched {
                projection,
                bottlenecks,
            },
            Err(e) => BgOp::RoadmapFailed(e),
        });
    });
    rx
}

/// Spawn session add message.
pub fn spawn_session_add_message(
    data_dir: PathBuf,
    session_id: String,
    role: String,
    content: String,
    bridge_address: Option<String>,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let session_db = data_dir.join("sessions.json");
        if let Err(e) = crate::tools::session_add_message(&session_db, &session_id, &role, &content)
        {
            let _ = tx.send(BgOp::BridgeCmd {
                entries: vec![super::LogEntry::Error(format!(
                    "Failed to add message: {e}"
                ))],
            });
            return;
        }

        // 若桥接可用，发送消息以触发 AI 响应。
        // 桥接错误仅记录日志，不会阻止 SessionUpdated — 会话
        // 必须始终重新加载，使 UI 不会卡在"思考"状态。
        let mut bridge_errors: Vec<super::LogEntry> = Vec::new();
        if let Some(ref addr) = bridge_address {
            let bridge_op = async {
                let mut client = BridgeClient::connect(addr).await.map_err(|e| format!("{e}"))?;
                client
                    .add_message(&session_id, &role, &content, &session_db.to_string_lossy())
                    .await
                    .map_err(|e| format!("{e}"))
            };
            match tokio::time::timeout(std::time::Duration::from_secs(120), bridge_op).await {
                Ok(Ok(resp)) => {
                    if !resp.success {
                        let err_msg = if resp.error.is_empty() {
                            "LLM returned empty response".into()
                        } else {
                            resp.error
                        };
                        bridge_errors.push(super::LogEntry::Error(format!(
                            "Bridge LLM error: {err_msg}",
                        )));
                    }
                },
                Ok(Err(e)) => {
                    bridge_errors.push(super::LogEntry::Error(format!(
                        "Bridge add_message failed: {e}",
                    )));
                },
                Err(_) => {
                    bridge_errors.push(super::LogEntry::Warn(
                        "LLM response timed out (120s), check bridge logs".into(),
                    ));
                },
            }
        }

        // 始终从磁盘重新加载会话详情，使"思考"指示停止
        // 且用户消息反映在持久化状态中。
        let _ = tx.send(BgOp::SessionUpdated {
            session_id,
            errors: bridge_errors,
        });
    });
    rx
}

/// T2.1 MVP：开发 Agent 运行句柄。
///
/// - `result`：任务最终结果（`DevResult`）接收端。
/// - `asks`：任务等待用户审批时下发的 `DevAsk` 消息队列。
/// - `answer`：审批应答通道（TUI → 任务）。
pub struct DevRunHandle {
    pub result: tokio::sync::oneshot::Receiver<BgOp>,
    pub asks: tokio::sync::mpsc::UnboundedReceiver<BgOp>,
    pub answer: tokio::sync::mpsc::UnboundedSender<bool>,
    /// 中断标志（T2.1 MVP）：TUI 置位后，开发循环在步骤边界返回 `Cancelled`。
    pub interrupt: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// T2.1 MVP：开发 Agent 审批 approver。
///
/// 判定走**统一权限体系**（T2.2）：先按 `CliPermission` 规则（glob / 危险默认 ask）
/// 判定 —— 命中 allow/deny 直接放行/拒绝并写审计；只有需要人工确认（Ask）时才
/// 向 TUI 下发 `DevAsk` 弹窗，等待用户应答。
///
/// 应答通道关闭（用户已离开）视为拒绝（fail-safe）。
struct DevAskApprover {
    ask: tokio::sync::mpsc::UnboundedSender<BgOp>,
    answer: tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<bool>>,
    perms: crate::permission::CliPermission,
}

#[async_trait::async_trait]
impl crate::tools::developer::DevApprover for DevAskApprover {
    async fn approve(&self, tool_id: &str, action: &serde_json::Value) -> Result<bool, String> {
        use crate::permission::Decision;

        // M2.2 命令内容护栏：灾难性 shell 命令直接拒绝（不进入审批弹窗）。
        if crate::tools::permissions::is_shell_tool_name(tool_id) {
            let command = action
                .get("params")
                .and_then(|p| p.get("command"))
                .or_else(|| action.get("command"))
                .and_then(|c| c.as_str());
            if let Some(command) = command {
                if let Some(hit) =
                    crate::tools::permissions::detect_dangerous_shell_command(command)
                {
                    let decision = crate::permission::PermissionDecision {
                        decision: Decision::Deny,
                        source: crate::permission::DecisionSource::Rule(format!(
                            "guardrail:{}",
                            hit.pattern
                        )),
                    };
                    self.perms.record_decision(tool_id, &decision, "guardrail-denied");
                    return Ok(false);
                }
            }
        }

        let decision = self.perms.evaluate(tool_id);
        match decision.decision {
            Decision::Allow => {
                self.perms.record_decision(tool_id, &decision, "allowed");
                return Ok(true);
            },
            Decision::Deny => {
                self.perms.record_decision(tool_id, &decision, "denied");
                return Ok(false);
            },
            Decision::Ask => {},
        }

        let _ = self.ask.send(crate::tui::background::BgOp::DevAsk {
            tool_id: tool_id.to_string(),
        });
        let mut answer = self.answer.lock().await;
        let answered =
            answer.recv().await.ok_or_else(|| "dev approval channel closed".to_string())?;
        self.perms.record_decision(
            tool_id,
            &decision,
            if answered {
                "asked-approved"
            } else {
                "asked-denied"
            },
        );
        Ok(answered)
    }
}

/// 派生 dev 运行的 checkpoint 目录（按目标区分）。
///
/// 同一目标的中断与恢复必须落在同一目录（resume 才能读到 checkpoint）；
/// 不同目标必须隔离 —— 否则 A 的 checkpoint 会被 B 覆盖，恢复 A 时按 B 的
/// 已完成步骤跳过，造成「跳过了没做过的步骤」。
///
/// TUI（`spawn_dev_agent`）与命令行 `dev --resume` 共用同一派生规则，
/// 保证同一目标在两种入口间中断后仍能互相恢复。
pub fn dev_checkpoint_dir(goal: &str) -> std::path::PathBuf {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut hasher = DefaultHasher::new();
    goal.hash(&mut hasher);
    let digest = hasher.finish();
    let slug: String = goal
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    let slug = if slug.is_empty() {
        "goal".to_string()
    } else {
        slug
    };
    std::env::temp_dir().join("sisyphus_dev_agent").join(format!("{slug}-{digest:016x}"))
}

/// 统一权限加载（纯函数，可测）：加载规则、挂同目录审计路径；
/// 加载失败（规则文件 JSON 损坏 / 未知 permission 取值 / 读失败）时回退为空规则
/// （与此前 `unwrap_or_default()` 静默回退语义一致），但返回含路径与原始错误的
/// 告警文案。无文件时 `load_with_data_dir` 本就返回 Ok 空规则，不产生告警。
///
/// 三处生产点共用本函数（`main.rs` 非 TUI 路径、`tui/mod.rs` TUI 主路径、
/// 开发代理后台 `dev_permissions`），仅呈现通道不同。告警文案同时给出数据目录与
/// 当前工作目录两个候选规则文件路径（`{err:#}` 的 anyhow 上下文链不携带具体文件
/// 名，即便其包含路径也与两处候选一并给出，不丢信息）。
pub fn load_permissions_with_warning(
    data_dir: &std::path::Path,
) -> (crate::permission::CliPermission, Option<String>) {
    let data_file = data_dir.join(".sisyphus-permissions.json");
    let cwd_file = std::path::PathBuf::from(".").join(".sisyphus-permissions.json");
    match crate::permission::CliPermission::load_with_data_dir(data_dir) {
        Ok(perms) => (
            perms.with_audit_path(data_dir.join("audit").join("permissions.jsonl")),
            None,
        ),
        Err(err) => (
            crate::permission::CliPermission::default()
                .with_audit_path(data_dir.join("audit").join("permissions.jsonl")),
            Some(format!(
                "权限规则加载失败，已回退为空规则（deny 等规则不生效）：{err:#}；候选规则文件：{}、{}",
                data_file.display(),
                cwd_file.display()
            )),
        ),
    }
}

/// 开发代理权限构造（与主路径同口径）：优先数据目录规则文件并挂同目录审计路径。
///
/// 本函数在后台线程构造（`spawn_dev_agent`），其 `ask_tx` 通道仅有弹窗提醒
/// （`DevAsk`）与结果回传（`DevResult`）两类消息，无日志通道（`BgOp::BridgeCmd`
/// 属于其他 `spawn_*` 独立 oneshot，不经 `DevRunHandle`）。向两类既有消息硬塞告警
/// 会污染弹窗触发或报告内容，故后台线程降级为 `eprintln!(warning:)`：同为
/// bin 进程的 stderr，消息仍可见，只是 TUI 绘制期可能被 ratatui 覆盖（stderr 与
/// stdout 共用同一终端时）。
fn dev_permissions(data_dir: &std::path::Path) -> crate::permission::CliPermission {
    let (perms, warning) = load_permissions_with_warning(data_dir);
    if let Some(warning) = warning {
        eprintln!("warning: {warning}");
    }
    perms
}

/// 启动运行开发代理并返回格式化报告的后台任务。
///
/// T2.1 MVP：同时接线 checkpoint（支持 resume）、中断标志与审批闸（`DevApprover`）。
pub fn spawn_dev_agent(
    config: sisyphus_types::Config,
    goal: String,
    context: String,
    parallel: bool,
    resume: bool,
    verify_cmd: Option<String>,
    verify_fix_attempts: Option<usize>,
    data_dir: PathBuf,
) -> DevRunHandle {
    let (tx, result) = tokio::sync::oneshot::channel();
    let (ask_tx, asks) = tokio::sync::mpsc::unbounded_channel::<BgOp>();
    let (answer_tx, answer_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
    let interrupt = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let interrupt_task = interrupt.clone();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let config = std::sync::Arc::new(std::sync::RwLock::new(config));
        // TUI `/dev`：优先使用 UI 传入值；未提供时回退配置（含 env 覆盖）默认值。
        let cfg_verify_cmd = config
            .read()
            .ok()
            .map(|c| c.dev.verify_cmd.trim().to_string())
            .filter(|s| !s.is_empty());
        let cfg_verify_fix_attempts =
            config.read().ok().map(|c| c.dev.verify_fix_attempts).filter(|&n| n > 0);
        let llm: std::sync::Arc<dyn crate::tools::metis::LlmClient> =
            std::sync::Arc::new(crate::tools::llm::DynamicLlmClient::new(config.clone()));
        let verify_cmd = verify_cmd
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or(cfg_verify_cmd)
            .or_else(|| {
                std::env::var("SISYPHUS_DEV_VERIFY_CMD")
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            });
        let verify_fix_attempts = verify_fix_attempts
            .filter(|&n| n > 0)
            .or(cfg_verify_fix_attempts)
            .or_else(|| {
                std::env::var("SISYPHUS_DEV_VERIFY_FIX_ATTEMPTS")
                    .ok()
                    .and_then(|s| s.trim().parse::<usize>().ok())
                    .filter(|&n| n > 0)
            })
            .or(if verify_cmd.is_some() { Some(2) } else { None });
        let mut developer = crate::tools::developer::Developer::new(llm)
            .with_checkpoint(dev_checkpoint_dir(&goal))
            .with_interrupt(interrupt_task)
            .with_approval_handler(std::sync::Arc::new(DevAskApprover {
                ask: ask_tx,
                answer: tokio::sync::Mutex::new(answer_rx),
                // 统一权限体系：dev 的工具调用同样受 glob 规则 / 危险默认 / 审计约束
                perms: dev_permissions(&data_dir),
            }));
        if let Some(cmd) = verify_cmd {
            developer = developer.with_final_verification(cmd);
            if let Some(attempts) = verify_fix_attempts {
                developer = developer.with_final_fix_attempts(attempts);
            }
        }
        let goal_c = goal.clone();
        match developer.develop(&goal, &context, parallel, resume).await {
            Ok(report) => {
                let formatted = crate::tools::developer::format_report(&report);
                let success =
                    report.overall_status == crate::tools::developer::DevOverallStatus::Success;
                let _ = tx.send(BgOp::DevResult {
                    goal: goal_c,
                    report: formatted,
                    success,
                });
            },
            Err(e) => {
                let _ = tx.send(BgOp::DevResult {
                    goal: goal_c,
                    report: format!("Development agent failed:\n{e}"),
                    success: false,
                });
            },
        }
    });
    DevRunHandle {
        result,
        asks,
        answer: answer_tx,
        interrupt,
    }
}

/// Spawn approve proposal.
pub fn spawn_approve_proposal(
    client: Option<crate::bridge::BridgeClient>,
    bridge_address: String,
    proposal_id: String,
    reviewer: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let result = async {
            let mut client = match client {
                Some(c) => c,
                None => BridgeClient::connect(&bridge_address)
                    .await
                    .map_err(|e| format!("connect: {e}"))?,
            };
            let args = serde_json::json!({
                "proposal_id": proposal_id,
                "reviewer": reviewer,
            });
            client
                .execute_tool("strategic:approve_proposal", &args.to_string())
                .await
                .map_err(|e| format!("approve: {e}"))
        }
        .await;
        let _ = tx.send(match result {
            Ok(_) => BgOp::BridgeCmd {
                entries: vec![super::LogEntry::Success("Proposal approved".to_string())],
            },
            Err(e) => BgOp::BridgeCmd {
                entries: vec![super::LogEntry::Error(format!("Approve failed: {e}"))],
            },
        });
    });
    rx
}

/// Spawn fetch sop trace.
pub fn spawn_fetch_sop_trace(
    bridge_address: String,
    sop_id: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/execute/goal/{}/trace", bridge_address, sop_id);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let data: serde_json::Value =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;
            let events: Vec<SopTraceEvent> = serde_json::from_value(data["events"].clone())
                .map_err(|e| format!("Trace event parse failed: {e}"))?;
            Ok(events)
        }
        .await;
        let _ = tx.send(match result {
            Ok(trace) => BgOp::SopTraceFetched { sop_id, trace },
            Err(e) => BgOp::SopTraceFailed(e),
        });
    });
    rx
}

/// Spawn fetch cognitive trace.
pub fn spawn_fetch_cognitive_trace(bridge_address: String) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/cognitive/trace?limit=100", bridge_address);
        let stage_url = format!("{}/api/cognitive/stage-metrics", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let data: serde_json::Value =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;
            let rows: Vec<CognitiveTraceRow> = serde_json::from_value(data["entries"].clone())
                .map_err(|e| format!("Cognitive trace parse failed: {e}"))?;
            let stage_metrics = async {
                let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&stage_url))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let data: serde_json::Value = resp.json().await.ok()?;
                parse_cognitive_stage_metrics_response(&data)
            }
            .await
            .unwrap_or_default();
            Ok((rows, stage_metrics))
        }
        .await;
        let _ = tx.send(match result {
            Ok((rows, stage_metrics)) => BgOp::CognitiveTraceFetched {
                rows,
                stage_metrics,
            },
            Err(e) => BgOp::CognitiveTraceFailed(e),
        });
    });
    rx
}

/// Spawn fetch cognitive trace history.
pub fn spawn_fetch_cognitive_trace_history(
    bridge_address: String,
    sop_id: Option<String>,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let mut url = format!("{}/api/cognitive/trace/history?limit=100", bridge_address);
        if let Some(sop) = sop_id {
            // sop_id 仅含 ASCII 标识符（如 "sop-main"），直接拼接即可。
            url.push_str(&format!("&sop_id={sop}"));
        }
        let stage_url = format!("{}/api/cognitive/stage-metrics", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let data: serde_json::Value =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;
            let rows: Vec<CognitiveTraceRow> = serde_json::from_value(data["entries"].clone())
                .map_err(|e| format!("Cognitive trace parse failed: {e}"))?;
            let stage_metrics = async {
                let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&stage_url))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let data: serde_json::Value = resp.json().await.ok()?;
                parse_cognitive_stage_metrics_response(&data)
            }
            .await
            .unwrap_or_default();
            Ok((rows, stage_metrics))
        }
        .await;
        let _ = tx.send(match result {
            Ok((rows, stage_metrics)) => BgOp::CognitiveTraceHistoryFetched {
                rows,
                stage_metrics,
            },
            Err(e) => BgOp::CognitiveTraceFailed(e),
        });
    });
    rx
}

/// Spawn fetch cognitive summary.
pub fn spawn_fetch_cognitive_summary(
    bridge_address: String,
    sop_id: Option<String>,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let mut url = format!("{}/api/cognitive/summary?limit=1000", bridge_address);
        if let Some(sop) = sop_id {
            // sop_id 仅含 ASCII 标识符（如 "sop-main"），直接拼接即可。
            url.push_str(&format!("&sop_id={sop}"));
        }
        let stage_url = format!("{}/api/cognitive/stage-metrics", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let summary: CognitiveSummaryRow =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;

            let stage_metrics = async {
                let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&stage_url))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let data: serde_json::Value = resp.json().await.ok()?;
                parse_cognitive_stage_metrics_response(&data)
            }
            .await
            .unwrap_or_default();
            Ok((summary, stage_metrics))
        }
        .await;
        let _ = tx.send(match result {
            Ok((summary, stage_metrics)) => BgOp::CognitiveSummaryFetched {
                summary,
                stage_metrics,
            },
            Err(e) => BgOp::CognitiveSummaryFailed(e),
        });
    });
    rx
}

/// 拉取仪表盘异常明细（REST `/api/anomaly`）。
///
/// 不带 `sop_id` 时返回全部作用域内的异常；服务端对空日志返回空数组。
pub fn spawn_fetch_anomaly_report(bridge_address: String) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/anomaly", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let rows: Vec<AnomalyRow> =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;
            Ok(rows)
        }
        .await;
        let _ = tx.send(match result {
            Ok(rows) => BgOp::AnomalyReportFetched { rows },
            Err(e) => BgOp::AnomalyReportFailed(e),
        });
    });
    rx
}

fn string_array(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|items| {
            items.iter().filter_map(|item| item.as_str().map(ToString::to_string)).collect()
        })
        .unwrap_or_default()
}

/// 解析 `/api/events` 的单个 SSE `data:` JSON。
///
/// 只识别团队冲突/工作区影响事件；其他事件与格式错误返回 `None`（由调用方忽略）。
/// 纯函数，便于单测覆盖事件字段映射而不依赖真实 SSE 连接。
pub fn parse_team_sse_data(data: &str) -> Option<BgOp> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    let event_type = value.get("event_type").and_then(|v| v.as_str())?;
    let payload = value.get("payload")?;
    let goal_id = payload.get("goal_id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
    match event_type {
        "team_conflict_detected" => {
            let kind = payload.get("kind")?.as_str()?.to_string();
            let key = payload.get("key")?.as_str()?.to_string();
            let task_ids = string_array(payload.get("task_ids"));
            Some(BgOp::TeamConflictDetected(TeamConflictRow {
                goal_id,
                kind,
                key,
                task_ids,
            }))
        },
        "team_workspace_impact" => {
            let batch_index = payload
                .get("batch_index")
                .and_then(|v| v.as_u64())
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(0);
            let changed_paths = string_array(payload.get("changed_paths"));
            let affected_task_ids = string_array(payload.get("affected_task_ids"));
            Some(BgOp::TeamWorkspaceImpact(TeamImpactRow {
                goal_id,
                batch_index,
                changed_paths,
                affected_task_ids,
            }))
        },
        _ => None,
    }
}

/// 订阅 bridge SSE 团队事件流，驱动仪表盘团队冲突/影响面板。
///
/// 断线或 bridge 不可达时后台任务静默结束（TUI 其他功能不依赖它）；
/// `App::process_events` 从返回的 channel 轮询事件。
pub fn spawn_team_event_stream(rest_base: String) -> tokio::sync::mpsc::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::mpsc::channel(100);
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        use futures::StreamExt;
        let base = rest_base.trim_end_matches('/');
        let url = format!("{base}/api/events?heartbeat=0");
        let resp =
            match crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url)).send().await {
                Ok(resp) if resp.status().is_success() => resp,
                _ => return,
            };
        let mut stream = resp.bytes_stream();
        let mut buffer = String::new();
        while let Some(chunk) = stream.next().await {
            let Ok(bytes) = chunk else { break };
            buffer.push_str(&String::from_utf8_lossy(&bytes));
            if buffer.contains('\r') {
                buffer = buffer.replace("\r\n", "\n");
            }
            while let Some(idx) = buffer.find("\n\n") {
                let block: String = buffer.drain(..idx + 2).collect();
                for line in block.lines() {
                    let Some(data) = line.strip_prefix("data:") else {
                        continue;
                    };
                    let Some(op) = parse_team_sse_data(data.trim()) else {
                        continue;
                    };
                    if tx.send(op).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    rx
}

/// Spawn fetch available skills.
pub fn spawn_fetch_available_skills(
    bridge_address: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    spawn_fetch_skills(bridge_address, "available", |skills| {
        BgOp::SkillsAvailable { skills }
    })
}

/// Spawn fetch installed skills.
pub fn spawn_fetch_installed_skills(
    bridge_address: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    spawn_fetch_skills(bridge_address, "installed", |skills| {
        BgOp::SkillsInstalled { skills }
    })
}

fn spawn_fetch_skills(
    bridge_address: String,
    segment: &'static str,
    on_success: impl FnOnce(Vec<RemoteSkillEntry>) -> BgOp + Send + 'static,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/skills/{segment}", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let skills: Vec<RemoteSkillEntry> =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;
            Ok(skills)
        }
        .await;
        let _ = tx.send(match result {
            Ok(skills) => on_success(skills),
            Err(e) => BgOp::BridgeCmd {
                entries: vec![super::LogEntry::Error(e)],
            },
        });
    });
    rx
}

/// Spawn install skill.
pub fn spawn_install_skill(
    bridge_address: String,
    skill_id: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/skills/install", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().post(&url))
                .json(&serde_json::json!({ "skill_id": skill_id }))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            Ok(())
        }
        .await;
        let _ = tx.send(match result {
            Ok(_) => BgOp::SkillOpResult {
                success: true,
                message: "Skill installed successfully".into(),
            },
            Err(e) => BgOp::SkillOpResult {
                success: false,
                message: e,
            },
        });
    });
    rx
}

/// Spawn uninstall skill.
pub fn spawn_uninstall_skill(
    bridge_address: String,
    skill_id: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/skills/remote/{}", bridge_address, skill_id);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().delete(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            Ok(())
        }
        .await;
        let _ = tx.send(match result {
            Ok(_) => BgOp::SkillOpResult {
                success: true,
                message: "Skill uninstalled successfully".into(),
            },
            Err(e) => BgOp::SkillOpResult {
                success: false,
                message: e,
            },
        });
    });
    rx
}

/// Spawn list workspaces.
pub fn spawn_list_workspaces(bridge_address: String) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/workspaces", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let workspaces: Vec<WorkspaceEntry> =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;
            Ok(workspaces)
        }
        .await;
        let _ = tx.send(match result {
            Ok(workspaces) => BgOp::WorkspacesListed { workspaces },
            Err(e) => BgOp::WorkspaceOpResult {
                success: false,
                message: e,
            },
        });
    });
    rx
}

/// Spawn switch workspace.
pub fn spawn_switch_workspace(
    bridge_address: String,
    workspace_id: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/workspaces/switch", bridge_address);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().post(&url))
                .json(&serde_json::json!({ "id": workspace_id }))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            Ok(())
        }
        .await;
        let _ = tx.send(match result {
            Ok(_) => BgOp::WorkspaceSwitched { id: workspace_id },
            Err(e) => BgOp::WorkspaceOpResult {
                success: false,
                message: e,
            },
        });
    });
    rx
}

/// Spawn delete workspace.
pub fn spawn_delete_workspace(
    bridge_address: String,
    workspace_id: String,
) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/workspaces/{}", bridge_address, workspace_id);
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().delete(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            Ok(())
        }
        .await;
        let _ = tx.send(match result {
            Ok(_) => BgOp::WorkspaceDeleted { id: workspace_id },
            Err(e) => BgOp::WorkspaceOpResult {
                success: false,
                message: e,
            },
        });
    });
    rx
}

/// Spawn fetch bridge `/health/deep`.
/// 解析 `all_ok` 与 `components` 两层结构，便于 TUI `:health` 面板渲染。
pub fn spawn_fetch_health_deep(bridge_address: String) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/health/deep", bridge_address);
        let stage_url = format!("{}/api/cognitive/stage-metrics", bridge_address);
        let result = async {
            let client = reqwest::Client::new();
            let resp = crate::bridge::with_bearer_auth(client.get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            // `/health/deep` 在组件降级时返回 207 Multi-Status；视作可解析的成功。
            let status = resp.status();
            if !(status.is_success() || status.as_u16() == 207) {
                return Err(format!("bridge returned {}", status));
            }
            let raw: serde_json::Value =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;
            let (all_ok, components, raw) =
                parse_health_deep_response(&raw).ok_or_else(|| "missing fields".to_string())?;

            // Best-effort: stage metrics may be unavailable on older bridge.
            let stage_metrics = async {
                let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&stage_url))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let data: serde_json::Value = resp.json().await.ok()?;
                parse_cognitive_stage_metrics_response(&data)
            }
            .await
            .unwrap_or_default();

            // Best-effort: shared HTTP client stats (new endpoint; old bridge may not have it).
            let http_client_stats = async {
                let stats_url = format!("{}/api/http-client/stats", bridge_address);
                let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&stats_url))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                resp.json::<HttpClientStatsRow>().await.ok()
            }
            .await;

            Ok((all_ok, components, raw, stage_metrics, http_client_stats))
        }
        .await;
        let _ = tx.send(match result {
            Ok((all_ok, components, raw, stage_metrics, http_client_stats)) => {
                BgOp::HealthDeepFetched {
                    all_ok,
                    components,
                    raw,
                    stage_metrics,
                    http_client_stats,
                }
            },
            Err(e) => BgOp::HealthDeepFailed(e),
        });
    });
    rx
}

/// 解析 `/api/cognitive/stage-metrics` JSON 响应。
pub fn parse_cognitive_stage_metrics_response(
    raw: &serde_json::Value,
) -> Option<Vec<CognitiveStageMetricRow>> {
    serde_json::from_value::<Vec<CognitiveStageMetricRow>>(raw.get("stages")?.clone()).ok()
}

/// 解析 `/health/deep` JSON 响应到 `(all_ok, components, raw)`。
/// 该函数是纯函数，便于单元测试覆盖边界条件。
pub fn parse_health_deep_response(
    raw: &serde_json::Value,
) -> Option<(
    bool,
    serde_json::Map<String, serde_json::Value>,
    serde_json::Value,
)> {
    let components = raw.get("components").and_then(|v| v.as_object())?.clone();

    // The bridge reports the verdict as a top-level `status` of "ok" /
    // "degraded"; it has no `all_ok` member. Prefer that, and otherwise
    // derive it from the component statuses using the same rule the bridge
    // applies -- "absent" is not a degradation (a CLI-mode bridge has no
    // shared HTTP client by design).
    let all_ok = match raw.get("status").and_then(|v| v.as_str()) {
        Some("ok") => true,
        Some("degraded") => false,
        _ => components.values().all(|c| {
            matches!(
                c.get("status").and_then(|v| v.as_str()),
                Some("ok") | Some("absent")
            )
        }),
    };

    Some((all_ok, components, raw.clone()))
}

#[cfg(test)]
mod health_deep_contract_tests {
    use super::parse_health_deep_response;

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

    /// 与 bridge 侧读同一份固定件：handler 改了 `/health/deep` 的形状而这里
    /// 没跟上时，这条会先红。
    #[test]
    fn parses_the_shared_ok_fixture() {
        let raw = load("health_deep_ok.json");
        let (all_ok, components, _) =
            parse_health_deep_response(&raw).expect("ok fixture must parse");
        assert!(all_ok, "an `ok` payload must not be reported as degraded");
        for name in ["session_db", "shared_http", "kernel", "token_budget"] {
            assert!(
                components.contains_key(name),
                "component `{name}` disappeared from the parsed payload; the bridge \
                 contract changed"
            );
        }
    }

    #[test]
    fn parses_the_shared_degraded_fixture() {
        let raw = load("health_deep_degraded.json");
        let (all_ok, _, _) = parse_health_deep_response(&raw).expect("degraded fixture must parse");
        assert!(
            !all_ok,
            "a `degraded` payload must not be reported as healthy"
        );
    }
}

#[cfg(test)]
mod health_deep_parse_tests {
    use super::parse_health_deep_response;

    /// Captured verbatim from `GET /health/deep` on a running bridge.
    fn live_ok_payload() -> serde_json::Value {
        serde_json::json!({
            "components": {
                "kernel": {"status": "ok"},
                "session_db": {"path": "data/sessions.json", "status": "ok"},
                "shared_http": {"status": "ok"},
                "token_budget": {"cap": null, "exhausted": false, "status": "ok", "usage": 0},
            },
            "status": "ok",
            "version": "0.1.0"
        })
    }

    /// 回归：解析器曾读顶层 `all_ok` 布尔字段，而 bridge 从不返回该字段，
    /// 于是 `:health` 面板永远显示 "DEGRADED (missing fields)" —— 尽管
    /// 请求本身成功。夹具当时凭空捏造了 `all_ok`，把 bug 藏住了。
    #[test]
    fn parses_the_actual_live_response() {
        let (all_ok, components, _back) =
            parse_health_deep_response(&live_ok_payload()).expect("live payload must parse");
        assert!(all_ok, "a healthy bridge must not render as degraded");
        assert_eq!(components.len(), 4);
        assert_eq!(components["kernel"]["status"], "ok");
        assert_eq!(components["token_budget"]["status"], "ok");
    }

    #[test]
    fn absent_component_is_not_a_degradation() {
        let raw = serde_json::json!({
            "components": {
                "shared_http": {"status": "absent"},
                "session_db": {"status": "ok"},
            },
            "status": "ok"
        });
        let (all_ok, _, _) = parse_health_deep_response(&raw).expect("parse");
        assert!(all_ok);
    }

    #[test]
    fn degraded_status_is_reported() {
        let raw = serde_json::json!({
            "components": {"session_db": {"status": "degraded"}},
            "status": "degraded"
        });
        let (all_ok, components, _) = parse_health_deep_response(&raw).expect("parse");
        assert!(!all_ok);
        assert_eq!(components["session_db"]["status"], "degraded");
    }

    /// No top-level `status`: fall back to deriving from components.
    #[test]
    fn derives_verdict_when_status_absent() {
        let ok = serde_json::json!({
            "components": {"a": {"status": "ok"}, "b": {"status": "absent"}}
        });
        assert!(parse_health_deep_response(&ok).expect("parse").0);

        let bad = serde_json::json!({
            "components": {"a": {"status": "degraded"}}
        });
        assert!(!parse_health_deep_response(&bad).expect("parse").0);
    }

    #[test]
    fn missing_components_returns_none() {
        let raw = serde_json::json!({"status": "ok"});
        assert!(parse_health_deep_response(&raw).is_none());
    }
}

#[cfg(test)]
mod dev_checkpoint_tests {
    use super::dev_checkpoint_dir;

    #[test]
    fn same_goal_maps_to_same_dir() {
        assert_eq!(
            dev_checkpoint_dir("修复登录"),
            dev_checkpoint_dir("修复登录")
        );
    }

    #[test]
    fn different_goals_map_to_different_dirs() {
        assert_ne!(dev_checkpoint_dir("目标 A"), dev_checkpoint_dir("目标 B"));
    }

    #[test]
    fn goal_with_path_separators_is_sanitized() {
        let dir = dev_checkpoint_dir("../../etc/passwd");
        let name = dir.file_name().expect("文件名").to_string_lossy().to_string();
        assert!(!name.contains('/'), "目录名不应含路径分隔符: {name}");
        assert!(!name.contains(".."), "目录名不应含 ..: {name}");
    }
}

#[cfg(test)]
mod dev_approver_tests {
    use super::*;
    use crate::permission::CliPermission;
    // `approve` 是 trait 方法：需要把 trait 引入作用域
    use crate::tools::developer::DevApprover;
    use serde_json::json;
    use std::path::{Path, PathBuf};

    /// 每个用例独占目录（并行执行时共用目录会互相覆盖规则文件）。
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sisyphus-dev-approver-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn perms(dir: &Path, rules: &str, audit: &Path) -> CliPermission {
        let rules_path = dir.join("rules.json");
        std::fs::write(&rules_path, rules).expect("写规则");
        CliPermission::load(Some(rules_path))
            .expect("加载规则")
            .with_audit_path(audit.to_path_buf())
    }

    #[test]
    fn dev_permissions_reads_rules_from_data_dir() {
        let dir = temp_dir("dev-perms-datadir");
        std::fs::write(
            dir.join(".sisyphus-permissions.json"),
            r#"[{"pattern":"builtin:bash_exec","permission":"deny"}]"#,
        )
        .expect("写入数据目录规则文件");
        let perms = dev_permissions(&dir);
        assert_eq!(perms.rule_count(), 1, "应读到数据目录中的一条规则");
        assert_eq!(
            perms.check("builtin:bash_exec"),
            Some(false),
            "deny 规则应拒绝该工具"
        );
        assert_eq!(
            perms.audit_path(),
            dir.join("audit").join("permissions.jsonl"),
            "审计路径应与主路径同口径挂到数据目录下"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dev_permissions_without_file_is_empty_rules() {
        let dir = temp_dir("dev-perms-empty");
        let perms = dev_permissions(&dir);
        assert_eq!(perms.rule_count(), 0, "无规则文件时应为空规则");
        assert_eq!(
            perms.audit_path(),
            dir.join("audit").join("permissions.jsonl"),
            "无规则文件时审计路径仍应挂到数据目录下"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_permissions_with_warning_corrupt_json_falls_back_with_warning() {
        let dir = temp_dir("perms-warn-corrupt");
        let rules_file = dir.join(".sisyphus-permissions.json");
        std::fs::write(&rules_file, "{ this is not valid json [").expect("写入坏 JSON");
        let (perms, warning) = load_permissions_with_warning(&dir);
        assert_eq!(
            perms.rule_count(),
            0,
            "坏 JSON 时应回退为空规则（回退语义不变）"
        );
        assert_eq!(
            perms.audit_path(),
            dir.join("audit").join("permissions.jsonl"),
            "回退时审计路径仍应挂到数据目录下"
        );
        let warning = warning.expect("坏 JSON 应产生告警");
        assert!(
            warning.contains(&rules_file.display().to_string()),
            "告警文案应含规则文件路径，实际：{warning}"
        );
        assert!(
            warning.contains("Failed to parse permission config"),
            "告警文案应含原始错误关键字（anyhow 上下文），实际：{warning}"
        );
        assert!(
            warning.contains("已回退"),
            "告警文案应说明回退语义，实际：{warning}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_permissions_with_warning_valid_rules_no_warning() {
        let dir = temp_dir("perms-warn-valid");
        std::fs::write(
            dir.join(".sisyphus-permissions.json"),
            r#"[{"pattern":"builtin:bash_exec","permission":"deny"}]"#,
        )
        .expect("写入合法规则文件");
        let (perms, warning) = load_permissions_with_warning(&dir);
        assert!(warning.is_none(), "合法规则不应产生告警，实际：{warning:?}");
        assert_eq!(perms.rule_count(), 1, "应读到一条规则");
        assert_eq!(
            perms.check("builtin:bash_exec"),
            Some(false),
            "deny 规则应生效（拒绝该工具）"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_permissions_with_warning_missing_file_no_warning() {
        // 前提：两处候选（数据目录与当前工作目录）皆不存在时 load_with_data_dir
        // 返回 Ok 空规则，不得误报。若当前工作目录恰存在同名文件，本用例前提失效。
        let cwd_file = std::path::PathBuf::from(".").join(".sisyphus-permissions.json");
        if cwd_file.exists() {
            eprintln!("跳过：当前工作目录存在 .sisyphus-permissions.json，前提不成立");
            return;
        }
        let dir = temp_dir("perms-warn-missing");
        let (perms, warning) = load_permissions_with_warning(&dir);
        assert!(
            warning.is_none(),
            "无规则文件时不应产生告警，实际：{warning:?}"
        );
        assert_eq!(perms.rule_count(), 0, "无规则文件时应为空规则");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn deny_rule_blocks_without_prompting() {
        let dir = temp_dir("deny");
        let audit = dir.join("audit.jsonl");
        let (ask_tx, mut ask_rx) = tokio::sync::mpsc::unbounded_channel::<BgOp>();
        let (_answer_tx, answer_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
        let approver = DevAskApprover {
            ask: ask_tx,
            answer: tokio::sync::Mutex::new(answer_rx),
            perms: perms(
                &dir,
                r#"[{"pattern":"builtin:bash_exec","permission":"deny"}]"#,
                &audit,
            ),
        };

        let allowed =
            approver.approve("builtin:bash_exec", &json!({})).await.expect("判定不应出错");
        assert!(!allowed, "deny 规则应拒绝执行");
        assert!(
            ask_rx.try_recv().is_err(),
            "deny 不应弹出审批（无需人工确认）"
        );
        let logged = std::fs::read_to_string(&audit).unwrap_or_default();
        assert!(
            logged.contains("\"resolved\":\"denied\""),
            "应写入 denied 审计：{logged}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn ask_decision_prompts_and_records_user_answer() {
        let dir = temp_dir("ask");
        let audit = dir.join("audit.jsonl");
        let (ask_tx, mut ask_rx) = tokio::sync::mpsc::unbounded_channel::<BgOp>();
        let (answer_tx, answer_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
        let approver = DevAskApprover {
            ask: ask_tx,
            answer: tokio::sync::Mutex::new(answer_rx),
            // 危险工具默认 ask（无规则时 builtin:bash_exec 走危险默认）
            perms: perms(&dir, "[]", &audit),
        };

        let pending = tokio::spawn(async move {
            let approver = approver;
            approver.approve("builtin:bash_exec", &json!({})).await
        });

        let ask = ask_rx.recv().await.expect("应下发审批请求");
        match ask {
            BgOp::DevAsk { tool_id } => assert_eq!(tool_id, "builtin:bash_exec"),
            other => panic!("期望 DevAsk，实际 {other:?}"),
        }
        answer_tx.send(true).expect("应答");

        let allowed = pending.await.expect("审批任务应结束").expect("判定不应出错");
        assert!(allowed, "用户放行应通过");
        let logged = std::fs::read_to_string(&audit).unwrap_or_default();
        assert!(
            logged.contains("\"resolved\":\"asked-approved\""),
            "应写入 asked-approved 审计：{logged}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn allowed_tool_runs_without_prompting() {
        let dir = temp_dir("allow");
        let audit = dir.join("audit.jsonl");
        let (ask_tx, mut ask_rx) = tokio::sync::mpsc::unbounded_channel::<BgOp>();
        let (_answer_tx, answer_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
        let approver = DevAskApprover {
            ask: ask_tx,
            answer: tokio::sync::Mutex::new(answer_rx),
            perms: perms(&dir, "[]", &audit),
        };

        // 非危险工具（文件写）默认放行，不打扰用户
        let allowed =
            approver.approve("builtin:file_write", &json!({})).await.expect("判定不应出错");
        assert!(allowed, "非危险工具应直接放行");
        assert!(ask_rx.try_recv().is_err(), "放行路径不应弹窗");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `GET /api/topology` 的最小反序列化视图。
///
/// `sisyphus-cli` 不依赖 `sisyphus-bridge`（仅依赖 `sisyphus-bridge-api`），
/// 因此这里用本地 DTO 与 bridge 的 `TopologyListResponse` JSON 结构对齐，
/// 而不是引用 `sisyphus_bridge::http::types::TopologyListResponse`。
#[derive(serde::Deserialize)]
struct TopologyListDto {
    #[serde(default)]
    nodes: Vec<TopologyNodeDto>,
}

#[derive(serde::Deserialize)]
struct TopologyNodeDto {
    id: String,
    name: String,
    status: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    children: Vec<String>,
}

/// Fetch system topology from the bridge REST `GET /api/topology`.
///
/// `rest_base` 为 bridge 的 REST 基址（`App::rest_base`, 来自 `http_address`,
/// **不是** gRPC `bridge_address`）。非 2xx / 网络 / JSON 错误一律以
/// `BgOp::TopologyFailed` 回传，不静默失败。
pub fn spawn_fetch_topology(rest_base: String) -> tokio::sync::oneshot::Receiver<BgOp> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        let url = format!("{}/api/topology", rest_base.trim_end_matches('/'));
        let result = async {
            let resp = crate::bridge::with_bearer_auth(reqwest::Client::new().get(&url))
                .send()
                .await
                .map_err(|e| format!("HTTP request failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Bridge returned error status: {}", resp.status()));
            }
            let data: TopologyListDto =
                resp.json().await.map_err(|e| format!("JSON parse failed: {e}"))?;

            // Map bridge nodes to TUI nodes; default collapsed.
            let nodes = data
                .nodes
                .into_iter()
                .map(|n| crate::tui::topology::TopologyNode {
                    id: n.id,
                    name: n.name,
                    status: match n.status.as_str() {
                        "running" | "evolving" => crate::tui::topology::NodeStatus::Running,
                        "completed" => crate::tui::topology::NodeStatus::Completed,
                        "failed" => crate::tui::topology::NodeStatus::Failed,
                        _ => crate::tui::topology::NodeStatus::Pending,
                    },
                    role: n.role,
                    children: n.children,
                    is_expanded: false,
                    confidence: 0.95,
                    token_usage: 1250,
                    duration_ms: 320,
                })
                .collect();
            Ok(nodes)
        }
        .await;
        let _ = tx.send(match result {
            Ok(nodes) => BgOp::TopologyFetched { nodes },
            Err(e) => BgOp::TopologyFailed(e),
        });
    });
    rx
}

#[cfg(test)]
mod stage_metrics_parse_tests {
    use super::parse_cognitive_stage_metrics_response;

    #[test]
    fn parses_stage_metrics_snapshot() {
        let raw = serde_json::json!({
            "stages": [
                {"stage":"predict","count":2,"duration_seconds_total":1.5,"tokens_total":42},
                {"stage":"execute","count":3,"duration_seconds_total":2.0,"tokens_total":0}
            ]
        });
        let rows = parse_cognitive_stage_metrics_response(&raw).expect("parse");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].stage, "predict");
        assert_eq!(rows[0].count, 2);
        assert_eq!(rows[0].tokens_total, 42);
    }

    #[test]
    fn rejects_missing_or_invalid_shape() {
        assert!(parse_cognitive_stage_metrics_response(&serde_json::json!({})).is_none());
        assert!(
            parse_cognitive_stage_metrics_response(&serde_json::json!({"stages": "bad"})).is_none()
        );
    }
}

#[cfg(test)]
mod team_sse_parse_tests {
    use super::{parse_team_sse_data, BgOp};

    #[test]
    fn parses_team_conflict_detected_event() {
        let data = serde_json::json!({
            "type": "custom",
            "event_type": "team_conflict_detected",
            "payload": {
                "goal_id": "goal-1",
                "kind": "write_write",
                "key": "src/lib.rs",
                "task_ids": ["t1", "t2"]
            },
            "timestamp": "2026-12-24T00:00:00Z"
        })
        .to_string();
        let op = parse_team_sse_data(&data).expect("conflict event must parse");
        match op {
            BgOp::TeamConflictDetected(row) => {
                assert_eq!(row.goal_id, "goal-1");
                assert_eq!(row.kind, "write_write");
                assert_eq!(row.key, "src/lib.rs");
                assert_eq!(row.task_ids, vec!["t1".to_string(), "t2".to_string()]);
            },
            other => panic!("unexpected op: {other:?}"),
        }
    }

    #[test]
    fn parses_team_workspace_impact_event() {
        let data = serde_json::json!({
            "type": "custom",
            "event_type": "team_workspace_impact",
            "payload": {
                "goal_id": "goal-2",
                "batch_index": 3,
                "changed_paths": ["a.rs", "b.rs"],
                "affected_task_ids": ["t9"]
            },
            "timestamp": "2026-12-24T00:00:00Z"
        })
        .to_string();
        let op = parse_team_sse_data(&data).expect("impact event must parse");
        match op {
            BgOp::TeamWorkspaceImpact(row) => {
                assert_eq!(row.goal_id, "goal-2");
                assert_eq!(row.batch_index, 3);
                assert_eq!(
                    row.changed_paths,
                    vec!["a.rs".to_string(), "b.rs".to_string()]
                );
                assert_eq!(row.affected_task_ids, vec!["t9".to_string()]);
            },
            other => panic!("unexpected op: {other:?}"),
        }
    }

    #[test]
    fn ignores_non_team_and_invalid_data() {
        let heartbeat = serde_json::json!({"timestamp": "2026-12-24T00:00:00Z"}).to_string();
        assert!(parse_team_sse_data(&heartbeat).is_none());
        assert!(parse_team_sse_data("not json").is_none());
        let other = serde_json::json!({
            "type": "sop_execution_started",
            "sop_id": "s",
            "goal_id": "g",
            "timestamp": "2026-12-24T00:00:00Z"
        })
        .to_string();
        assert!(parse_team_sse_data(&other).is_none());
        // conflict 缺少必需字段时不伪造数据
        let malformed = serde_json::json!({
            "type": "custom",
            "event_type": "team_conflict_detected",
            "payload": {"goal_id": "g"},
            "timestamp": "2026-12-24T00:00:00Z"
        })
        .to_string();
        assert!(parse_team_sse_data(&malformed).is_none());
    }
}
