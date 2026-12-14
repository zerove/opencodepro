//! 协调器（coordinator）：租约多数派提交协调。由 `control_plane` 拆分而来，逻辑逐字搬运。
//!
//! 本子模块承载 `ControlPlaneCoordinator` 结构体及其 impl：先本地 apply，再并发请求其他节点，
//! 多数派公式、超时处理、幂等缓存与 channel 复用逻辑与拆分前完全一致，仅作用域改为子模块。

use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::peer::manager::PeerManager;
use sisyphus_bridge_api::cluster_proto::{cluster_client::ClusterClient, ControlProposeRequest};
use tonic::transport::{Channel, ClientTlsConfig};

use super::{ControlDecision, ControlPlaneState, LeaseQuorumOutcome};

pub struct ControlPlaneCoordinator {
    peer_manager: Arc<PeerManager>,
    state: Arc<ControlPlaneState>,
    propose_timeout: Duration,
    connect_timeout: Duration,
    client_tls: Option<ClientTlsConfig>,
    /// ADR-019：协调节点本地 `(key, request_id)` 幂等/重试缓存（有界，缓解不确定提交重试风暴）。
    /// 跨节点幂等仍依赖各节点 `ControlPlaneState`；此缓存仅用于同一协调入口的快速重放。
    decision_cache: RwLock<std::collections::VecDeque<((String, String), LeaseQuorumOutcome)>>,
    /// gRPC channel 复用（按 endpoint）。失败时 best-effort 驱逐。
    channels: Arc<RwLock<HashMap<String, Channel>>>,
}

impl ControlPlaneCoordinator {
    const DECISION_CACHE_CAP: usize = 1024;

    pub fn new(
        peer_manager: Arc<PeerManager>,
        state: Arc<ControlPlaneState>,
        propose_timeout: Duration,
    ) -> Self {
        Self::with_timeouts(
            peer_manager,
            state,
            propose_timeout,
            propose_timeout.min(Duration::from_millis(1000)),
        )
    }

    pub fn with_timeouts(
        peer_manager: Arc<PeerManager>,
        state: Arc<ControlPlaneState>,
        propose_timeout: Duration,
        connect_timeout: Duration,
    ) -> Self {
        Self::with_timeouts_and_tls(peer_manager, state, propose_timeout, connect_timeout, None)
    }

    pub fn with_timeouts_and_tls(
        peer_manager: Arc<PeerManager>,
        state: Arc<ControlPlaneState>,
        propose_timeout: Duration,
        connect_timeout: Duration,
        client_tls: Option<ClientTlsConfig>,
    ) -> Self {
        Self {
            peer_manager,
            state,
            propose_timeout,
            connect_timeout,
            client_tls,
            decision_cache: RwLock::new(std::collections::VecDeque::new()),
            channels: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn state(&self) -> &Arc<ControlPlaneState> {
        &self.state
    }

    /// 通过多数派提交租约操作。`self` 先本地 apply（计入票数），再并发请求其他 peers。
    /// 任一导致多数派不确定的超时/错误 => `uncertain=true` 且不返回成功。
    fn cached_decision(&self, key: &str, request_id: &str) -> Option<LeaseQuorumOutcome> {
        let g = self.decision_cache.read();
        g.iter().find(|((k, r), _)| k == key && r == request_id).map(|(_, v)| v.clone())
    }

    fn cache_decision(&self, key: &str, request_id: &str, out: &LeaseQuorumOutcome) {
        let mut g = self.decision_cache.write();
        if g.iter().any(|((k, r), _)| k == key && r == request_id) {
            return;
        }
        if g.len() >= Self::DECISION_CACHE_CAP {
            g.pop_front();
        }
        g.push_back(((key.to_string(), request_id.to_string()), out.clone()));
    }

    pub async fn propose_lease(
        &self,
        request_id: &str,
        key: &str,
        operation: &str,
        payload_json: &[u8],
        expected_generation: u64,
        min_ttl_secs: u64,
        max_ttl_secs: u64,
    ) -> LeaseQuorumOutcome {
        if let Some(cached) = self.cached_decision(key, request_id) {
            let mut d = cached.decision;
            d.idempotent_replay = true;
            let out = LeaseQuorumOutcome {
                decision: d,
                ..cached
            };
            self.state.record_submit_outcome(&out);
            return out;
        }
        let cluster_size = self.peer_manager.cluster_size().max(1);
        let majority = cluster_size / 2 + 1;
        let local = self.state.apply(
            request_id,
            key,
            operation,
            payload_json,
            expected_generation,
            min_ttl_secs,
            max_ttl_secs,
        );
        // 本地拒绝（持有中/无效参数/fencing 不匹配等）不广播：被拒绝的请求绝不能
        // 修改 peer 状态（v1 无回滚，广播只会制造「协调节点拒绝但 peer 已应用」的分歧）。
        if !local.accepted {
            let out = LeaseQuorumOutcome {
                decision: local,
                accepts: 0,
                cluster_size,
                uncertain: false,
            };
            self.cache_decision(key, request_id, &out);
            self.state.record_submit_outcome(&out);
            return out;
        }
        // idempotent replay of accepted local decision is fine to count
        let mut accepts = usize::from(local.accepted);
        let mut uncertain = false;
        let local_decision = local.clone();

        let self_id = self.peer_manager.self_node_id().to_string();
        let peers: Vec<_> = self
            .peer_manager
            .list_peers()
            .into_iter()
            .filter(|p| {
                p.node_id != self_id && p.grpc_addr != "self" && !p.grpc_addr.trim().is_empty()
            })
            .collect();

        let req = ControlProposeRequest {
            request_id: request_id.to_string(),
            key: key.to_string(),
            operation: operation.to_string(),
            payload_json: payload_json.to_vec(),
            source_node_id: self_id.clone(),
            expected_generation,
        };

        let channels = self.channels.clone();
        let client_tls = self.client_tls.clone();
        let mut tasks = Vec::new();
        for p in peers {
            let mut endpoint = p.grpc_addr.clone();
            if client_tls.is_some() {
                if endpoint.starts_with("http://") {
                    endpoint = format!("https://{}", &endpoint["http://".len()..]);
                } else if !endpoint.starts_with("https://") {
                    endpoint = format!("https://{endpoint}");
                }
            } else if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
                endpoint = format!("http://{endpoint}");
            }
            let req = req.clone();
            let propose_timeout = self.propose_timeout;
            let connect_timeout = self.connect_timeout;
            let channels = channels.clone();
            let tls = client_tls.clone();
            let ep = endpoint.clone();
            // usage-scope: no-llm:non_llm_task
            tasks.push(tokio::spawn(async move {
                let cached = { channels.read().get(&ep).cloned() };
                let channel = if let Some(ch) = cached {
                    ch
                } else {
                    let mut ep_parsed = match Channel::from_shared(ep.clone()) {
                        Ok(e) => e,
                        Err(_) => return Err(()),
                    };
                    if let Some(tls_cfg) = tls {
                        ep_parsed = match ep_parsed.tls_config(tls_cfg) {
                            Ok(e) => e,
                            Err(_) => return Err(()),
                        };
                    }
                    match tokio::time::timeout(connect_timeout, ep_parsed.connect()).await {
                        Ok(Ok(ch)) => {
                            channels.write().insert(ep.clone(), ch.clone());
                            ch
                        },
                        _ => return Err(()),
                    }
                };
                let mut client = ClusterClient::new(channel);
                match tokio::time::timeout(propose_timeout, client.propose_control(req)).await {
                    Ok(Ok(resp)) => Ok(resp.into_inner().accepted),
                    _ => {
                        channels.write().remove(&ep);
                        Err(())
                    },
                }
            }));
        }

        for t in tasks {
            match t.await {
                Ok(Ok(true)) => accepts += 1,
                Ok(Ok(false)) => {},
                _ => {
                    uncertain = true;
                },
            }
        }

        // If local rejected, don't report success; but peers may have accepted (we already sent) -
        // v1: coordinator returns local decision context; uncertainty dominates.
        let out = if uncertain {
            // Can we still prove majority? only if accepts already >= majority despite uncertainty -
            // but uncertainty means some peers' state unknown; safer to report uncertain.
            LeaseQuorumOutcome {
                decision: if local_decision.accepted && accepts >= majority {
                    // majority known accepted, but had uncertainties; still conservative on "uncertain"
                    let mut d = local_decision;
                    d.accepted = false;
                    d.error_code = "CONTROL_PLANE_UNCERTAIN".to_string();
                    d.error_message = format!(
                        "uncertain peer responses; accepts={accepts} majority={majority} cluster_size={cluster_size}"
                    );
                    d
                } else {
                    ControlDecision::err(
                        "CONTROL_PLANE_UNCERTAIN",
                        format!(
                            "uncertain peer responses; accepts={accepts} majority={majority} cluster_size={cluster_size}"
                        ),
                        local_decision.current_generation,
                    )
                },
                accepts,
                cluster_size,
                uncertain: true,
            }
        } else if (local_decision.accepted && accepts >= majority) || !local_decision.accepted {
            LeaseQuorumOutcome {
                decision: local_decision,
                accepts,
                cluster_size,
                uncertain: false,
            }
        } else {
            LeaseQuorumOutcome {
                decision: ControlDecision::err(
                    "QUORUM_NOT_REACHED",
                    format!("accepts={accepts} majority={majority} cluster_size={cluster_size}"),
                    local_decision.current_generation,
                ),
                accepts,
                cluster_size,
                uncertain: false,
            }
        };
        // ADR-019：不缓存不确定结果（可能已部分提交；客户端应以同 request_id 重试并结合状态查询）。
        if !out.uncertain {
            self.cache_decision(key, request_id, &out);
        }
        self.state.record_submit_outcome(&out);
        out
    }
}
