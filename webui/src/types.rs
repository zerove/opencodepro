//! API 与桥接契约类型：请求、响应与只读快照结构体。
//!
//! 从原 `lib.rs` 单文件拆出（结构性第十二批，行为不变）。
//! 字段可见性由模块内私有提升为 `pub(crate)`，不改变序列化语义。

use serde::{Deserialize, Serialize};

// ── API 类型 ─────────────────────────────────

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct HealthResponse {
    pub(crate) status: String,
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) uptime_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct HttpClientStatsResponse {
    #[serde(default)]
    pub(crate) available: bool,
    #[serde(default)]
    pub(crate) requests_total: u64,
    #[serde(default)]
    pub(crate) errors_total: u64,
    #[serde(default)]
    pub(crate) in_flight: u64,
    #[serde(default)]
    pub(crate) shutdowns_total: u64,
    #[serde(default)]
    pub(crate) uptime_seconds: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Session {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) message_count: usize,
    pub(crate) created_at: Option<String>,
    #[serde(default)]
    pub(crate) updated_at: Option<String>,
    #[serde(default)]
    pub(crate) parent_session_id: Option<String>,
}

#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct ChatMessage {
    pub(crate) role: String,
    pub(crate) content: String,
    pub(crate) created_at: String,
    pub(crate) estimated_tokens: u64,
}

#[derive(Deserialize)]
pub(crate) struct SearchRequest {
    pub(crate) query: String,
    pub(crate) top_k: Option<usize>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SearchResult {
    pub(crate) id: String,
    pub(crate) score: f64,
    pub(crate) content: String,
}

/// 目标执行请求（`POST /api/execute/goal`）。
///
/// `goal` 是用户输入的目标文本；WebUI 的表单不强制填写，未填时用
/// `执行 SOP: <id>` 作为目标，避免向服务端发送空字符串（服务端会拒绝）。
#[derive(Deserialize)]
pub(crate) struct ExecuteRequest {
    pub(crate) sop_id: String,
    pub(crate) goal: Option<String>,
}

/// 目标执行响应（服务端 `GoalExecuteResponse`）：`output` 是任意 JSON
/// （`NodeOutput`），`report` 是执行报告文本。
#[derive(Serialize, Deserialize)]
pub(crate) struct GoalExecuteResult {
    pub(crate) output: serde_json::Value,
    pub(crate) report: String,
}

/// SOP 详情（`GET /api/sops/{id}`）。服务端返回
/// `{id, name, version, config}`，其中 `config` 是 `SOPGraphConfig`。
#[derive(Serialize, Deserialize)]
pub(crate) struct SopDetail {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) version: Option<String>,
    #[serde(default)]
    pub(crate) config: SopGraphConfig,
}

#[derive(Serialize, Deserialize, Default)]
pub(crate) struct SopGraphConfig {
    #[serde(default)]
    pub(crate) nodes: Vec<SopNodeConfig>,
    #[serde(default)]
    pub(crate) edges: Vec<(usize, usize)>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SopNodeConfig {
    pub(crate) name: String,
    /// `NodeKind` 是外部标签枚举（`{"Wasm": {...}}`），只取标签名做展示。
    #[serde(default)]
    pub(crate) kind: serde_json::Value,
}

impl SopNodeConfig {
    /// 节点类型标签（`NodeKind` 的变体名），未知结构返回 `"node"`。
    pub(crate) fn kind_label(&self) -> &str {
        match &self.kind {
            serde_json::Value::Object(map) => {
                map.keys().next().map(String::as_str).unwrap_or("node")
            },
            _ => "node",
        }
    }
}

/// 技能条目（`GET /api/skills`）：服务端只有
/// `name/description/version/author/tags/source`，没有 id/downloads/rating。
#[derive(Serialize, Deserialize)]
pub(crate) struct SkillEntry {
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) description: String,
    #[serde(default)]
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) author: String,
    #[serde(default)]
    pub(crate) tags: Vec<String>,
    #[serde(default)]
    pub(crate) source: String,
}

#[derive(Deserialize)]
pub(crate) struct SkillInstallRequest {
    pub(crate) skill_id: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct DagNode {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) status: String,
    pub(crate) x: f64,
    pub(crate) y: f64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct DagEdge {
    pub(crate) from: String,
    pub(crate) to: String,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct DagGraph {
    pub(crate) nodes: Vec<DagNode>,
    pub(crate) edges: Vec<DagEdge>,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SessionDetail {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) message_count: usize,
    #[serde(default)]
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) updated_at: String,
    #[serde(default)]
    pub(crate) messages: Vec<ChatMessage>,
}

#[derive(Deserialize)]
pub(crate) struct AuthRequest {
    pub(crate) api_key: String,
}

#[derive(Serialize)]
pub(crate) struct AuthResponse {
    pub(crate) valid: bool,
    pub(crate) message: String,
}

#[derive(Deserialize)]
pub(crate) struct SessionCreateRequest {
    pub(crate) name: String,
}

#[derive(Deserialize)]
pub(crate) struct MessageAddRequest {
    pub(crate) role: String,
    pub(crate) content: String,
}

// ── 集群 / 控制面只读观测 ─────────────────────

/// 控制面安全装配视图（ADR-019）。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ControlPlaneSecurityView {
    pub(crate) tls_enabled_config: bool,
    pub(crate) tls_wired: bool,
    pub(crate) submit_auth_mode_config: String,
    pub(crate) submit_auth_enforced: bool,
    pub(crate) app_layer_submit_auth_enforced: bool,
    pub(crate) effective_armed: bool,
    pub(crate) allowed_submit_subjects_count: u64,
    pub(crate) note: String,
}

/// 控制面统计快照（未装配时为 null）。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ControlPlaneStats {
    #[serde(default)]
    pub(crate) submit_total: u64,
    #[serde(default)]
    pub(crate) accepted: u64,
    #[serde(default)]
    pub(crate) rejected: u64,
    #[serde(default)]
    pub(crate) uncertain: u64,
    #[serde(default)]
    pub(crate) disabled: u64,
    #[serde(default)]
    pub(crate) unavailable: u64,
}

/// `[cluster.control_plane]` 生效配置快照。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ControlPlaneConfigView {
    pub(crate) enabled: bool,
    pub(crate) propose_timeout_ms: u64,
    pub(crate) connect_timeout_ms: u64,
    pub(crate) lease_ttl_min_secs: u64,
    pub(crate) lease_ttl_max_secs: u64,
}

/// `[cluster]` 生效配置快照。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ClusterConfigView {
    pub(crate) node_id: String,
    #[serde(default)]
    pub(crate) peer_ttl_secs: u64,
    #[serde(default)]
    pub(crate) join_timeout_secs: u64,
    #[serde(default)]
    pub(crate) strategy_sync_interval_secs: u64,
    #[serde(default)]
    pub(crate) static_peers: Vec<String>,
    #[serde(default)]
    pub(crate) control_plane_enabled: bool,
    #[serde(default)]
    pub(crate) control_plane: ControlPlaneConfigView,
}

/// 控制面运行时状态（只读）。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ControlPlaneStatus {
    pub(crate) configured: bool,
    #[serde(default)]
    pub(crate) coordinator_configured: bool,
    #[serde(default)]
    pub(crate) security: ControlPlaneSecurityView,
    #[serde(default)]
    pub(crate) stats: Option<ControlPlaneStats>,
}

/// peer manager 的只读视图。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct PeerManagerView {
    #[serde(default)]
    pub(crate) self_node_id: Option<String>,
    #[serde(default)]
    pub(crate) leader_id: Option<String>,
    #[serde(default)]
    pub(crate) is_leader: bool,
    #[serde(default)]
    pub(crate) cluster_size: u64,
    #[serde(default)]
    pub(crate) state_proposal_broadcasts: u64,
    #[serde(default)]
    pub(crate) experience_sync: PeerExperienceSync,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct PeerExperienceSync {
    #[serde(default)]
    pub(crate) broadcasts: u64,
    #[serde(default)]
    pub(crate) inbound_delivered: u64,
    #[serde(default)]
    pub(crate) inbound_applied: u64,
    #[serde(default)]
    pub(crate) inbound_rejected: u64,
    #[serde(default)]
    pub(crate) inbound_rejected_deserialize: u64,
    #[serde(default)]
    pub(crate) inbound_rejected_quality: u64,
    #[serde(default)]
    pub(crate) inbound_rejected_apply: u64,
}

/// 集群协调只读快照（`GET /api/cluster/status`）。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ClusterStatus {
    pub(crate) enabled: bool,
    pub(crate) cluster_name: String,
    #[serde(default)]
    pub(crate) config: ClusterConfigView,
    #[serde(default)]
    pub(crate) control_plane: ControlPlaneStatus,
    #[serde(default)]
    pub(crate) peer_manager: PeerManagerView,
    #[serde(default)]
    pub(crate) consensus: ConsensusView,
    #[serde(default)]
    pub(crate) peers: Vec<ClusterPeer>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ConsensusView {
    #[serde(default)]
    pub(crate) leader_id: Option<String>,
    #[serde(default)]
    pub(crate) is_leader: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ClusterPeer {
    pub(crate) node_id: String,
    pub(crate) grpc_addr: String,
    #[serde(default)]
    pub(crate) joined_at: u64,
    #[serde(default)]
    pub(crate) last_seen_secs_ago: Option<u64>,
}

/// 控制面租约查询响应（`GET /api/cluster/control/leases/{key}`，只读）。
#[derive(Serialize, Deserialize, Clone, Default)]
pub(crate) struct ControlLease {
    pub(crate) found: bool,
    pub(crate) key: String,
    #[serde(default)]
    pub(crate) owner: String,
    #[serde(default)]
    pub(crate) generation: u64,
    #[serde(default)]
    pub(crate) expires_at_unix_ms: u64,
    #[serde(default)]
    pub(crate) last_request_id: String,
    #[serde(default)]
    pub(crate) status_code: String,
    #[serde(default)]
    pub(crate) status_message: String,
}
