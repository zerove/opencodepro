//! SSE 事件类型定义。
//!
//! 从 `sse_handlers` 拆出的 `SseEvent` 枚举、其实现与执行事件名映射。
//! 处理器侧继续经 `crate::http::sse_handlers::SseEvent` 引用本类型。

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::borrow::Cow;

/// SSE 事件类型
///
/// `timestamp` 字段统一为 `jiff::Timestamp`（chrono 迁移后类型），serde 序列化为
/// RFC 3339 UTC 字符串。注意：jiff 的 Display/Serialize 会 trim 尾零，与迁移前
/// chrono 的 `AutoSi` 不同，但输出仍合法 RFC 3339 — 下游 consumer 无需适配。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SseEvent {
    /// 认知迭代开始
    CognitiveIterationStarted {
        iteration: usize,
        goal_id: String,
        timestamp: jiff::Timestamp,
    },
    /// 认知迭代完成
    CognitiveIterationCompleted {
        iteration: usize,
        goal_id: String,
        deviation: f64,
        converged: bool,
        timestamp: jiff::Timestamp,
    },
    /// 节点执行开始
    NodeExecutionStarted {
        sop_id: String,
        node_id: String,
        node_name: String,
        timestamp: jiff::Timestamp,
    },
    /// 节点执行完成
    NodeExecutionCompleted {
        sop_id: String,
        node_id: String,
        node_name: String,
        success: bool,
        output: Option<serde_json::Value>,
        timestamp: jiff::Timestamp,
    },
    /// SOP 执行开始
    SopExecutionStarted {
        sop_id: String,
        goal_id: String,
        timestamp: jiff::Timestamp,
    },
    /// SOP 执行完成
    SopExecutionCompleted {
        sop_id: String,
        goal_id: String,
        success: bool,
        timestamp: jiff::Timestamp,
    },
    /// 混沌故障注入
    ChaosFaultInjected {
        fault_type: String,
        target: String,
        timestamp: jiff::Timestamp,
    },
    /// 混沌自动修复触发
    ChaosAutoFixTriggered {
        fault_count: u64,
        timestamp: jiff::Timestamp,
    },
    /// 技能安装
    SkillInstalled {
        skill_id: String,
        version: String,
        timestamp: jiff::Timestamp,
    },
    /// 技能卸载
    SkillUninstalled {
        skill_id: String,
        timestamp: jiff::Timestamp,
    },
    /// 插件加载
    PluginLoaded {
        plugin_id: String,
        version: String,
        timestamp: jiff::Timestamp,
    },
    /// 插件卸载
    PluginUnloaded {
        plugin_id: String,
        timestamp: jiff::Timestamp,
    },
    /// 工作区切换
    WorkspaceSwitched {
        workspace_id: String,
        workspace_name: String,
        timestamp: jiff::Timestamp,
    },
    /// 会话消息新增
    SessionMessageAdded {
        session_id: String,
        role: String,
        content: String,
        timestamp: jiff::Timestamp,
    },
    /// 自定义事件
    Custom {
        event_type: String,
        payload: serde_json::Value,
        timestamp: jiff::Timestamp,
    },
}

impl SseEvent {
    /// 创建自定义事件
    pub fn custom(event_type: String, payload: serde_json::Value) -> Self {
        Self::Custom {
            event_type,
            payload,
            timestamp: jiff::Timestamp::now(),
        }
    }

    /// 获取事件类型字符串
    pub fn event_type(&self) -> Cow<'static, str> {
        match self {
            SseEvent::CognitiveIterationStarted { .. } => "cognitive_iteration_started".into(),
            SseEvent::CognitiveIterationCompleted { .. } => "cognitive_iteration_completed".into(),
            SseEvent::NodeExecutionStarted { .. } => "node_execution_started".into(),
            SseEvent::NodeExecutionCompleted { .. } => "node_execution_completed".into(),
            SseEvent::SopExecutionStarted { .. } => "sop_execution_started".into(),
            SseEvent::SopExecutionCompleted { .. } => "sop_execution_completed".into(),
            SseEvent::ChaosFaultInjected { .. } => "chaos_fault_injected".into(),
            SseEvent::ChaosAutoFixTriggered { .. } => "chaos_auto_fix_triggered".into(),
            SseEvent::SkillInstalled { .. } => "skill_installed".into(),
            SseEvent::SkillUninstalled { .. } => "skill_uninstalled".into(),
            SseEvent::PluginLoaded { .. } => "plugin_loaded".into(),
            SseEvent::PluginUnloaded { .. } => "plugin_unloaded".into(),
            SseEvent::WorkspaceSwitched { .. } => "workspace_switched".into(),
            SseEvent::SessionMessageAdded { .. } => "session_message_added".into(),
            SseEvent::Custom { event_type, .. } => Cow::Owned(event_type.clone()),
        }
    }

    /// 提取事件携带的 SOP ID（若该变体包含）
    ///
    /// 用于 `?sop_id=` 服务端过滤。只有节点/SOP 执行类事件带有此维度，
    /// 其余变体返回 `None`（**不匹配任何 sop_id 过滤条件**）。
    pub fn sop_id(&self) -> Option<&str> {
        match self {
            SseEvent::NodeExecutionStarted { sop_id, .. }
            | SseEvent::NodeExecutionCompleted { sop_id, .. }
            | SseEvent::SopExecutionStarted { sop_id, .. }
            | SseEvent::SopExecutionCompleted { sop_id, .. } => Some(sop_id),
            // Custom 变体的维度信息只能来自 payload。生产中唯一真正广播的事件
            // （`intervention`）就是 Custom，若不在此提取，`?sop_id=` 过滤会把
            // 它连同它自己所属 sop 的订阅者一起全部丢弃。
            SseEvent::Custom { payload, .. } => payload.get("sop_id").and_then(|v| v.as_str()),
            _ => None,
        }
    }

    /// 提取事件携带的会话 ID（若该变体包含）
    pub fn session_id(&self) -> Option<&str> {
        match self {
            SseEvent::SessionMessageAdded { session_id, .. } => Some(session_id),
            // 同 sop_id：Custom 事件的会话维度来自 payload
            SseEvent::Custom { payload, .. } => payload.get("session_id").and_then(|v| v.as_str()),
            _ => None,
        }
    }

    /// 提取事件携带的项目 ID（若该变体包含）
    ///
    /// `Custom` 变体从 payload 读取。用于 `?project_id=` 服务端过滤：
    /// 广播端点会把请求顶层的 `project_id` 注入 payload，订阅方据此判定归属。
    /// 不携带项目维度的事件不会投递给带项目过滤的订阅者（避免跨项目泄露）。
    pub fn project_id(&self) -> Option<&str> {
        match self {
            SseEvent::Custom { payload, .. } => payload.get("project_id").and_then(|v| v.as_str()),
            _ => None,
        }
    }

    /// 提取事件携带的目标 ID（若该变体包含）
    ///
    /// 认知迭代 / SOP 执行事件带结构化 `goal_id`；`Custom` 变体从 payload 读取
    /// （team 事件转发器会把 `goal_id` 写入 payload）。用于 `?goal_id=` 过滤，
    /// 让客户端只订阅某一次团队/目标执行的事件。
    pub fn goal_id(&self) -> Option<&str> {
        match self {
            SseEvent::CognitiveIterationStarted { goal_id, .. }
            | SseEvent::CognitiveIterationCompleted { goal_id, .. }
            | SseEvent::SopExecutionStarted { goal_id, .. }
            | SseEvent::SopExecutionCompleted { goal_id, .. } => Some(goal_id),
            SseEvent::Custom { payload, .. } => payload.get("goal_id").and_then(|v| v.as_str()),
            _ => None,
        }
    }

    /// Team 事件：任务开始（M1.3 对外一致暴露）。
    pub fn team_task_started(
        goal_id: impl Into<String>,
        task_id: impl Into<String>,
        agent_id: impl Into<String>,
        tool_id: impl Into<String>,
    ) -> Self {
        Self::custom(
            "team_task_started".into(),
            json!({
                "goal_id": goal_id.into(),
                "task_id": task_id.into(),
                "agent_id": agent_id.into(),
                "tool_id": tool_id.into(),
            }),
        )
    }

    /// Team 事件：任务完成（M1.3 对外一致暴露）。
    pub fn team_task_completed(
        goal_id: impl Into<String>,
        task_id: impl Into<String>,
        agent_id: impl Into<String>,
        success: bool,
        duration_ms: u128,
        error: Option<String>,
    ) -> Self {
        Self::custom(
            "team_task_completed".into(),
            json!({
                "goal_id": goal_id.into(),
                "task_id": task_id.into(),
                "agent_id": agent_id.into(),
                "success": success,
                "duration_ms": duration_ms,
                "error": error,
            }),
        )
    }

    /// Team 事件：并行冲突检测（M1.3 对外一致暴露）。
    pub fn team_conflict_detected(
        goal_id: impl Into<String>,
        kind: impl Into<String>,
        key: impl Into<String>,
        task_ids: Vec<String>,
    ) -> Self {
        Self::custom(
            "team_conflict_detected".into(),
            json!({
                "goal_id": goal_id.into(),
                "kind": kind.into(),
                "key": key.into(),
                "task_ids": task_ids,
            }),
        )
    }

    /// Team 事件：工作区变更影响评估（M1.3 对外一致暴露）。
    pub fn team_workspace_impact(
        goal_id: impl Into<String>,
        batch_index: usize,
        changed_paths: Vec<String>,
        affected_task_ids: Vec<String>,
    ) -> Self {
        Self::custom(
            "team_workspace_impact".into(),
            json!({
                "goal_id": goal_id.into(),
                "batch_index": batch_index,
                "changed_paths": changed_paths,
                "affected_task_ids": affected_task_ids,
            }),
        )
    }

    /// Team 事件：综合/汇总阶段（M1.3 对外一致暴露）。
    pub fn team_synthesizing(goal_id: impl Into<String>, completed: usize, failed: usize) -> Self {
        Self::custom(
            "team_synthesizing".into(),
            json!({
                "goal_id": goal_id.into(),
                "completed": completed,
                "failed": failed,
            }),
        )
    }

    /// Team 事件：执行完成（M1.3 对外一致暴露，含冲突统计与影响记录摘要）。
    pub fn team_complete(goal_id: impl Into<String>, report: serde_json::Value) -> Self {
        Self::custom(
            "team_complete".into(),
            json!({
                "goal_id": goal_id.into(),
                "report": report,
            }),
        )
    }

    /// 返回 `Custom` 事件的整个 payload（测试用）
    ///
    /// 非 `Custom` 变体返回 `Null`：治理规则禁止 panic，
    /// 测试辅助也不应例外。
    #[cfg(test)]
    pub(crate) fn payload_field_raw(&self) -> serde_json::Value {
        match self {
            SseEvent::Custom { payload, .. } => payload.clone(),
            _ => serde_json::Value::Null,
        }
    }

    /// 读取 `Custom` 事件的单个 payload 字段（测试用）
    ///
    /// `sop_id()` / `session_id()` 只暴露维度，不便于断言其他业务字段
    /// 在维度注入后仍然完好。
    #[cfg(test)]
    pub(crate) fn payload_field(&self, key: &str) -> Option<serde_json::Value> {
        match self {
            SseEvent::Custom { payload, .. } => payload.get(key).cloned(),
            _ => None,
        }
    }

    /// 转换为 SSE 格式字符串
    pub fn to_sse_string(&self) -> String {
        let data = serde_json::to_string(self).unwrap_or_default();
        format!("event: {}\ndata: {}\n\n", self.event_type(), data)
    }

    /// 将团队编排事件转换为可广播的 SSE 事件（M1.3 对外一致暴露/桥接辅助）。
    ///
    /// team 事件在工具层定义（`sisyphus_tools_agent::team::TeamEvent`），bridge 侧通过
    /// `Custom` 事件承载以保持 `SseEvent` 枚举稳定。`goal_id` 由调用方提供（部分 team 事件
    /// 本身不携带 goal_id）。
    pub fn from_team_event(
        event: &sisyphus_tools_agent::team::TeamEvent,
        goal_id: Option<&str>,
    ) -> Self {
        let goal = goal_id.unwrap_or_default().to_string();
        match event {
            sisyphus_tools_agent::team::TeamEvent::Planning { goal_id, objective } => Self::custom(
                "team_planning".into(),
                json!({ "goal_id": goal_id, "objective": objective }),
            ),
            sisyphus_tools_agent::team::TeamEvent::PlanReady { task_count } => Self::custom(
                "team_plan_ready".into(),
                json!({ "goal_id": goal, "task_count": task_count }),
            ),
            sisyphus_tools_agent::team::TeamEvent::TaskStarted {
                task_id,
                agent_id,
                tool_id,
            } => Self::team_task_started(goal, task_id.clone(), agent_id.clone(), tool_id.clone()),
            sisyphus_tools_agent::team::TeamEvent::TaskCompleted(result) => {
                Self::team_task_completed(
                    if goal.is_empty() {
                        // 无 goal_id 时仍保留任务信息
                        String::new()
                    } else {
                        goal
                    },
                    result.task_id.clone(),
                    result.agent_id.clone(),
                    result.success,
                    result.duration_ms,
                    result.error.clone(),
                )
            },
            sisyphus_tools_agent::team::TeamEvent::ConflictDetected {
                kind,
                key,
                task_ids,
            } => Self::team_conflict_detected(goal, kind.clone(), key.clone(), task_ids.clone()),
            sisyphus_tools_agent::team::TeamEvent::WorkspaceImpact {
                batch_index,
                changed_paths,
                affected_task_ids,
            } => Self::team_workspace_impact(
                goal,
                *batch_index,
                changed_paths.clone(),
                affected_task_ids.clone(),
            ),
            sisyphus_tools_agent::team::TeamEvent::ImpactRetry { round, task_ids } => Self::custom(
                "team_impact_retry".into(),
                json!({ "goal_id": goal, "round": round, "task_ids": task_ids }),
            ),
            sisyphus_tools_agent::team::TeamEvent::RecoveryRetry { round, task_ids } => {
                Self::custom(
                    "team_recovery_retry".into(),
                    json!({ "goal_id": goal, "round": round, "task_ids": task_ids }),
                )
            },
            sisyphus_tools_agent::team::TeamEvent::LlmRemediation {
                round,
                failed_task_ids,
                remediation_task_count,
            } => Self::custom(
                "team_llm_remediation".into(),
                json!({
                    "goal_id": goal,
                    "round": round,
                    "failed_task_ids": failed_task_ids,
                    "remediation_task_count": remediation_task_count,
                }),
            ),
            sisyphus_tools_agent::team::TeamEvent::Synthesizing { completed, failed } => {
                Self::team_synthesizing(goal, *completed, *failed)
            },
            sisyphus_tools_agent::team::TeamEvent::Reflecting { iteration } => Self::custom(
                "team_reflecting".into(),
                json!({ "goal_id": goal, "iteration": iteration }),
            ),
            sisyphus_tools_agent::team::TeamEvent::Replanning { iteration, reason } => {
                Self::custom(
                    "team_replanning".into(),
                    json!({ "goal_id": goal, "iteration": iteration, "reason": reason }),
                )
            },
            sisyphus_tools_agent::team::TeamEvent::Complete(report) => {
                let goal_id = if report.goal_id.is_empty() {
                    goal
                } else {
                    report.goal_id.clone()
                };
                Self::team_complete(
                    goal_id,
                    serde_json::to_value(report).unwrap_or_else(|_| json!({})),
                )
            },
            sisyphus_tools_agent::team::TeamEvent::Error { message } => Self::custom(
                "team_error".into(),
                json!({ "goal_id": goal, "message": message }),
            ),
        }
    }

    /// 把内核的 `ExecutionEvent` 转为可广播的 `SseEvent`
    ///
    /// 内核事件不带 `sop_id`（只有 `node_name`），因此由调用方补齐归属，
    /// 注入 payload 后即可被 `?sop_id=` 服务端过滤正确识别。
    ///
    /// 采用 `Custom` 承载而非扩展枚举：`SseEvent` 是公开 API，新增变体是
    /// 破坏性变更；而 `ExecutionEvent` 本身已 `Serialize`，整体放入 payload
    /// 可无损保留全部字段（含 `fuel_consumed` / `duration_ms` 等枚举变体
    /// 中无处安放的信息），事件名用 snake_case 与既有 SSE 事件保持一致。
    /// 同 [`SseEvent::from_execution_event`]，额外把 trace id 作为维度键注入 payload。
    ///
    /// T4.4：让订阅方能把事件与发起它的 HTTP/gRPC 请求串联（`trace_id` 键）。
    pub fn from_execution_event_with_trace(
        event: &sisyphus_types::ExecutionEvent,
        sop_id: &str,
        trace_id: Option<&str>,
    ) -> Self {
        let mut sse = Self::from_execution_event(event, sop_id);
        if let (SseEvent::Custom { payload, .. }, Some(trace_id)) = (&mut sse, trace_id) {
            if let Some(map) = payload.as_object_mut() {
                map.insert(
                    "trace_id".to_string(),
                    serde_json::Value::String(trace_id.to_string()),
                );
            }
        }
        sse
    }

    pub fn from_execution_event(event: &sisyphus_types::ExecutionEvent, sop_id: &str) -> Self {
        // 序列化为 {"NodeStarted": {...}} 的外部标签形态，取出内部值。
        // 失败时退回 NullValue 而不是丢弃事件：SSE 流的语义是「尽力送达」，
        // 一个无法序列化的变体不应中断整条流。
        let inner = serde_json::to_value(event)
            .ok()
            .and_then(|v| match v {
                // 外部标签枚举只有一个键，该键即变体名，取出其内部值
                serde_json::Value::Object(m) => m.into_iter().next().map(|(_, val)| val),
                other => Some(other),
            })
            .unwrap_or(serde_json::Value::Null);

        let event_type = execution_event_type(event);
        let mut payload = match inner {
            serde_json::Value::Object(m) => m,
            _ => serde_json::Map::new(),
        };
        // 维度键必须与 sop_id()/session_id() 读取的键名一致
        payload.insert(
            "sop_id".to_string(),
            serde_json::Value::String(sop_id.to_string()),
        );

        SseEvent::Custom {
            event_type,
            payload: serde_json::Value::Object(payload),
            timestamp: jiff::Timestamp::now(),
        }
    }
}

/// 内核执行事件的 snake_case 事件名
fn execution_event_type(event: &sisyphus_types::ExecutionEvent) -> String {
    use sisyphus_types::ExecutionEvent as E;
    match event {
        E::NodeStarted { .. } => "node_started",
        E::NodeCompleted { .. } => "node_completed",
        E::NodeFailed { .. } => "node_failed",
        E::ToolCall { .. } => "tool_call",
        E::TokenUsage { .. } => "token_usage",
        E::ExecutionComplete { .. } => "execution_complete",
        E::CognitivePlan { .. } => "cognitive_plan",
        E::CognitiveStep { .. } => "cognitive_step",
        E::MicroReflection { .. } => "micro_reflection",
        E::CognitiveComplete { .. } => "cognitive_complete",
    }
    .to_string()
}
