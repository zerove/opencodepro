//! 工作区处理器。

use super::super::types::*;
use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};

pub(crate) async fn list_workspaces_handler(
    State(state): State<RestApiState>,
) -> impl IntoResponse {
    let workspaces = state.bridge.workspace_manager.list_workspaces().await;
    (StatusCode::OK, Json(workspaces)).into_response()
}

pub(crate) async fn create_workspace_handler(
    State(state): State<RestApiState>,
    Json(req): Json<CreateWorkspaceRequest>,
) -> impl IntoResponse {
    match state
        .bridge
        .workspace_manager
        .create_workspace(req.name, req.project_id, req.root_dir)
        .await
    {
        Ok(ws) => (StatusCode::CREATED, Json(ws)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn switch_workspace_handler(
    State(state): State<RestApiState>,
    Json(req): Json<SwitchWorkspaceRequest>,
) -> impl IntoResponse {
    match state.bridge.workspace_manager.switch_workspace(&req.id).await {
        Ok(_) => StatusCode::OK.into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn get_current_workspace_handler(
    State(state): State<RestApiState>,
) -> impl IntoResponse {
    match state.bridge.workspace_manager.get_current().await {
        Some(ws) => (StatusCode::OK, Json(ws)).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "No active workspace" })),
        )
            .into_response(),
    }
}
