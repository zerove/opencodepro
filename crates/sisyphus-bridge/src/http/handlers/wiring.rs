//! 执行事件 SSE 转发接线。

use tokio::sync::mpsc;

/// 把内核 `ExecutionEvent` 流转发到 SSE 广播器
///
/// 内核通过 `mpsc::UnboundedSender<ExecutionEvent>` 推送执行进度，
/// 该 channel 与 SSE 的 `broadcast::Sender<SseEvent>` 是两套独立通道，
/// 必须显式桥接，否则事件在发送端即被丢弃（`send` 返回 `Err`，
/// 不 panic、不记日志 —— 客户端只能看到「执行完了但没有任何过程」）。
///
/// `sop_id` 由调用方补齐：内核事件本身只带 `node_name`，不知道归属哪个 SOP。
///
/// 返回 JoinHandle；调用方 drop 掉 sender 后应 await 它，确保缓冲区事件
/// 已全部推送（直接 abort 会丢掉执行末尾的完成事件）。
pub(crate) fn spawn_sse_event_forwarder(
    publisher: crate::http::sse_replay::SsePublisher,
    mut rx: mpsc::UnboundedReceiver<sisyphus_types::ExecutionEvent>,
    sop_id: String,
    trace_id: Option<String>,
) -> tokio::task::JoinHandle<()> {
    // usage-scope: no-llm:non_llm_task
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            let sse_event = crate::http::sse_handlers::SseEvent::from_execution_event_with_trace(
                &event,
                &sop_id,
                trace_id.as_deref(),
            );
            // 无订阅者时 receivers=0 属正常情况（不该让内核执行失败）；
            // 事件仍会写入重放缓冲，断线重连的客户端可凭 ID 补收。
            let _ = publisher.publish(sse_event);
        }
    })
}

/// 按 `event_tx` 请求参数决定是否接线内核事件到 SSE
///
/// 返回 `(内核 sender, 转发器句柄)`；两者同时为 `None` 表示不转发。
///
/// 抽为独立函数的原因：这段接线本身就是缺陷所在 —— 旧实现只取
/// `unbounded_channel()` 的 sender 而丢弃 receiver，内核 `send` 立即
/// 返回 `Err`，事件被静默吞掉。若把它内联在 handler 里，测试就只能
/// 测到转发器本身，handler 是否真正调用它无从验证（变异退回旧写法时
/// 全部测试仍会通过）。
///
/// `event_tx` 语义：`None` 或 `Some(true)` 表示转发（内核已产生事件，
/// 丢弃反而是错的）；`Some(false)` 是调用方明确不要，才完全不转发。
pub(crate) fn wire_execution_events(
    publisher: crate::http::sse_replay::SsePublisher,
    event_tx: Option<bool>,
    sop_id: String,
    trace_id: Option<String>,
) -> (
    Option<mpsc::UnboundedSender<sisyphus_types::ExecutionEvent>>,
    Option<tokio::task::JoinHandle<()>>,
) {
    if event_tx == Some(false) {
        return (None, None);
    }
    let (tx, rx) = mpsc::unbounded_channel();
    (
        Some(tx),
        Some(spawn_sse_event_forwarder(publisher, rx, sop_id, trace_id)),
    )
}
