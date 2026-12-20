//! HTMX 局部片段处理器：仪表盘、会话、DAG、技能与混沌控制。

use axum::{
    extract::{Form, Path, Query, State},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::bridge::{
    add_message, execute_sop, fetch_cluster_status, fetch_control_lease, fetch_health,
    fetch_http_client_stats, fetch_roadmap_dashboard, fetch_session_detail, fetch_sessions,
    fetch_skill_list, fetch_sop_detail, fetch_sop_ids, install_skill, layout_dag, render_dag_svg,
};
use crate::state::AppState;
use crate::types::{MessageAddRequest, SkillInstallRequest};

// ── HTMX 局部处理器 ─────────────────────

pub(crate) async fn dashboard_htmx(State(state): State<Arc<AppState>>) -> Response {
    let (health, sessions, http_stats) = tokio::join!(
        fetch_health(&state),
        fetch_sessions(&state),
        fetch_http_client_stats(&state),
    );

    let http_stats_line = if http_stats.available {
        format!(
            "请求 {} / 错误 {} / 进行中 {} / shutdown {}",
            http_stats.requests_total,
            http_stats.errors_total,
            http_stats.in_flight,
            http_stats.shutdowns_total
        )
    } else {
        "不可用（未启用共享 HTTP 客户端）".to_string()
    };

    let html = format!(
        r#"<div class="stat"><span class="label">状态</span><span class="value status-{}">{}</span></div>
<div class="stat"><span class="label">版本</span><span class="value">{}</span></div>
<div class="stat"><span class="label">运行时间</span><span class="value">{}s</span></div>
<div class="stat"><span class="label">会话数</span><span class="value">{}</span></div>
<div class="stat"><span class="label">共享 HTTP</span><span class="value">{}</span></div>"#,
        if health.status == "ok" { "ok" } else { "err" },
        health.status,
        health.version,
        health.uptime_secs,
        sessions.len(),
        http_stats_line
    );

    Html(html).into_response()
}

pub(crate) async fn roadmap_dashboard_htmx(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<String>,
) -> Response {
    let data = fetch_roadmap_dashboard(&state, &project_id).await;
    let inner = if data.is_null() {
        r#"<div class="card"><h2>路线图仪表盘</h2><p class="muted">加载失败：bridge 不可达或接口错误。</p></div>"#.to_string()
    } else {
        let pretty = serde_json::to_string_pretty(&data).unwrap_or_else(|_| "{}".to_string());
        format!(
            r#"<div class="card"><h2>路线图仪表盘</h2><pre class="muted" style="white-space:pre-wrap;">{}</pre></div>"#,
            pretty
        )
    };
    Html(inner).into_response()
}

pub(crate) async fn sessions_htmx(State(state): State<Arc<AppState>>) -> Response {
    let sessions = fetch_sessions(&state).await;
    let mut html = String::from("<table class='session-table'><thead><tr><th>名称</th><th>消息数</th><th>更新时间</th><th>操作</th></tr></thead><tbody>");

    for s in &sessions {
        html.push_str(&format!(
            r#"<tr>
<td>{}</td>
<td>{}</td>
<td>{}</td>
<td><button class='btn-sm' hx-get='/htmx/session/{}/detail' hx-target='#session-detail'>查看</button></td>
</tr>"#,
            s.name,
            s.message_count,
            s.updated_at.as_deref().unwrap_or("-"),
            s.id
        ));
    }

    html.push_str("</tbody></table>");
    if sessions.is_empty() {
        html.push_str("<p class='muted'>暂无会话。</p>");
    }
    Html(html).into_response()
}

pub(crate) async fn session_detail_htmx(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> Response {
    let detail = fetch_session_detail(&state, &session_id).await;

    let mut html = format!(
        r#"<div class='card'><h2>{}</h2><div class='messages'>"#,
        detail.name
    );

    for msg in &detail.messages {
        let role_class = if msg.role == "user" {
            "user-msg"
        } else {
            "ai-msg"
        };
        html.push_str(&format!(
            r#"<div class='message {}'><div class='msg-role'>{}</div><div class='msg-content'>{}</div><div class='msg-meta'>{} tokens</div></div>"#,
            role_class, msg.role, msg.content, msg.estimated_tokens
        ));
    }

    html.push_str("</div></div>");
    html.push_str(&format!(
        r#"<div class='card'><h2>发送消息</h2>
<form hx-post='/htmx/session/{}/messages' hx-target='#session-detail' hx-swap='innerHTML'>
<textarea name='content' placeholder='输入消息...' rows='3'></textarea>
<input type='hidden' name='role' value='user'>
<button type='submit' style='margin-top:8px'>发送</button>
</form></div>"#,
        session_id
    ));

    Html(html).into_response()
}

pub(crate) async fn dag_htmx(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let sop_id = params.get("sop_id").map(|s| s.as_str()).unwrap_or("default");
    match fetch_sop_detail(&state, sop_id).await {
        Some(detail) => {
            let graph = layout_dag(&detail.config);
            let header = format!(
                "<p class='muted'>SOP {} v{} — {} 个节点（布局由服务端配置推导，非运行时状态）</p>",
                detail.id,
                detail.version.as_deref().unwrap_or("-"),
                detail.config.nodes.len()
            );
            Html(format!("{header}{}", render_dag_svg(&graph))).into_response()
        },
        None => Html(
            "<p class='muted'>无法加载 SOP：bridge 不可达、SOP 不存在，或缺少工作区标识（WEBUI_WORKSPACE_ID）。</p>"
                .to_string(),
        )
        .into_response(),
    }
}

pub(crate) async fn sop_list_htmx(State(state): State<Arc<AppState>>) -> Response {
    // 服务端 `GET /api/sops` 返回的是 SOP ID 字符串数组，没有名称/节点数。
    let sops = fetch_sop_ids(&state).await;
    let mut html = String::from(
        "<table class='session-table'><thead><tr><th>SOP ID</th><th>操作</th></tr></thead><tbody>",
    );
    for id in &sops {
        html.push_str(&format!(
            r#"<tr><td>{id}</td><td>
<button class='btn-sm' hx-get='/htmx/dag?sop_id={id}' hx-target='#dag-container' hx-swap='innerHTML'>DAG</button>
<button class='btn-sm btn-exec' hx-post='/htmx/exec' hx-vals='{{"sop_id":"{id}"}}' hx-include='#exec-goal' hx-target='#exec-result'>运行</button>
</td></tr>"#
        ));
    }
    html.push_str("</tbody></table>");
    if sops.is_empty() {
        html.push_str("<p class='muted'>暂无可用 SOP。</p>");
    }
    Html(html).into_response()
}

pub(crate) async fn skills_list_htmx(State(state): State<Arc<AppState>>) -> Response {
    // 服务端 `GET /api/skills` 返回 name/description/version/author/tags/source，
    // 没有 id/downloads/rating —— 旧模板的星级与下载量是凭空展示的。
    let skills = fetch_skill_list(&state).await;
    let mut html = String::from("<div class='skill-grid'>");
    for s in &skills {
        let tags = if s.tags.is_empty() {
            String::new()
        } else {
            format!("<p class='skill-author'>标签: {}</p>", s.tags.join(", "))
        };
        html.push_str(&format!(
            r#"<div class='skill-card'><h4>{}</h4><p class='muted'>{}</p>
<div class='skill-meta'><span>{}</span><span>{}</span></div>
<p class='skill-author'>作者 {} v{}</p>{}
</div>"#,
            s.name,
            s.description,
            s.source,
            s.tags.len(),
            s.author,
            s.version,
            tags
        ));
    }
    html.push_str("</div>");
    if skills.is_empty() {
        html.push_str("<p class='muted'>暂无可用技能。</p>");
    }
    Html(html).into_response()
}

/// HTMX 表单体（`application/x-www-form-urlencoded`）。
///
/// htmx 默认以 urlencoded 提交、`hx-vals` 也只是追加参数，不会改成 JSON；
/// 旧实现用 `Json<T>` 提取器，浏览器提交会直接 415。
#[derive(Deserialize)]
pub(crate) struct ExecuteForm {
    pub(crate) sop_id: String,
    #[serde(default)]
    pub(crate) goal: Option<String>,
}

pub(crate) async fn exec_result_htmx(
    State(state): State<Arc<AppState>>,
    Form(req): Form<ExecuteForm>,
) -> Response {
    let mut m = state.metrics.write().await;
    m.sop_executions += 1;
    drop(m);

    // 未填目标时用 SOP ID 组成一个明确目标（服务端要求非空 goal）。
    let goal = req
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("执行 SOP: {}", req.sop_id));

    match execute_sop(&state, &req.sop_id, &goal).await {
        Ok(r) => {
            let output =
                serde_json::to_string_pretty(&r.output).unwrap_or_else(|_| r.output.to_string());
            Html(format!(
                r#"<div class='exec-result status-ok'><h4>执行结果</h4>
<div class='stat'><span class='label'>SOP</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>目标</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>报告</span><span class='value'>{}</span></div>
<pre class='muted' style='white-space:pre-wrap;'>{}</pre></div>"#,
                req.sop_id, goal, r.report, output
            ))
            .into_response()
        },
        Err(e) => Html(format!(
            "<div class='exec-result status-err'>错误: {e}</div>"
        ))
        .into_response(),
    }
}

pub(crate) async fn add_message_htmx(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    Form(req): Form<MessageAddRequest>,
) -> Response {
    let _ = add_message(&state, &session_id, &req.role, &req.content).await;

    let event = serde_json::json!({"event_type": "message_added", "session_id": session_id});
    let _ = state.event_tx.send(serde_json::to_string(&event).unwrap_or_default());

    session_detail_htmx(State(state), Path(session_id)).await
}

pub(crate) async fn skill_install_htmx(
    State(state): State<Arc<AppState>>,
    Form(req): Form<SkillInstallRequest>,
) -> Response {
    // 必须真的打 bridge：旧实现只回一句「已安装」，从未发出请求。
    match install_skill(&state, &req.skill_id).await {
        Ok(()) => Html(format!(
            "<span class='installed'>已安装: {}</span>",
            req.skill_id
        ))
        .into_response(),
        Err(e) => Html(format!(
            "<span class='status-err'>安装失败 {}: {e}</span>",
            req.skill_id
        ))
        .into_response(),
    }
}

// ── 混沌 HTMX 处理器 ────────────────────

/// 返回混沌状态的 HTML 片段，显示启用/禁用状态、当前故障概率和故障总数。
pub(crate) async fn cluster_status_htmx(State(state): State<Arc<AppState>>) -> Response {
    let status = fetch_cluster_status(&state).await;
    let html = format!(
        r#"<div class='card'><h2>集群状态</h2>
<div class='stat'><span class='label'>enabled</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>cluster_name</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>control_plane.effective_armed</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>peers</span><span class='value'>{}</span></div>
</div>"#,
        status.enabled,
        status.cluster_name,
        status.control_plane.security.effective_armed,
        status.peers.len()
    );
    Html(html).into_response()
}

pub(crate) async fn cluster_control_lease_htmx(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let key = params.get("key").cloned().unwrap_or_else(|| "lease:n3-quorum".to_string());
    let lease = fetch_control_lease(&state, &key).await;
    Html(format!(
        r#"<div class='card'><h2>控制面租约</h2>
<div class='stat'><span class='label'>key</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>found</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>status_code</span><span class='value'>{}</span></div>
<div class='stat'><span class='label'>status_message</span><span class='value'>{}</span></div>
</div>"#,
        key, lease.found, lease.status_code, lease.status_message
    ))
    .into_response()
}

pub(crate) async fn chaos_status_htmx(State(state): State<Arc<AppState>>) -> Response {
    let enabled = state.chaos_enabled.load(Ordering::Relaxed);
    let prob = *state.chaos_fault_probability.read().await;
    let count = *state.chaos_fault_count.read().await;

    let status_label = if enabled { "运行中" } else { "已停止" };
    let status_class = if enabled { "status-ok" } else { "muted" };

    let html = format!(
        r#"<div class="stat"><span class="label">状态</span><span class="value {}">{}</span></div>
<div class="stat"><span class="label">故障概率</span><span class="value">{:.0}%</span></div>
<div class="stat"><span class="label">已注入故障</span><span class="value status-{}">{}</span></div>"#,
        status_class,
        status_label,
        prob * 100.0,
        if count > 0 { "err" } else { "ok" },
        count
    );
    Html(html).into_response()
}

/// 切换混沌开启/关闭。启用时，增加故障计数以模拟仪表盘可见的活跃故障注入。
pub(crate) async fn chaos_toggle_htmx(State(state): State<Arc<AppState>>) -> Response {
    let was_enabled = state.chaos_enabled.fetch_xor(true, Ordering::Relaxed);
    let now_enabled = !was_enabled;

    // 切换时模拟故障注入以提供视觉反馈
    if now_enabled {
        let mut count = state.chaos_fault_count.write().await;
        *count += 1;
    }

    // 广播混沌切换事件
    let event = serde_json::json!({
        "event_type": "chaos_toggle",
        "enabled": now_enabled,
        "timestamp_secs": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    });
    let _ = state.event_tx.send(serde_json::to_string(&event).unwrap_or_default());

    chaos_status_htmx(State(state)).await
}

/// 解析混沌概率参数（百分比，0-100）。
///
/// 缺失（`None`）静默默认 10；存在但解析失败时 warn 后仍默认 10；
/// 合法值钳制到 0-100。抽为纯函数便于直测四路。
pub(crate) fn chaos_probability_percent(raw: Option<&str>) -> f64 {
    match raw {
        None => 10.0,
        Some(v) => match v.parse::<f64>() {
            Ok(n) => n.clamp(0.0, 100.0),
            Err(e) => {
                let preview: String = v.chars().take(32).collect();
                tracing::warn!(
                    "chaos probability parse failed, defaulting to 10: value={preview:?} error={e}"
                );
                10.0
            },
        },
    }
}

/// 从滑块值 (0-100 整数) 设置混沌故障概率。
pub(crate) async fn chaos_probability_htmx(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> Response {
    let pct = chaos_probability_percent(params.get("probability").map(String::as_str));
    *state.chaos_fault_probability.write().await = pct / 100.0;

    chaos_status_htmx(State(state)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::app_with_token;
    use crate::test_support::{post_form_and_read_body, test_state};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use std::collections::HashMap;
    use std::sync::atomic::Ordering;
    use tower::ServiceExt;

    #[tokio::test]
    async fn test_chaos_status_htmx_initial_stopped() {
        let state = test_state();
        let resp = chaos_status_htmx(State(state.clone())).await;
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(html.contains("已停止"));
        assert!(html.contains("10%"));
        assert!(html.contains("0"));
    }

    #[tokio::test]
    async fn test_chaos_toggle_htmx_enables_and_increments() {
        let state = test_state();
        let resp = chaos_toggle_htmx(State(state.clone())).await;
        let _ = resp.into_response();
        assert!(state.chaos_enabled.load(Ordering::Relaxed));
        assert_eq!(*state.chaos_fault_count.read().await, 1);
    }

    #[tokio::test]
    async fn test_chaos_probability_htmx_sets_value() {
        let state = test_state();
        let mut params = HashMap::new();
        params.insert("probability".to_string(), "42".to_string());
        let resp = chaos_probability_htmx(State(state.clone()), Query(params)).await;
        let _ = resp.into_response();
        assert!((*state.chaos_fault_probability.read().await - 0.42).abs() < 1e-9);
    }

    #[tokio::test]
    async fn test_htmx_exec_accepts_form_encoded_body() {
        // htmx 提交的是 application/x-www-form-urlencoded（`hx-vals` 只是
        // 追加参数），旧实现用 Json<T> 提取器 → 415。现改 Form<T>，断言
        // 表单可进入到 handler 后因 bridge 不可达返回「错误」分支（而非 415）。
        let (status, body) =
            post_form_and_read_body("/htmx/exec", "sop_id=sop1&goal=analyze").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("exec-result"), "body: {body}");
    }

    #[tokio::test]
    async fn test_htmx_add_message_accepts_form_encoded_body() {
        let router = app_with_token("http://localhost:8080".into(), None);
        let resp = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/htmx/session/s1/messages")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from("role=user&content=hello"))
                    .unwrap(),
            )
            .await
            .unwrap();
        // bridge 不可达 → handler 重新渲染会话详情（不崩溃、不 415）。
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_htmx_skill_install_accepts_form_encoded_body() {
        // bridge 不可达 → install_skill 报错 → handler 渲染错误分支（200）。
        let (status, body) = post_form_and_read_body("/htmx/skills/install", "skill_id=sk1").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("sk1"), "body: {body}");
    }

    // ── 混沌概率纯助手 chaos_probability_percent ──
    // fetch_* 需起假 bridge 才能直测，本批如实标注链路缺口，仅直测纯助手。

    #[test]
    fn test_chaos_probability_percent_missing_defaults_10() {
        assert_eq!(chaos_probability_percent(None), 10.0);
    }

    #[test]
    fn test_chaos_probability_percent_bad_value_defaults_10() {
        assert_eq!(chaos_probability_percent(Some("abc")), 10.0);
        assert_eq!(chaos_probability_percent(Some("")), 10.0);
    }

    #[test]
    fn test_chaos_probability_percent_valid_value() {
        assert_eq!(chaos_probability_percent(Some("25")), 25.0);
        assert_eq!(chaos_probability_percent(Some("0")), 0.0);
        assert_eq!(chaos_probability_percent(Some("100")), 100.0);
    }

    #[test]
    fn test_chaos_probability_percent_out_of_range_clamped() {
        assert_eq!(chaos_probability_percent(Some("150")), 100.0);
        assert_eq!(chaos_probability_percent(Some("-5")), 0.0);
    }
}
