//! 经验相似度与策略权重处理器。

use super::super::types::*;
use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};

pub(crate) async fn experience_similar_handler(
    State(state): State<RestApiState>,
    Json(req): Json<ExperienceQueryRequest>,
) -> impl IntoResponse {
    let kernel = state.bridge.kernel();
    let query = sisyphus_types::experience::ExperienceQuery {
        query_text: req.query_text,
        context_hash: String::new(),
        project_id: req.project_id.filter(|p| !p.trim().is_empty()),
        action_id: req.action_id,
        visual_embedding: None,
        limit: req.limit.unwrap_or(5),
    };
    match kernel.experience_bank.query_similar(query).await {
        Ok(exps) => (
            StatusCode::OK,
            Json(ExperienceSimilarResponse { experiences: exps }),
        )
            .into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn strategy_weights_handler(
    State(state): State<RestApiState>,
) -> impl IntoResponse {
    // v0.4.0 Phase B（ADR-017）：返回本节点 + 已收到的对端策略快照的聚合视图。
    // 共享视图挂在 MySisyphusBridge 上（而非 RestApiState），避免改动其构造点。
    // 读守卫在语句结束即释放：`to_json()` 返回自有值，不存在跨 await 持有。
    let body = state.bridge.strategy_weights().read().to_json();
    (StatusCode::OK, Json(body)).into_response()
}
