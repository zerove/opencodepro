//! 健康检查纯函数：深度健康检查的组件分类逻辑（ok/degraded/absent）。
//!
//! 自 `handlers` 拆出：`health_deep_assess` 从 `health_deep_handler` 提取，
//! 可在不启动 axum 路由与真实 `RestApiState` 的情况下单测。
//! 本模块不导入任何区外符号：路径与快照类型均以全限定名引用。

/// Pure logic for the deep health check: classify each component as
/// `ok` / `degraded` / `absent` and return a `(all_ok, components_map)` pair
/// ready to be serialized. Extracted from `health_deep_handler` so the
/// classification rules can be unit-tested without spinning up an axum
/// router and a real `RestApiState`.
pub(in super::super) fn health_deep_assess(
    session_db: &std::path::Path,
    shared_http_present: bool,
    token_budget: Option<&sisyphus_intel::token_budget::TokenBudgetSnapshot>,
) -> (bool, serde_json::Map<String, serde_json::Value>) {
    let mut components = serde_json::Map::new();
    let mut all_ok = true;

    // 1) Session DB: file 已存在 → ok；否则父目录存在 → ok；否则 degraded。
    let db_parent_exists = session_db.parent().is_some_and(|p| p.exists());
    let db_ok = session_db.exists() || db_parent_exists;
    components.insert(
        "session_db".into(),
        serde_json::json!({
            "status": if db_ok { "ok" } else { "degraded" },
            "path": session_db.display().to_string(),
        }),
    );
    all_ok &= db_ok;

    // 2) Shared HTTP client: 缺失在 CLI 模式下是预期的，不算降级。
    let http_status = if shared_http_present { "ok" } else { "absent" };
    components.insert(
        "shared_http".into(),
        serde_json::json!({ "status": http_status }),
    );

    // 3) Kernel handle: 构造时已注入，仅占位。
    let kernel_ok = true;
    components.insert(
        "kernel".into(),
        serde_json::json!({ "status": if kernel_ok { "ok" } else { "degraded" } }),
    );
    all_ok &= kernel_ok;
    // 4) Token budget（阶段 7.1 增强）：可选组件。
    // 无 cap（unbounded）→ ok；使用率 < 90% → ok；≥ 90% 或已耗尽 → degraded。
    if let Some(snap) = token_budget {
        let status = if snap.exhausted {
            "degraded"
        } else if let Some(cap) = snap.cap {
            let used_ratio = snap.usage as f64 / cap.max(1) as f64;
            if used_ratio >= 0.9 {
                "degraded"
            } else {
                "ok"
            }
        } else {
            "ok" // unbounded tracker
        };
        components.insert(
            "token_budget".into(),
            serde_json::json!({
                "status": status,
                "usage": snap.usage,
                "cap": snap.cap,
                "exhausted": snap.exhausted,
            }),
        );
        all_ok &= status == "ok";
    }

    (all_ok, components)
}
