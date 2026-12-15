//! Sisyphus Web 仪表盘 —— axum + HTMX + SSE
//!
//! 功能完整的 Web 界面：
//! - 实时 SSE 事件流式传输
//! - DAG 可视化 (交互式 SVG)
//! - 会话详情与消息历史
//! - SOP 执行面板
//! - 技能市场浏览器
//! - 记忆搜索
//! - Prometheus 指标端点
//! - OAuth2/API key 认证中间件
//!
//! 结构（行为不变拆分，原单文件分块）：
//! - `state`：共享状态与指标收集器
//! - `types`：API 请求、响应与桥接契约类型
//! - `pages`：整页 HTML 处理器与模板外壳
//! - `htmx`：HTMX 局部片段处理器
//! - `streams`：SSE 与 WebSocket 处理器
//! - `metrics`：Prometheus 指标端点
//! - `api`：JSON API 处理器
//! - `bridge`：对 bridge 的客户端访问辅助
//! - `router`：认证中间件与路由组装
//!
//! 公开路径保持不变：`app`/`app_with_token`/`app_with_config`、`
//! `AppState`、`MetricsCollector` 仍可在 crate 根引用。

pub(crate) mod api;
pub(crate) mod bridge;
pub(crate) mod htmx;
pub(crate) mod metrics;
pub(crate) mod pages;
pub(crate) mod router;
pub(crate) mod state;
pub(crate) mod streams;
pub(crate) mod types;

#[cfg(test)]
pub(crate) mod test_support;

pub use router::{app, app_with_config, app_with_token};
pub use state::{AppState, MetricsCollector};
