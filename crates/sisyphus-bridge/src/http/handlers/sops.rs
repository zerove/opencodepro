//! SOP 列表与增删改查处理器。

use super::super::types::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use sisyphus_types::graph::SOPGraphConfig;

pub(crate) async fn list_sops_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
) -> impl IntoResponse {
    let kernel = state.bridge.kernel();
    match kernel.execution_manager.list_sops(workspace.project_id.as_deref()).await {
        Ok(sops) => (StatusCode::OK, Json(sops)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn get_sop_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let kernel = state.bridge.kernel();
    let project_id = match workspace.project_id {
        Some(pid) => pid,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                "Missing X-Sisyphus-Workspace-Id header",
            )
                .into_response();
        },
    };
    match kernel.execution_manager.load_sop(&id, &project_id).await {
        Ok(sop) => {
            let config = SOPGraphConfig::from_graph(&sop).unwrap_or_default();
            (
                StatusCode::OK,
                Json(SopDetailResponse {
                    id,
                    name: "Sisyphus SOP".into(), // Name is not currently in SOPGraph
                    version: Some("1.0.0".into()),
                    config,
                }),
            )
                .into_response()
        },
        Err(e) => (StatusCode::NOT_FOUND, Json(e.to_string())).into_response(),
    }
}

pub(crate) async fn save_sop_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    Json(req): Json<SopSaveRequest>,
) -> impl IntoResponse {
    let project_id = match workspace.project_id {
        Some(pid) => pid,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                "Missing X-Sisyphus-Workspace-Id header",
            )
                .into_response();
        },
    };
    let sop_store = &state.bridge.kernel().execution_manager.sop_store;
    match sop_store.save_sop(&req.id, &project_id, &req.name, req.version, &req.config).await {
        Ok(_) => StatusCode::CREATED.into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_error(&e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn delete_sop_handler(
    State(state): State<RestApiState>,
    workspace: WorkspaceContext,
    Path(id): Path<String>,
) -> impl IntoResponse {
    let project_id = match workspace.project_id {
        Some(pid) => pid,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                "Missing X-Sisyphus-Workspace-Id header",
            )
                .into_response();
        },
    };
    let sop_store = &state.bridge.kernel().execution_manager.sop_store;
    match sop_store.delete_sop(&id, &project_id).await {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_error(&e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}
