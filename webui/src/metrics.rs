//! Prometheus 指标端点。

use axum::{
    extract::State,
    response::{IntoResponse, Response},
};
use std::sync::Arc;

use crate::state::AppState;

pub(crate) async fn metrics_endpoint(State(state): State<Arc<AppState>>) -> Response {
    let m = state.metrics.read().await;
    let body = format!(
        "# HELP sisyphus_requests_total Total HTTP requests\n# TYPE sisyphus_requests_total counter\nsisyphus_requests_total {}\n# HELP sisyphus_sessions_created Total sessions created\n# TYPE sisyphus_sessions_created counter\nsisyphus_sessions_created {}\n# HELP sisyphus_sop_executions Total SOP executions\n# TYPE sisyphus_sop_executions counter\nsisyphus_sop_executions {}\n# HELP sisyphus_search_queries Total search queries\n# TYPE sisyphus_search_queries counter\nsisyphus_search_queries {}\n# HELP sisyphus_uptime_seconds Server uptime\n# TYPE sisyphus_uptime_seconds gauge\nsisyphus_uptime_seconds {}\n",
        m.requests_total, m.sessions_created, m.sop_executions, m.search_queries, m.uptime_secs()
    );
    (
        [("Content-Type", "text/plain; version=0.0.4; charset=utf-8")],
        body,
    )
        .into_response()
}
