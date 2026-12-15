//! 路线图与项目成本处理器。

use super::super::types::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};

pub(crate) async fn roadmap_project_handler(
    State(state): State<RestApiState>,
    method: axum::http::Method,
    Path(id): Path<String>,
    payload: Option<Json<CreateProjectRequest>>,
) -> impl IntoResponse {
    let rm = &state.bridge.kernel().roadmap_manager;
    match method {
        axum::http::Method::GET => match rm.get_project(&id).await {
            Ok(Some(p)) => (StatusCode::OK, Json(p)).into_response(),
            Ok(None) => StatusCode::NOT_FOUND.into_response(),
            Err(e) => (
                crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
                Json(e.to_string()),
            )
                .into_response(),
        },
        axum::http::Method::POST => {
            let Some(Json(req)) = payload else {
                return (StatusCode::BAD_REQUEST, "Missing payload").into_response();
            };
            match rm.create_project(&req.id, &req.name, &req.description).await {
                Ok(p) => (StatusCode::CREATED, Json(p)).into_response(),
                Err(e) => (
                    crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
                    Json(e.to_string()),
                )
                    .into_response(),
            }
        },
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

pub(crate) async fn roadmap_milestone_handler(
    State(state): State<RestApiState>,
    Json(req): Json<AddMilestoneRequest>,
) -> impl IntoResponse {
    match state.bridge.kernel().roadmap_manager.add_milestone(&req.project_id, req.milestone).await
    {
        Ok(_) => StatusCode::CREATED.into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn roadmap_phase_handler(
    State(state): State<RestApiState>,
    Json(req): Json<AddPhaseRequest>,
) -> impl IntoResponse {
    match state
        .bridge
        .kernel()
        .roadmap_manager
        .add_phase(&req.project_id, &req.milestone_id, req.phase)
        .await
    {
        Ok(_) => StatusCode::CREATED.into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn roadmap_goal_handler(
    State(state): State<RestApiState>,
    Path(goal_id): Path<String>,
    method: axum::http::Method,
    payload: Option<Json<UpdateGoalStatusRequest>>,
) -> impl IntoResponse {
    let rm = &state.bridge.kernel().roadmap_manager;
    match method {
        axum::http::Method::PATCH => {
            let Some(Json(req)) = payload else {
                return (StatusCode::BAD_REQUEST, "Missing payload").into_response();
            };
            match rm
                .update_goal_status(
                    &req.project_id,
                    &req.milestone_id,
                    &req.phase_id,
                    &goal_id,
                    req.status,
                )
                .await
            {
                Ok(_) => StatusCode::OK.into_response(),
                Err(e) => (
                    crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
                    Json(e.to_string()),
                )
                    .into_response(),
            }
        },
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

pub(crate) async fn roadmap_health_handler(
    State(state): State<RestApiState>,
    Path(project_id): Path<String>,
) -> impl IntoResponse {
    match state.bridge.kernel().roadmap_manager.evaluate_health(&project_id).await {
        Ok(health) => (StatusCode::OK, Json(health)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

// --- Roadmap Dashboard Handler ---

/// Aggregate a project's roadmap dashboard view: project metadata,
/// milestone/phase/goal structure, computed progress, and health snapshot.
///
/// Web dashboard 前端一次拉齐「项目 + 里程碑 + 进度 + 健康」四个信号，
/// 替代前端自行跨端点拼装。
pub(crate) async fn roadmap_dashboard_handler(
    State(state): State<RestApiState>,
    Path(project_id): Path<String>,
) -> impl IntoResponse {
    let rm = &state.bridge.kernel().roadmap_manager;
    let project = match rm.get_project(&project_id).await {
        Ok(Some(p)) => p,
        Ok(None) => return StatusCode::NOT_FOUND.into_response(),
        Err(e) => {
            return (
                crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
                Json(e.to_string()),
            )
                .into_response();
        },
    };

    let milestones = project.roadmap.milestones.clone();
    let progress = rm.calculate_progress(&project_id).await.unwrap_or(0.0);
    let health = rm.evaluate_health(&project_id).await.ok();

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "project": project,
            "milestones": milestones,
            "progress": progress,
            "health": health,
        })),
    )
        .into_response()
}

// --- Roadmap Prediction Handlers ---

pub(crate) async fn predict_completion_handler(
    State(state): State<RestApiState>,
    Json(req): Json<PredictCompletionRequest>,
) -> impl IntoResponse {
    match state.bridge.kernel().roadmap_manager.predict_completion_time(&req.project_id).await {
        Ok(prediction) => (StatusCode::OK, Json(prediction)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn check_delay_alerts_handler(
    State(state): State<RestApiState>,
    Json(req): Json<CheckDelayAlertsRequest>,
) -> impl IntoResponse {
    match state
        .bridge
        .kernel()
        .roadmap_manager
        .check_delay_alerts(&req.project_id, req.threshold_multiplier)
        .await
    {
        Ok(alerts) => (StatusCode::OK, Json(DelayAlertsResponse { alerts })).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

// --- Strategic Proposal Handlers ---

pub(crate) async fn project_costs_handler(
    State(state): State<RestApiState>,
    Json(req): Json<ProjectCostsRequest>,
) -> impl IntoResponse {
    match state
        .bridge
        .kernel()
        .roadmap_manager
        .project_costs(&req.project_id, req.total_goals, req.completed_goals)
        .await
    {
        Ok(projection) => (StatusCode::OK, Json(projection)).into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn find_bottlenecks_handler(
    State(state): State<RestApiState>,
    Json(req): Json<FindBottlenecksRequest>,
) -> impl IntoResponse {
    match state.bridge.kernel().roadmap_manager.find_bottlenecks(&req.project_id).await {
        Ok(bottlenecks) => (
            StatusCode::OK,
            Json(FindBottlenecksResponse { bottlenecks }),
        )
            .into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn suggest_parallel_execution_handler(
    State(state): State<RestApiState>,
    Json(req): Json<SuggestParallelExecutionRequest>,
) -> impl IntoResponse {
    match state.bridge.kernel().roadmap_manager.suggest_parallel_execution(&req.project_id).await {
        Ok(opportunities) => (
            StatusCode::OK,
            Json(SuggestParallelExecutionResponse { opportunities }),
        )
            .into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

pub(crate) async fn estimate_goal_resources_handler(
    State(state): State<RestApiState>,
    Json(req): Json<EstimateGoalResourcesRequest>,
) -> impl IntoResponse {
    match state
        .bridge
        .kernel()
        .roadmap_manager
        .estimate_goal_resources(&req.project_id, &req.goal_ids)
        .await
    {
        Ok(estimates) => (
            StatusCode::OK,
            Json(EstimateGoalResourcesResponse { estimates }),
        )
            .into_response(),
        Err(e) => (
            crate::http::handlers_platform::status_for_typed(Some(&e), &e.to_string()),
            Json(e.to_string()),
        )
            .into_response(),
    }
}

// --- Strategic Proposal Handlers ---
