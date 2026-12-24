//! SSE 运维端点：Prometheus 指标与 SSE 健康检查。
//!
//! 从原 `sse_handlers` 单文件拆出（结构性第十一批，行为不变）
//! （`metrics_handler` 原以 `pub` 定义，公开性不变）。

use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde_json::json;

use crate::http::RestApiState;

/// Prometheus 文本格式指标端点 (GET /api/metrics)
///
/// 暴露：
/// - sisyphus_http_requests_total / errors_total / in_flight
/// - sisyphus_http_shutdowns_total
/// - 进程启动时间（uptime_seconds）
///
/// 格式遵循 Prometheus exposition format (0.0.4)：
/// <https://prometheus.io/docs/instrumenting/exposition_formats/>
///
/// 设计原则：
/// - 纯字符串拼接，**不**依赖 prometheus crate（保持轻量）
/// - 即使 shared_http 不可用（如手工 register 的 registry）也返回 200 + 全 0
/// - 进程启动时间在 handler 第一次构造时确定（每次请求相对便宜）
pub async fn metrics_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    (
        [("Content-Type", "text/plain; version=0.0.4; charset=utf-8")],
        metrics_text(&state).await,
    )
}

/// 共享 HTTP 客户端运行时统计（GET /api/http-client/stats）。
///
/// JSON 形式便于 WebUI/TUI 面板消费；Prometheus 抓取仍走 `/api/metrics`。
pub async fn http_client_stats_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let started_at: u64 = *state.metrics_started_at.read().await;
    let stats = state.http_stats.as_ref().map(|f| f()).unwrap_or_default();
    Json(json!({
        "available": state.http_stats.is_some(),
        "requests_total": stats.requests_total,
        "errors_total": stats.errors_total,
        "in_flight": stats.in_flight,
        "shutdowns_total": stats.shutdowns_total,
        "uptime_seconds": now.saturating_sub(started_at),
    }))
}

async fn metrics_text(state: &RestApiState) -> String {
    use std::fmt::Write as _;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // 进程启动时间（首次访问时固化）
    let started_at: u64 = *state.metrics_started_at.read().await;
    let uptime_secs = now.saturating_sub(started_at);

    // 拿 shared_http（如果 bridge 持有 ProviderRegistry 间接的）
    let stats = state.http_stats.as_ref().map(|f| f()).unwrap_or_default();

    // SSE 活跃连接数 = SSE_MAX_CONNECTIONS - 剩余许可
    let sse_max = crate::http::types::SSE_MAX_CONNECTIONS;
    let sse_active = sse_max.saturating_sub(state.sse_connection_limit.available_permits());

    // Chaos engineering 累计故障注入次数
    let chaos_total = state.bridge.chaos_fault_count();

    let mut out = String::with_capacity(1024);
    let _ = writeln!(
        out,
        "# HELP sisyphus_http_requests_total Total HTTP requests since process start"
    );
    let _ = writeln!(out, "# TYPE sisyphus_http_requests_total counter");
    let _ = writeln!(out, "sisyphus_http_requests_total {}", stats.requests_total);
    let _ = writeln!(
        out,
        "# HELP sisyphus_http_errors_total Total failed HTTP requests"
    );
    let _ = writeln!(out, "# TYPE sisyphus_http_errors_total counter");
    let _ = writeln!(out, "sisyphus_http_errors_total {}", stats.errors_total);
    let _ = writeln!(
        out,
        "# HELP sisyphus_http_in_flight Currently in-flight HTTP requests"
    );
    let _ = writeln!(out, "# TYPE sisyphus_http_in_flight gauge");
    let _ = writeln!(out, "sisyphus_http_in_flight {}", stats.in_flight);
    let _ = writeln!(
        out,
        "# HELP sisyphus_http_shutdowns_total Total graceful shutdown invocations"
    );
    let _ = writeln!(out, "# TYPE sisyphus_http_shutdowns_total counter");
    let _ = writeln!(
        out,
        "sisyphus_http_shutdowns_total {}",
        stats.shutdowns_total
    );
    let _ = writeln!(
        out,
        "# HELP sisyphus_uptime_seconds Process uptime in seconds"
    );
    let _ = writeln!(out, "# TYPE sisyphus_uptime_seconds gauge");
    let _ = writeln!(out, "sisyphus_uptime_seconds {}", uptime_secs);
    let _ = writeln!(
        out,
        "# HELP sisyphus_sse_connections_active Active SSE client connections"
    );
    let _ = writeln!(out, "# TYPE sisyphus_sse_connections_active gauge");
    let _ = writeln!(out, "sisyphus_sse_connections_active {}", sse_active);
    let _ = writeln!(
        out,
        "# HELP sisyphus_chaos_faults_total Total chaos engineering faults injected"
    );
    let _ = writeln!(out, "# TYPE sisyphus_chaos_faults_total counter");
    let _ = writeln!(out, "sisyphus_chaos_faults_total {}", chaos_total);

    // ── 认知循环 / 执行器子系统 ────────────────────────────────────
    // 这些量此前只能通过 /health/deep 的 JSON 或 /api/anomaly 查询，
    // 无法被 Prometheus 抓取。
    let kernel = state.bridge.kernel();
    let anomaly_entries = kernel.strategic_manager.anomaly_log.len();
    let budget = {
        // 立刻释放读锁，避免守卫跨越后续代码。
        let guard = kernel.strategic_manager.token_budget.read();
        guard.snapshot()
    };
    let (exec_limit, exec_available) = kernel
        .execution_manager
        .get_executor()
        .map(|ex| {
            (
                ex.configured_limit(),
                ex.concurrency_limit.available_permits(),
            )
        })
        .unwrap_or((0, 0));

    let _ = writeln!(
        out,
        "# HELP sisyphus_anomaly_log_entries Anomalies currently retained in the bounded anomaly log"
    );
    let _ = writeln!(out, "# TYPE sisyphus_anomaly_log_entries gauge");
    let _ = writeln!(out, "sisyphus_anomaly_log_entries {}", anomaly_entries);
    let _ = writeln!(
        out,
        "# HELP sisyphus_token_budget_usage Estimated tokens consumed by LLM stages"
    );
    let _ = writeln!(out, "# TYPE sisyphus_token_budget_usage gauge");
    let _ = writeln!(out, "sisyphus_token_budget_usage {}", budget.usage);
    let _ = writeln!(
        out,
        "# HELP sisyphus_token_budget_capped Whether a token budget cap is configured (1) or unbounded (0)"
    );
    let _ = writeln!(out, "# TYPE sisyphus_token_budget_capped gauge");
    let _ = writeln!(
        out,
        "sisyphus_token_budget_capped {}",
        if budget.cap.is_some() { 1 } else { 0 }
    );
    let _ = writeln!(
        out,
        "# HELP sisyphus_token_budget_exhausted Whether remaining budget is below the reserve threshold (1) or not (0)"
    );
    let _ = writeln!(out, "# TYPE sisyphus_token_budget_exhausted gauge");
    let _ = writeln!(
        out,
        "sisyphus_token_budget_exhausted {}",
        if budget.exhausted { 1 } else { 0 }
    );
    if let Some(cap) = budget.cap {
        let _ = writeln!(
            out,
            "# HELP sisyphus_token_budget_remaining Remaining tokens before the configured cap"
        );
        let _ = writeln!(out, "# TYPE sisyphus_token_budget_remaining gauge");
        let _ = writeln!(
            out,
            "sisyphus_token_budget_remaining {}",
            cap.saturating_sub(budget.usage)
        );
    }
    let _ = writeln!(
        out,
        "# HELP sisyphus_executor_concurrency_limit Configured node concurrency limit"
    );
    let _ = writeln!(out, "# TYPE sisyphus_executor_concurrency_limit gauge");
    let _ = writeln!(out, "sisyphus_executor_concurrency_limit {}", exec_limit);
    let _ = writeln!(
        out,
        "# HELP sisyphus_executor_available_permits Idle node slots in the executor semaphore"
    );
    let _ = writeln!(out, "# TYPE sisyphus_executor_available_permits gauge");
    let _ = writeln!(
        out,
        "sisyphus_executor_available_permits {}",
        exec_available
    );

    // 认知阶段全局快照（进程内聚合，不带 sop_id 标签，避免高基数）。
    // 与 /api/cognitive/stage-metrics 同源：sisyphus_metrics::cognitive_stage_snapshot()。
    let stage_snap = sisyphus_metrics::cognitive_stage_snapshot();
    let _ = writeln!(
        out,
        "# HELP sisyphus_cognitive_stage_executions_total Cognitive loop stage executions (global snapshot)"
    );
    let _ = writeln!(
        out,
        "# TYPE sisyphus_cognitive_stage_executions_total counter"
    );
    let _ = writeln!(
        out,
        "# HELP sisyphus_cognitive_stage_duration_seconds_total Cognitive loop stage duration seconds (global snapshot)"
    );
    let _ = writeln!(
        out,
        "# TYPE sisyphus_cognitive_stage_duration_seconds_total counter"
    );
    let _ = writeln!(
        out,
        "# HELP sisyphus_cognitive_stage_tokens_total Cognitive loop stage token usage (global snapshot)"
    );
    let _ = writeln!(out, "# TYPE sisyphus_cognitive_stage_tokens_total counter");
    for s in &stage_snap {
        let _ = writeln!(
            out,
            "sisyphus_cognitive_stage_executions_total{{stage=\"{}\"}} {}",
            s.stage, s.count
        );
        let _ = writeln!(
            out,
            "sisyphus_cognitive_stage_duration_seconds_total{{stage=\"{}\"}} {}",
            s.stage, s.duration_seconds_total
        );
        let _ = writeln!(
            out,
            "sisyphus_cognitive_stage_tokens_total{{stage=\"{}\"}} {}",
            s.stage, s.tokens_total
        );
    }

    out
}

/// SSE 端点健康检查
///
/// 附带重放缓冲指标：`buffered`/`capacity` 反映断线窗口占用，
/// `latest_id` 是当前最新全局序号（高 32 位 boot epoch + 低 32 位进程内序号），
/// `boot_epoch` 是本进程的 epoch（重启后变化，客户端可据此判断断点是否跨进程）。
pub async fn sse_health_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let replay = state.sse_broadcaster.replay();
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "service": "sse",
            "replay": {
                "buffered": replay.len(),
                "capacity": replay.capacity(),
                "latest_id": replay.latest_id(),
                "boot_epoch": replay.boot_epoch(),
            }
        })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::sse_handlers::test_support::{custom_with_goal, make_test_state};
    use std::sync::Arc;

    /// 健康检查暴露重放窗口指标（buffered/capacity/latest_id）。
    #[tokio::test]
    async fn test_sse_health_reports_replay_stats() {
        let state = make_test_state(None).await;
        let epoch = state.sse_broadcaster.boot_epoch();
        let published = state.sse_broadcaster.publish(custom_with_goal("x", "goal-health"));

        let resp = sse_health_handler(State(state)).await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 16384).await.expect("读取响应体");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("JSON 响应");
        assert_eq!(json["replay"]["buffered"], 1);
        assert_eq!(json["replay"]["latest_id"], published.id);
        assert_eq!(json["replay"]["boot_epoch"], epoch);
        assert!(
            json["replay"]["capacity"].as_u64().unwrap_or(0) > 0,
            "容量应为正数：{json}"
        );
    }

    #[tokio::test]
    async fn test_metrics_handler_without_shared_http() {
        // 当 shared_http = None，应返回全 0 + 进程 uptime
        let state = make_test_state(None).await;
        let resp = metrics_handler(State(state)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 16384).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        // 即使没有 shared_http 也要有所有 5 个指标（值 0）
        assert!(text.contains("sisyphus_http_requests_total 0"), "{text}");
        assert!(text.contains("sisyphus_http_errors_total 0"), "{text}");
        assert!(text.contains("sisyphus_http_in_flight 0"), "{text}");
        assert!(text.contains("sisyphus_http_shutdowns_total 0"), "{text}");
        assert!(text.contains("sisyphus_uptime_seconds"), "{text}");
        // Content-Type 应为 prometheus 文本格式
        assert!(
            text.contains("# TYPE sisyphus_http_requests_total counter"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn test_metrics_handler_increments_after_request() {
        // shared_http 注入后，stats 仍为 0 (无实际请求); 主要验证"读到" 不是 panic
        use sisyphus_tools_llm::http_client::{SharedHttpClient, SharedHttpClientConfig};
        let cfg = SharedHttpClientConfig::default();
        let client = Arc::new(SharedHttpClient::new(cfg).expect("构造 client"));
        let reader = {
            let client = client.clone();
            Arc::new(move || client.stats())
                as Arc<dyn Fn() -> sisyphus_types::HttpClientStats + Send + Sync>
        };
        let state = make_test_state(Some(reader)).await;
        let resp = metrics_handler(State(state)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 16384).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        // 计数器仍是 0 (没人发过请求)
        assert!(text.contains("sisyphus_http_requests_total 0"), "{text}");
        // 启动时间应已固化（> 0 unix 时间）
        let started_at_line =
            text.lines().find(|l| l.starts_with("sisyphus_uptime_seconds")).expect("uptime line");
        // uptime 应是合理正数（< 几小时）
        let secs: u64 = started_at_line.split_whitespace().last().unwrap().parse().unwrap();
        assert!(secs < 86_400, "uptime 看起来不真实: {secs}");
    }

    #[tokio::test]
    async fn test_http_client_stats_handler_reports_shared_stats() {
        use sisyphus_tools_llm::http_client::{SharedHttpClient, SharedHttpClientConfig};
        let cfg = SharedHttpClientConfig::default();
        let client = Arc::new(SharedHttpClient::new(cfg).expect("构造 client"));
        let reader = {
            let client = client.clone();
            Arc::new(move || client.stats())
                as Arc<dyn Fn() -> sisyphus_types::HttpClientStats + Send + Sync>
        };
        let state = make_test_state(Some(reader)).await;
        let resp = http_client_stats_handler(State(state)).await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).expect("JSON 响应");
        assert_eq!(json["available"], true);
        assert_eq!(json["requests_total"], 0);
        assert_eq!(json["errors_total"], 0);
        assert_eq!(json["in_flight"], 0);
        assert_eq!(json["shutdowns_total"], 0);
        assert!(json["uptime_seconds"].as_u64().is_some());
    }

    #[tokio::test]
    async fn test_http_client_stats_handler_without_shared_http() {
        let state = make_test_state(None).await;
        let resp = http_client_stats_handler(State(state)).await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 16384).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).expect("JSON 响应");
        assert_eq!(json["available"], false);
        assert_eq!(json["requests_total"], 0);
        assert_eq!(json["errors_total"], 0);
        assert_eq!(json["in_flight"], 0);
        assert_eq!(json["shutdowns_total"], 0);
    }

    #[tokio::test]
    async fn test_metrics_handler_exposes_sse_and_chaos() {
        // 验证两个新增指标均存在且语义正确：
        // - sisyphus_sse_connections_active: 初始 0（无客户端）
        // - sisyphus_chaos_faults_total: 初始 0 (MySisyphusBridge::chaos_fault_count)
        let state = make_test_state(None).await;
        let resp = metrics_handler(State(state)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 16384).await.unwrap();
        let text = String::from_utf8_lossy(&body);

        // SSE 活跃连接 — 初始应为 0
        let sse_line = text
            .lines()
            .find(|l| l.starts_with("sisyphus_sse_connections_active"))
            .expect("sse line");
        let sse_active: u64 = sse_line.split_whitespace().last().unwrap().parse().unwrap();
        assert_eq!(sse_active, 0, "初始 SSE 连接数应为 0");

        // 认知阶段快照（全局，4 个阶段）
        assert!(
            text.contains("sisyphus_cognitive_stage_executions_total{stage=\"predict\"}"),
            "{text}"
        );
        assert!(
            text.contains("sisyphus_cognitive_stage_duration_seconds_total{stage=\"reflect\"}"),
            "{text}"
        );
        assert!(
            text.contains("sisyphus_cognitive_stage_tokens_total{stage=\"evolve\"}"),
            "{text}"
        );

        // Chaos 计数 — 初始应为 0
        let chaos_line = text
            .lines()
            .find(|l| l.starts_with("sisyphus_chaos_faults_total"))
            .expect("chaos line");
        let chaos_total: u64 = chaos_line.split_whitespace().last().unwrap().parse().unwrap();
        assert_eq!(chaos_total, 0, "初始 chaos count 应为 0");

        // TYPE 注释齐全（Prometheus 规范）
        assert!(
            text.contains("# TYPE sisyphus_sse_connections_active gauge"),
            "{text}"
        );
        assert!(
            text.contains("# TYPE sisyphus_chaos_faults_total counter"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn test_metrics_handler_exports_nonzero_cognitive_stage_snapshot() {
        // 直接记录阶段指标（全局计数器），验证 /api/metrics 导出非零快照。
        sisyphus_metrics::record_cognitive_stage("sop-prom-smoke", "predict", 0.123);
        sisyphus_metrics::record_cognitive_stage_tokens("sop-prom-smoke", "reflect", 77);

        let state = make_test_state(None).await;
        let resp = metrics_handler(State(state)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 16384).await.unwrap();
        let text = String::from_utf8_lossy(&body);

        let predict_count = text
            .lines()
            .find(|l| l.starts_with("sisyphus_cognitive_stage_executions_total{stage=\"predict\"}"))
            .and_then(|l| l.split_whitespace().last())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        assert!(predict_count >= 1, "predict count should be >=1: {text}");

        let reflect_tokens = text
            .lines()
            .find(|l| l.starts_with("sisyphus_cognitive_stage_tokens_total{stage=\"reflect\"}"))
            .and_then(|l| l.split_whitespace().last())
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        assert!(
            reflect_tokens >= 77,
            "reflect tokens should be >=77: {text}"
        );
    }
}
