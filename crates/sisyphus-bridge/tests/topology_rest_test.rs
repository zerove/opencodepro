//! `GET /api/topology` REST 测试：200 + `{nodes,updated_at}`，空数据返回 `nodes: []`，
//! 不 404，不造假节点。OpenAPI 门禁已覆盖；此处覆盖 handler/router wiring。

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use sisyphus_bridge::bridge_service::MySisyphusBridge;
use sisyphus_bridge::http::{build_router, RestApiState};
use sisyphus_tools_llm::metis::DummyLlmClient;
use sisyphus_types::Config;
use std::sync::{Arc, RwLock};
use tower::ServiceExt;

async fn app() -> Router {
    let mut config = Config::default();
    config.cache.database_url = "sqlite::memory:".to_string();
    config.sandbox.wasm_tools_dir = "tests/wasm_tools".to_string();
    config.llm.embedding.allow_dummy_embeddings = true;
    let shared_config = Arc::new(RwLock::new(config));

    let bridge = MySisyphusBridge::new(shared_config, Some(Arc::new(DummyLlmClient)), None)
        .await
        .expect("Failed to create bridge");

    build_router(RestApiState::new(Arc::new(bridge), std::env::temp_dir()))
}

#[tokio::test]
async fn get_api_topology_returns_200_nodes_and_updated_at() {
    let response = app()
        .await
        .oneshot(Request::builder().uri("/api/topology").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);

    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

    // TopologyListResponse { nodes, updated_at }
    assert!(body.get("nodes").and_then(|n| n.as_array()).is_some());
    assert!(body.get("updated_at").and_then(|t| t.as_u64()).is_some());

    // 没有 active execution / cognitive map 时返回空列表，而非 404 或假节点
    assert_eq!(body["nodes"].as_array().unwrap().len(), 0);
}
