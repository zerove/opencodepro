//! 提案审批与执行处理器。

use super::super::types::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use sisyphus_types::ToolExecutor;

pub(crate) async fn list_proposals_handler(
    State(state): State<RestApiState>,
    Path(project_id): Path<String>,
) -> impl IntoResponse {
    match state.bridge.kernel().roadmap_manager.proposal_manager().list_proposals(&project_id).await
    {
        Ok(proposals) => (StatusCode::OK, Json(ProposalListResponse { proposals })).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn get_proposal_handler(
    State(state): State<RestApiState>,
    Path((project_id, proposal_id)): Path<(String, String)>,
) -> impl IntoResponse {
    match state
        .bridge
        .kernel()
        .roadmap_manager
        .proposal_manager()
        .get_proposal(&project_id, &proposal_id)
        .await
    {
        Ok(Some(proposal)) => (StatusCode::OK, Json(proposal)).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Proposal not found" })),
        )
            .into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn approve_proposal_handler(
    State(state): State<RestApiState>,
    Json(req): Json<ProposalActionRequest>,
) -> impl IntoResponse {
    proposal_action(
        state,
        req,
        "approve",
        "Proposal approved",
        |manager, project_id, proposal_id, reviewer| {
            Box::pin(manager.approve_proposal(project_id, proposal_id, reviewer))
        },
    )
    .await
}

pub(crate) async fn reject_proposal_handler(
    State(state): State<RestApiState>,
    Json(req): Json<ProposalActionRequest>,
) -> impl IntoResponse {
    proposal_action(
        state,
        req,
        "reject",
        "Proposal rejected",
        |manager, project_id, proposal_id, reviewer| {
            Box::pin(manager.reject_proposal(project_id, proposal_id, reviewer))
        },
    )
    .await
}

async fn proposal_action<F>(
    state: RestApiState,
    req: ProposalActionRequest,
    action: &'static str,
    message: &'static str,
    operation: F,
) -> impl IntoResponse
where
    F: for<'a> FnOnce(
        &'a sisyphus_roadmap::proposal_manager::ProposalManager,
        &'a str,
        &'a str,
        &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), sisyphus_roadmap::RoadmapError>>
                + Send
                + 'a,
        >,
    >,
{
    let manager = state.bridge.kernel().roadmap_manager.proposal_manager();
    match operation(manager, &req.project_id, &req.proposal_id, &req.reviewer).await {
        Ok(_) => {
            // Log audit entry
            tracing::info!(
                project_id = %req.project_id,
                proposal_id = %req.proposal_id,
                reviewer = %req.reviewer,
                action = action,
                "{message}"
            );
            StatusCode::OK.into_response()
        },
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn execute_handler(
    State(state): State<RestApiState>,
    Json(req): Json<ExecuteRequest>,
) -> impl IntoResponse {
    let fuel = if req.fuel_limit > 0 {
        req.fuel_limit
    } else {
        state.bridge.default_fuel()
    };
    let args_bytes = req.args_json.into_bytes();
    match state
        .bridge
        .kernel()
        .execution_manager
        .tool_router
        .execute(&req.tool_id, args_bytes, fuel)
        .await
    {
        Ok(bytes) => {
            let result_str = String::from_utf8_lossy(&bytes).to_string();
            (
                StatusCode::OK,
                Json(ExecuteResponse {
                    status: "SUCCESS".into(),
                    result_json: result_str,
                }),
            )
        },
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(ExecuteResponse {
                status: format!("ERROR: {e}"),
                result_json: String::new(),
            }),
        ),
    }
}
