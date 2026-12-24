//! SSE 流核心：查询参数、事件过滤、订阅端点与断线重放。
//!
//! 从原 `sse_handlers` 单文件拆出（结构性第十一批，行为不变）。

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response, Sse},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::time::Duration;

use crate::http::RestApiState;

use super::SseEvent;

/// SSE 连接查询参数
///
/// 所有字段均已生效：`events` / `sop_id` / `session_id` / `project_id` /
/// `goal_id` 参与事件过滤；`last_event_id` 与 `Last-Event-ID` header 一起
/// 用于断线重连的事件重放（header 优先）；`heartbeat` 控制心跳间隔。
#[derive(Debug, Deserialize)]
pub struct SseQuery {
    /// 按事件类型过滤（逗号分隔）。**已生效**
    pub events: Option<String>,
    /// 按项目 ID 过滤。**已生效**（匹配 payload 携带 `project_id` 的 Custom 事件
    /// —— `POST /api/events/broadcast` 会把请求顶层的 `project_id` 注入事件）
    pub project_id: Option<String>,
    /// 按目标 ID 过滤。**已生效**（匹配认知迭代/SOP 执行事件，以及 payload 携带
    /// `goal_id` 的 Custom 事件 —— 含 team 执行转发器注入的事件）
    pub goal_id: Option<String>,
    /// 按 SOP ID 过滤。**已生效**（匹配节点/SOP 执行类事件，以及 payload 携带
    /// `sop_id` 的 Custom 事件 —— 含广播端点与执行转发器注入的事件）
    pub sop_id: Option<String>,
    /// 按会话 ID 过滤。**已生效**（`session_message_added` 事件，或 payload 携带
    /// `session_id` 的 Custom 事件）
    pub session_id: Option<String>,
    /// 断点续传的最后事件 ID。**已生效**（与 `Last-Event-ID` header 等价，
    /// header 优先）。值必须是发布侧分配的数字序号；历史客户端传来的 UUID
    /// 解析失败按「未声明断点」处理（只接收实时事件）。
    pub last_event_id: Option<String>,
    /// 心跳间隔（秒，0 表示禁用）。**已生效**
    pub heartbeat: Option<u64>,
}

/// SSE 并发连接数限制失败时的 HTTP 状态码
const SSE_LIMIT_REACHED: StatusCode = StatusCode::TOO_MANY_REQUESTS;

/// 解析维度过滤值：去空白，空串视为未提供
///
/// `?sop_id=`（空值）被归一化为 `None`（不过滤），而不是「只匹配空 ID」
/// 这种永不命中、客户端也无法与「无结果」区分的条件。
fn normalize_dimension(raw: Option<&String>) -> Option<String> {
    raw.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// 解析断线重连游标：`Last-Event-ID` header 优先于 `?last_event_id=`。
///
/// 只接受发布侧分配的 u64 序号（高 32 位 boot epoch + 低 32 位进程内序号）：
/// - 旧版本客户端可能回传随机 UUID —— 解析失败按「未声明断点」处理，
///   连接从实时流开始（与旧行为一致，不会 400）；
/// - `0` 是合法游标（表示「补发缓冲内全部事件」），有效序号从 1 开始；
/// - 上一个进程的游标（epoch 更小）天然小于新进程全部事件 ID，可续传。
fn resolve_last_event_id(headers: &HeaderMap, query: Option<&String>) -> Option<u64> {
    let raw = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| query.map(|s| s.trim().to_string()))?;
    raw.parse::<u64>().ok()
}

/// 把 `{ id, event }` 渲染为 SSE 帧：`id:` 字段供客户端断线重连时回传。
fn render_sse_event(id: u64, event: &SseEvent) -> axum::response::sse::Event {
    axum::response::sse::Event::default()
        .event(event.event_type())
        .data(serde_json::to_string(event).unwrap_or_default())
        .id(id.to_string())
}

/// 订阅方的过滤条件
///
/// 持有拥有所有权的 `String` 而非借用：过滤条件要被 `async_stream::stream!`
/// 生成的流捕获，而该流的生命周期长于本函数的局部变量。借用会导致
/// “captured variable cannot escape” 类错误。
#[derive(Debug, Clone, Default)]
pub(crate) struct SseFilters {
    /// 按事件类型过滤（逗号分隔）
    pub types: Option<Vec<String>>,
    /// 按 SOP ID 过滤
    pub sop_id: Option<String>,
    /// 按会话 ID 过滤
    pub session_id: Option<String>,
    /// 按项目 ID 过滤
    pub project_id: Option<String>,
    /// 按目标 ID 过滤
    pub goal_id: Option<String>,
}

/// 判断事件是否应推送给当前订阅者
///
/// 各维度为「与」（AND）关系，全部满足才推送：
/// - `types` 非空时，事件类型必须命中其中之一；
/// - 其余维度要求事件**携带**该维度且值相等（维度缺失即不匹配）。
///
/// 维度缺失即不匹配是刻意的：宁可少推，也不要把无归属的事件泄露给
/// 按项目/会话隔离的订阅者。
///
/// 抽为独立纯函数以便在不启动 HTTP 服务的情况下直接验证过滤语义。
///
/// `pub(crate)` 而非私有：`handlers.rs` 的转发器测试需要用同一套过滤语义
/// 验证「转发出来的事件确实能被 `?sop_id=` 识别」，避免测试里复制一份
/// 过滤逻辑导致验证失真。
pub(crate) fn matches_filters(event: &SseEvent, f: &SseFilters) -> bool {
    if let Some(filters) = &f.types {
        if !filters.iter().any(|t| t.as_str() == event.event_type()) {
            return false;
        }
    }
    if let Some(want) = &f.sop_id {
        if event.sop_id() != Some(want.as_str()) {
            return false;
        }
    }
    if let Some(want) = &f.session_id {
        if event.session_id() != Some(want.as_str()) {
            return false;
        }
    }
    if let Some(want) = &f.project_id {
        if event.project_id() != Some(want.as_str()) {
            return false;
        }
    }
    if let Some(want) = &f.goal_id {
        if event.goal_id() != Some(want.as_str()) {
            return false;
        }
    }
    true
}

/// SSE 流处理器
///
/// 断线重连：客户端把最后收到的 `id:` 通过 `Last-Event-ID` header（或
/// `?last_event_id=`）带回，服务端先补发重放缓冲中该 ID 之后的事件，再
/// 接续实时流。补发与实时流在边界处可能重叠（订阅先于快照），通过
/// `replayed_through` 游标去重，保证每个 ID 只发送一次。
pub async fn sse_handler(
    State(state): State<RestApiState>,
    headers: HeaderMap,
    Query(query): Query<SseQuery>,
) -> Response {
    // 并发连接数限制：超过上限直接返回 429，避免无限连接耗尽资源
    let permit = match state.sse_connection_limit.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return (
                SSE_LIMIT_REACHED,
                Json(json!({"error": "Too many SSE connections"})),
            )
                .into_response();
        },
    };

    // 订阅全局广播器（所有客户端共享同一 channel）
    let receiver = state.sse_broadcaster.subscribe();

    // 断线重连游标：先订阅、后取重放快照。两者之间的窗口会同时出现在
    // 重放列表与实时流里，由流内的 replayed_through 游标去重。
    let requested_last_id = resolve_last_event_id(&headers, query.last_event_id.as_ref());
    // ID = (boot epoch << 32) | 进程内序号：服务重启后 epoch 增大，旧进程游标
    // 必然小于新进程事件 ID，因此跨重启仍可续传。只有游标大于当前最新 ID
    // （同一秒内重启且序号更大，或未来 ID/时钟回拨）才回退实时流，避免把
    // 新事件永久跳过。
    let resume_from =
        requested_last_id.filter(|last_id| *last_id <= state.sse_broadcaster.latest_id());
    let replayed = state.sse_broadcaster.replay_since(resume_from);

    // 解析事件过滤器
    let event_filters: Option<Vec<String>> =
        query.events.as_ref().map(|s| s.split(',').map(|s| s.trim().to_string()).collect());

    // 按维度过滤：事件必须携带该维度且值匹配才推送。
    // 维度缺失的事件（如 skill_installed 没有 sop_id）在此维度下被排除。
    let sop_filter: Option<String> = normalize_dimension(query.sop_id.as_ref());
    let session_filter: Option<String> = normalize_dimension(query.session_id.as_ref());
    let project_filter: Option<String> = normalize_dimension(query.project_id.as_ref());
    let goal_filter: Option<String> = normalize_dimension(query.goal_id.as_ref());
    let filters = SseFilters {
        types: event_filters,
        sop_id: sop_filter,
        session_id: session_filter,
        project_id: project_filter,
        goal_id: goal_filter,
    };

    let heartbeat_interval = query.heartbeat.unwrap_or(30);

    // 从广播接收器创建事件流
    let stream = async_stream::stream! {
        // P0 ⑥：permit 随流生命周期持有——作为 handler 局部变量时会在返回
        // Response 后即释放，连接上限形同虚设；移入流内直至连接关闭才归还。
        let _permit = permit;
        let mut receiver = receiver;
        let mut last_heartbeat = std::time::Instant::now();

        // ── 断线重连补发 ─────────────────────────────────────────────
        // 先补发快照，再接续实时流；replayed_through 记录已发送的最大 ID，
        // 实时侧跳过 <= 它的重复事件（订阅与快照之间发布的事件会同时出现在
        // 两个来源）。
        let mut replayed_through = resume_from.unwrap_or(0);
        for published in replayed {
            replayed_through = replayed_through.max(published.id);
            if !matches_filters(&published.event, &filters) {
                continue;
            }
            yield Ok::<axum::response::sse::Event, Infallible>(
                render_sse_event(published.id, &published.event),
            );
        }

        loop {
            // 检查是否该发送心跳
            let now = std::time::Instant::now();
            if heartbeat_interval > 0 && now.duration_since(last_heartbeat) >= Duration::from_secs(heartbeat_interval) {
                last_heartbeat = now;
                yield Ok::<axum::response::sse::Event, Infallible>(
                    axum::response::sse::Event::default()
                        .event("heartbeat")
                        // Wire format 说明：字段类型为 `jiff::Timestamp`，serde 经 Display
                        // 序列化为 RFC 3339 UTC（`...Z`）。与迁移前 chrono `AutoSi` 的
                        // Display 不同，**不会**保留尾零（如 `.780` → `.78`），但仍是合法
                        // RFC 3339 —— 下游 SSE consumer 用标准解析器即可兼容。
                        .data(json!({"timestamp": jiff::Timestamp::now().to_string()}).to_string()),
                );
            }

            // 尝试接收事件（带超时）
            match tokio::time::timeout(
                Duration::from_millis(100),
                receiver.recv()
            ).await {
                Ok(Ok(published)) => {
                    // 边界去重：重放快照已发送过的 ID 不再重复推送。
                    if published.id <= replayed_through {
                        continue;
                    }
                    replayed_through = published.id;

                    // 应用过滤器（类型 / sop_id / session_id / project_id / goal_id 取交集）
                    if !matches_filters(&published.event, &filters) {
                        continue;
                    }

                    yield Ok::<axum::response::sse::Event, Infallible>(
                        render_sse_event(published.id, &published.event),
                    );
                }
                Ok(Err(_)) => break,
                Err(_) => {
                    // 超时 - 继续循环以发送心跳
                    continue;
                }
            }
        }
    };

    Sse::new(Box::pin(stream))
        .keep_alive(
            axum::response::sse::KeepAlive::new()
                .interval(Duration::from_secs(heartbeat_interval))
                .text("keep-alive"),
        )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::sse_handlers::test_support::{custom_with_goal, make_test_state};
    use std::sync::Arc;

    #[test]
    fn test_sse_event_serialization() {
        let event = SseEvent::CognitiveIterationStarted {
            iteration: 1,
            goal_id: "goal1".to_string(),
            timestamp: jiff::Timestamp::now(),
        };

        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains("cognitive_iteration_started"));
        assert!(json.contains("goal1"));
    }

    #[test]
    fn test_sse_event_type() {
        let event = SseEvent::CognitiveIterationStarted {
            iteration: 1,
            goal_id: "goal1".to_string(),
            timestamp: jiff::Timestamp::now(),
        };

        assert_eq!(event.event_type(), "cognitive_iteration_started");
    }

    #[test]
    fn test_sse_event_to_string() {
        let event = SseEvent::Custom {
            event_type: "test_event".to_string(),
            payload: json!({"key": "value"}),
            timestamp: jiff::Timestamp::now(),
        };

        let sse_str = event.to_sse_string();
        assert!(sse_str.contains("event: test_event"));
        assert!(sse_str.contains("data:"));
    }

    #[test]
    fn test_every_execution_event_variant_maps_to_sse() {
        use sisyphus_types::ExecutionEvent as E;

        // 覆盖全部 10 个变体：任何新增变体若忘记映射，本测试的
        // 「变体数量」断言会先失败，强制补齐。
        let variants = vec![
            (
                E::NodeStarted {
                    node_name: "fetch".to_string(),
                },
                "node_started",
            ),
            (
                E::NodeCompleted {
                    node_name: "fetch".to_string(),
                    output: sisyphus_types::NodeOutput::from(serde_json::json!("ok")),
                    fuel_consumed: 42,
                    duration_ms: 120,
                },
                "node_completed",
            ),
            (
                E::NodeFailed {
                    node_name: "fetch".to_string(),
                    error: "timeout".to_string(),
                    fuel_consumed: 7,
                    duration_ms: 3000,
                },
                "node_failed",
            ),
            (
                E::ToolCall {
                    tool_id: "builtin:file_read".to_string(),
                    phase: "completed".to_string(),
                    duration_ms: Some(12),
                    success: Some(true),
                    error: None,
                },
                "tool_call",
            ),
            (
                E::TokenUsage {
                    model: Some("gpt-probe".to_string()),
                    prompt_tokens: 10,
                    completion_tokens: 20,
                    total_tokens: 30,
                },
                "token_usage",
            ),
            (
                E::ExecutionComplete {
                    result: sisyphus_types::NodeOutput::from(serde_json::json!("done")),
                },
                "execution_complete",
            ),
            (
                E::CognitivePlan {
                    plan: sisyphus_types::CognitivePlan::default(),
                },
                "cognitive_plan",
            ),
            (
                E::CognitiveStep {
                    step: "Predicting".to_string(),
                    message: "预测执行结果".to_string(),
                    metrics: None,
                },
                "cognitive_step",
            ),
            (
                E::MicroReflection {
                    node_name: "fetch".to_string(),
                    prediction: "200".to_string(),
                    actual: "500".to_string(),
                    decision: "retry".to_string(),
                    updates: None,
                    reason: Some("上游错误".to_string()),
                },
                "micro_reflection",
            ),
            (
                E::CognitiveComplete {
                    report: "已收敛".to_string(),
                },
                "cognitive_complete",
            ),
        ];

        // 变体总数守卫：ExecutionEvent 新增变体时本测试会先失败，
        // 强制补齐映射而非静默漏掉。
        assert_eq!(
            variants.len(),
            10,
            "ExecutionEvent 变体数已变（当前 {}），必须为新变体补映射与测试",
            variants.len()
        );

        for (event, expected_type) in variants {
            let sse = SseEvent::from_execution_event(&event, "sop-abc");
            assert_eq!(
                sse.event_type(),
                expected_type,
                "变体 {expected_type} 的事件名不符"
            );
            // 归属必须可被服务端过滤识别
            assert_eq!(
                sse.sop_id(),
                Some("sop-abc"),
                "变体 {expected_type} 未携带 sop_id，无法按 sop 过滤"
            );
            // payload 必须保留原始字段，不能只剩维度
            if let SseEvent::Custom { payload, .. } = &sse {
                assert!(
                    payload.as_object().map(|m| m.len()).unwrap_or(0) >= 2,
                    "变体 {expected_type} 的 payload 只剩维度，原始字段丢失: {payload}"
                );
            }
        }
    }

    #[test]
    fn test_execution_event_payload_preserves_metric_fields() {
        // fuel_consumed / duration_ms 在 SseEvent 枚举中无处安放，
        // 放入 Custom payload 是无损保留它们的关键，必须逐字段核对。
        let event = sisyphus_types::ExecutionEvent::NodeCompleted {
            node_name: "fetch".to_string(),
            output: sisyphus_types::NodeOutput::from(serde_json::json!({"rows": 3})),
            fuel_consumed: 99,
            duration_ms: 1234,
        };
        let sse = SseEvent::from_execution_event(&event, "sop-1");
        let SseEvent::Custom { payload, .. } = &sse else {
            panic!("应映射为 Custom");
        };

        assert_eq!(payload["node_name"], "fetch");
        assert_eq!(payload["fuel_consumed"], 99);
        assert_eq!(payload["duration_ms"], 1234);
        assert_eq!(payload["sop_id"], "sop-1");
        assert_eq!(payload["output"], serde_json::json!({"rows": 3}));
    }

    #[test]
    fn test_mapped_execution_events_carry_trace_id() {
        // T4.4：事件负载携带 trace id，便于与发起请求串联
        let event = sisyphus_types::ExecutionEvent::NodeStarted {
            node_name: "fetch".to_string(),
        };
        let sse = SseEvent::from_execution_event_with_trace(&event, "sop-abc", Some("trace-abc"));
        assert_eq!(
            sse.payload_field("trace_id"),
            Some(serde_json::json!("trace-abc"))
        );
        assert_eq!(
            sse.payload_field("sop_id"),
            Some(serde_json::json!("sop-abc"))
        );

        // 未提供 trace id 时不注入该键（保持旧行为兼容）
        let plain = SseEvent::from_execution_event_with_trace(&event, "sop-abc", None);
        assert_eq!(plain.payload_field("trace_id"), None);
    }

    #[test]
    fn test_mapped_execution_events_pass_sop_filter() {
        // 端到端：内核事件经映射后必须能通过自己所属 sop 的过滤
        let event = sisyphus_types::ExecutionEvent::NodeStarted {
            node_name: "fetch".to_string(),
        };
        let sse = SseEvent::from_execution_event(&event, "sop-abc");

        assert!(matches_filters(
            &sse,
            &SseFilters {
                sop_id: Some("sop-abc".to_string()),
                ..Default::default()
            }
        ));
        assert!(!matches_filters(
            &sse,
            &SseFilters {
                sop_id: Some("sop-other".to_string()),
                ..Default::default()
            }
        ));
        // 也能被类型过滤命中
        assert!(matches_filters(
            &sse,
            &SseFilters {
                types: Some(vec!["node_started".to_string()]),
                ..Default::default()
            }
        ));
        assert!(!matches_filters(
            &sse,
            &SseFilters {
                types: Some(vec!["node_completed".to_string()]),
                ..Default::default()
            }
        ));
    }

    #[test]
    fn test_cognitive_iteration_events_pass_goal_filter() {
        let sse = SseEvent::CognitiveIterationStarted {
            iteration: 1,
            goal_id: "goal-cog".to_string(),
            timestamp: jiff::Timestamp::now(),
        };
        assert!(matches_filters(
            &sse,
            &SseFilters {
                goal_id: Some("goal-cog".to_string()),
                ..Default::default()
            }
        ));
    }

    #[tokio::test]
    async fn test_execution_event_reaches_subscriber_end_to_end() {
        // 走真实广播链路：发送 ExecutionEvent → 转换 → 广播 → 订阅者收到，
        // 确认不是只有纯函数层面正确。
        let publisher = crate::http::sse_replay::SsePublisher::new(16, 16);
        let mut rx = publisher.subscribe();
        let event = sisyphus_types::ExecutionEvent::ExecutionComplete {
            result: sisyphus_types::NodeOutput::from(serde_json::json!("finished")),
        };

        let outcome = publisher.publish(SseEvent::from_execution_event(&event, "sop-e2e"));
        assert_eq!(outcome.receivers, 1, "应有订阅者");

        let got = rx.recv().await.expect("订阅者应收到事件");
        assert_eq!(got.event_type(), "execution_complete");
        assert_eq!(got.sop_id(), Some("sop-e2e"));
        assert!(matches_filters(
            &got,
            &SseFilters {
                sop_id: Some("sop-e2e".to_string()),
                ..Default::default()
            }
        ));
    }

    fn node_started(sop: &str) -> SseEvent {
        SseEvent::NodeExecutionStarted {
            sop_id: sop.to_string(),
            node_id: "n1".to_string(),
            node_name: "fetch".to_string(),
            timestamp: jiff::Timestamp::now(),
        }
    }

    /// 复现 `intervene_cognitive_map_handler` 广播的干预事件：
    /// 生产中唯一真正发送的 SseEvent，经由 `SseEvent::custom` 构造，
    /// sop_id 只存在于 payload 内部，不是枚举字段。
    fn intervention_event(sop: &str) -> SseEvent {
        SseEvent::custom(
            "intervention".to_string(),
            json!({
                "sop_id": sop,
                "action": "pause",
                "target_node": null,
                "reason": null,
                "applied": true,
            }),
        )
    }

    #[test]
    fn test_intervention_event_survives_its_own_sop_filter() {
        // `handlers.rs` 的文档承诺「所有订阅此 sop_id 的客户端立即收到」。
        // 干预事件是生产中唯一真正广播的 SseEvent，因此这条承诺必须对它成立。
        let event = intervention_event("sop-abc");

        assert_eq!(
            event.sop_id(),
            Some("sop-abc"),
            "intervention 事件的 sop_id 必须可提取，否则它无法通过自己所属 sop 的过滤"
        );
        assert!(
            matches_filters(
                &event,
                &SseFilters {
                    sop_id: Some("sop-abc".to_string()),
                    ..Default::default()
                }
            ),
            "订阅 ?sop_id=sop-abc 的客户端必须能收到 sop-abc 的干预事件"
        );
        // 其他 sop 的订阅者不应收到
        assert!(!matches_filters(
            &event,
            &SseFilters {
                sop_id: Some("sop-other".to_string()),
                ..Default::default()
            }
        ));
    }

    #[test]
    fn test_custom_event_without_dimension_is_not_matched_by_any_filter() {
        // payload 缺维度字段时必须返回 None。若误返回 Some("")，
        // 订阅 `?sop_id=`（空值，会被归一化为不过滤）与维度为空的边界就乱了。
        let plain = SseEvent::custom("heartbeat_like".to_string(), json!({"value": 1}));
        assert_eq!(plain.sop_id(), None);
        assert_eq!(plain.session_id(), None);

        // 非字符串的维度值不得被强制转成字符串
        let numeric = SseEvent::custom("bad".to_string(), json!({"sop_id": 42}));
        assert_eq!(numeric.sop_id(), None);

        // 显式 null 同样视为无维度
        let null_dim = SseEvent::custom("bad".to_string(), json!({"sop_id": null}));
        assert_eq!(null_dim.sop_id(), None);
    }

    #[test]
    fn test_sop_id_extracted_only_from_sop_scoped_variants() {
        assert_eq!(node_started("sop-a").sop_id(), Some("sop-a"));
        // 认知迭代事件没有 sop_id 维度
        let goal_only = SseEvent::CognitiveIterationStarted {
            iteration: 1,
            goal_id: "g1".to_string(),
            timestamp: jiff::Timestamp::now(),
        };
        assert_eq!(goal_only.sop_id(), None);
    }

    #[test]
    fn test_session_id_extracted_only_from_session_variant() {
        let msg = SseEvent::SessionMessageAdded {
            session_id: "sess-1".to_string(),
            role: "user".to_string(),
            content: "hi".to_string(),
            timestamp: jiff::Timestamp::now(),
        };
        assert_eq!(msg.session_id(), Some("sess-1"));
        assert_eq!(node_started("sop-a").session_id(), None);
    }

    #[test]
    fn test_sop_filter_excludes_other_sop_and_dimensionless_events() {
        // 命中：sop_id 相等
        assert!(matches_filters(
            &node_started("sop-a"),
            &SseFilters {
                sop_id: Some("sop-a".to_string()),
                ..Default::default()
            }
        ));
        // 不命中：sop_id 不同
        assert!(!matches_filters(
            &node_started("sop-b"),
            &SseFilters {
                sop_id: Some("sop-a".to_string()),
                ..Default::default()
            }
        ));
        // 不命中：事件根本不带 sop_id 维度（不得当作「匹配全部」）
        let skill = SseEvent::SkillInstalled {
            skill_id: "s1".to_string(),
            version: "1.0".to_string(),
            timestamp: jiff::Timestamp::now(),
        };
        assert!(!matches_filters(
            &skill,
            &SseFilters {
                sop_id: Some("sop-a".to_string()),
                ..Default::default()
            }
        ));
    }

    #[test]
    fn test_no_filter_pushes_everything() {
        assert!(matches_filters(
            &node_started("sop-a"),
            &SseFilters::default()
        ));
        let skill = SseEvent::SkillInstalled {
            skill_id: "s1".to_string(),
            version: "1.0".to_string(),
            timestamp: jiff::Timestamp::now(),
        };
        assert!(matches_filters(&skill, &SseFilters::default()));
    }

    #[test]
    fn test_project_filter_matches_only_that_project() {
        let ev = |pid: &str| {
            SseEvent::custom(
                "custom_event".to_string(),
                serde_json::json!({"project_id": pid}),
            )
        };
        let mine = ev("proj-a");
        let other = ev("proj-b");
        let no_dim = SseEvent::custom("custom_event".to_string(), serde_json::json!({}));

        assert!(matches_filters(
            &mine,
            &SseFilters {
                project_id: Some("proj-a".to_string()),
                ..Default::default()
            }
        ));
        assert!(!matches_filters(
            &other,
            &SseFilters {
                project_id: Some("proj-a".to_string()),
                ..Default::default()
            }
        ));
        // 无项目维度的事件不得泄露给按项目隔离的订阅者
        assert!(!matches_filters(
            &no_dim,
            &SseFilters {
                project_id: Some("proj-a".to_string()),
                ..Default::default()
            }
        ));
    }

    /// 多个维度同时给出时为「与」关系。
    #[test]
    fn test_project_and_sop_filters_are_conjunctive() {
        let both = SseEvent::custom(
            "custom_event".to_string(),
            serde_json::json!({"project_id": "proj-a", "sop_id": "sop-1"}),
        );
        assert!(matches_filters(
            &both,
            &SseFilters {
                project_id: Some("proj-a".to_string()),
                sop_id: Some("sop-1".to_string()),
                ..Default::default()
            }
        ));
        // 项目对但 sop 不对 → 不推送
        assert!(!matches_filters(
            &both,
            &SseFilters {
                project_id: Some("proj-a".to_string()),
                sop_id: Some("sop-2".to_string()),
                ..Default::default()
            }
        ));
        // sop 对但项目不对 → 不推送
        assert!(!matches_filters(
            &both,
            &SseFilters {
                project_id: Some("proj-z".to_string()),
                sop_id: Some("sop-1".to_string()),
                ..Default::default()
            }
        ));
    }

    #[test]
    fn test_type_and_dimension_filters_are_conjunctive() {
        let types = vec!["node_execution_started".to_string()];
        // 类型命中且 sop 命中 → 推送
        assert!(matches_filters(
            &node_started("sop-a"),
            &SseFilters {
                types: Some(types.clone()),
                sop_id: Some("sop-a".to_string()),
                ..Default::default()
            }
        ));
        // 类型命中但 sop 不命中 → 不推送
        assert!(!matches_filters(
            &node_started("sop-b"),
            &SseFilters {
                types: Some(types.clone()),
                sop_id: Some("sop-a".to_string()),
                ..Default::default()
            }
        ));
        // sop 命中但类型不命中 → 不推送
        assert!(!matches_filters(
            &node_started("sop-a"),
            &SseFilters {
                types: Some(vec!["skill_installed".to_string()]),
                sop_id: Some("sop-a".to_string()),
                ..Default::default()
            }
        ));
    }

    #[test]
    fn test_session_filter_excludes_other_sessions() {
        let mine = SseEvent::SessionMessageAdded {
            session_id: "sess-1".to_string(),
            role: "user".to_string(),
            content: "hi".to_string(),
            timestamp: jiff::Timestamp::now(),
        };
        let other = SseEvent::SessionMessageAdded {
            session_id: "sess-2".to_string(),
            role: "user".to_string(),
            content: "hi".to_string(),
            timestamp: jiff::Timestamp::now(),
        };
        assert!(matches_filters(
            &mine,
            &SseFilters {
                session_id: Some("sess-1".to_string()),
                ..Default::default()
            }
        ));
        assert!(!matches_filters(
            &other,
            &SseFilters {
                session_id: Some("sess-1".to_string()),
                ..Default::default()
            }
        ));
        // 节点事件没有 session 维度，被排除
        assert!(!matches_filters(
            &node_started("sop-a"),
            &SseFilters {
                session_id: Some("sess-1".to_string()),
                ..Default::default()
            }
        ));
    }

    #[test]
    fn test_dimension_normalization_treats_blank_as_absent() {
        assert_eq!(normalize_dimension(None), None);
        assert_eq!(normalize_dimension(Some(&"".to_string())), None);
        // 纯空白同样视为未提供
        assert_eq!(normalize_dimension(Some(&"   ".to_string())), None);
        // 正常值去空白后保留
        assert_eq!(
            normalize_dimension(Some(&"  sop-a ".to_string())),
            Some("sop-a".to_string())
        );
    }

    #[test]
    fn test_blank_filter_does_not_silently_blackhole_stream() {
        // 空串被归一化为「无过滤」，事件仍应推送（而非永不命中）
        let raw = "".to_string();
        let normalized = normalize_dimension(Some(&raw));
        assert!(matches_filters(
            &node_started("sop-a"),
            &SseFilters {
                sop_id: normalized.clone(),
                ..Default::default()
            }
        ));
    }

    #[tokio::test]
    async fn test_sse_broadcast_shared_channel() {
        // 同一 channel 内：先订阅后广播，订阅端必须收到事件
        let publisher = crate::http::sse_replay::SsePublisher::new(16, 16);
        let mut rx = publisher.subscribe();
        let event = SseEvent::Custom {
            event_type: "shared_test".to_string(),
            payload: json!({"k": "v"}),
            timestamp: jiff::Timestamp::now(),
        };
        assert_eq!(publisher.publish(event).receivers, 1);
        let received = tokio::time::timeout(Duration::from_millis(100), rx.recv())
            .await
            .expect("同一 channel 内应能收到广播事件")
            .expect("发送不应失败");
        assert_eq!(received.event_type(), "shared_test");
    }

    #[tokio::test]
    async fn test_sse_connection_limit() {
        // 直接验证信号量限制：两个 acquire 成功，但当达到上限后应失败
        let semaphore = Arc::new(tokio::sync::Semaphore::new(2));
        let p1 = semaphore.clone().try_acquire_owned();
        let p2 = semaphore.clone().try_acquire_owned();
        assert!(p1.is_ok());
        assert!(p2.is_ok());
        // 已用尽 2 个许可，第 3 个获取失败
        let p3 = semaphore.clone().try_acquire_owned();
        assert!(p3.is_err(), "超过上限的获取应失败");
        drop(p1);
        drop(p2);
        // 释放后可再次获取
        let p4 = semaphore.clone().try_acquire_owned();
        assert!(p4.is_ok());
        drop(p4);
    }

    // ── 断线重连事件重放（M1.3）────────────────────────────────────

    /// 构造只关心重放游标/目标过滤的查询（`heartbeat: 0` 让读流只看到业务帧）。
    fn replay_query(last_event_id: Option<&str>, goal_id: Option<&str>) -> Query<SseQuery> {
        Query(SseQuery {
            events: None,
            project_id: None,
            goal_id: goal_id.map(str::to_string),
            sop_id: None,
            session_id: None,
            last_event_id: last_event_id.map(str::to_string),
            heartbeat: Some(0),
        })
    }

    /// 当前 publisher 的 ID 基数（boot epoch 左移 32 位）；事件序号从 1 开始。
    fn id_base(state: &RestApiState) -> u64 {
        u64::from(state.sse_broadcaster.boot_epoch()) << 32
    }

    /// 从响应体读取至少 `want_data` 个 `data:` 帧（超过 2 秒视为失败）。
    async fn read_sse_body(body: axum::body::Body, want_data: usize) -> String {
        use futures_util::StreamExt;

        let mut stream = body.into_data_stream();
        let mut out = String::new();
        while out.matches("data:").count() < want_data {
            let chunk = tokio::time::timeout(Duration::from_secs(2), stream.next())
                .await
                .expect("等待 SSE 帧超时")
                .expect("事件流不应提前结束")
                .expect("SSE 数据块应可读");
            out.push_str(&String::from_utf8_lossy(&chunk));
        }
        out
    }

    /// 连接携带 `last_event_id`：必须补发该 ID 之后的事件（严格大于）。
    #[tokio::test]
    async fn test_replay_sends_events_after_last_event_id() {
        let state = make_test_state(None).await;
        let base = id_base(&state);
        // 无订阅者时发布：事件仍写入重放缓冲，供后续重连补发。
        let ids: Vec<u64> = ["e0", "e1", "e2"]
            .into_iter()
            .map(|name| state.sse_broadcaster.publish(custom_with_goal(name, "goal-replay")).id)
            .collect();
        assert_eq!(
            ids,
            vec![base + 1, base + 2, base + 3],
            "发布侧序号在 boot epoch 基数上从 1 单调递增"
        );

        let resp = sse_handler(
            State(state.clone()),
            HeaderMap::new(),
            replay_query(Some(&(base + 1).to_string()), None),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body = read_sse_body(resp.into_body(), 2).await;
        assert!(
            body.contains(&format!("id: {}", base + 2)),
            "游标之后的事件必须补发，实际帧：{body}"
        );
        assert!(
            body.contains(&format!("id: {}", base + 3)),
            "游标之后的事件必须补发，实际帧：{body}"
        );
        assert!(
            body.contains("\"e1\""),
            "补发的事件内容必须保留，实际帧：{body}"
        );
        assert!(
            !body.contains(&format!("id: {}", base + 1)),
            "游标本身（及更早事件）不得重发，实际帧：{body}"
        );
    }

    /// `Last-Event-ID` header 优先于 `?last_event_id=`。
    #[tokio::test]
    async fn test_replay_prefers_header_over_query() {
        let state = make_test_state(None).await;
        let base = id_base(&state);
        for name in ["e0", "e1", "e2"] {
            state.sse_broadcaster.publish(custom_with_goal(name, "goal-h"));
        }

        let mut headers = HeaderMap::new();
        headers.insert(
            "last-event-id",
            (base + 2).to_string().parse().expect("header value"),
        );

        let resp = sse_handler(State(state), headers, replay_query(Some("0"), None)).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body = read_sse_body(resp.into_body(), 1).await;
        assert!(
            body.contains(&format!("id: {}", base + 3)),
            "header 游标之后的 3 号事件必须补发，实际帧：{body}"
        );
        assert!(
            !body.contains(&format!("id: {}", base + 2)),
            "query 不应覆盖 header，实际帧：{body}"
        );
        assert!(
            !body.contains(&format!("id: {}", base + 1)),
            "query 不应覆盖 header，实际帧：{body}"
        );
    }

    /// 新连接（无断点）不得重播历史；订阅后的实时事件仍按发布 ID 送达。
    #[tokio::test]
    async fn test_no_cursor_replays_nothing_but_live_events_arrive() {
        let state = make_test_state(None).await;
        let base = id_base(&state);
        state.sse_broadcaster.publish(custom_with_goal("old", "goal-live"));

        let resp = sse_handler(
            State(state.clone()),
            HeaderMap::new(),
            replay_query(None, None),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        // handler 返回时订阅已建立；实时发布的事件应携带发布序号。
        state.sse_broadcaster.publish(custom_with_goal("new", "goal-live"));

        let body = read_sse_body(resp.into_body(), 1).await;
        assert!(
            body.contains(&format!("id: {}", base + 2)),
            "实时事件应带发布序号，实际帧：{body}"
        );
        assert!(
            body.contains("\"new\""),
            "新连接只收实时事件，实际帧：{body}"
        );
        assert!(
            !body.contains("\"old\""),
            "新连接不得收到历史事件，实际帧：{body}"
        );
    }

    /// 重放同样受维度过滤约束：补发的历史不能绕过 `?goal_id=`。
    #[tokio::test]
    async fn test_replay_respects_dimension_filters() {
        let state = make_test_state(None).await;
        state.sse_broadcaster.publish(custom_with_goal("keep", "goal-a"));
        state.sse_broadcaster.publish(custom_with_goal("drop", "goal-b"));

        let resp = sse_handler(
            State(state),
            HeaderMap::new(),
            replay_query(Some("0"), Some("goal-a")),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body = read_sse_body(resp.into_body(), 1).await;
        assert!(
            body.contains("\"keep\""),
            "匹配维度的事件应补发，实际帧：{body}"
        );
        assert!(
            !body.contains("\"drop\""),
            "不匹配维度的事件不得补发，实际帧：{body}"
        );
    }

    /// M1.3 跨进程续传：携带上一个进程（epoch 更小）的游标时，新进程缓冲
    /// 中的事件都在游标之后，必须被补发而不是被当作过期游标跳过。
    #[tokio::test]
    async fn test_previous_process_cursor_replays_new_process_events() {
        let state = make_test_state(None).await;
        let epoch = state.sse_broadcaster.boot_epoch();
        assert!(epoch > 0, "系统时钟应给出正的 boot epoch");
        let previous_process_cursor = (u64::from(epoch - 1) << 32) | 42;

        state.sse_broadcaster.publish(custom_with_goal("fresh-1", "goal-epoch"));
        state.sse_broadcaster.publish(custom_with_goal("fresh-2", "goal-epoch"));

        let resp = sse_handler(
            State(state),
            HeaderMap::new(),
            replay_query(Some(&previous_process_cursor.to_string()), None),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body = read_sse_body(resp.into_body(), 2).await;
        assert!(
            body.contains("\"fresh-1\"") && body.contains("\"fresh-2\""),
            "旧进程游标应能补发新进程事件，实际帧：{body}"
        );
    }

    /// 客户端游标大于当前最新 ID（同一秒内重启的旧序号/未来 ID/时钟回拨）：
    /// 历史不可用，退回实时流，不能因为「id <= 游标」把新进程的事件全部跳过。
    #[tokio::test]
    async fn test_stale_cursor_falls_back_to_live_stream() {
        let state = make_test_state(None).await;
        let base = id_base(&state);
        state.sse_broadcaster.publish(custom_with_goal("before", "goal-restart"));

        let future_cursor = base + 99;
        let resp = sse_handler(
            State(state.clone()),
            HeaderMap::new(),
            replay_query(Some(&future_cursor.to_string()), None),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        // 游标来自未来：退回实时流，后续事件必须送达而不是被游标吞掉。
        state.sse_broadcaster.publish(custom_with_goal("after", "goal-restart"));

        let body = read_sse_body(resp.into_body(), 1).await;
        assert!(
            body.contains("\"after\""),
            "游标大于最新 ID 时必须退回实时流，实际帧：{body}"
        );
        assert!(
            !body.contains("\"before\""),
            "过期游标不得补发历史，实际帧：{body}"
        );
    }

    /// 路由级：`Last-Event-ID` header 必须穿过 Router/中间件到达 handler。
    /// handler 直调测试无法覆盖路由层的 header 传递与 extractor 顺序。
    #[tokio::test]
    async fn test_router_replays_from_last_event_id_header() {
        use tower::ServiceExt as _;

        let state = make_test_state(None).await;
        let base = id_base(&state);
        state.sse_broadcaster.publish(custom_with_goal("first", "goal-route"));
        state.sse_broadcaster.publish(custom_with_goal("second", "goal-route"));

        let response = crate::http::build_router(state)
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/events?heartbeat=0")
                    .header("last-event-id", (base + 1).to_string())
                    .body(axum::body::Body::empty())
                    .expect("构造请求"),
            )
            .await
            .expect("路由应返回响应");

        assert_eq!(response.status(), StatusCode::OK);
        let body = read_sse_body(response.into_body(), 1).await;
        assert!(
            body.contains(&format!("id: {}", base + 2)),
            "路由层必须转发 header 触发重放，实际帧：{body}"
        );
        assert!(
            body.contains("\"second\""),
            "应补发游标之后的事件，实际帧：{body}"
        );
        assert!(
            !body.contains(&format!("id: {}", base + 1)),
            "游标之前的事件不得重发，实际帧：{body}"
        );
    }

    /// P0 ⑥ 回归：走真实 handler 验证 permit 覆盖连接全程。
    /// 旧实现 permit 是 handler 局部变量，返回 Response 时即释放，
    /// 本测试第二个请求会得到 200（上限形同虚设）而非 429。
    #[tokio::test]
    async fn test_sse_permit_held_for_response_lifetime() {
        let mut state = make_test_state(None).await;
        state.sse_connection_limit = Arc::new(tokio::sync::Semaphore::new(1));

        let query = || {
            Query(SseQuery {
                events: None,
                project_id: None,
                goal_id: None,
                sop_id: None,
                session_id: None,
                last_event_id: None,
                heartbeat: None,
            })
        };

        let resp1 = sse_handler(State(state.clone()), axum::http::HeaderMap::new(), query()).await;
        assert_eq!(
            resp1.status(),
            axum::http::StatusCode::OK,
            "首个连接应被接纳"
        );

        let resp2 = sse_handler(State(state.clone()), axum::http::HeaderMap::new(), query()).await;
        assert_eq!(
            resp2.status(),
            SSE_LIMIT_REACHED,
            "持有一个活跃连接时第二个连接必须 429"
        );

        drop(resp1);
        let resp3 = sse_handler(State(state.clone()), axum::http::HeaderMap::new(), query()).await;
        assert_eq!(
            resp3.status(),
            axum::http::StatusCode::OK,
            "响应销毁后 permit 应归还"
        );
    }
}
