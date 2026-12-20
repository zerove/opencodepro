//! 对 bridge 的客户端访问：统一附加工作区头并解析契约响应。

use crate::state::AppState;
use crate::types::{
    ClusterStatus, ControlLease, DagEdge, DagGraph, DagNode, GoalExecuteResult, HealthResponse,
    HttpClientStatsResponse, SearchResult, Session, SessionDetail, SkillEntry, SopDetail,
    SopGraphConfig,
};

// ── Bridge 客户端辅助函数 ─────────────────────
//
// 所有对 bridge 的读写都经 `bridge_get`/`bridge_post`，以便统一附加
// `X-Sisyphus-Workspace-Id`：`GET /api/sops/{id}` 等服务端按工作区隔离的
// 端点缺少该头会直接返回 400。

/// `X-Sisyphus-Workspace-Id` 请求头（服务端 `WorkspaceContext` 读取）。
pub(crate) const WORKSPACE_HEADER: &str = "X-Sisyphus-Workspace-Id";

pub(crate) fn bridge_get(state: &AppState, path: &str) -> reqwest::RequestBuilder {
    let rb = state.client.get(format!("{}{path}", state.bridge_url));
    match &state.workspace_id {
        Some(ws) => rb.header(WORKSPACE_HEADER, ws),
        None => rb,
    }
}

pub(crate) fn bridge_post(state: &AppState, path: &str) -> reqwest::RequestBuilder {
    let rb = state.client.post(format!("{}{path}", state.bridge_url));
    match &state.workspace_id {
        Some(ws) => rb.header(WORKSPACE_HEADER, ws),
        None => rb,
    }
}

pub(crate) async fn fetch_health(state: &AppState) -> HealthResponse {
    match bridge_get(state, "/health").send().await {
        Ok(r) => r.json::<HealthResponse>().await.unwrap_or(HealthResponse {
            status: "unreachable".into(),
            version: "unknown".into(),
            uptime_secs: 0,
        }),
        Err(_) => HealthResponse {
            status: "unreachable".into(),
            version: "unknown".into(),
            uptime_secs: 0,
        },
    }
}

pub(crate) async fn fetch_http_client_stats(state: &AppState) -> HttpClientStatsResponse {
    match bridge_get(state, "/api/http-client/stats").send().await {
        Ok(r) => r.json::<HttpClientStatsResponse>().await.unwrap_or_default(),
        Err(_) => HttpClientStatsResponse::default(),
    }
}

pub(crate) async fn fetch_roadmap_dashboard(
    state: &AppState,
    project_id: &str,
) -> serde_json::Value {
    match bridge_get(state, &format!("/api/roadmap/dashboard/{project_id}")).send().await {
        Ok(r) => r.json::<serde_json::Value>().await.unwrap_or(serde_json::Value::Null),
        Err(_) => serde_json::Value::Null,
    }
}

pub(crate) async fn fetch_sessions(state: &AppState) -> Vec<Session> {
    match bridge_get(state, "/api/sessions").send().await {
        Ok(r) => r.json::<Vec<Session>>().await.unwrap_or_default(),
        Err(_) => vec![],
    }
}

pub(crate) fn unknown_session_detail(id: &str) -> SessionDetail {
    SessionDetail {
        id: id.into(),
        name: "unknown".into(),
        message_count: 0,
        created_at: String::new(),
        updated_at: String::new(),
        messages: vec![],
    }
}

pub(crate) async fn fetch_session_detail(state: &AppState, id: &str) -> SessionDetail {
    match bridge_get(state, &format!("/api/sessions/{id}")).send().await {
        Ok(r) => r.json::<SessionDetail>().await.unwrap_or_else(|_| unknown_session_detail(id)),
        Err(_) => unknown_session_detail(id),
    }
}

/// 服务端 `POST /api/sessions` 返回 `SessionDetail`（不是列表条目）。
pub(crate) fn session_from_detail(detail: SessionDetail, fallback_name: &str) -> Session {
    Session {
        id: detail.id,
        name: if detail.name.is_empty() {
            fallback_name.into()
        } else {
            detail.name
        },
        message_count: detail.message_count,
        created_at: Some(detail.created_at).filter(|s| !s.is_empty()),
        updated_at: Some(detail.updated_at).filter(|s| !s.is_empty()),
        parent_session_id: None,
    }
}

pub(crate) async fn create_session(state: &AppState, name: &str) -> Session {
    match bridge_post(state, "/api/sessions").json(&serde_json::json!({"name": name})).send().await
    {
        Ok(r) => match r.json::<SessionDetail>().await {
            Ok(detail) => session_from_detail(detail, name),
            Err(_) => session_from_detail(unknown_session_detail("unknown"), name),
        },
        Err(_) => session_from_detail(unknown_session_detail("unknown"), name),
    }
}

pub(crate) fn format_bridge_error(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        let err = v.get("error").and_then(|x| x.as_str()).unwrap_or(body).to_string();
        if let Some(hint) = v.get("hint").and_then(|x| x.as_str()) {
            return format!("HTTP {status}: {err} (hint: {hint})");
        }
        return format!("HTTP {status}: {err}");
    }
    format!("HTTP {status}: {body}")
}

/// `POST /api/sessions/{id}/messages` 返回更新后的 `SessionDetail`。
pub(crate) async fn add_message(
    state: &AppState,
    sid: &str,
    role: &str,
    content: &str,
) -> Result<SessionDetail, String> {
    let resp = bridge_post(state, &format!("/api/sessions/{sid}/messages"))
        .json(&serde_json::json!({"role": role, "content": content}))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format_bridge_error(status, &body));
    }
    resp.json::<SessionDetail>().await.map_err(|e| e.to_string())
}

pub(crate) async fn search_memory(
    state: &AppState,
    query: &str,
    top_k: usize,
) -> Vec<SearchResult> {
    match bridge_post(state, "/api/vector/search")
        .json(&serde_json::json!({"query": query, "top_k": top_k}))
        .send()
        .await
    {
        Ok(r) => r.json::<Vec<SearchResult>>().await.unwrap_or_default(),
        Err(_) => vec![],
    }
}

/// 通过 SOP 执行认知目标（`POST /api/execute/goal`）。
///
/// 注意：`POST /api/execute` 是**工具**执行端点（`tool_id`/`args_json`），
/// 旧实现把 SOP 执行打到那里，请求体会被服务端拒绝。
pub(crate) async fn execute_sop(
    state: &AppState,
    sop_id: &str,
    goal: &str,
) -> Result<GoalExecuteResult, String> {
    let resp = bridge_post(state, "/api/execute/goal")
        .json(&serde_json::json!({"sop_id": sop_id, "goal": goal}))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format_bridge_error(status, &body));
    }
    resp.json::<GoalExecuteResult>().await.map_err(|e| e.to_string())
}

/// 可用的 SOP ID 列表（服务端返回字符串数组）。
pub(crate) async fn fetch_sop_ids(state: &AppState) -> Vec<String> {
    match bridge_get(state, "/api/sops").send().await {
        Ok(r) => match r.json::<Vec<String>>().await {
            Ok(ids) => ids,
            Err(e) => {
                tracing::warn!("fetch_sop_ids: bridge response JSON parse failed: {e}");
                vec![]
            },
        },
        Err(e) => {
            tracing::warn!("fetch_sop_ids: bridge request failed: {e}");
            vec![]
        },
    }
}

/// 单个 SOP 详情（`GET /api/sops/{id}`）。
pub(crate) async fn fetch_sop_detail(state: &AppState, sop_id: &str) -> Option<SopDetail> {
    let resp = match bridge_get(state, &format!("/api/sops/{sop_id}")).send().await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("fetch_sop_detail: sop_id={sop_id} bridge request failed: {e}");
            return None;
        },
    };
    if !resp.status().is_success() {
        let status = resp.status();
        tracing::warn!(
            "fetch_sop_detail: sop_id={sop_id} bridge returned non-success status: {status}"
        );
        return None;
    }
    match resp.json::<SopDetail>().await {
        Ok(detail) => Some(detail),
        Err(e) => {
            tracing::warn!(
                "fetch_sop_detail: sop_id={sop_id} bridge response JSON parse failed: {e}"
            );
            None
        },
    }
}

/// 把 `SOPGraphConfig` 铺成固定网格布局（服务端不提供坐标）。
///
/// 纯函数：节点按索引以 4 列网格排布，边按索引映射；未知索引的边被丢弃，
/// 而不是画到 (0,0)。
pub(crate) fn layout_dag(config: &SopGraphConfig) -> DagGraph {
    const NODE_W: f64 = 120.0;
    const NODE_H: f64 = 40.0;
    const GAP_X: f64 = 40.0;
    const GAP_Y: f64 = 40.0;
    const COLS: usize = 4;

    let nodes: Vec<DagNode> = config
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| DagNode {
            id: i.to_string(),
            label: format!("{} ({})", n.name, n.kind_label()),
            status: "pending".to_string(),
            x: 20.0 + (i % COLS) as f64 * (NODE_W + GAP_X),
            y: 20.0 + (i / COLS) as f64 * (NODE_H + GAP_Y),
        })
        .collect();

    let edges: Vec<DagEdge> = config
        .edges
        .iter()
        .filter(|(from, to)| *from < nodes.len() && *to < nodes.len())
        .map(|(from, to)| DagEdge {
            from: from.to_string(),
            to: to.to_string(),
        })
        .collect();

    let rows = nodes.len().div_ceil(COLS);
    DagGraph {
        width: if nodes.is_empty() {
            0.0
        } else {
            COLS as f64 * (NODE_W + GAP_X)
        },
        height: rows as f64 * (NODE_H + GAP_Y),
        nodes,
        edges,
    }
}

pub(crate) async fn fetch_skill_list(state: &AppState) -> Vec<SkillEntry> {
    match bridge_get(state, "/api/skills").send().await {
        Ok(r) => r.json::<Vec<SkillEntry>>().await.unwrap_or_default(),
        Err(_) => vec![],
    }
}

/// 安装远端技能（`POST /api/skills/install`，成功返回 201 且无响应体）。
///
/// 早期实现只在前端显示「已安装」而不请求 bridge —— 那是伪造成功。
pub(crate) async fn install_skill(state: &AppState, skill_id: &str) -> Result<(), String> {
    let resp = bridge_post(state, "/api/skills/install")
        .json(&serde_json::json!({"skill_id": skill_id}))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format_bridge_error(status, &body));
    }
    Ok(())
}

// ── SVG DAG 渲染器 ──────────────────────────

pub(crate) async fn fetch_cluster_status(state: &AppState) -> ClusterStatus {
    match bridge_get(state, "/api/cluster/status").send().await {
        Ok(r) => r.json::<ClusterStatus>().await.unwrap_or_default(),
        Err(_) => ClusterStatus::default(),
    }
}

pub(crate) async fn fetch_control_lease(state: &AppState, key: &str) -> ControlLease {
    match bridge_get(state, &format!("/api/cluster/control/leases/{key}")).send().await {
        Ok(r) => r.json::<ControlLease>().await.unwrap_or(ControlLease {
            found: false,
            key: key.to_string(),
            ..Default::default()
        }),
        Err(_) => ControlLease {
            found: false,
            key: key.to_string(),
            ..Default::default()
        },
    }
}

pub(crate) fn render_dag_svg(graph: &DagGraph) -> String {
    if graph.nodes.is_empty() {
        return "<p class='muted'>No DAG to display.</p>".into();
    }
    let w = graph.width + 40.0;
    let h = graph.height + 100.0; // 为图例预留额外空间
    let mut svg =
        format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {w} {h}' class='dag-svg'>");
    svg.push_str("<defs><marker id='arrow' markerWidth='10' markerHeight='7' refX='10' refY='3.5' orient='auto'><polygon points='0 0,10 3.5,0 7' fill='#30363d'/></marker></defs>");

    for edge in &graph.edges {
        if let (Some(f), Some(t)) = (
            graph.nodes.iter().find(|n| n.id == edge.from),
            graph.nodes.iter().find(|n| n.id == edge.to),
        ) {
            svg.push_str(&format!("<line x1='{}' y1='{}' x2='{}' y2='{}' stroke='#30363d' stroke-width='2' marker-end='url(#arrow)'/>", f.x + 60.0, f.y + 20.0, t.x + 60.0, t.y + 20.0));
        }
    }

    for node in &graph.nodes {
        let color = match node.status.as_str() {
            "completed" => "#3fb950",
            "running" => "#d29922",
            "failed" => "#f85149",
            _ => "#484f58",
        };
        svg.push_str(&format!("<rect x='{}' y='{}' width='120' height='40' rx='6' fill='#161b22' stroke='{color}' stroke-width='2'/>", node.x, node.y));
        svg.push_str(&format!("<text x='{}' y='{}' text-anchor='middle' fill='#c9d1d9' font-size='12' font-family='system-ui'>{}</text>", node.x + 60.0, node.y + 25.0, node.label));
    }

    // ── 颜色编码图例 ───────────────────────
    let legend_y = graph.height + 20.0;
    let legend_items = [
        ("#3fb950", "Completed"),
        ("#d29922", "Running"),
        ("#f85149", "Failed"),
        ("#484f58", "Pending"),
    ];
    let mut legend_x = 20.0;
    for (color, label) in &legend_items {
        svg.push_str(&format!(
            "<rect x='{legend_x}' y='{legend_y}' width='14' height='14' rx='3' fill='#161b22' stroke='{color}' stroke-width='2'/>"
        ));
        svg.push_str(&format!(
            "<text x='{}' y='{}' fill='#8b949e' font-size='11' font-family='system-ui'>{label}</text>",
            legend_x + 20.0,
            legend_y + 12.0,
        ));
        legend_x += 90.0;
    }

    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        DagEdge, DagGraph, DagNode, GoalExecuteResult, SessionDetail, SkillEntry, SopDetail,
        SopGraphConfig, SopNodeConfig,
    };

    #[test]
    fn test_render_dag_svg_empty_graph() {
        let graph = DagGraph {
            nodes: vec![],
            edges: vec![],
            width: 0.0,
            height: 0.0,
        };
        let svg = render_dag_svg(&graph);
        assert!(svg.contains("No DAG to display"));
    }

    #[test]
    fn test_render_dag_svg_nodes_and_edges() {
        let graph = DagGraph {
            nodes: vec![
                DagNode {
                    id: "a".into(),
                    label: "Fetch".into(),
                    status: "completed".into(),
                    x: 0.0,
                    y: 0.0,
                },
                DagNode {
                    id: "b".into(),
                    label: "Analyze".into(),
                    status: "running".into(),
                    x: 200.0,
                    y: 0.0,
                },
                DagNode {
                    id: "c".into(),
                    label: "Report".into(),
                    status: "pending".into(),
                    x: 400.0,
                    y: 0.0,
                },
            ],
            edges: vec![
                DagEdge {
                    from: "a".into(),
                    to: "b".into(),
                },
                DagEdge {
                    from: "b".into(),
                    to: "c".into(),
                },
            ],
            width: 500.0,
            height: 100.0,
        };
        let svg = render_dag_svg(&graph);
        // SVG 容器带图例空间
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        // 节点带状态颜色
        assert!(svg.contains("Fetch"));
        assert!(svg.contains("Analyze"));
        assert!(svg.contains("Report"));
        assert!(svg.contains("#3fb950")); // completed
        assert!(svg.contains("#d29922")); // running
        assert!(svg.contains("#484f58")); // pending
                                          // 边渲染为线条
        assert_eq!(svg.matches("<line").count(), 2);
        // 图例
        assert!(svg.contains("Completed"));
        assert!(svg.contains("Failed"));
    }

    #[test]
    fn test_render_dag_svg_failed_status() {
        let graph = DagGraph {
            nodes: vec![DagNode {
                id: "x".into(),
                label: "Broken".into(),
                status: "failed".into(),
                x: 0.0,
                y: 0.0,
            }],
            edges: vec![],
            width: 100.0,
            height: 50.0,
        };
        let svg = render_dag_svg(&graph);
        assert!(svg.contains("#f85149"));
    }

    #[test]
    fn test_sop_list_decodes_string_array() {
        // 服务端 `GET /api/sops` 返回 string[]。
        let sops: Vec<String> =
            serde_json::from_str(r#"["sop-a", "sop-b"]"#).expect("decode sop list");
        assert_eq!(sops, vec!["sop-a".to_string(), "sop-b".to_string()]);
    }

    #[test]
    fn test_goal_execute_result_decodes_output_and_report() {
        // 服务端 `POST /api/execute/goal` 返回 {output, report}。
        let result: GoalExecuteResult =
            serde_json::from_str(r#"{"output":{"answer":42},"report":"ok"}"#)
                .expect("decode result");
        assert_eq!(result.report, "ok");
        assert_eq!(result.output["answer"], 42);
    }

    #[test]
    fn test_sop_detail_decodes_server_fields() {
        // 服务端 `GET /api/sops/{id}` 返回 {id, name, version, config}。
        let detail: SopDetail = serde_json::from_str(
            r#"{"id":"sop-a","name":"SOP A","version":"1.0.0","config":{"nodes":[{"name":"Fetch","kind":{"Wasm":{"tool_id":"fetch"}}}],"edges":[]}}"#,
        )
        .expect("decode sop detail");
        assert_eq!(detail.id, "sop-a");
        assert_eq!(detail.version.as_deref(), Some("1.0.0"));
        assert_eq!(detail.config.nodes.len(), 1);
        assert_eq!(detail.config.nodes[0].kind_label(), "Wasm");
    }

    #[test]
    fn test_skill_entry_decodes_real_server_fields() {
        // 服务端 `GET /api/skills` 字段：name/description/version/author/tags/source。
        let skills: Vec<SkillEntry> = serde_json::from_str(
            r#"[{"name":"demo","description":"demo desc","version":"0.1.0","author":"alice","tags":["demo"],"source":"builtin"}]"#,
        )
        .expect("decode skills");
        assert_eq!(skills[0].name, "demo");
        assert_eq!(skills[0].source, "builtin");
        assert_eq!(skills[0].tags, vec!["demo".to_string()]);
    }

    #[test]
    fn test_layout_dag_assigns_indices_and_drops_unknown_edges() {
        let config = SopGraphConfig {
            nodes: vec![
                SopNodeConfig {
                    name: "Fetch".into(),
                    kind: serde_json::json!({"Wasm": {"tool_id": "fetch"}}),
                },
                SopNodeConfig {
                    name: "Filter".into(),
                    kind: serde_json::json!({"Wasm": {"tool_id": "filter"}}),
                },
            ],
            edges: vec![(0usize, 1usize)],
        };
        let graph = layout_dag(&config);
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.nodes[0].id, "0");
        assert_eq!(graph.nodes[1].id, "1");
    }

    #[test]
    fn test_layout_dag_empty_config_yields_empty_graph() {
        let graph = layout_dag(&SopGraphConfig::default());
        assert!(graph.nodes.is_empty());
        assert!(graph.edges.is_empty());
    }

    #[test]
    fn test_session_from_detail_maps_created_fields() {
        let detail = SessionDetail {
            id: "s3".into(),
            name: "New Session".into(),
            message_count: 2,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:01Z".into(),
            messages: vec![],
        };
        let session = session_from_detail(detail, "fallback-name");
        assert_eq!(session.id, "s3");
        assert_eq!(session.name, "New Session");
        assert_eq!(session.message_count, 2);
        assert_eq!(session.created_at.as_deref(), Some("2026-01-01T00:00:00Z"));
        assert_eq!(session.updated_at.as_deref(), Some("2026-01-01T00:00:01Z"));
    }

    #[test]
    fn test_cluster_status_deserializes_bridge_response() {
        // GET /api/cluster/status 的真实响应形状（含 control_plane/security 嵌套）。
        let status: ClusterStatus = serde_json::from_str(
            r#"{
                "enabled": true,
                "cluster_name": "demo",
                "config": {
                    "node_id": "n1",
                    "peer_ttl_secs": 30,
                    "join_timeout_secs": 5,
                    "strategy_sync_interval_secs": 10,
                    "static_peers": ["n2"],
                    "control_plane_enabled": true,
                    "control_plane": {
                        "enabled": true,
                        "propose_timeout_ms": 2000,
                        "connect_timeout_ms": 1000,
                        "lease_ttl_min_secs": 5,
                        "lease_ttl_max_secs": 300
                    }
                },
                "control_plane": {
                    "configured": true,
                    "coordinator_configured": true,
                    "security": {
                        "tls_enabled_config": true,
                        "tls_wired": true,
                        "submit_auth_mode_config": "mtls_subject_allowlist",
                        "submit_auth_enforced": true,
                        "app_layer_submit_auth_enforced": true,
                        "effective_armed": true,
                        "allowed_submit_subjects_count": 3,
                        "note": "ADR-019"
                    },
                    "stats": {
                        "submit_total": 1,
                        "accepted": 1,
                        "rejected": 0,
                        "uncertain": 0,
                        "disabled": 0,
                        "unavailable": 0
                    }
                },
                "peer_manager": {
                    "self_node_id": "n1",
                    "leader_id": "n1",
                    "is_leader": true,
                    "cluster_size": 3,
                    "state_proposal_broadcasts": 7,
                    "experience_sync": {
                        "broadcasts": 1,
                        "inbound_delivered": 2,
                        "inbound_applied": 2,
                        "inbound_rejected": 0,
                        "inbound_rejected_deserialize": 0,
                        "inbound_rejected_quality": 0,
                        "inbound_rejected_apply": 0
                    }
                },
                "consensus": { "leader_id": "n1", "is_leader": true },
                "peers": [
                    {
                        "node_id": "n1",
                        "grpc_addr": "http://127.0.0.1:50051",
                        "joined_at": 0,
                        "last_seen_secs_ago": 0
                    }
                ]
            }"#,
        )
        .expect("decode cluster status");
        assert!(status.enabled);
        assert!(status.control_plane.security.effective_armed);
        assert_eq!(status.peer_manager.cluster_size, 3);
        assert_eq!(status.peers.len(), 1);
    }

    #[test]
    fn test_control_lease_deserializes_bridge_response() {
        // GET /api/cluster/control/leases/{key} 的真实响应形状（只读，永远 200）。
        let lease: ControlLease = serde_json::from_str(
            r#"{
                "found": true,
                "key": "lease:n3-quorum",
                "owner": "n1",
                "generation": 1,
                "expires_at_unix_ms": 1794276574733,
                "last_request_id": "req-1",
                "status_code": "OK",
                "status_message": ""
            }"#,
        )
        .expect("decode control lease");
        assert!(lease.found);
        assert_eq!(lease.status_code, "OK");
        assert_eq!(lease.generation, 1);
    }

    #[test]
    fn test_format_bridge_error_extracts_hint() {
        let msg = format_bridge_error(
            reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            r#"{"error":"boom","hint":"try sop run"}"#,
        );
        assert!(msg.contains("boom"));
        assert!(msg.contains("hint: try sop run"));
    }

    #[test]
    fn test_format_bridge_error_falls_back_to_body() {
        let msg = format_bridge_error(reqwest::StatusCode::BAD_REQUEST, "plain failure");
        assert_eq!(msg, "HTTP 400 Bad Request: plain failure");
    }
}
