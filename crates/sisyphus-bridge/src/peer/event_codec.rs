//! 对等事件编解码：Manager 事件与 proto 事件互转、同步请求应答与入站事件应用。
//!
//! 本模块从 `peer::service` 逐字搬运六个自由函数，逻辑零触碰：
//! 反熵页尾判定（`is_page_end` / `sync_page_end_of`）、`SyncRequest` 应答
//! （`handle_sync_request`）、Manager 事件与 proto 事件互转
//! （`mgr_event_to_proto` / `proto_to_mgr_event`）及入站事件应用
//! （`apply_mgr_event`）。`service.rs` 以再导出保持原路径，调用方不变。

use crate::peer::anti_entropy;
use crate::peer::manager::{ClusterEvent as MgrEvent, PeerInfo, PeerManager};
use sisyphus_bridge_api::cluster_proto::{
    ClusterEvent as ProtoEvent, ExperienceSync, PeerInfo as ProtoPeerInfo, PeerJoined, PeerLeft,
    StateProposal,
};
use std::sync::Arc;
use tokio::sync::mpsc;

/// 判定事件是否为反熵页尾标记（纯控制消息，不进入 manager 事件总线）。
pub(crate) fn is_page_end(evt: &ProtoEvent) -> bool {
    sync_page_end_of(evt).is_some()
}

/// 提取 inbound 事件里的 `SyncPageEnd` 控制标记。
///
/// ADR-015（反向反熵）：流建立后本节点会主动发起拉取，对端驱动分页并以这个标记
/// 回执；拨号方自己发起的拉取也照常消费它。提取到单一定点后，`is_page_end` 与
/// 各侧分页状态机复用同一份判定，避免「应答」与「翻页」两条路径各自长出一套 matcher。
pub(crate) fn sync_page_end_of(
    evt: &ProtoEvent,
) -> Option<sisyphus_bridge_api::cluster_proto::SyncPageEnd> {
    evt.event.as_ref().and_then(|e| match e {
        sisyphus_bridge_api::cluster_proto::cluster_event::Event::SyncPageEnd(m) => Some(m.clone()),
        _ => None,
    })
}

/// ADR-010：应答一条 `SyncRequest`，把差量分页回写给请求方。
///
/// **方向无关**：本节点既可能是 dial 方（收到对端回应分差量），也可能在流建立后
/// 主动发出的拉取中充当应答方（收到 dial 方/对端的请求并回送差量）。调用方
/// （拨号侧 `run_stream` 或服务端流任务）决定谁在发请求、谁在应答，本函数只
/// 负责「收到请求 → 算差量 → 分页回写 + `SyncPageEnd`」。
///
/// **差量以既有 `ExperienceSync` 事件的形式发送**，因此请求方的
/// `ExperienceSyncHandler` 用与实时广播**完全相同**的路径接收并落库——
/// 反熵不引入第二套合并语义，这是它幂等的根源。
///
/// 每页末尾补发 [`SyncPageEnd`] 标记：差量事件与实时广播在 wire 上无法区分，
/// 缺少页边界时 dial 方只能靠计数推测，而实时广播会被误计入页内使游标错乱。
///
/// 单页有界是有意为之：经验库随运行时间单调增长，无界回灌会让单条 gRPC
/// 消息超出默认 4MB 限制，整条流被拒——反而比不同步更糟。
pub(crate) async fn handle_sync_request(
    experience_bank: Option<&Arc<sisyphus_mem::experience_bank::VectorExperienceBank>>,
    request: &sisyphus_bridge_api::cluster_proto::SyncRequest,
    out_tx: &mpsc::UnboundedSender<ProtoEvent>,
) {
    let Some(bank) = experience_bank else {
        tracing::debug!(
            "anti-entropy: SyncRequest received but this node has no experience bank; skipping"
        );
        return;
    };

    let requested = anti_entropy::parse_sync_request_payload(request);
    // ADR-012：游标取主键而非下标。老节点的 `offset` 一律忽略（按空游标
    // 从头回送）：合并路径幂等，重发一轮只浪费带宽，不会造成错漏。
    let cursor = request.cursor.as_str();
    match anti_entropy::serve_sync_request(bank, &requested, cursor, anti_entropy::SYNC_PAGE_SIZE)
        .await
    {
        Ok(page) => {
            let count = page.experiences.len();
            for sync in page.experiences {
                let evt = ProtoEvent {
                    event: Some(
                        sisyphus_bridge_api::cluster_proto::cluster_event::Event::ExperienceSync(
                            sync,
                        ),
                    ),
                };
                if out_tx.send(evt).is_err() {
                    tracing::debug!("anti-entropy: outbound channel closed while serving sync");
                    return;
                }
            }
            // 页尾标记必须在该页所有差量之后发出，否则请求方会提前翻页，
            // 造成后续页与本页交错。
            let end = ProtoEvent {
                event: Some(
                    sisyphus_bridge_api::cluster_proto::cluster_event::Event::SyncPageEnd(
                        sisyphus_bridge_api::cluster_proto::SyncPageEnd {
                            more: page.more,
                            // 已废弃字段恒置 0：老 dial 方读它推进，而新语义下
                            // 「从哪一页继续」由 `next_cursor` 决定。老方读到 0
                            // 会从第一页重来，靠摘要缩短收敛（见 ADR-012）。
                            #[allow(deprecated)]
                            next_offset: 0,
                            next_cursor: page.next_cursor.clone(),
                            delivered: count as u32,
                        },
                    ),
                ),
            };
            let _ = out_tx.send(end);
            tracing::info!(
                sent = count,
                more = page.more,
                next_cursor = %page.next_cursor,
                "anti-entropy: replied to sync request"
            );
        },
        Err(e) => {
            // 反熵失败不影响实时广播与本地写入，只记日志。
            tracing::warn!(error = %e, "anti-entropy: failed to serve sync request");
        },
    }
}

/// Manager ClusterEvent → proto ClusterEvent（部分子集，不含 inbound only 事件）
pub(crate) fn mgr_event_to_proto(evt: MgrEvent) -> Option<ProtoEvent> {
    match evt {
        MgrEvent::PeerJoined(p) => Some(ProtoEvent {
            event: Some(
                sisyphus_bridge_api::cluster_proto::cluster_event::Event::PeerJoined(PeerJoined {
                    peer: Some(ProtoPeerInfo {
                        node_id: p.node_id,
                        grpc_addr: p.grpc_addr,
                        joined_at: p.joined_at,
                    }),
                }),
            ),
        }),
        MgrEvent::PeerLeft { node_id, reason } => Some(ProtoEvent {
            event: Some(
                sisyphus_bridge_api::cluster_proto::cluster_event::Event::PeerLeft(PeerLeft {
                    node_id,
                    reason,
                }),
            ),
        }),
        MgrEvent::StateProposal {
            source_node_id,
            key,
            value,
        } => Some(ProtoEvent {
            event: Some(
                sisyphus_bridge_api::cluster_proto::cluster_event::Event::StateProposal(
                    StateProposal {
                        key,
                        value,
                        vector_clock: Default::default(),
                        source_node_id,
                    },
                ),
            ),
        }),
        MgrEvent::ExperienceSync {
            exp_key,
            version,
            vector_clock_json,
            payload,
        } => Some(ProtoEvent {
            event: Some(
                sisyphus_bridge_api::cluster_proto::cluster_event::Event::ExperienceSync(
                    ExperienceSync {
                        exp_key,
                        version,
                        vector_clock_json,
                        payload,
                    },
                ),
            ),
        }),
    }
}

/// proto ClusterEvent → Manager ClusterEvent
pub(crate) fn proto_to_mgr_event(evt: ProtoEvent) -> Option<MgrEvent> {
    use sisyphus_bridge_api::cluster_proto::cluster_event::Event;
    evt.event.and_then(|e| match e {
        Event::PeerJoined(p) => {
            p.peer.map(|info| MgrEvent::PeerJoined(PeerInfo::new(info.node_id, info.grpc_addr)))
        },
        Event::PeerLeft(pl) => Some(MgrEvent::PeerLeft {
            node_id: pl.node_id,
            reason: pl.reason,
        }),
        // ADR-017：入站状态提案必须进事件总线，否则集群策略权重只有「出去」
        // 没有「回来」——生产里 `Consensus::propose` 没有注入 proposer，这条
        // 流是策略权重唯一的传播路径。
        Event::StateProposal(sp) => Some(MgrEvent::StateProposal {
            source_node_id: sp.source_node_id,
            key: sp.key,
            value: sp.value,
        }),
        Event::ExperienceSync(e) => Some(MgrEvent::ExperienceSync {
            exp_key: e.exp_key,
            version: e.version,
            vector_clock_json: e.vector_clock_json,
            payload: e.payload,
        }),
        // ADR-010 控制消息，不是成员/经验事件：与 `is_page_end` 一样不进入
        // 事件总线，由调用方在转 manager 之前就分流掉。
        Event::SyncRequest(_) | Event::SyncPageEnd(_) => None,
    })
}

/// 应用一个 manager 事件
pub(crate) fn apply_mgr_event(manager: &PeerManager, evt: MgrEvent) {
    match evt {
        MgrEvent::PeerJoined(p) => {
            let _ = manager.on_peer_joined(p);
        },
        MgrEvent::PeerLeft { node_id, reason } => {
            let _ = manager.on_peer_left(&node_id, reason);
        },
        MgrEvent::StateProposal {
            source_node_id,
            key,
            value,
        } => {
            // ADR-017：投递到入站总线，由 StrategyWeightsHandler 消费。
            // 用 deliver_ 而非 broadcast_：事件已来自远端，再广播会形成回环。
            // Phase G：`source_node_id` 随事件一起进总线，供定向判断使用。
            manager.deliver_inbound_state_proposal(source_node_id, key, value);
        },
        MgrEvent::ExperienceSync {
            exp_key,
            version,
            vector_clock_json,
            payload,
        } => {
            // 投递到本地事件总线，由 ExperienceSyncHandler 按 CRDT 合并落库。
            // 此前这里直接丢弃，跨节点经验同步实际从未打通。
            // 注意用 deliver_ 而非 broadcast_：已经来自远端，再转发会形成回环。
            manager.deliver_inbound_experience_sync(exp_key, version, vector_clock_json, payload);
        },
    }
}
