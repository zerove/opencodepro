//! JSON API 处理器：会话、搜索、执行、技能与集群只读端点。

use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use std::sync::Arc;

use crate::bridge::{
    add_message, create_session, execute_sop, fetch_cluster_status, fetch_control_lease,
    fetch_health, fetch_roadmap_dashboard, fetch_session_detail, fetch_sessions, fetch_skill_list,
    fetch_sop_detail, fetch_sop_ids, install_skill, layout_dag, search_memory,
};
use crate::state::AppState;
use crate::types::{
    AuthRequest, AuthResponse, ClusterStatus, ControlLease, DagGraph, ExecuteRequest,
    GoalExecuteResult, HealthResponse, MessageAddRequest, SearchRequest, SearchResult, Session,
    SessionCreateRequest, SessionDetail, SkillEntry, SkillInstallRequest,
};

// ── 认证 API ──────────────────────────────────

pub(crate) async fn auth_validate(
    State(state): State<Arc<AppState>>,
    Json(req): Json<AuthRequest>,
) -> Result<Json<AuthResponse>, StatusCode> {
    let keys = state.api_keys.read().await;
    let valid = keys.is_empty() || keys.contains(&req.api_key);
    Ok(Json(AuthResponse {
        valid,
        message: if valid { "authorized" } else { "unauthorized" }.into(),
    }))
}

// ── REST API 处理器 ─────────────────────────

pub(crate) async fn api_health(
    State(state): State<Arc<AppState>>,
) -> Result<Json<HealthResponse>, StatusCode> {
    Ok(Json(fetch_health(&state).await))
}

pub(crate) async fn api_sessions(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<Session>>, StatusCode> {
    Ok(Json(fetch_sessions(&state).await))
}

pub(crate) async fn api_session_detail(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<SessionDetail>, StatusCode> {
    Ok(Json(fetch_session_detail(&state, &id).await))
}

pub(crate) async fn api_create_session(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SessionCreateRequest>,
) -> Result<Json<Session>, StatusCode> {
    let session = create_session(&state, &req.name).await;
    state.metrics.write().await.sessions_created += 1;
    Ok(Json(session))
}

pub(crate) async fn api_add_message(
    State(state): State<Arc<AppState>>,
    Path(sid): Path<String>,
    Json(req): Json<MessageAddRequest>,
) -> Result<Json<SessionDetail>, (StatusCode, String)> {
    // 与 bridge 保持一致：返回更新后的会话详情（不是单条消息）。
    add_message(&state, &sid, &req.role, &req.content)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))
}

pub(crate) async fn api_search(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SearchRequest>,
) -> Result<Json<Vec<SearchResult>>, StatusCode> {
    state.metrics.write().await.search_queries += 1;
    Ok(Json(
        search_memory(&state, &req.query, req.top_k.unwrap_or(10)).await,
    ))
}

pub(crate) async fn api_execute_sop(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ExecuteRequest>,
) -> Result<Json<GoalExecuteResult>, (StatusCode, String)> {
    state.metrics.write().await.sop_executions += 1;
    let goal = req
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("执行 SOP: {}", req.sop_id));
    execute_sop(&state, &req.sop_id, &goal)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_GATEWAY, e))
}

pub(crate) async fn api_sop_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<String>>, StatusCode> {
    // 直通 bridge 契约：`GET /api/sops` 是 SOP ID 数组。
    Ok(Json(fetch_sop_ids(&state).await))
}

pub(crate) async fn api_dag(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<DagGraph>, StatusCode> {
    match fetch_sop_detail(&state, &id).await {
        Some(detail) => Ok(Json(layout_dag(&detail.config))),
        None => Err(StatusCode::NOT_FOUND),
    }
}

pub(crate) async fn api_skill_list(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<SkillEntry>>, StatusCode> {
    Ok(Json(fetch_skill_list(&state).await))
}

pub(crate) async fn api_skill_install(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SkillInstallRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    install_skill(&state, &req.skill_id).await.map_err(|e| (StatusCode::BAD_GATEWAY, e))?;
    Ok(Json(
        serde_json::json!({"status": "installed", "skill_id": req.skill_id}),
    ))
}

// 集群 / 控制面只读观测类型见 crate::types（结构性第十二批去重）。

pub(crate) async fn api_cluster_status(
    State(state): State<Arc<AppState>>,
) -> Result<Json<ClusterStatus>, StatusCode> {
    Ok(Json(fetch_cluster_status(&state).await))
}

pub(crate) async fn api_cluster_control_lease(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
) -> Result<Json<ControlLease>, StatusCode> {
    Ok(Json(fetch_control_lease(&state, &key).await))
}

pub(crate) async fn api_roadmap_dashboard(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    Ok(Json(fetch_roadmap_dashboard(&state, &project_id).await))
}
