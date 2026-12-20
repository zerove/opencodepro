//! 服务端发送事件 (SSE) 处理器，用于实时事件流式传输。
//!
//! 提供 `/api/events` 端点，基于 Server-Sent Events 实现实时事件流式传输。
//!
//! 结构（行为不变拆分，原单文件三块）：
//! - `core`：SSE 流端点、查询参数、事件过滤与断线重放游标解析
//! - `broadcast`：事件发布端点与团队事件转发
//! - `ops`：Prometheus 指标与 SSE 健康检查端点
//! - `test_support`：测试共享状态构造（仅测试编译）
//!
//! 公开路径保持 `crate::http::sse_handlers::*` 不变：`pub use` 重导出
//! 三个子模块的公共项，`SseEvent` 继续经此处再导出。

pub(crate) mod broadcast;
pub(crate) mod core;
pub(crate) mod ops;

#[cfg(test)]
pub(crate) mod test_support;

pub(crate) use crate::http::sse_event::SseEvent;

pub use broadcast::{broadcast_event_handler, forward_team_events_to_sse};
// 兼容门面：`BroadcastEventRequest`/`SseQuery` 是对外处理器签名的一部分
// （axum 提取器类型），`SseFilters`/`matches_filters` 供同 crate 测试复用。
// 当前 lib 编译路径未直接引用这几项，保留重导出以维持原公开路径不变。
#[allow(unused_imports)]
pub use broadcast::{BroadcastEventRequest, TeamSseScope};
pub use core::sse_handler;
#[allow(unused_imports)]
pub use core::SseQuery;
#[allow(unused_imports)]
pub(crate) use core::{matches_filters, SseFilters};
pub use ops::{http_client_stats_handler, metrics_handler, sse_health_handler};
