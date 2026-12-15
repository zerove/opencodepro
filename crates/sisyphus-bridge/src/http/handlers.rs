//! REST API 处理器（一）：认知映射、技能、工作区、目标执行、路线图、会话。
//!
//! 结构性第十三批拆分：各功能域拆至 handlers/ 子模块，门面以 pub(super) use
//! 重导出保持 `use handlers::*` 与 crate::http::handlers::* 路径不变。

use super::types::*;
use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};

mod cluster;
mod cogmap;
mod experience;
mod goals;
mod proposals;
mod roadmap;
mod sessions;
mod skills;
mod sops;
mod tools_mcp;
mod wiring;
mod workspace;

pub(crate) use cluster::*;
pub(crate) use cogmap::*;
pub(crate) use experience::*;
pub(crate) use goals::*;
pub(crate) use proposals::*;
pub(crate) use roadmap::*;
pub(crate) use sessions::*;
pub(crate) use skills::*;
pub(crate) use sops::*;
pub(crate) use tools_mcp::*;
pub(crate) use wiring::*;
pub(crate) use workspace::*;

// ── 健康检查入口（保留门面，health_deep_assess 纯函数在 health 子模块）──

pub(crate) async fn health_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let _ = state.bridge.kernel();
    Json(HealthResponse {
        status: "SERVING".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

/// Deep health check: probe every startup dependency (session DB directory,
/// shared HTTP client presence, kernel handle) and report per-component
/// status. Returns 200 only when every check is OK; partial degradation
/// returns 207 Multi-Status with detailed per-component status. Useful for
/// K8s readiness probes and the TUI `:health` panel (阶段 7.1).
pub(crate) async fn health_deep_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    // Token budget snapshot（阶段 7.1 增强）：从 kernel.strategic_manager 读快照
    let token_snap = state.bridge.kernel().strategic_manager.token_budget.read().snapshot();
    let (all_ok, components) = health_deep_assess(
        &state.session_db,
        state.http_stats.is_some(),
        Some(&token_snap),
    );
    let body = serde_json::json!({
        // Previously this object listed "status" twice; serde_json silently keeps
        // the last, so the response looked right by accident.
        "status": if all_ok { "ok" } else { "degraded" },
        "version": env!("CARGO_PKG_VERSION"),
        "components": components,
    });
    let code = if all_ok {
        StatusCode::OK
    } else {
        StatusCode::MULTI_STATUS
    };
    (code, Json(body))
}

// ── 内核执行事件 → SSE 转发 ───────────────────────────────────────────────

/// Liveness probe: 始终返回 200，只要 HTTP server 能响应即视为存活。
/// 不检查任何依赖（避免依赖抖动触发 pod 重启）。
pub(crate) async fn health_live_handler() -> impl IntoResponse {
    let body = serde_json::json!({
        "status": "ok",
        "kind": "liveness",
        "version": env!("CARGO_PKG_VERSION"),
    });
    (StatusCode::OK, Json(body))
}

/// Readiness probe: 200 当所有关键依赖 OK；503 当任一 degraded。
/// 复用 `health_deep_assess`（无 token_budget 维度，保持轻量）。
pub(crate) async fn health_ready_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let (all_ok, components) =
        health_deep_assess(&state.session_db, state.http_stats.is_some(), None);
    let body = serde_json::json!({
        "status": if all_ok { "ok" } else { "degraded" },
        "kind": "readiness",
        "version": env!("CARGO_PKG_VERSION"),
        "components": components,
    });
    let code = if all_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, Json(body))
}

mod health;

pub(super) use health::health_deep_assess;

#[cfg(test)]
mod tests;
