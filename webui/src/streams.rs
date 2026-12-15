//! 实时通道：SSE 流与 WebSocket 处理器。

use axum::{
    extract::{
        ws::{Message as WsMessage, WebSocket},
        State, WebSocketUpgrade,
    },
    response::{
        sse::{Event, KeepAlive, Sse},
        Response,
    },
};
use futures::stream::{Stream, StreamExt};
use futures::SinkExt;
use std::convert::Infallible;
use std::sync::Arc;

use crate::state::AppState;

// ── SSE 处理器 ────────────────────────────────

pub(crate) async fn sse_handler(
    State(state): State<Arc<AppState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.event_tx.subscribe();
    let stream = futures::stream::unfold(rx, |mut rx| async {
        match rx.recv().await {
            Ok(data) => Some((Ok(Event::default().data(data)), rx)),
            Err(_) => None,
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// 仪表盘的 SSE 端点。订阅与 `/events` 相同的事件总线，但将每个事件包装为 HTML 片段，
/// 以便 htmx-ext-sse 直接注入仪表盘的 "Live Events" 面板。
pub(crate) async fn dashboard_events_sse(
    State(state): State<Arc<AppState>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = state.event_tx.subscribe();
    let stream = futures::stream::unfold(rx, |mut rx| async {
        match rx.recv().await {
            Ok(data) => {
                // 转义 HTML 特殊字符以避免仪表盘 XSS
                let escaped = data.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                let html = format!(
                    r#"<div style="padding:6px;margin-bottom:4px;background:#0d1117;border:1px solid #21262d;border-radius:4px;font-size:0.8rem;font-family:monospace;word-break:break-all;">{}</div>"#,
                    escaped
                );
                Some((Ok(Event::default().data(html)), rx))
            },
            Err(_) => None,
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

// ── WebSocket 处理器 ──────────────────────────

pub(crate) async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
) -> Response {
    ws.on_upgrade(move |socket| handle_ws(socket, (*state).clone()))
}

pub(crate) async fn handle_ws(socket: WebSocket, state: AppState) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.event_tx.subscribe();
    let mut send_task = tokio::spawn(async move {
        while let Ok(msg) = rx.recv().await {
            if sender.send(WsMessage::Text(msg.into())).await.is_err() {
                break;
            }
        }
    });
    let mut recv_task =
        tokio::spawn(async move { while let Some(Ok(_)) = receiver.next().await {} });
    tokio::select! {
        _ = &mut send_task => recv_task.abort(),
        _ = &mut recv_task => send_task.abort(),
    }
}

// ── Prometheus 指标 ───────────────────────────
