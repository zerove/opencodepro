//! 集群状态与（已删除的）控制面租约只读处理器。

use super::super::types::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};

/// 控制面已删除：租约只读查询恒返回 DISABLED 空状态（不编造分布式语义）。
pub(crate) async fn cluster_control_lease_get_handler(
    State(_state): State<RestApiState>,
    Path(key): Path<String>,
) -> impl IntoResponse {
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "found": false,
            "key": key,
            "owner": "",
            "generation": 0,
            "expires_at_unix_ms": 0,
            "last_request_id": "",
            "status_code": "DISABLED",
            "status_message": "control plane removed (single-node)",
        })),
    )
        .into_response()
}

pub(crate) async fn cluster_status_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    // Phase 6.1：只读协调状态快照，不改变传播/合并/决策路径。
    let cluster_cfg = state.bridge.cluster_config();
    let (peers_json, peer_view) = match state.bridge.peer_manager() {
        Some(pm) => {
            let now = std::time::Instant::now();
            let peers: Vec<serde_json::Value> = pm
                .list_peers()
                .into_iter()
                .map(|p| {
                    let last_seen_secs_ago =
                        pm.last_seen(&p.node_id).map(|t| now.duration_since(t).as_secs());
                    serde_json::json!({
                        "node_id": p.node_id,
                        "grpc_addr": p.grpc_addr,
                        "joined_at": p.joined_at,
                        "last_seen_secs_ago": last_seen_secs_ago,
                    })
                })
                .collect();
            let view = serde_json::json!({
                "self_node_id": pm.self_node_id(),
                "leader_id": pm.leader_id(),
                "is_leader": pm.is_leader(),
                "cluster_size": pm.cluster_size(),
                "state_proposal_broadcasts": pm.state_proposal_broadcasts(),
                "experience_sync": {
                    "broadcasts": pm.experience_sync_broadcasts(),
                    "inbound_delivered": pm.experience_sync_inbound_delivered(),
                    "inbound_applied": pm.experience_sync_inbound_applied(),
                    "inbound_rejected": pm.experience_sync_inbound_rejected(),
                    "inbound_rejected_deserialize": pm.experience_sync_inbound_rejected_deserialize(),
                    "inbound_rejected_quality": pm.experience_sync_inbound_rejected_quality(),
                    "inbound_rejected_apply": pm.experience_sync_inbound_rejected_apply(),
                },
            });
            (serde_json::Value::Array(peers), view)
        },
        None => (
            serde_json::Value::Array(Vec::new()),
            serde_json::json!({
                "self_node_id": null,
                "leader_id": null,
                "is_leader": false,
                "cluster_size": 1,
                "state_proposal_broadcasts": 0,
                "experience_sync": {
                    "broadcasts": 0,
                    "inbound_delivered": 0,
                    "inbound_applied": 0,
                    "inbound_rejected": 0,
                    "inbound_rejected_deserialize": 0,
                    "inbound_rejected_quality": 0,
                    "inbound_rejected_apply": 0,
                },
            }),
        ),
    };

    // Consensus trait view（async）；单机装配为 LocalConsensus（恒为 leader）。
    let consensus_leader = state.bridge.consensus.get_leader().await;
    let consensus_is_leader = state.bridge.consensus.is_leader().await;

    let body = serde_json::json!({
        "enabled": cluster_cfg.enabled,
        "cluster_name": cluster_cfg.cluster_name,
        "config": {
            "node_id": cluster_cfg.node_id,
            "peer_ttl_secs": cluster_cfg.peer_ttl_secs,
            "join_timeout_secs": cluster_cfg.join_timeout_secs,
            "strategy_sync_interval_secs": cluster_cfg.strategy_sync_interval_secs,
            "static_peers": cluster_cfg.peers,
            "control_plane_enabled": false,
        },
        // 控制面已删除：恒呈未装配空状态（不编造分布式语义）。
        "control_plane": serde_json::json!({
            "configured": false,
            "coordinator_configured": false,
            "security": {
                "tls_enabled_config": false,
                "tls_wired": false,
                "submit_auth_mode_config": "none",
                "submit_auth_enforced": false,
                "app_layer_submit_auth_enforced": false,
                "effective_armed": false,
                "allowed_submit_subjects_count": 0,
                "note": "control plane removed (single-node)",
            },
            "stats": null,
        }),
        "peer_manager": peer_view,
        "consensus": {
            "leader_id": consensus_leader,
            "is_leader": consensus_is_leader,
        },
        "peers": peers_json,
    });
    (StatusCode::OK, Json(body)).into_response()
}

/// 拓扑视图数据端点：返回当前可用的拓扑节点列表（供 TUI 消费）。
/// 逻辑：遍历内核中的活跃执行 / 认知映射，合成为扁平节点列表。
pub(crate) async fn topology_handler(State(state): State<RestApiState>) -> impl IntoResponse {
    let kernel = state.bridge.kernel();
    let mut nodes = Vec::new();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // 从活跃执行中收集节点
    for entry in kernel.execution_manager.active_executions.iter() {
        let goal_id = entry.key();
        let exec = entry.value();
        // 以 goal_id 为根节点
        nodes.push(crate::http::types::TopologyNodeResponse {
            id: format!("goal:{}", goal_id),
            name: goal_id.clone(),
            status: exec.status.clone(),
            role: "goal".to_string(),
            children: exec.current_node.iter().map(|n| format!("node:{}", n)).collect(),
        });

        // 如果有当前节点，添加为子节点
        if let Some(current) = &exec.current_node {
            nodes.push(crate::http::types::TopologyNodeResponse {
                id: format!("node:{}", current),
                name: current.clone(),
                status: "running".to_string(),
                role: "node".to_string(),
                children: vec![],
            });
        }
    }

    // 从认知映射中补充节点
    for entry in kernel.execution_manager.cognitive_maps.iter() {
        let sop_id = entry.key();
        let cogmap = entry.value();
        let root_id = format!("sop:{}", sop_id);
        let has_root = nodes.iter().any(|n| n.id == root_id);
        if !has_root {
            nodes.push(crate::http::types::TopologyNodeResponse {
                id: root_id.clone(),
                name: sop_id.clone(),
                status: if cogmap.iteration > 0 {
                    "evolving"
                } else {
                    "initialized"
                }
                .to_string(),
                role: "sop".to_string(),
                children: cogmap.nodes.iter().map(|n| format!("cognode:{}", n.id)).collect(),
            });
        }

        for cog_node in &cogmap.nodes {
            let node_id = format!("cognode:{}", cog_node.id);
            let has_node = nodes.iter().any(|n| n.id == node_id);
            if !has_node {
                nodes.push(crate::http::types::TopologyNodeResponse {
                    id: node_id,
                    name: cog_node.id.clone(),
                    status: match cog_node.status.as_str() {
                        "pending" => "pending",
                        "running" => "running",
                        "completed" => "completed",
                        "failed" => "failed",
                        _ => "unknown",
                    }
                    .to_string(),
                    role: "cognode".to_string(),
                    children: vec![],
                });
            }
        }
    }

    // 如果没有任何数据，返回空列表而非 404（前端可据此显示「暂无数据」）
    (
        StatusCode::OK,
        Json(crate::http::types::TopologyListResponse {
            nodes,
            updated_at: now,
        }),
    )
}
