#![cfg(test)]
//! SSE 测试共享构造：最小 `RestApiState` 与常用事件助手。
//!
//! 原单文件测试模块内的 `make_test_state` 与 `custom_with_goal`
//! 下沉至此，供 `core` 与 `ops` 子模块测试共用，避免复制。

use serde_json::json;

use crate::http::{sse_handlers::SseEvent, RestApiState};
use std::sync::Arc;

pub(crate) fn custom_with_goal(event_type: &str, goal_id: &str) -> SseEvent {
    SseEvent::Custom {
        event_type: event_type.to_string(),
        payload: json!({ "goal_id": goal_id }),
        timestamp: jiff::Timestamp::now(),
    }
}

/// 构造一个最小 RestApiState 供 SSE 测试使用
pub(crate) async fn make_test_state(
    http_stats: Option<Arc<dyn Fn() -> sisyphus_types::HttpClientStats + Send + Sync>>,
) -> RestApiState {
    use crate::bridge_service::MySisyphusBridge;
    use sisyphus_types::Config;
    use std::sync::Arc as StdArc;
    use std::sync::RwLock as StdRwLock;
    // 构造一个允许 dummy embedding 的 minimal bridge。
    // 默认 Config 的 embedding provider = "dummy" + 不允许，
    // 桥接初始化会 panic，这里手动开启。
    let mut cfg = Config::default();
    cfg.llm.embedding.allow_dummy_embeddings = true;
    // 并行单测共用默认文件库会互相踩 SQLite 初始化/迁移；用独立内存库隔离。
    cfg.cache.database_url = "sqlite::memory:".to_string();
    let cfg = StdArc::new(StdRwLock::new(cfg));
    let bridge = Arc::new(MySisyphusBridge::new(cfg, None, None).await.expect("构造 test bridge"));
    let state = RestApiState::new(bridge, std::path::PathBuf::from("/tmp"));
    match http_stats {
        Some(p) => state.with_http_stats(p),
        None => state,
    }
}
