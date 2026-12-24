//! REST API 请求/响应类型定义（DTO）与共享状态。

use async_trait::async_trait;
use axum::extract::FromRequestParts;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sisyphus_roadmap::strategic_reflection::StrategicProposal;
use sisyphus_roadmap::{Bottleneck, DelayAlert, GoalResourceEstimate, ParallelizationOpportunity};
use std::path::PathBuf;
use std::sync::Arc;

use crate::http::sse_replay::SsePublisher;
use crate::MySisyphusBridge;

// ── Response / Request Types ───────────────────────────────────────────────

#[derive(Serialize)]
/// Health Response.
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

// --- Goal Execution Types ---

#[derive(Serialize)]
/// Trace Event Detail.
pub struct TraceEventDetail {
    pub node_id: String,
    pub status: String,
    pub output: Option<String>,
    pub fuel_consumed: i64,
    pub duration_ms: i64,
}

#[derive(Serialize)]
/// Goal Trace Response.
pub struct GoalTraceResponse {
    pub sop_id: String,
    pub events: Vec<TraceEventDetail>,
}

#[derive(Serialize)]
/// Goal Status Response.
pub struct GoalStatusResponse {
    pub status: String,
    pub current_node: Option<String>,
    pub progress: f32,
    pub thought_logs: Vec<String>,
    pub last_updated: u64,
}

#[derive(Serialize, Deserialize)]
/// Goal Execute Request.
pub struct GoalExecuteRequest {
    pub goal: String,
    pub sop_id: String,
    pub project_id: Option<String>,
    pub event_tx: Option<bool>,
}

#[derive(Serialize)]
/// Goal Execute Response.
pub struct GoalExecuteResponse {
    pub output: sisyphus_types::NodeOutput,
    pub report: String,
}

#[derive(Serialize, Deserialize)]
/// Composite Execute Request.
pub struct CompositeExecuteRequest {
    pub goals: Vec<String>,
    pub project_id: Option<String>,
    pub event_tx: Option<bool>,
}

#[derive(Serialize)]
/// Composite Execute Response.
pub struct CompositeExecuteResponse {
    pub results: std::collections::HashMap<String, sisyphus_types::NodeOutput>,
    pub execution_order: Vec<String>,
    /// 本次复合执行在 SSE 中的事件归属标识（`composite-<uuid>`）。
    ///
    /// 复合执行没有单一 sop_id，客户端据此用
    /// `/api/events?sop_id=<本字段值>` 订阅本次执行的实时事件。
    /// 新增字段对既有客户端是兼容的（反序列化不受影响）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sse_sop_id: Option<String>,
}

// --- Team Execution Types ---

/// Team 执行请求（显式计划；bridge 侧 planner LLM 未接线时由客户端提供 DAG）。
#[derive(Debug, Deserialize)]
pub struct TeamExecuteRequest {
    /// 待执行的团队计划（任务 DAG）。
    pub plan: sisyphus_tools_agent::team::TeamPlan,
    /// 项目归属；缺省时回退工作区上下文/`default`。
    pub project_id: Option<String>,
    /// 是否把执行事件转发到 SSE（`None`/`true` 转发，`false` 关闭）。
    pub event_tx: Option<bool>,
    /// 工作区影响自动定向重跑轮次（`0`/缺省关闭）。
    pub impact_retry_rounds: Option<usize>,
    /// 工作区影响策略：`observe` / `record_affected` / `fail_affected_pending`
    /// （其它值返回 400）。缺省：`impact_retry_rounds > 0` 时为
    /// `fail_affected_pending`，否则为 `record_affected`。
    pub impact_policy: Option<String>,
    /// 按失败根因自动定向重跑轮次（M2.1；`0`/缺省关闭）。
    /// 可重试：工作区影响/超时/瞬时/未知；确定性失败不重试。
    /// 与 `impact_retry_rounds` 同时 > 0 时本字段优先。
    pub recovery_retry_rounds: Option<usize>,
    /// LLM 驱动的失败诊断 → 补救任务 → 定向重试轮次（M2.1 修复闭环；`0`/缺省关闭）。
    /// 需要 Bridge 装配 planner LLM；无 LLM 或补救任务为空时安全退化为普通执行。
    /// 与 `recovery_retry_rounds`/`impact_retry_rounds` 同时 > 0 时本字段优先。
    pub llm_remediation_rounds: Option<usize>,
}

/// Team 执行响应。
#[derive(Debug, Serialize)]
pub struct TeamExecuteResponse {
    pub goal_id: String,
    pub success: bool,
    pub report: sisyphus_tools_agent::team::TeamReport,
    /// 本次执行的 SSE 过滤建议（`GET /api/events?goal_id=...&project_id=...`）。
    pub sse_filter: TeamSseFilter,
}

/// 团队执行对应的 SSE 订阅维度。
#[derive(Debug, Serialize)]
pub struct TeamSseFilter {
    pub goal_id: String,
    pub project_id: String,
}

// --- Skill Registry Types ---

#[derive(Serialize)]
/// Remote Skill Entry.
pub struct RemoteSkillEntry {
    pub id: String,
    pub metadata: sisyphus_types::skill::SkillMetadata,
}

#[derive(Deserialize)]
/// Install Skill Request.
pub struct InstallSkillRequest {
    pub skill_id: String,
}

#[derive(Clone, Debug)]
/// Workspace Context.
pub struct WorkspaceContext {
    pub project_id: Option<String>,
}

#[async_trait]
impl<S> FromRequestParts<S> for WorkspaceContext
where
    S: Send + Sync,
{
    type Rejection = StatusCode;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let header_value =
            parts.headers.get("X-Sisyphus-Workspace-Id").and_then(|v| v.to_str().ok());

        Ok(WorkspaceContext {
            project_id: header_value.map(|s| s.to_string()),
        })
    }
}

#[derive(Deserialize)]
/// Switch Workspace Request.
pub struct SwitchWorkspaceRequest {
    pub id: String,
}

#[derive(Deserialize)]
/// Create Workspace Request.
pub struct CreateWorkspaceRequest {
    pub name: String,
    pub project_id: String,
    pub root_dir: String,
}

// --- SOP Management Types ---
#[derive(Serialize, Deserialize)]
/// Sop Save Request.
pub struct SopSaveRequest {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub config: sisyphus_types::graph::SOPGraphConfig,
}

#[derive(Serialize)]
/// Sop Detail Response.
pub struct SopDetailResponse {
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    pub config: sisyphus_types::graph::SOPGraphConfig,
}

// --- Cognitive Map Types ---

#[derive(Serialize)]
/// Cog Map Response.
pub struct CogMapResponse {
    pub map: Option<sisyphus_types::CogMap>,
    pub status: String,
}

// --- Cognitive Trace (Explainability) Types ---

#[derive(Deserialize)]
/// Cognitive Trace Query.
pub struct CognitiveTraceQuery {
    /// 最多返回多少条最近决策（默认 100，上限 200）。
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
pub struct CognitiveTraceHistoryQuery {
    /// 按 SOP 过滤（可选，缺省返回全部）。
    pub sop_id: Option<String>,
    /// 最多返回多少条（默认 100，上限 1000）。
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
pub struct CognitiveTraceSummaryQuery {
    /// 按 SOP 过滤（可选，缺省聚合全部）。
    pub sop_id: Option<String>,
    /// 参与聚合的记录数上限（默认 1000）。
    pub limit: Option<usize>,
}

#[derive(Serialize)]
pub struct CognitiveTraceResponse {
    /// 最近的认知决策链，新→旧排序。
    pub entries: Vec<sisyphus_core::execution_manager::CognitiveTraceEntry>,
}
#[derive(Serialize, Deserialize)]
pub struct ExperienceQueryRequest {
    pub query_text: String,
    pub action_id: Option<String>,
    pub limit: Option<usize>,
    pub project_id: Option<String>,
}

#[derive(Serialize)]
/// Experience Similar Response.
pub struct ExperienceSimilarResponse {
    pub experiences: Vec<sisyphus_types::experience::ExperienceTuple>,
}

#[derive(Serialize, Deserialize)]
/// Create Project Request.
pub struct CreateProjectRequest {
    pub id: String,
    pub name: String,
    pub description: String,
}

#[derive(Serialize, Deserialize)]
/// Proposal Action Request.
pub struct ProposalActionRequest {
    pub project_id: String,
    pub proposal_id: String,
    pub reviewer: String,
}

#[derive(Serialize)]
/// Proposal List Response.
pub struct ProposalListResponse {
    pub proposals: Vec<StrategicProposal>,
}

#[derive(Serialize, Deserialize)]
/// Predict Completion Request.
pub struct PredictCompletionRequest {
    pub project_id: String,
}

#[derive(Serialize, Deserialize)]
/// Check Delay Alerts Request.
pub struct CheckDelayAlertsRequest {
    pub project_id: String,
    #[serde(default)]
    pub threshold_multiplier: Option<f64>,
}

#[derive(Serialize, Deserialize)]
/// Delay Alerts Response.
pub struct DelayAlertsResponse {
    pub alerts: Vec<DelayAlert>,
}

#[derive(Serialize, Deserialize)]
/// Project Costs Request.
pub struct ProjectCostsRequest {
    pub project_id: String,
    pub total_goals: usize,
    pub completed_goals: usize,
}

#[derive(Serialize, Deserialize)]
/// Find Bottlenecks Request.
pub struct FindBottlenecksRequest {
    pub project_id: String,
}

#[derive(Serialize, Deserialize)]
/// Suggest Parallel Execution Request.
pub struct SuggestParallelExecutionRequest {
    pub project_id: String,
}

#[derive(Serialize, Deserialize)]
/// Estimate Goal Resources Request.
pub struct EstimateGoalResourcesRequest {
    pub project_id: String,
    pub goal_ids: Vec<String>,
}

#[derive(Serialize, Deserialize)]
/// Estimate Goal Resources Response.
pub struct EstimateGoalResourcesResponse {
    pub estimates: Vec<GoalResourceEstimate>,
}

#[derive(Serialize, Deserialize)]
/// Find Bottlenecks Response.
pub struct FindBottlenecksResponse {
    pub bottlenecks: Vec<Bottleneck>,
}

#[derive(Serialize, Deserialize)]
/// Suggest Parallel Execution Response.
pub struct SuggestParallelExecutionResponse {
    pub opportunities: Vec<ParallelizationOpportunity>,
}

#[derive(Serialize, Deserialize)]
/// Update Goal Status Request.
pub struct UpdateGoalStatusRequest {
    pub project_id: String,
    pub milestone_id: String,
    pub phase_id: String,
    pub status: sisyphus_types::MilestoneStatus,
}

#[derive(Serialize, Deserialize)]
/// Add Milestone Request.
pub struct AddMilestoneRequest {
    pub project_id: String,
    pub milestone: sisyphus_types::Milestone,
}

#[derive(Serialize, Deserialize)]
/// Add Phase Request.
pub struct AddPhaseRequest {
    pub project_id: String,
    pub milestone_id: String,
    pub phase: sisyphus_types::Phase,
}

#[derive(Serialize, Deserialize)]
/// Add Goal Request.
pub struct AddGoalRequest {
    pub project_id: String,
    pub milestone_id: String,
    pub phase_id: String,
    pub goal: sisyphus_types::GoalRef,
}

// --- Tool Execution Types ---
#[derive(Deserialize)]
/// Execute Tool Request.
pub struct ExecuteToolRequest {
    pub tool_id: String,
    pub args_json: String,
    pub fuel_limit: Option<u64>,
}

#[derive(Serialize)]
/// Execute Tool Response.
pub struct ExecuteToolResponse {
    pub status: String,
    pub result_json: String,
}

// --- Cognitive Delegation Types ---
#[derive(Deserialize)]
/// Delegate Cognitive Task Request.
pub struct DelegateCognitiveTaskRequest {
    pub goal: String,
    pub context: String,
    /// Optional project ID (default: "default"). Can be overridden by `x-project-id` header.
    pub project_id: Option<String>,
}

#[derive(Serialize)]
pub struct DelegateCognitiveTaskResponse {
    pub success: bool,
    pub error: String,
    pub plan_json: String,
}

// --- Feedback Types ---
#[derive(Deserialize)]
/// Submit Feedback Request.
pub struct SubmitFeedbackRequest {
    pub feedback_json: String,
    /// Optional project ID (default: "default"). Can be overridden by `x-project-id` header.
    pub project_id: Option<String>,
}

#[derive(Serialize)]
pub struct SubmitFeedbackResponse {
    pub success: bool,
    pub error: String,
    pub evolution_json: String,
}

// --- Experience Capture Types ---
#[derive(Deserialize)]
/// Capture Experience Request.
pub struct CaptureExperienceRequest {
    pub plan_id: String,
    pub plan_json: String,
    /// Optional project ID (default: "default"). Can be overridden by `x-project-id` header.
    pub project_id: Option<String>,
}

#[derive(Serialize)]
pub struct CaptureExperienceResponse {
    pub success: bool,
    pub error: String,
}

// --- Experience Sharing Types (multi-workspace knowledge transfer) ---
#[derive(Deserialize)]
/// Share Experience Request.
pub struct ShareExperienceRequest {
    /// Storage key of the experience, e.g. "exp:1700000000".
    pub exp_key: String,
    /// Target project for unshare; ignored when sharing.
    pub project_id: Option<String>,
}

#[derive(Serialize)]
pub struct ShareExperienceResponse {
    pub success: bool,
    pub error: String,
}

#[derive(Serialize)]
/// Shared Experiences Response.
pub struct SharedExperiencesResponse {
    pub experiences: Vec<sisyphus_types::experience::ExperienceTuple>,
}

// --- Skill Detail Types ---
#[derive(Serialize)]
/// Skill Detail Response.
pub struct SkillDetailResponse {
    pub found: bool,
    pub skill: Option<sisyphus_types::skill::SkillMetadata>,
}

// --- Skill Market / Peer Registry Types ---
#[derive(Deserialize)]
/// Publish Skill Request.
pub struct PublishSkillRequest {
    /// Remote registry base URL, e.g. "https://registry.sisyphus.ai".
    pub registry_url: String,
    /// ID of the locally installed skill to publish.
    pub skill_id: String,
}

#[derive(Serialize)]
pub struct PublishSkillResponse {
    pub success: bool,
    pub entry: Option<sisyphus_mem::skill_market::SkillRegistryEntry>,
    pub error: String,
}

#[derive(Serialize)]
/// Skill Search Response.
pub struct SkillSearchResponse {
    pub results: Vec<sisyphus_mem::skill_market::SkillRegistryEntry>,
}

/// Response for the peer protocol used by other Sisyphus instances.
#[derive(Serialize)]
pub struct PeerSkillListResponse {
    pub skills: Vec<sisyphus_types::skill::SkillMetadata>,
}

#[derive(Deserialize)]
/// Search Skills Request.
pub struct SearchSkillsRequest {
    pub q: String,
}

// --- Benchmark Types ---
#[derive(Serialize)]
/// Benchmark Entry.
pub struct BenchmarkEntry {
    pub name: String,
    pub duration_secs: f64,
    pub timestamp: u64,
    pub success: bool,
    pub metrics_json: String,
}

#[derive(Deserialize)]
/// List Benchmarks Request.
pub struct ListBenchmarksRequest {
    pub name_filter: Option<String>,
}

#[derive(Serialize)]
/// List Benchmarks Response.
pub struct ListBenchmarksResponse {
    pub benchmarks: Vec<BenchmarkEntry>,
}

// --- Circuit Breaker Types ---
#[derive(Serialize)]
/// Breaker Status.
pub struct BreakerStatus {
    pub model_name: String,
    pub state: String,
    pub failure_count: u32,
    pub success_count: u32,
}

#[derive(Deserialize)]
/// Breaker Metrics Request.
pub struct BreakerMetricsRequest {
    pub model_name: Option<String>,
}

#[derive(Serialize)]
/// Breaker Metrics Response.
pub struct BreakerMetricsResponse {
    pub breakers: Vec<BreakerStatus>,
}

// --- Learning Insights Types ---
#[derive(Deserialize)]
/// Learning Insights Request.
pub struct LearningInsightsRequest {
    pub strategy_filter: Option<String>,
}

#[derive(Serialize)]
/// Strategy Insight.
pub struct StrategyInsight {
    pub strategy: String,
    pub total_uses: u64,
    pub successes: u64,
    pub failures: u64,
    pub avg_duration_secs: f64,
    pub success_rate: f64,
}

#[derive(Serialize)]
/// Learning Insights Response.
pub struct LearningInsightsResponse {
    pub total_samples: u64,
    pub overall_success_rate: f64,
    pub strategies: Vec<StrategyInsight>,
}

// --- Plugin Types ---
#[derive(Serialize)]
/// Plugin Descriptor.
pub struct PluginDescriptor {
    pub name: String,
    pub version: String,
    pub wasm_path: String,
    pub tool_id: String,
    pub fuel_limit: u64,
    pub checksum: String,
}

#[derive(Deserialize)]
/// Load Plugin Request.
pub struct LoadPluginRequest {
    pub name: String,
    pub version: String,
    pub wasm_path: String,
    pub tool_id: String,
    pub fuel_limit: Option<u64>,
}

#[derive(Serialize)]
/// Load Plugin Response.
pub struct LoadPluginResponse {
    pub success: bool,
    pub error: String,
}

#[derive(Deserialize)]
/// Unload Plugin Request.
pub struct UnloadPluginRequest {
    pub name: String,
}

#[derive(Serialize)]
/// Unload Plugin Response.
pub struct UnloadPluginResponse {
    pub success: bool,
    pub error: String,
}

// --- JCode Call Types ---
#[derive(Deserialize)]
/// Call Jcode Request.
pub struct CallJcodeRequest {
    pub task_id: String,
    pub goal: String,
    pub context_json: String,
}

#[derive(Serialize)]
/// Call Jcode Response.
pub struct CallJcodeResponse {
    pub success: bool,
    pub result: String,
    pub error: String,
}

// --- Chaos Types ---
#[derive(Deserialize)]
/// Chaos Start Request.
pub struct ChaosStartRequest {
    pub name: String,
    pub fault_types: Vec<String>,
    pub fault_probability: f64,
    pub duration_seconds: u64,
    pub target_operations: Vec<String>,
}

#[derive(Serialize)]
/// Chaos Start Response.
pub struct ChaosStartResponse {
    pub success: bool,
    pub experiment_id: String,
    pub error: String,
}

#[derive(Deserialize)]
/// Chaos Stop Request.
pub struct ChaosStopRequest {
    pub experiment_id: String,
}

#[derive(Serialize)]
/// Chaos Experiment Result.
pub struct ChaosExperimentResult {
    pub name: String,
    pub operations_attempted: u64,
    pub operations_succeeded: u64,
    pub operations_failed: u64,
    pub faults_injected: u64,
    pub success_rate: f64,
}

#[derive(Serialize)]
/// Chaos Stop Response.
pub struct ChaosStopResponse {
    pub success: bool,
    pub result: ChaosExperimentResult,
    pub error: String,
}

#[derive(Deserialize)]
/// Chaos Status Request.
pub struct ChaosStatusRequest {
    pub experiment_id: String,
}

#[derive(Serialize)]
/// Chaos Status Response.
pub struct ChaosStatusResponse {
    pub running: bool,
    pub result: ChaosExperimentResult,
}

// --- Anomaly Types ---
#[derive(Serialize)]
/// Anomaly Report.
pub struct AnomalyReport {
    pub node_name: String,
    pub severity: String,
    pub metric: String,
    pub observed: f64,
    pub expected: f64,
    pub description: String,
    pub timestamp: u64,
}

#[derive(Deserialize)]
/// Anomaly Request.
pub struct AnomalyRequest {
    pub sop_id: String,
}

// --- Topology Visualization Types ---
/// 单个拓扑节点（供 TUI 拓扑视图消费）。
#[derive(Serialize)]
pub struct TopologyNodeResponse {
    pub id: String,
    pub name: String,
    pub status: String,
    pub role: String,
    pub children: Vec<String>,
}

/// 拓扑列表响应。
#[derive(Serialize)]
pub struct TopologyListResponse {
    pub nodes: Vec<TopologyNodeResponse>,
    pub updated_at: u64,
}

// --- Delete Workspace ---
#[derive(Deserialize)]
/// Delete Workspace Request.
pub struct DeleteWorkspaceRequest {
    pub workspace_id: String,
}

#[derive(Serialize)]
/// Delete Workspace Response.
pub struct DeleteWorkspaceResponse {
    pub success: bool,
    pub error: String,
}

#[derive(Serialize)]
/// Session Summary.
pub struct SessionSummary {
    pub id: String,
    pub name: String,
    pub message_count: u64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Serialize, Deserialize)]
/// Session Detail.
pub struct SessionDetail {
    pub id: String,
    pub name: String,
    pub message_count: u64,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<MessageDto>,
}

#[derive(Serialize, Deserialize)]
/// Message Dto.
pub struct MessageDto {
    pub role: String,
    pub content: String,
    pub created_at: String,
    pub estimated_tokens: u64,
}

#[derive(Serialize, Deserialize)]
/// Create Session Request.
pub struct CreateSessionRequest {
    pub name: String,
}

#[derive(Serialize, Deserialize)]
/// Add Message Request.
pub struct AddMessageRequest {
    pub role: String,
    pub content: String,
}

#[derive(Serialize, Deserialize)]
/// Execute Request.
pub struct ExecuteRequest {
    pub tool_id: String,
    #[serde(default)]
    pub args_json: String,
    #[serde(default)]
    pub fuel_limit: u64,
}

#[derive(Serialize)]
/// Execute Response.
pub struct ExecuteResponse {
    pub status: String,
    pub result_json: String,
}

#[derive(Serialize)]
/// Tool Entry.
pub struct ToolEntry {
    pub tool_id: String,
    pub name: String,
    pub description: String,
    pub source: String,
}

#[derive(Serialize)]
/// Agent Entry.
pub struct AgentEntry {
    pub agent_id: String,
    pub display_name: String,
    pub description: String,
    pub tool_prefixes: Vec<String>,
    pub max_concurrency: u32,
}

#[derive(Serialize)]
/// Skill Entry.
pub struct SkillEntry {
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub tags: Vec<String>,
    pub source: String,
}

// ── 共享状态 ──────────────────────────────────────────────────────────

use sisyphus_types::config::JwtConfig;

#[derive(Clone)]
/// Rest Api State.
pub struct RestApiState {
    pub bridge: Arc<MySisyphusBridge>,
    pub session_db: PathBuf,
    /// 可选的静态 Bearer token，保护所有 `/api/*` 路由。
    /// `None` = 无认证（开发模式）。
    pub auth_token: Option<String>,
    /// 基于 token 的 JWT 认证配置。
    /// 若设置了 `jwt.secret`，则为 REST API 启用 JWT 认证。
    pub jwt_config: Option<JwtConfig>,
    /// 全局 SSE 发布器：广播通道 + 断线重放缓冲（M1.3）。
    ///
    /// 发布必须走 [`SsePublisher::publish`]：它会先为事件分配全局序号
    /// 并写入重放缓冲，再广播给订阅者。绕过它直接 `channel().send(...)`
    /// 的事件没有可用 ID，断线重连时无法补发。
    pub sse_broadcaster: SsePublisher,
    /// SSE 并发连接数限制（默认 64）。
    pub sse_connection_limit: Arc<tokio::sync::Semaphore>,
    /// 共享 HTTP 客户端（来自 ProviderRegistry，暴露给 /api/metrics）。
    /// `None` = 桥接未启用 LLM（开发/CLI 模式）。
    /// Live counter reader for the shared outbound HTTP client, if any.
    pub http_stats: Option<Arc<dyn Fn() -> sisyphus_types::HttpClientStats + Send + Sync>>,
    /// 进程启动 unix 时间（秒），用于计算 uptime。首次构造时固化。
    pub metrics_started_at: Arc<tokio::sync::RwLock<u64>>,
}

/// SSE 事件广播器 channel 容量。
pub const SSE_CHANNEL_CAPACITY: usize = 1000;
/// SSE 并发连接数上限。
pub const SSE_MAX_CONNECTIONS: usize = 64;

impl RestApiState {
    fn new_sse_components() -> (SsePublisher, Arc<tokio::sync::Semaphore>) {
        (
            SsePublisher::new(
                SSE_CHANNEL_CAPACITY,
                crate::http::sse_replay::SSE_REPLAY_CAPACITY,
            ),
            Arc::new(tokio::sync::Semaphore::new(SSE_MAX_CONNECTIONS)),
        )
    }

    /// New.
    pub fn new(bridge: Arc<MySisyphusBridge>, data_dir: PathBuf) -> Self {
        let session_db = data_dir.join("sessions.json");
        let (sse_broadcaster, sse_connection_limit) = Self::new_sse_components();
        let started_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            bridge,
            session_db,
            auth_token: None,
            jwt_config: None,
            sse_broadcaster,
            sse_connection_limit,
            http_stats: None,
            metrics_started_at: Arc::new(tokio::sync::RwLock::new(started_at)),
        }
    }

    /// Create state with optional bearer-token authentication for the REST API.
    pub fn new_with_auth(
        bridge: Arc<MySisyphusBridge>,
        data_dir: PathBuf,
        auth_token: Option<String>,
    ) -> Self {
        let session_db = data_dir.join("sessions.json");
        let (sse_broadcaster, sse_connection_limit) = Self::new_sse_components();
        let started_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            bridge,
            session_db,
            auth_token,
            jwt_config: None,
            sse_broadcaster,
            sse_connection_limit,
            http_stats: None,
            metrics_started_at: Arc::new(tokio::sync::RwLock::new(started_at)),
        }
    }

    /// Create state with JWT configuration for token-based authentication.
    pub fn new_with_jwt(
        bridge: Arc<MySisyphusBridge>,
        data_dir: PathBuf,
        jwt_config: JwtConfig,
    ) -> Self {
        let session_db = data_dir.join("sessions.json");
        let (sse_broadcaster, sse_connection_limit) = Self::new_sse_components();
        let started_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Self {
            bridge,
            session_db,
            auth_token: None,
            jwt_config: Some(jwt_config),
            sse_broadcaster,
            sse_connection_limit,
            http_stats: None,
            metrics_started_at: Arc::new(tokio::sync::RwLock::new(started_at)),
        }
    }

    /// 注入共享 HTTP 客户端（让 `/api/metrics` 能读到 ProviderRegistry 的真实统计）。
    /// 通常在 main.rs 里 `bridge` 构造后、HTTP 服务器启动前调用。
    pub fn with_http_stats(
        mut self,
        provider: Arc<dyn Fn() -> sisyphus_types::HttpClientStats + Send + Sync>,
    ) -> Self {
        self.http_stats = Some(provider);
        self
    }

    /// 配置 SSE 断线重连重放窗口容量（条事件，`0` 归一化为 `1`）。
    ///
    /// 来源为 `Config.sse_replay_capacity` / `SISYPHUS_SSE_REPLAY_CAPACITY`。
    /// 必须在发布任何事件之前调用（main.rs 构造后立即调用）；重建
    /// `SsePublisher` 会丢弃已发布事件与现有订阅者，因此不提供运行时热更新。
    pub fn with_sse_replay_capacity(mut self, replay_capacity: usize) -> Self {
        // 保留当前 boot epoch：重放窗口调整不应改变既有 Last-Event-ID 的解析空间。
        let boot_epoch = self.sse_broadcaster.boot_epoch();
        self.sse_broadcaster =
            SsePublisher::with_boot_epoch(SSE_CHANNEL_CAPACITY, replay_capacity, boot_epoch);
        self
    }
}

#[derive(Deserialize)]
/// Mcp Read Resource Query.
pub struct McpReadResourceQuery {
    pub server: String,
    pub uri: String,
}

#[derive(Deserialize)]
/// Mcp Get Prompt Request.
pub struct McpGetPromptRequest {
    pub server: String,
    pub name: String,
    pub arguments: Option<std::collections::BTreeMap<String, String>>,
}
