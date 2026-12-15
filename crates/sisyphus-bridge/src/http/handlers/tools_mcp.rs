//! 工具、MCP 资源与智能体列表处理器。

use super::super::types::*;
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};

pub(crate) async fn list_tools_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let tools = state.bridge.tool_registry().list();
    let entries: Vec<ToolEntry> = tools
        .into_iter()
        .map(|(tool_id, info)| {
            let source = match &info.source {
                sisyphus_tools_mcp::tool_registry::ToolSource::Builtin => "builtin",
                sisyphus_tools_mcp::tool_registry::ToolSource::Mcp { .. } => "mcp",
                sisyphus_tools_mcp::tool_registry::ToolSource::Strategic => "strategic",
                sisyphus_tools_mcp::tool_registry::ToolSource::Wasm => "wasm",
            };
            ToolEntry {
                tool_id,
                name: info.name,
                description: info.description,
                source: source.into(),
            }
        })
        .collect();
    (StatusCode::OK, Json(entries))
}

pub(crate) async fn list_mcp_resources_handler(
    State(state): State<RestApiState>,
) -> impl IntoResponse {
    let snapshot = state.bridge.mcp_catalog().as_ref().clone();
    let executors = state.bridge.mcp_executors();
    let mut servers: Vec<serde_json::Value> = Vec::with_capacity(snapshot.len());
    for s in snapshot {
        let (resources, resource_templates) = if let Some(ex) = executors.get(&s.server_prefix) {
            match ex.list_resources().await {
                Ok(r) => (r.resources, r.resource_templates),
                Err(_) => (s.resources, s.resource_templates),
            }
        } else {
            (s.resources, s.resource_templates)
        };
        servers.push(serde_json::json!({
            "server_prefix": s.server_prefix,
            "label": s.label,
            "resources": resources,
            "resource_templates": resource_templates,
        }));
    }
    (StatusCode::OK, Json(servers))
}

pub(crate) async fn list_mcp_prompts_handler(
    State(state): State<RestApiState>,
) -> impl IntoResponse {
    let snapshot = state.bridge.mcp_catalog().as_ref().clone();
    let executors = state.bridge.mcp_executors();
    let mut servers: Vec<serde_json::Value> = Vec::with_capacity(snapshot.len());
    for s in snapshot {
        let prompts = if let Some(ex) = executors.get(&s.server_prefix) {
            match ex.list_prompts().await {
                Ok(p) => p.prompts,
                Err(_) => s.prompts,
            }
        } else {
            s.prompts
        };
        servers.push(serde_json::json!({
            "server_prefix": s.server_prefix,
            "label": s.label,
            "prompts": prompts,
        }));
    }
    (StatusCode::OK, Json(servers))
}

pub(crate) async fn mcp_read_resource_handler(
    State(state): State<RestApiState>,
    Query(params): Query<crate::http::types::McpReadResourceQuery>,
) -> impl IntoResponse {
    let executors = state.bridge.mcp_executors();
    let Some(executor) = executors.get(&params.server) else {
        return (
            StatusCode::NOT_FOUND,
            Json(
                serde_json::json!({ "error": format!("MCP server not found: {}", params.server) }),
            ),
        );
    };
    match executor.read_resource(&params.uri).await {
        Ok(result) => (
            StatusCode::OK,
            Json(serde_json::to_value(result).unwrap_or_default()),
        ),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

pub(crate) async fn mcp_get_prompt_handler(
    State(state): State<RestApiState>,
    Json(req): Json<crate::http::types::McpGetPromptRequest>,
) -> impl IntoResponse {
    let executors = state.bridge.mcp_executors();
    let Some(executor) = executors.get(&req.server) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": format!("MCP server not found: {}", req.server) })),
        );
    };
    match executor.get_prompt(&req.name, req.arguments).await {
        Ok(result) => (
            StatusCode::OK,
            Json(serde_json::to_value(result).unwrap_or_default()),
        ),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        ),
    }
}

pub(crate) async fn list_agents_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let agents = state.bridge.agent_registry().list();
    let entries: Vec<AgentEntry> = agents
        .into_iter()
        .map(|(agent_id, info)| {
            let description = if !info.tool_prefixes.is_empty() {
                let tools = state.bridge.tool_registry().list_for_prefixes(&info.tool_prefixes);
                let tool_names: Vec<&str> = tools.iter().map(|(_, t)| t.name.as_str()).collect();
                if tool_names.is_empty() {
                    info.description
                } else {
                    format!("{} | Tools: {}", info.description, tool_names.join(", "))
                }
            } else {
                info.description
            };
            AgentEntry {
                agent_id,
                display_name: info.display_name,
                description,
                tool_prefixes: info.tool_prefixes,
                max_concurrency: info.max_concurrency as u32,
            }
        })
        .collect();
    (StatusCode::OK, Json(entries))
}
