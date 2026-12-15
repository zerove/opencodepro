//! 认知映射、技能（可用/已安装/远程安装卸载）处理器。

use super::super::types::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};

pub(crate) async fn get_cognitive_map_handler(
    State(state): State<RestApiState>,
    Path(sop_id): Path<String>,
) -> impl IntoResponse {
    match state.bridge.kernel().execution_manager.cognitive_maps.get(&sop_id) {
        Some(map) => (StatusCode::OK, Json(map.clone())).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "No active cognitive map for this SOP" })),
        )
            .into_response(),
    }
}

pub(crate) async fn list_available_skills_handler(
    State(state): State<RestApiState>,
) -> impl IntoResponse {
    match state.bridge.skill_registry.fetch_available_skills().await {
        Ok(skills) => (StatusCode::OK, Json(skills)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn install_remote_skill_handler(
    State(state): State<RestApiState>,
    Json(req): Json<InstallSkillRequest>,
) -> impl IntoResponse {
    match state.bridge.skill_registry.install_skill(&req.skill_id).await {
        Ok(_) => StatusCode::CREATED.into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn list_installed_skills_handler(
    State(state): State<RestApiState>,
) -> impl IntoResponse {
    match state.bridge.skill_registry.list_installed_skills().await {
        Ok(skills) => (StatusCode::OK, Json(skills)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn uninstall_remote_skill_handler(
    State(state): State<RestApiState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    match state.bridge.skill_registry.uninstall_skill(&id).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

// --- Workspace Management Handlers ---

pub(crate) async fn list_skills_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let skills = state.bridge.skill_loader().load_all();
    let entries: Vec<SkillEntry> = skills
        .into_iter()
        .map(|s| SkillEntry {
            name: s.name,
            description: s.description,
            version: s.version,
            author: s.author.unwrap_or_default(),
            tags: s.tags,
            source: match s.source {
                sisyphus_tools_session::skill::SkillSource::BuiltIn => "builtin",
                sisyphus_tools_session::skill::SkillSource::User => "user",
                sisyphus_tools_session::skill::SkillSource::Project => "project",
            }
            .into(),
        })
        .collect();
    (StatusCode::OK, Json(entries))
}

// =====================================================================
// 实时认知地图 SSE 流（EVOLUTION_PLAN §3.2 第一步）
// ---------------------------------------------------------------------
// 端点：`GET /api/cognitive/map/:sop_id/stream`
//
// 行为：
// 1. 客户端订阅后，server 立即推送一次当前 CogMap（如果存在）
// 2. 之后每 `poll_ms`（默认 500ms）轮询 `cognitive_maps`，
//    若 iteration 变化或 active_node 变化则推送 `update` 事件
// 3. 推送 `heartbeat` 事件保持连接活跃
// 4. 客户端断开则退出循环
//
// 端点位置与现有 `/api/cognitive/map/:sop_id` 互补：一次性查询用前者，
// 实时观察用后者。
