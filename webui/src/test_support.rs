#![cfg(test)]
//! 测试共享构造：最小 `AppState` 与表单请求助手。

use axum::body::Body;
use axum::http::{Request, StatusCode};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tokio::sync::{broadcast, RwLock};
use tower::ServiceExt;

use crate::router::app_with_token;
use crate::state::{AppState, MetricsCollector};

pub(crate) fn test_state() -> Arc<AppState> {
    let (event_tx, _) = broadcast::channel(64);
    Arc::new(AppState {
        bridge_url: "http://localhost:8080".into(),
        client: reqwest::Client::new(),
        event_tx,
        api_keys: Arc::new(RwLock::new(vec![])),
        metrics: Arc::new(RwLock::new(MetricsCollector::default())),
        auth_token: None,
        chaos_enabled: Arc::new(AtomicBool::new(false)),
        chaos_fault_probability: Arc::new(RwLock::new(0.1)),
        chaos_fault_count: Arc::new(RwLock::new(0)),
        workspace_id: None,
    })
}

// 共享助手：以 form-urlencoded 构造 POST 请求并读回响应体。
// 沿用本文件 `test_state` 的助手风格（无 `test_` 前缀、返回具体值）；
// 状态码与片段断言留在各测试薄包装里，强度不降。
pub(crate) async fn post_form_and_read_body(uri: &str, form_body: &str) -> (StatusCode, String) {
    let router = app_with_token("http://localhost:8080".into(), None);
    let resp = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(uri)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(form_body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let body = String::from_utf8(bytes.to_vec()).unwrap();
    (status, body)
}
