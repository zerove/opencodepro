//! 共享状态：`AppState` 与指标收集器。
//!
//! 从原 `lib.rs` 单文件拆出（结构性第十二批，行为不变）。

use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{broadcast, RwLock};

// ── 共享状态 ───────────────────────────────

#[derive(Clone)]
pub struct AppState {
    pub bridge_url: String,
    pub client: reqwest::Client,
    pub event_tx: broadcast::Sender<String>,
    pub api_keys: Arc<RwLock<Vec<String>>>,
    pub metrics: Arc<RwLock<MetricsCollector>>,
    /// 可选的认证 token，来自 WEBUI_API_KEY 环境变量。若设置，则除 events/ws/metrics 外的所有请求必须包含 `Authorization: Bearer <token>`。
    pub auth_token: Option<String>,
    /// 混沌工程：故障注入当前是否启用。
    pub chaos_enabled: Arc<AtomicBool>,
    /// 混沌工程：故障概率，范围 0.0 到 1.0。
    pub chaos_fault_probability: Arc<RwLock<f64>>,
    /// 混沌工程：启动以来注入的故障总数。
    pub chaos_fault_count: Arc<RwLock<u64>>,
    /// 工作区标识，作为 `X-Sisyphus-Workspace-Id` 发给 bridge。
    ///
    /// `GET /api/sops/{id}` 等服务端按工作区隔离的端点要求该头，缺失时
    /// 服务端返回 400。来自 `WEBUI_WORKSPACE_ID` 环境变量。
    pub workspace_id: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct MetricsCollector {
    pub requests_total: u64,
    pub sessions_created: u64,
    pub sop_executions: u64,
    pub search_queries: u64,
    pub ws_connections: u64,
    pub errors: u64,
    #[serde(skip)]
    pub uptime_start: Option<Instant>,
}

impl MetricsCollector {
    pub(crate) fn uptime_secs(&self) -> u64 {
        self.uptime_start.map(|t| t.elapsed().as_secs()).unwrap_or(0)
    }
}
