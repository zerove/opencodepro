//! SSE 事件发布：广播端点、维度注入与团队事件转发。
//!
//! 从原 `sse_handlers` 单文件拆出（结构性第十一批，行为不变）。

use axum::{
    extract::{Extension, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;

use crate::http::RestApiState;

use super::SseEvent;

/// 用于内部广播事件的 REST 端点
pub async fn broadcast_event_handler(
    State(state): State<RestApiState>,
    maybe_trace_id: Option<Extension<sisyphus_types::trace::TraceId>>,
    Json(payload): Json<BroadcastEventRequest>,
) -> impl IntoResponse {
    // T4.4：广播事件的 trace id 来自请求头（入口中间件注入），
    // 与执行事件同构 —— 订阅方据此把事件与发起请求串联。
    let trace_id = maybe_trace_id.map(|ext| ext.0.as_str().to_string());
    let event = SseEvent::Custom {
        event_type: payload.event_type.clone(),
        payload: inject_broadcast_dimensions(
            payload.payload.clone(),
            &payload,
            trace_id.as_deref(),
        ),
        timestamp: jiff::Timestamp::now(),
    };

    // 事件始终写入重放缓冲（即使当前无订阅者），断线重连的客户端仍能补收。
    // 但「广播时无人订阅」沿用既有契约：返回 500 提示调用方。
    let outcome = state.sse_broadcaster.publish(event);
    if outcome.receivers > 0 {
        (
            StatusCode::OK,
            Json(json!({"status": "broadcasted", "event_id": outcome.id})),
        )
            .into_response()
    } else {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "No subscribers", "event_id": outcome.id})),
        )
            .into_response()
    }
}

/// 团队事件转发到 SSE 时补齐的归属维度（M1.3）。
///
/// `goal_id` 同时用于 `from_team_event` 补齐事件缺失的目标维度；
/// `project_id` / `trace_id` 会注入 Custom payload，使 `/api/events`
/// 的 `?project_id=` / `?goal_id=` 过滤与请求追踪可用。
#[derive(Debug, Clone, Default)]
pub struct TeamSseScope {
    /// 团队执行目标 ID（事件归属/过滤维度）。
    pub goal_id: Option<String>,
    /// 项目归属（`?project_id=` 过滤维度）。
    pub project_id: Option<String>,
    /// 请求级 trace id（串联入口请求与事件流）。
    pub trace_id: Option<String>,
}

/// 将团队事件流转发到 SSE 广播器（M1.3 广播接线）。
///
/// 将 `TeamEvent` 转换为统一 `SseEvent::Custom(team_*)` 并广播给
/// `/api/events` 订阅者，按 `scope` 补齐 `goal_id`/`project_id`/`trace_id`
/// 维度。接收端关闭（执行结束）后自行退出。
pub async fn forward_team_events_to_sse(
    mut rx: tokio::sync::mpsc::Receiver<sisyphus_tools_agent::team::TeamEvent>,
    publisher: crate::http::sse_replay::SsePublisher,
    scope: TeamSseScope,
) {
    while let Some(event) = rx.recv().await {
        let sse = SseEvent::from_team_event(&event, scope.goal_id.as_deref());
        // publish 会分配全局序号并写入重放缓冲：team 事件因此可在断线后
        // 按 `Last-Event-ID` 补发（窗口受缓冲容量限制）。
        let _ = publisher.publish(inject_team_scope(sse, &scope));
    }
}

/// 把团队执行的归属维度写入 Custom payload（不改动事件类型/业务字段）。
fn inject_team_scope(mut sse: SseEvent, scope: &TeamSseScope) -> SseEvent {
    if let SseEvent::Custom { payload, .. } = &mut sse {
        if let Some(map) = payload.as_object_mut() {
            if let Some(project_id) = scope.project_id.as_deref() {
                map.insert(
                    "project_id".to_string(),
                    serde_json::Value::String(project_id.to_string()),
                );
            }
            if let Some(trace_id) = scope.trace_id.as_deref() {
                map.insert(
                    "trace_id".to_string(),
                    serde_json::Value::String(trace_id.to_string()),
                );
            }
        }
    }
    sse
}

/// 把请求顶层的归属维度写入事件 payload
///
/// 顶层 `sop_id` / `session_id` / `project_id` 是 API 契约里专门的归属声明，
/// 而 `SseEvent::sop_id()` 等对 `Custom` 变体正是从 payload 读取维度。旧实现
/// 只透传 `payload`、丢弃全部顶层字段，于是调用方按契约在顶层传 `sop_id`，
/// 事件却因「无维度」被 `?sop_id=` 服务端过滤永久丢弃 —— 广播返回 200，
/// 看起来成功，实际没有订阅者能收到。
///
/// 优先级：顶层 > payload。顶层字段是专门的归属声明，payload 只是业务载荷；
/// 顶层缺省（或为空白字符串，与订阅侧 `normalize_dimension` 归一化一致）时
/// 不写入，payload 里已有的同名维度原样保留。
///
/// payload 不是对象（如 `null`、数组、标量）时无法注入维度，直接原样返回：
/// 维度缺失只会让过滤条件不匹配，不会破坏事件本身。
fn inject_broadcast_dimensions(
    payload: serde_json::Value,
    req: &BroadcastEventRequest,
    trace_id: Option<&str>,
) -> serde_json::Value {
    let mut map = match payload {
        serde_json::Value::Object(m) => m,
        other => return other,
    };

    // trace id 优先取请求头（请求级归属），payload 内同名字段让位。
    if let Some(trace_id) = trace_id.map(str::trim).filter(|s| !s.is_empty()) {
        map.insert(
            "trace_id".to_string(),
            serde_json::Value::String(trace_id.to_string()),
        );
    }

    for (key, value) in [
        ("sop_id", &req.sop_id),
        ("session_id", &req.session_id),
        ("project_id", &req.project_id),
    ] {
        // 与订阅侧 `?sop_id=` 的空值归一化保持一致：空白不是有效归属声明，
        // 写入它会抹掉 payload 里本已正确的维度。
        if let Some(v) = value.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            map.insert(key.to_string(), serde_json::Value::String(v.to_string()));
        }
    }
    serde_json::Value::Object(map)
}

/// 广播事件请求
#[derive(Debug, Deserialize)]
// 字段豁免说明：`event_type` / `payload` 已被 broadcast_event_handler 使用；
//   `project_id` / `sop_id` / `session_id` 经 inject_broadcast_dimensions
//   写入事件 payload，参与 `?project_id=` / `?sop_id=` / `?session_id=`
//   三维服务端过滤。serde 按字段名反序列化，编译器静态看不见字段读取，
//   故保留 `#[allow(dead_code)]` 并在此登记理由（与项目规范一致）。
#[allow(dead_code)]
pub struct BroadcastEventRequest {
    /// 事件类型。**已生效**
    pub event_type: String,
    /// 事件载荷。**已生效**
    pub payload: serde_json::Value,
    /// 项目 ID。**已生效**：写入事件 payload，参与 `?project_id=` 过滤
    pub project_id: Option<String>,
    /// SOP ID。**已生效**：写入事件 payload，参与 `?sop_id=` 过滤
    pub sop_id: Option<String>,
    /// 会话 ID。**已生效**：写入事件 payload，参与 `?session_id=` 过滤
    pub session_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::sse_handlers::test_support::make_test_state;
    use crate::http::sse_handlers::{matches_filters, SseFilters};
    use std::sync::Arc;
    use std::time::Duration;

    // ── broadcast_event_handler 维度透传 ────────────────────────────
    //
    // 缺陷：handler 只透传 payload，把 BroadcastEventRequest 顶层的
    // sop_id / session_id / project_id 全丢了。而 SseEvent::sop_id()
    // 对 Custom 变体正是从 payload 读维度，于是调用方按 API 契约在
    // 顶层传 sop_id，事件却因「无维度」被 ?sop_id= 过滤永久丢弃。

    /// 顶层维度必须落到事件上，且能被服务端过滤识别。
    /// 走真实 handler，不复制逻辑。
    #[tokio::test]
    async fn broadcast_top_level_dimensions_reach_subscribers() {
        let state = make_test_state(None).await;
        let expected_id = (u64::from(state.sse_broadcaster.boot_epoch()) << 32) + 1;
        let mut rx = state.sse_broadcaster.subscribe();

        let req = BroadcastEventRequest {
            event_type: "custom_event".to_string(),
            payload: serde_json::json!({"message": "hi"}),
            project_id: Some("proj-a".to_string()),
            sop_id: Some("sop-top".to_string()),
            session_id: Some("sess-top".to_string()),
        };
        let resp = broadcast_event_handler(State(state), None, Json(req)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), 4096).await.expect("读取响应体");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("JSON 响应");
        assert_eq!(
            json["event_id"], expected_id,
            "响应必须回传发布序号（boot epoch 基数 + 1），客户端可用作 Last-Event-ID: {json}"
        );

        let ev = rx.recv().await.expect("订阅者应收到广播事件");
        assert_eq!(
            ev.id,
            json["event_id"].as_u64().expect("数字 ID"),
            "广播事件与响应 ID 必须一致"
        );
        assert_eq!(ev.event_type(), "custom_event");
        assert_eq!(
            ev.sop_id(),
            Some("sop-top"),
            "顶层 sop_id 必须成为事件维度，否则 ?sop_id=sop-top 订阅者收不到"
        );
        assert_eq!(ev.session_id(), Some("sess-top"));
        // 业务字段不得被维度注入覆盖
        assert_eq!(ev.payload_field("message"), Some(serde_json::json!("hi")));
    }

    /// payload 里的维度与顶层冲突时，顶层是权威的
    /// （顶层字段是 API 契约里专门的归属声明，payload 只是业务载荷）。
    #[tokio::test]
    async fn top_level_dimensions_override_payload() {
        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();

        let req = BroadcastEventRequest {
            event_type: "custom_event".to_string(),
            payload: serde_json::json!({"sop_id": "from-payload", "session_id": "sess-payload"}),
            project_id: None,
            sop_id: Some("sop-top".to_string()),
            session_id: Some("sess-top".to_string()),
        };
        let resp = broadcast_event_handler(State(state), None, Json(req)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let ev = rx.recv().await.expect("订阅者应收到广播事件");
        assert_eq!(ev.sop_id(), Some("sop-top"));
        assert_eq!(ev.session_id(), Some("sess-top"));
    }

    /// 顶层未提供维度时，payload 内的维度必须原样保留。
    #[tokio::test]
    async fn payload_dimensions_survive_when_top_level_absent() {
        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();

        let req = BroadcastEventRequest {
            event_type: "custom_event".to_string(),
            payload: serde_json::json!({"sop_id": "sop-payload"}),
            project_id: None,
            sop_id: None,
            session_id: None,
        };
        let resp = broadcast_event_handler(State(state), None, Json(req)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let ev = rx.recv().await.expect("订阅者应收到广播事件");
        assert_eq!(
            ev.sop_id(),
            Some("sop-payload"),
            "顶层缺省时应回退到 payload 的维度，不能被 None 抹掉"
        );
    }

    /// 端到端：顶层 sop_id 广播的事件必须能通过 ?sop_id= 过滤。
    /// 只测维度提取不够 —— 还要证明 matches_filters 对它返回 true。
    #[tokio::test]
    async fn top_level_sop_id_is_filterable_end_to_end() {
        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();

        let req = BroadcastEventRequest {
            event_type: "custom_event".to_string(),
            payload: serde_json::json!({}),
            project_id: None,
            sop_id: Some("sop-e2e".to_string()),
            session_id: None,
        };
        let _ = broadcast_event_handler(State(state), None, Json(req)).await;
        let ev = rx.recv().await.expect("订阅者应收到广播事件");

        assert!(
            matches_filters(
                &ev,
                &SseFilters {
                    sop_id: Some("sop-e2e".to_string()),
                    ..Default::default()
                }
            ),
            "?sop_id=sop-e2e 的订阅者必须能收到顶层声明该 sop_id 的事件"
        );
        assert!(
            !matches_filters(
                &ev,
                &SseFilters {
                    sop_id: Some("other-sop".to_string()),
                    ..Default::default()
                }
            ),
            "不得匹配无关 sop_id"
        );
    }

    /// payload 不是对象时不能注入维度，但也不能因此损坏事件。
    #[tokio::test]
    async fn non_object_payload_is_broadcast_unchanged() {
        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();

        for payload in [
            serde_json::Value::Null,
            serde_json::json!([1, 2, 3]),
            serde_json::json!("plain"),
            serde_json::json!(7),
        ] {
            let req = BroadcastEventRequest {
                event_type: "custom_event".to_string(),
                payload: payload.clone(),
                project_id: None,
                sop_id: Some("sop-x".to_string()),
                session_id: None,
            };
            let resp = broadcast_event_handler(State(state.clone()), None, Json(req))
                .await
                .into_response();
            assert_eq!(resp.status(), axum::http::StatusCode::OK, "{payload}");

            let ev = rx.recv().await.expect("订阅者应收到广播事件");
            assert_eq!(
                ev.payload_field_raw(),
                payload,
                "非对象 payload 必须原样送达，不能被维度注入破坏"
            );
            assert_eq!(ev.sop_id(), None);
        }
    }

    /// 顶层空串视为「未声明」，不得抹掉 payload 里已有的维度。
    /// 与 SSE 订阅侧 `normalize_dimension` 的空值归一化保持一致。
    #[tokio::test]
    async fn blank_top_level_dimension_does_not_erase_payload_dimension() {
        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();

        let req = BroadcastEventRequest {
            event_type: "custom_event".to_string(),
            payload: serde_json::json!({"sop_id": "sop-payload"}),
            project_id: Some("   ".to_string()),
            sop_id: Some("  ".to_string()),
            session_id: None,
        };
        let resp = broadcast_event_handler(State(state), None, Json(req)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let ev = rx.recv().await.expect("订阅者应收到广播事件");
        assert_eq!(
            ev.sop_id(),
            Some("sop-payload"),
            "顶层空串不是有效归属声明，不应覆盖 payload 的维度"
        );
        assert_eq!(ev.project_id(), None);
    }

    #[test]
    fn test_broadcast_payload_carries_trace_id() {
        // T4.4：广播事件的 trace id 来自请求头（入口中间件注入），
        // 与执行事件同构；payload 内同名字段让位于请求级归属。
        let req = BroadcastEventRequest {
            event_type: "custom".into(),
            payload: serde_json::json!({"message": "hi"}),
            project_id: None,
            sop_id: None,
            session_id: None,
        };
        let payload = inject_broadcast_dimensions(req.payload.clone(), &req, Some("trace-abc"));
        assert_eq!(payload["trace_id"], "trace-abc");

        // 无 trace id 时不注入该键（保持旧行为）
        let payload = inject_broadcast_dimensions(req.payload.clone(), &req, None);
        assert!(payload.get("trace_id").is_none());
    }

    /// M2.1：LLM 补救事件必须映射为 `team_llm_remediation` 并携带诊断轮次
    /// 与补救任务数量，且保留 goal_id 维度供订阅过滤。
    #[test]
    fn test_llm_remediation_event_maps_to_sse_payload() {
        let event = sisyphus_tools_agent::team::TeamEvent::LlmRemediation {
            round: 2,
            failed_task_ids: vec!["t1".to_string(), "t2".to_string()],
            remediation_task_count: 3,
        };
        let sse = SseEvent::from_team_event(&event, Some("goal-remediation"));
        assert_eq!(sse.event_type(), "team_llm_remediation");
        assert_eq!(sse.goal_id(), Some("goal-remediation"));
        assert_eq!(sse.payload_field("round"), Some(serde_json::json!(2)));
        assert_eq!(
            sse.payload_field("failed_task_ids"),
            Some(serde_json::json!(["t1", "t2"]))
        );
        assert_eq!(
            sse.payload_field("remediation_task_count"),
            Some(serde_json::json!(3))
        );
    }

    #[test]
    fn test_team_events_pass_goal_filter() {
        // M1.3：team 事件必须携带 goal_id 维度，并能被 ?goal_id= 精确过滤。
        let event = sisyphus_tools_agent::team::TeamEvent::TaskStarted {
            task_id: "t1".to_string(),
            agent_id: "metis".to_string(),
            tool_id: "metis/analyse".to_string(),
        };
        let sse = SseEvent::from_team_event(&event, Some("goal-abc"));
        assert_eq!(sse.event_type(), "team_task_started");
        assert_eq!(sse.goal_id(), Some("goal-abc"));
        assert!(matches_filters(
            &sse,
            &SseFilters {
                goal_id: Some("goal-abc".to_string()),
                ..Default::default()
            }
        ));
        assert!(!matches_filters(
            &sse,
            &SseFilters {
                goal_id: Some("goal-other".to_string()),
                ..Default::default()
            }
        ));
    }

    #[tokio::test]
    async fn test_forward_team_events_injects_scope_dimensions() {
        // 转发器必须把 goal/project/trace 维度写进 payload，供订阅过滤与追踪使用。
        use sisyphus_tools_agent::team::TeamEvent;

        let publisher = crate::http::sse_replay::SsePublisher::new(16, 16);
        let mut broadcast_rx = publisher.subscribe();
        let (event_tx, event_rx) = tokio::sync::mpsc::channel(16);
        let handle = tokio::spawn(forward_team_events_to_sse(
            event_rx,
            publisher,
            TeamSseScope {
                goal_id: Some("goal-f".to_string()),
                project_id: Some("proj-f".to_string()),
                trace_id: Some("trace-f".to_string()),
            },
        ));

        event_tx.send(TeamEvent::PlanReady { task_count: 2 }).await.expect("事件应可发送");
        drop(event_tx);

        let ev = broadcast_rx.recv().await.expect("订阅者应收到事件");
        assert_eq!(ev.event_type(), "team_plan_ready");
        assert_eq!(ev.goal_id(), Some("goal-f"));
        assert_eq!(ev.project_id(), Some("proj-f"));
        assert_eq!(
            ev.payload_field("trace_id"),
            Some(serde_json::json!("trace-f"))
        );
        assert!(matches_filters(
            &ev,
            &SseFilters {
                goal_id: Some("goal-f".to_string()),
                project_id: Some("proj-f".to_string()),
                ..Default::default()
            }
        ));

        tokio::time::timeout(std::time::Duration::from_secs(5), handle)
            .await
            .expect("sender 释放后转发器应退出")
            .expect("转发器不得 panic");
    }

    /// team 事件转发必须走发布器：序号连续递增，断线后可按
    /// `Last-Event-ID` 从重放缓冲补发（M1.3）。
    #[tokio::test]
    async fn test_team_events_get_replayable_ids() {
        use sisyphus_tools_agent::team::TeamEvent;

        let publisher = crate::http::sse_replay::SsePublisher::new(16, 16);
        let (event_tx, event_rx) = tokio::sync::mpsc::channel(16);
        let handle = tokio::spawn(forward_team_events_to_sse(
            event_rx,
            publisher.clone(),
            TeamSseScope {
                goal_id: Some("goal-ids".to_string()),
                project_id: Some("proj-ids".to_string()),
                trace_id: None,
            },
        ));

        event_tx.send(TeamEvent::PlanReady { task_count: 2 }).await.expect("发送计划事件");
        event_tx
            .send(TeamEvent::Synthesizing {
                completed: 1,
                failed: 0,
            })
            .await
            .expect("发送聚合事件");
        drop(event_tx);
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("转发器应退出")
            .expect("不得 panic");

        let base = u64::from(publisher.boot_epoch()) << 32;
        let buffered = publisher.replay_since(Some(0));
        let ids: Vec<u64> = buffered.iter().map(|entry| entry.id).collect();
        assert_eq!(
            ids,
            vec![base + 1, base + 2],
            "team 事件必须获得连续发布序号（boot epoch 基数 + 序号）"
        );
        assert_eq!(buffered[0].event_type(), "team_plan_ready");
        assert_eq!(buffered[1].event_type(), "team_synthesizing");
        assert_eq!(buffered[0].goal_id(), Some("goal-ids"));

        // 重连者从第 1 条之后补发：只应拿到第 2 条。
        let resumed = publisher.replay_since(Some(base + 1));
        assert_eq!(resumed.len(), 1);
        assert_eq!(resumed[0].id, base + 2);
    }

    /// 端到端：`POST /api/team/execute` 的响应与 SSE 事件必须带同一
    /// goal/project 维度，客户端可据此过滤本次执行的事件流。
    #[tokio::test]
    async fn team_execute_handler_broadcasts_scoped_events() {
        use crate::http::handlers::team_execute_handler;
        use crate::http::types::{TeamExecuteRequest, WorkspaceContext};
        use sisyphus_tools_agent::team::{TaskNode, TeamPlan};

        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();
        let req = TeamExecuteRequest {
            plan: TeamPlan {
                goal_id: "goal-http".to_string(),
                tasks: vec![TaskNode {
                    id: "bad".to_string(),
                    agent_id: "unknown-agent".to_string(),
                    tool_id: "unknown/tool".to_string(),
                    args: serde_json::json!({}),
                    depends_on: vec![],
                    read_keys: vec![],
                    write_keys: vec![],
                }],
            },
            project_id: Some("proj-http".to_string()),
            event_tx: None,
            impact_retry_rounds: None,
            impact_policy: None,
            recovery_retry_rounds: None,
            llm_remediation_rounds: None,
        };

        let resp = team_execute_handler(
            State(state.clone()),
            WorkspaceContext { project_id: None },
            None,
            Json(req),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body = axum::body::to_bytes(resp.into_body(), 64 * 1024).await.expect("读取响应体");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("响应应为 JSON");
        assert_eq!(json["goal_id"], "goal-http");
        assert_eq!(json["success"], false);
        assert_eq!(json["sse_filter"]["goal_id"], "goal-http");
        assert_eq!(json["sse_filter"]["project_id"], "proj-http");

        let mut saw_complete = false;
        while let Ok(ev) = rx.try_recv() {
            if ev.event_type() == "team_complete" {
                saw_complete = true;
                assert_eq!(ev.goal_id(), Some("goal-http"));
                assert_eq!(ev.project_id(), Some("proj-http"));
                assert!(matches_filters(
                    &ev,
                    &SseFilters {
                        goal_id: Some("goal-http".to_string()),
                        project_id: Some("proj-http".to_string()),
                        ..Default::default()
                    }
                ));
            }
        }
        assert!(saw_complete, "应广播 team_complete 事件");
    }

    /// 配置化重放窗口：`with_sse_replay_capacity` 必须真正改变缓冲容量并裁剪旧事件。
    #[tokio::test]
    async fn test_with_sse_replay_capacity_configures_window() {
        let state = make_test_state(None).await;
        let epoch = state.sse_broadcaster.boot_epoch();
        let state = state.with_sse_replay_capacity(2);
        assert_eq!(state.sse_broadcaster.replay().capacity(), 2);
        assert_eq!(
            state.sse_broadcaster.boot_epoch(),
            epoch,
            "调整重放窗口不得改变 boot epoch（否则已有 Last-Event-ID 会失效）"
        );
        let base = u64::from(epoch) << 32;
        for i in 0..3 {
            state.sse_broadcaster.publish(SseEvent::Custom {
                event_type: "custom_event".to_string(),
                payload: serde_json::json!({"i": i}),
                timestamp: jiff::Timestamp::now(),
            });
        }
        let replayed = state.sse_broadcaster.replay_since(Some(0));
        let ids: Vec<u64> = replayed.iter().map(|e| e.id).collect();
        assert_eq!(
            ids,
            vec![base + 2, base + 3],
            "容量 2 只保留最近两条，旧事件淘汰"
        );
    }

    /// Bridge 共享 `TeamOrchestrator` + 请求级作用域：`builtin:file_write`
    /// 成功后的路径必须记录到本次请求的 `TeamContext`（来源
    /// `tool:file_mutation_sink`），且不污染共享实例下其他上下文。
    #[tokio::test]
    async fn bridge_scoped_orchestrator_records_builtin_file_mutations() {
        use sisyphus_tools_agent::team::{TaskNode, TeamContext, TeamPlan};

        let state = make_test_state(None).await;
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("bridge-scoped.txt");
        let path_str = path.to_string_lossy().to_string();
        let plan = |goal_id: &str| TeamPlan {
            goal_id: goal_id.to_string(),
            tasks: vec![TaskNode {
                id: "write".to_string(),
                agent_id: "builtin".to_string(),
                tool_id: "builtin:file_write".to_string(),
                args: serde_json::json!({"path": path_str, "content": "scoped"}),
                depends_on: vec![],
                read_keys: vec![],
                write_keys: vec![],
            }],
        };

        let scoped_ctx = Arc::new(TeamContext::new());
        let scoped = state.bridge.team_orchestrator.with_file_mutation_context(scoped_ctx.clone());
        let report = scoped
            .execute_plan_with_context(plan("goal-scoped"), scoped_ctx.clone())
            .await
            .expect("scoped team execution");
        assert!(report.success, "report: {report:?}");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read written file"),
            "scoped"
        );
        let sink_paths: Vec<String> = scoped_ctx
            .workspace_changes()
            .into_iter()
            .filter(|c| c.source.as_deref() == Some("tool:file_mutation_sink"))
            .map(|c| c.path)
            .collect();
        assert_eq!(sink_paths, vec![path_str.clone()]);

        // 未装饰的共享实例保持原行为：不会把变更记进新上下文。
        let other_ctx = Arc::new(TeamContext::new());
        let other_report = state
            .bridge
            .team_orchestrator
            .execute_plan_with_context(plan("goal-unscoped"), other_ctx.clone())
            .await
            .expect("unscoped team execution");
        assert!(other_report.success);
        assert!(
            other_ctx
                .workspace_changes()
                .iter()
                .all(|c| c.source.as_deref() != Some("tool:file_mutation_sink")),
            "共享实例不应携带请求级 sink"
        );
    }

    /// 端到端：`POST /api/team/execute` 执行 `builtin:file_write` 后，
    /// 影响评估记录与 `team_workspace_impact` SSE 事件应包含真实写入路径。
    #[tokio::test]
    async fn team_execute_handler_records_builtin_file_mutation_impact() {
        use crate::http::handlers::team_execute_handler;
        use crate::http::types::{TeamExecuteRequest, WorkspaceContext};
        use sisyphus_tools_agent::team::{TaskNode, TeamPlan};

        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("handler-write.txt");
        let path_str = path.to_string_lossy().to_string();

        let req = TeamExecuteRequest {
            plan: TeamPlan {
                goal_id: "goal-builtin-write".to_string(),
                tasks: vec![
                    TaskNode {
                        id: "write".to_string(),
                        agent_id: "builtin".to_string(),
                        tool_id: "builtin:file_write".to_string(),
                        args: serde_json::json!({"path": path_str, "content": "handler"}),
                        depends_on: vec![],
                        read_keys: vec![],
                        write_keys: vec![],
                    },
                    TaskNode {
                        id: "read".to_string(),
                        agent_id: "builtin".to_string(),
                        tool_id: "builtin:file_read".to_string(),
                        args: serde_json::json!({"path": path_str}),
                        depends_on: vec!["write".to_string()],
                        read_keys: vec![],
                        write_keys: vec![],
                    },
                ],
            },
            project_id: Some("proj-builtin".to_string()),
            event_tx: None,
            impact_retry_rounds: None,
            impact_policy: None,
            recovery_retry_rounds: None,
            llm_remediation_rounds: None,
        };

        let resp = team_execute_handler(
            State(state.clone()),
            WorkspaceContext { project_id: None },
            None,
            Json(req),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 256 * 1024).await.expect("读取响应体");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("响应应为 JSON");
        assert_eq!(json["success"], true, "团队执行应成功: {json}");
        assert_eq!(
            std::fs::read_to_string(&path).expect("读取写入文件"),
            "handler"
        );

        let records =
            json["report"]["workspace_impact_records"].as_array().expect("应有影响审计记录");
        assert!(
            records.iter().any(|rec| {
                rec["changed_paths"]
                    .as_array()
                    .is_some_and(|paths| paths.iter().any(|p| p == path_str.as_str()))
                    && rec["affected_task_ids"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|id| id == "read"))
            }),
            "影响记录应含真实写入路径与受影响任务: {records:?}"
        );
        // 请求级 sink 注入记录 + 调度写键推断记录，至少 2 条变更被消费。
        assert!(
            json["report"]["processed_change_count"].as_u64().unwrap_or(0) >= 2,
            "processed_change_count 应体现 sink 注入: {}",
            json["report"]["processed_change_count"]
        );

        let mut saw_impact_path = false;
        while let Ok(ev) = rx.try_recv() {
            if let SseEvent::Custom {
                event_type,
                payload,
                ..
            } = &*ev
            {
                if event_type == "team_workspace_impact" {
                    let has_path = payload["changed_paths"]
                        .as_array()
                        .is_some_and(|paths| paths.iter().any(|p| p == path_str.as_str()));
                    let has_task = payload["affected_task_ids"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|id| id == "read"));
                    saw_impact_path |= has_path && has_task;
                }
            }
        }
        assert!(
            saw_impact_path,
            "应广播含真实路径与受影响任务的 team_workspace_impact"
        );
    }

    /// project_id 过滤必须真的走生产广播链路，而不只是纯函数。
    #[tokio::test]
    async fn test_broadcast_project_id_is_filterable_end_to_end() {
        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();

        let req = BroadcastEventRequest {
            event_type: "custom_event".to_string(),
            payload: serde_json::json!({"data": 1}),
            project_id: Some("proj-e2e".to_string()),
            sop_id: None,
            session_id: None,
        };
        let resp = broadcast_event_handler(State(state), None, Json(req)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let ev = rx.recv().await.expect("订阅者应收到广播事件");
        assert!(matches_filters(
            &ev,
            &SseFilters {
                project_id: Some("proj-e2e".to_string()),
                ..Default::default()
            }
        ));
        assert!(!matches_filters(
            &ev,
            &SseFilters {
                project_id: Some("other-proj".to_string()),
                ..Default::default()
            }
        ));
    }

    /// 非法 `impact_policy` 必须在进入调度前返回 400（不得静默回退默认策略）。
    #[tokio::test]
    async fn team_execute_rejects_invalid_impact_policy() {
        use crate::http::handlers::team_execute_handler;
        use crate::http::types::{TeamExecuteRequest, WorkspaceContext};
        use sisyphus_tools_agent::team::{TaskNode, TeamPlan};

        let state = make_test_state(None).await;
        let req = TeamExecuteRequest {
            plan: TeamPlan {
                goal_id: "goal-bad-policy".to_string(),
                tasks: vec![TaskNode {
                    id: "read".to_string(),
                    agent_id: "builtin".to_string(),
                    tool_id: "builtin:file_read".to_string(),
                    args: json!({"path": "/nonexistent"}),
                    depends_on: vec![],
                    read_keys: vec![],
                    write_keys: vec![],
                }],
            },
            project_id: None,
            event_tx: Some(false),
            impact_retry_rounds: None,
            impact_policy: Some("bogus".to_string()),
            recovery_retry_rounds: None,
            llm_remediation_rounds: None,
        };
        let resp = team_execute_handler(
            State(state),
            WorkspaceContext { project_id: None },
            None,
            Json(req),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(resp.into_body(), 16 * 1024).await.expect("读取响应体");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("响应应为 JSON");
        assert!(
            json["error"].as_str().unwrap_or("").contains("impact_policy"),
            "错误应指出非法 impact_policy: {json}"
        );
    }

    /// M2.1 跨路径接线：`recovery_retry_rounds > 0` 时仅重跑可重试失败
    /// （未知/瞬时/超时/工作区影响），确定性失败不重跑，并广播
    /// `team_recovery_retry` 事件。
    #[tokio::test]
    async fn team_execute_recovery_retry_rounds_retry_only_retryable() {
        use crate::http::handlers::team_execute_handler;
        use crate::http::types::{TeamExecuteRequest, WorkspaceContext};
        use sisyphus_tools_agent::team::{TaskNode, TeamPlan};

        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();
        let req = TeamExecuteRequest {
            plan: TeamPlan {
                goal_id: "goal-recovery".to_string(),
                tasks: vec![
                    // 读取不存在的文件：错误未命中确定性信号 → Unknown（可重试）。
                    TaskNode {
                        id: "missing".to_string(),
                        agent_id: "builtin".to_string(),
                        tool_id: "builtin:file_read".to_string(),
                        args: json!({"path": "/definitely/missing/recovery-retry.txt"}),
                        depends_on: vec![],
                        read_keys: vec![],
                        write_keys: vec![],
                    },
                    // 缺少必填参数：错误含 "Missing required param" → Deterministic（不重试）。
                    TaskNode {
                        id: "bad-args".to_string(),
                        agent_id: "builtin".to_string(),
                        tool_id: "builtin:json_query".to_string(),
                        args: json!({"nope": 1}),
                        depends_on: vec![],
                        read_keys: vec![],
                        write_keys: vec![],
                    },
                ],
            },
            project_id: Some("proj-recovery".to_string()),
            event_tx: None,
            impact_retry_rounds: None,
            impact_policy: None,
            recovery_retry_rounds: Some(1),
            llm_remediation_rounds: None,
        };
        let resp = team_execute_handler(
            State(state.clone()),
            WorkspaceContext { project_id: None },
            None,
            Json(req),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 256 * 1024).await.expect("读取响应体");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("响应应为 JSON");
        assert_eq!(json["success"], false, "确定性失败应保持失败: {json}");
        assert_eq!(
            json["report"]["iterations"], 2,
            "一次初始执行 + 一轮根因定向重跑"
        );
        assert!(
            json["report"]["synthesis"].as_str().unwrap_or("").contains("[recovery-retry]"),
            "synthesis 应标注根因定向重跑: {}",
            json["report"]["synthesis"]
        );

        let mut retries: Vec<serde_json::Value> = Vec::new();
        let mut started: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        while let Ok(ev) = rx.try_recv() {
            if let SseEvent::Custom {
                event_type,
                payload,
                ..
            } = &*ev
            {
                match event_type.as_str() {
                    "team_recovery_retry" => retries.push(payload.clone()),
                    "team_task_started" => {
                        if let Some(id) = payload["task_id"].as_str() {
                            *started.entry(id.to_string()).or_insert(0) += 1;
                        }
                    },
                    _ => {},
                }
            }
        }
        assert_eq!(
            retries.len(),
            1,
            "应恰好广播一次 team_recovery_retry: {retries:?}"
        );
        assert_eq!(retries[0]["round"], 1);
        let retry_ids = retries[0]["task_ids"].as_array().expect("task_ids 应为数组");
        assert!(
            retry_ids.iter().any(|v| v == "missing"),
            "应重试可重试失败: {retry_ids:?}"
        );
        assert!(
            !retry_ids.iter().any(|v| v == "bad-args"),
            "确定性失败不得进入重试列表: {retry_ids:?}"
        );
        assert_eq!(started.get("missing"), Some(&2), "可重试任务应再次启动");
        assert_eq!(started.get("bad-args"), Some(&1), "确定性失败不得重跑");
    }

    /// M1.2 跨路径接线：`impact_retry_rounds > 0` 且未显式指定
    /// `impact_policy` 时，默认启用 `FailAffectedPending`，使受影响待执行
    /// 任务被标记失败并可自动定向重跑成功。
    #[tokio::test]
    async fn team_execute_impact_retry_rounds_default_to_fail_affected_pending() {
        use crate::http::handlers::team_execute_handler;
        use crate::http::types::{TeamExecuteRequest, WorkspaceContext};
        use sisyphus_tools_agent::team::{TaskNode, TeamPlan};

        let state = make_test_state(None).await;
        let mut rx = state.sse_broadcaster.subscribe();
        let dir = tempfile::tempdir().expect("tempdir");
        let shared_path = dir.path().join("shared.txt");
        let shared_str = shared_path.to_string_lossy().to_string();
        let gate_path = dir.path().join("gate.txt");
        let gate_str = gate_path.to_string_lossy().to_string();

        let req = TeamExecuteRequest {
            plan: TeamPlan {
                goal_id: "goal-impact-default".to_string(),
                tasks: vec![
                    TaskNode {
                        id: "write".to_string(),
                        agent_id: "builtin".to_string(),
                        tool_id: "builtin:file_write".to_string(),
                        args: json!({"path": shared_str, "content": "shared"}),
                        depends_on: vec![],
                        read_keys: vec![],
                        write_keys: vec!["shared".to_string()],
                    },
                    TaskNode {
                        id: "gate".to_string(),
                        agent_id: "builtin".to_string(),
                        tool_id: "builtin:file_write".to_string(),
                        args: json!({"path": gate_str, "content": "gate"}),
                        depends_on: vec![],
                        read_keys: vec![],
                        write_keys: vec!["gate".to_string()],
                    },
                    TaskNode {
                        id: "consume".to_string(),
                        agent_id: "builtin".to_string(),
                        tool_id: "builtin:file_read".to_string(),
                        args: json!({"path": shared_str}),
                        depends_on: vec!["gate".to_string()],
                        read_keys: vec!["shared".to_string()],
                        write_keys: vec![],
                    },
                ],
            },
            project_id: Some("proj-impact".to_string()),
            event_tx: None,
            impact_retry_rounds: Some(1),
            impact_policy: None,
            recovery_retry_rounds: None,
            llm_remediation_rounds: None,
        };
        let resp = team_execute_handler(
            State(state.clone()),
            WorkspaceContext { project_id: None },
            None,
            Json(req),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), 256 * 1024).await.expect("读取响应体");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("响应应为 JSON");
        assert_eq!(
            json["success"], true,
            "默认 FailAffectedPending + 重试应恢复: {json}"
        );
        assert_eq!(
            json["report"]["iterations"], 2,
            "一次初始执行 + 一轮影响定向重跑"
        );
        assert!(
            !json["report"]["workspace_impact_records"]
                .as_array()
                .expect("影响记录数组")
                .is_empty(),
            "应记录工作区影响审计"
        );

        let mut saw_impact = false;
        let mut saw_impact_retry = false;
        while let Ok(ev) = rx.try_recv() {
            if let SseEvent::Custom {
                event_type,
                payload,
                ..
            } = &*ev
            {
                match event_type.as_str() {
                    "team_workspace_impact" => {
                        let affected = payload["affected_task_ids"]
                            .as_array()
                            .is_some_and(|ids| ids.iter().any(|id| id == "consume"));
                        saw_impact |= affected;
                    },
                    "team_impact_retry" => {
                        let retried = payload["task_ids"]
                            .as_array()
                            .is_some_and(|ids| ids.iter().any(|id| id == "consume"));
                        saw_impact_retry |= retried;
                    },
                    _ => {},
                }
            }
        }
        assert!(
            saw_impact,
            "应广播受影响任务 consume 的 team_workspace_impact"
        );
        assert!(saw_impact_retry, "应广播重跑 consume 的 team_impact_retry");
    }
}
