//! 集群状态与控制面租约只读处理器。

use super::super::types::*;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};

/// ADR-019 只读：查询控制面租约（不改变状态）。与 gRPC `GetControlLease` 语义对齐。
pub(crate) async fn cluster_control_lease_get_handler(
    State(state): State<RestApiState>,
    Path(key): Path<String>,
) -> impl IntoResponse {
    let enabled = state.bridge.cluster_config().control_plane.enabled;
    if !enabled {
        return (
            StatusCode::OK,
            Json(serde_json::json!({
                "found": false,
                "key": key,
                "owner": "",
                "generation": 0,
                "expires_at_unix_ms": 0,
                "last_request_id": "",
                "status_code": "DISABLED",
                "status_message": "cluster.control_plane.enabled is false (ADR-019 gate)",
            })),
        )
            .into_response();
    }
    match state.bridge.control_plane_state() {
        Some(cp) => match cp.get(&key) {
            Some(lease) => (
                StatusCode::OK,
                Json(serde_json::json!({
                    "found": true,
                    "key": lease.key,
                    "owner": lease.owner,
                    "generation": lease.generation,
                    "expires_at_unix_ms": lease.expires_at_unix_ms,
                    "last_request_id": lease.last_request_id,
                    "status_code": "OK",
                    "status_message": "",
                })),
            )
                .into_response(),
            None => (
                StatusCode::OK,
                Json(serde_json::json!({
                    "found": false,
                    "key": key,
                    "owner": "",
                    "generation": 0,
                    "expires_at_unix_ms": 0,
                    "last_request_id": "",
                    "status_code": "NOT_FOUND",
                    "status_message": "lease not found or expired",
                })),
            )
                .into_response(),
        },
        None => (
            StatusCode::OK,
            Json(serde_json::json!({
                "found": false,
                "key": key,
                "owner": "",
                "generation": 0,
                "expires_at_unix_ms": 0,
                "last_request_id": "",
                "status_code": "UNAVAILABLE",
                "status_message": "control plane state not configured",
            })),
        )
            .into_response(),
    }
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

    // Consensus trait view（async）；生产装配为字典序 leader / proposer 可能为 None。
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
            "control_plane_enabled": cluster_cfg.control_plane.enabled,
            "control_plane": {
                "enabled": cluster_cfg.control_plane.enabled,
                "propose_timeout_ms": cluster_cfg.control_plane.propose_timeout_ms,
                "connect_timeout_ms": cluster_cfg.control_plane.connect_timeout_ms,
                "lease_ttl_min_secs": cluster_cfg.control_plane.lease_ttl_min_secs,
                "lease_ttl_max_secs": cluster_cfg.control_plane.lease_ttl_max_secs,
            },
        },
        "control_plane": match state.bridge.control_plane_state() {
            Some(s) => {
                let mode = &cluster_cfg.control_plane.submit_auth_mode;
                let tls_wired = state.bridge.control_plane_tls_wired();
                let app_enforced = mode == "mtls_subject_allowlist" && tls_wired;
                serde_json::json!({
                    "configured": true,
                    "coordinator_configured": state.bridge.control_plane_coordinator().is_some(),
                    "security": {
                        "tls_enabled_config": cluster_cfg.control_plane.tls_enabled,
                        "tls_wired": tls_wired,
                        "submit_auth_mode_config": mode,
                        "submit_auth_enforced": app_enforced,
                        "app_layer_submit_auth_enforced": app_enforced,
                        "effective_armed": true,
                        "allowed_submit_subjects_count": cluster_cfg.control_plane.allowed_submit_subjects.len(),
                        "note": "ADR-019: tls_wired/effective_armed reflect runtime. mtls_subject_allowlist enforces peer cert subject (DNS/URI/CN, fail-closed) when armed+wired; requires correct allowlist+real certs+dedicated-runner evidence. REST 写入/调度器未接入.",
                    },
                    "stats": s.stats_snapshot(),
                })
            }
            None => serde_json::json!({
                "configured": false,
                "coordinator_configured": false,
                "security": {
                    "tls_enabled_config": cluster_cfg.control_plane.tls_enabled,
                    "tls_wired": state.bridge.control_plane_tls_wired(),
                    "submit_auth_mode_config": cluster_cfg.control_plane.submit_auth_mode,
                    "submit_auth_enforced": false,
                    "app_layer_submit_auth_enforced": false,
                    "effective_armed": false,
                    "allowed_submit_subjects_count": cluster_cfg.control_plane.allowed_submit_subjects.len(),
                    "note": "ADR-019: control plane not armed (disabled or fail-closed). mtls_subject_allowlist requires wired mTLS + non-empty allowed_submit_subjects; unknown modes refuse. Production requires evidence.",
                },
                "stats": null,
            }),
        },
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
