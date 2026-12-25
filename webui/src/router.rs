//! 认证中间件与路由组装：公开路由、受保护路由与 CORS。
//!
//! 路由路径与 handler 绑定逐字保留，不在此改动 API 表面。

use axum::{
    http::StatusCode,
    middleware as axum_mw,
    routing::{get, post},
    Router,
};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{broadcast, RwLock};
use tower_http::cors::CorsLayer;
use tower_http::services::ServeDir;

use crate::api::{
    api_add_message, api_cluster_control_lease, api_cluster_status, api_create_session, api_dag,
    api_execute_sop, api_health, api_roadmap_dashboard, api_search, api_session_detail,
    api_sessions, api_skill_install, api_skill_list, api_sop_list, auth_validate,
};
use crate::htmx::{
    add_message_htmx, chaos_probability_htmx, chaos_status_htmx, chaos_toggle_htmx,
    cluster_control_lease_htmx, cluster_status_htmx, dag_htmx, dashboard_htmx, exec_result_htmx,
    roadmap_dashboard_htmx, session_detail_htmx, sessions_htmx, skill_install_htmx,
    skills_list_htmx, sop_list_htmx,
};
use crate::metrics::metrics_endpoint;
use crate::pages::{
    chaos_page, cluster_page, cogmap_page, dag_page, index, sessions_page, skills_page, sop_page,
};
use crate::state::{AppState, MetricsCollector};
use crate::streams::{dashboard_events_sse, sse_handler, ws_handler};

// ── 路由 ────────────────────────────────────

/// 认证中间件：检查 `Authorization: Bearer <token>` 与 State 中的 auth_token。
/// 未配置 token 时直接放行。
///
/// token 由 [`app_with_token`] 显式传入（[`AuthToken`] 作为中间件 State），
/// 不再从环境变量读取。此前中间件每请求都重读 `WEBUI_API_KEY`，这既冗余
/// （`app()` 已经读过一次），又让 token 藏在进程全局状态里——测试只能靠
/// `std::env::set_var` 改写它，而那正是并行执行下互相污染、且 panic 后
/// 永久残留的来源。
async fn auth_middleware(
    axum::extract::State(auth): axum::extract::State<AuthToken>,
    request: axum::http::Request<axum::body::Body>,
    next: axum::middleware::Next,
) -> Result<axum::http::Response<axum::body::Body>, (StatusCode, &'static str)> {
    let auth_token: Option<String> = auth.0.clone();
    if let Some(ref token) = auth_token {
        let header =
            request.headers().get("Authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
        let expected = format!("Bearer {}", token);
        if header != expected {
            return Err((StatusCode::UNAUTHORIZED, "Missing or invalid API key"));
        }
    }
    Ok(next.run(request).await)
}

/// 认证中间件的 State：只携带可选 token，与 [`AppState`] 解耦。
#[derive(Clone, Default)]
struct AuthToken(Option<String>);

pub fn app(bridge_url: String) -> Router {
    // 从环境变量读取可选认证 token。设置后，所有非公开路由
    // 需携带 `Authorization: Bearer <WEBUI_API_KEY>`。
    let auth_token: Option<String> = std::env::var("WEBUI_API_KEY").ok().filter(|s| !s.is_empty());
    let workspace_id: Option<String> =
        std::env::var("WEBUI_WORKSPACE_ID").ok().filter(|s| !s.is_empty());
    app_with_config(bridge_url, auth_token, workspace_id)
}

/// 与 [`app`] 相同，但认证 token 由调用方显式给出而非读环境变量。
///
/// 测试必须走这个入口。`app()` 读的是进程级 `WEBUI_API_KEY`，测试若要
/// 覆盖「已设置 token」与「未设置 token」两种情形就只能改写环境变量，
/// 而并行执行下这会互相污染，且某个断言 panic 会让清理语句被跳过、
/// 变量永久残留给后续测试——失败现场表现为「某个无关测试突然开始
/// 401」，极难归因。
pub fn app_with_token(bridge_url: String, auth_token: Option<String>) -> Router {
    app_with_config(bridge_url, auth_token, None)
}

/// 与 [`app_with_token`] 相同，并显式给出工作区标识。
///
/// 测试与嵌入式用法走这个入口：既不读进程环境变量，也能覆盖
/// `X-Sisyphus-Workspace-Id` 的行为。
pub fn app_with_config(
    bridge_url: String,
    auth_token: Option<String>,
    workspace_id: Option<String>,
) -> Router {
    // 先按 token 克隆出中间件 State，再把所有权交给 `AppState`。
    let auth_state = AuthToken(auth_token.clone());

    let (event_tx, _) = broadcast::channel(256);
    let state = Arc::new(AppState {
        bridge_url,
        client: reqwest::Client::new(),
        event_tx,
        api_keys: Arc::new(RwLock::new(vec![])),
        metrics: Arc::new(RwLock::new(MetricsCollector {
            uptime_start: Some(Instant::now()),
            ..Default::default()
        })),
        auth_token,
        chaos_enabled: Arc::new(AtomicBool::new(false)),
        chaos_fault_probability: Arc::new(RwLock::new(0.1)),
        chaos_fault_count: Arc::new(RwLock::new(0)),
        workspace_id,
    });

    // 公开路由：无需认证即可访问
    let public_routes = Router::new()
        .route("/events", get(sse_handler))
        .route("/htmx/dashboard-events", get(dashboard_events_sse))
        .route("/ws", get(ws_handler))
        .route("/metrics", get(metrics_endpoint))
        .nest_service("/static", ServeDir::new("static"));

    // 受保护路由：设置 WEBUI_API_KEY 时需要认证
    let protected_routes = Router::new()
        .route("/", get(index))
        .route("/sessions", get(sessions_page))
        .route("/dag", get(dag_page))
        .route("/sop", get(sop_page))
        .route("/skills", get(skills_page))
        .route("/chaos", get(chaos_page))
        .route("/cogmap", get(cogmap_page))
        .route("/htmx/dashboard", get(dashboard_htmx))
        .route(
            "/htmx/roadmap/dashboard/{project_id}",
            get(roadmap_dashboard_htmx),
        )
        .route("/htmx/sessions", get(sessions_htmx))
        .route("/htmx/session/{id}/detail", get(session_detail_htmx))
        .route("/htmx/dag", get(dag_htmx))
        .route("/htmx/sops", get(sop_list_htmx))
        .route("/htmx/skills", get(skills_list_htmx))
        .route("/htmx/exec", post(exec_result_htmx))
        .route("/htmx/session/{id}/messages", post(add_message_htmx))
        .route("/htmx/skills/install", post(skill_install_htmx))
        .route("/htmx/chaos/status", get(chaos_status_htmx))
        .route("/htmx/chaos/toggle", post(chaos_toggle_htmx))
        .route("/htmx/chaos/probability", post(chaos_probability_htmx))
        .route("/api/health", get(api_health))
        .route("/api/sessions", get(api_sessions).post(api_create_session))
        .route("/api/sessions/{id}", get(api_session_detail))
        .route("/api/sessions/{id}/messages", post(api_add_message))
        .route("/api/search", post(api_search))
        .route("/api/execute", post(api_execute_sop))
        .route("/api/sops", get(api_sop_list))
        .route("/api/sops/{id}/dag", get(api_dag))
        .route("/api/skills", get(api_skill_list))
        .route("/api/skills/install", post(api_skill_install))
        .route("/api/auth/validate", post(auth_validate))
        .route("/cluster", get(cluster_page))
        .route("/htmx/cluster/status", get(cluster_status_htmx))
        .route(
            "/htmx/cluster/control-lease",
            get(cluster_control_lease_htmx),
        )
        .route("/api/cluster/status", get(api_cluster_status))
        .route(
            "/api/cluster/control/leases/{key}",
            get(api_cluster_control_lease),
        )
        .route(
            "/api/roadmap/dashboard/{project_id}",
            get(api_roadmap_dashboard),
        )
        // 用 `from_fn_with_state` 而非 `from_fn`：token 作为中间件 State
        // 直接传入，不依赖请求 extensions——后者在 `.layer()` 先于
        // `with_state()` 调用时取不到值，会静默退化成「永不校验」。
        .layer(axum_mw::from_fn_with_state(auth_state, auth_middleware));

    Router::new()
        .merge(public_routes)
        .merge(protected_routes)
        .layer(CorsLayer::permissive())
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{header, Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn test_htmx_cluster_status_returns_html() {
        let router = app_with_token("http://localhost:8080".into(), None);
        let resp = router
            .oneshot(Request::builder().uri("/htmx/cluster/status").body(Body::empty()).unwrap())
            .await
            .unwrap();
        // bridge 不可达 → 渲染默认状态快照（200 + HTML 片段）。
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(body.contains("集群状态"), "body: {body}");
    }

    #[tokio::test]
    async fn test_htmx_cluster_control_lease_returns_html() {
        let router = app_with_token("http://localhost:8080".into(), None);
        let resp = router
            .oneshot(
                Request::builder()
                    .uri("/htmx/cluster/control-lease?key=lease:n3-quorum")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        // bridge 不可达 → 渲染默认租约快照（200 + HTML 片段）。
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(body.contains("控制面租约"), "body: {body}");
    }

    #[tokio::test]
    async fn test_cluster_page_serves() {
        let router = app_with_token("http://localhost:8080".into(), None);
        let resp = router
            .oneshot(Request::builder().uri("/cluster").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(body.contains("集群"), "body: {body}");
        assert!(body.contains("/htmx/cluster/status"), "body: {body}");
    }

    #[tokio::test]
    async fn test_router_index_serves_dashboard() {
        let router = app_with_token("http://localhost:8080".into(), None);
        let resp =
            router.oneshot(Request::builder().uri("/").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_router_metrics_endpoint() {
        let router = app_with_token("http://localhost:8080".into(), None);
        let resp = router
            .oneshot(Request::builder().uri("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(body.contains("sisyphus_requests_total"));
        assert!(body.contains("sisyphus_uptime_seconds"));
    }

    #[tokio::test]
    async fn test_router_auth_required_when_token_set() {
        let router = app_with_token(
            "http://localhost:8080".into(),
            Some("test-secret-key".into()),
        );

        // 无认证头 → 401
        let resp = router
            .clone()
            .oneshot(Request::builder().uri("/api/sessions").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 错误 token → 401
        let resp = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/sessions")
                    .header(header::AUTHORIZATION, "Bearer wrong-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // 正确 token → 200
        let resp = router
            .oneshot(
                Request::builder()
                    .uri("/api/sessions")
                    .header(header::AUTHORIZATION, "Bearer test-secret-key")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_router_events_public_no_auth() {
        // 未配置 token → 公开路由无需认证即可访问。
        let router = app_with_token("http://localhost:8080".into(), None);
        let resp = router
            .oneshot(Request::builder().uri("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// 守护用例：token 必须来自显式参数，而非进程级环境变量。
    ///
    /// 若把 `app_with_token(.., Some(t))` 换回读 `WEBUI_API_KEY`，
    /// 本用例与 `test_router_auth_required_when_token_set` 会同时失败。
    /// 这正是本次改动的核心断言——中间件与构造器都不再碰全局状态，
    /// 因此三个路由测试可以安全并行，不必靠互斥锁串行。
    #[tokio::test]
    async fn test_two_routers_with_different_tokens_are_independent() {
        let strict = app_with_token("http://localhost:8080".into(), Some("token-a".into()));
        let other = app_with_token("http://localhost:8080".into(), Some("token-b".into()));

        // token-a 不应被 token-b 放行
        let resp = strict
            .oneshot(
                Request::builder()
                    .uri("/api/sessions")
                    .header(header::AUTHORIZATION, "Bearer token-b")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // token-b 应放行 token-b
        let resp = other
            .oneshot(
                Request::builder()
                    .uri("/api/sessions")
                    .header(header::AUTHORIZATION, "Bearer token-b")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
}
