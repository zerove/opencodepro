//! 认知映射流与人工干预处理器。

use super::super::types::*;
use axum::{
    extract::{Path, State},
    response::IntoResponse,
    Json,
};

pub(crate) async fn stream_cognitive_map_handler(
    State(state): State<RestApiState>,
    Path(sop_id): Path<String>,
) -> impl IntoResponse {
    use axum::response::sse::{Event, KeepAlive, Sse};

    use std::time::Duration;

    let kernel = state.bridge.kernel().clone();
    let sop_id_owned = sop_id.clone();

    let sse_stream = async_stream::stream! {
        // 第一次立即推送（如果存在）
        let initial = kernel
            .execution_manager
            .cognitive_maps
            .get(&sop_id_owned)
            .map(|m| m.clone());
        match initial {
            Some(map) => {
                let payload = serde_json::to_string(&map).unwrap_or_default();
                yield Ok::<Event, std::convert::Infallible>(
                    Event::default()
                        .event("snapshot")
                        .data(payload),
                );
            }
            None => {
                // 必须用 serde_json 序列化而非 format! 拼接：sop_id 来自 URL 路径，
                // 含引号/反斜杠/控制字符时会产出**非法 JSON**，客户端 JSON.parse
                // 直接抛异常（webui 的 catch 是空的，表现为静默失败）。
                let payload = serde_json::json!({
                    "sop_id": sop_id_owned,
                    "message": "No active cognitive map",
                })
                .to_string();
                yield Ok::<Event, std::convert::Infallible>(
                    Event::default().event("absent").data(payload),
                );
            }
        }

        // 轮询循环：仅在 iteration / active_node 变化时推送
        let mut last_iteration: Option<usize> = None;
        let mut last_active: Option<Option<String>> = None;
        let poll_interval = Duration::from_millis(500);
        let mut heartbeat = std::time::Instant::now();
        let heartbeat_interval = Duration::from_secs(15);

        loop {
            tokio::time::sleep(poll_interval).await;

            let current = kernel
                .execution_manager
                .cognitive_maps
                .get(&sop_id_owned)
                .map(|m| m.clone());

            if let Some(map) = current {
                let active = map.active_node.clone();
                let iter = map.iteration;
                if last_iteration != Some(iter) || last_active.as_ref() != Some(&active) {
                    last_iteration = Some(iter);
                    last_active = Some(active.clone());
                    let payload = serde_json::to_string(&map).unwrap_or_default();
                    yield Ok::<Event, std::convert::Infallible>(
                        Event::default()
                            .event("update")
                            .data(payload),
                    );
                }
            }

            if heartbeat.elapsed() >= heartbeat_interval {
                heartbeat = std::time::Instant::now();
                yield Ok::<Event, std::convert::Infallible>(
                    Event::default()
                        .event("heartbeat")
                        .data(format!(
                            r#"{{"sop_id":"{sop_id_owned}","ts":{}}}"#,
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0)
                        )),
                );
            }
        }
    };

    Sse::new(Box::pin(sse_stream)).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

// ── 认知映射实时干预端点 (P1-2) ────────────────────────────────────────────

/// POST /api/cognitive/map/:sop_id/intervene
///
/// 实时干预正在运行的 SOP。请求体：
/// ```json
/// { "action": "abort" | "pause" | "resume" | "redirect", "target_node": "optional-node-id", "reason": "optional" }
/// ```
///
/// 实现：
/// 1. 通过 `sse_broadcaster` 广播 `intervention` SSE 事件，所有订阅此 sop_id 的客户端立即收到。
/// 2. 更新 `ExecutionManager.active_executions` 中的状态（abort → 移除条目；pause/resume → 更新 status；redirect → 记录目标节点）。
/// 3. 实时干预通过 `cogmap_subscribers` 通道触发内核的运行循环（若可用）。
#[derive(serde::Deserialize)]
pub(crate) struct InterventionRequest {
    pub action: String,
    #[serde(default)]
    pub target_node: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

pub(crate) async fn intervene_cognitive_map_handler(
    State(state): State<RestApiState>,
    Path(sop_id): Path<String>,
    Json(req): Json<InterventionRequest>,
) -> impl IntoResponse {
    use axum::http::StatusCode;
    let kernel = state.bridge.kernel().clone();
    let action = req.action.to_lowercase();

    // 1) 更新 active_executions（如果存在）
    let mut applied = false;
    match action.as_str() {
        "abort" => {
            // 直接移除条目；运行循环下次检测时退出
            if kernel.execution_manager.active_executions.remove(&sop_id).is_some() {
                applied = true;
            }
        },
        "pause" | "resume" => {
            if let Some(mut entry) = kernel.execution_manager.active_executions.get_mut(&sop_id) {
                entry.status = if action == "pause" {
                    "paused".to_string()
                } else {
                    "running".to_string()
                };
                applied = true;
            }
        },
        "redirect" => {
            if let Some(mut entry) = kernel.execution_manager.active_executions.get_mut(&sop_id) {
                if let Some(target) = &req.target_node {
                    entry.current_node = Some(target.clone());
                    applied = true;
                }
            }
        },
        _ => {},
    }

    // 2) 广播 SSE 事件给所有订阅者
    let payload = serde_json::json!({
        "sop_id": sop_id,
        "action": action,
        "target_node": req.target_node,
        "reason": req.reason,
        "applied": applied,
        "ts": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
    });
    let event = crate::http::sse_handlers::SseEvent::custom("intervention".to_string(), payload);
    let _ = state.sse_broadcaster.publish(event);

    let status = if applied {
        StatusCode::OK
    } else {
        StatusCode::ACCEPTED // 状态已广播，但目标 sop 未在 active_executions 中（可能已完成）
    };

    (
        status,
        axum::Json(serde_json::json!({
            "sop_id": sop_id,
            "action": action,
            "applied": applied,
            "message": if applied { "intervention applied" } else { "intervention broadcast but no active execution found" },
        })),
    )
}

// ── K8s 标准健康度端点（阶段 8.2）────────────────────────
// liveness: 始终 200（进程能响应 HTTP 即存活）
// readiness: 200 当所有关键依赖 OK；503 当任一 degraded
// 用法（K8s Deployment.yaml）：
//   livenessProbe:  httpGet /health/live
//   readinessProbe: httpGet /health/ready
