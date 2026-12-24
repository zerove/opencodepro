# 已知问题：SSE 重连断点续传（`last_event_id`）— 已解决

**状态**：✅ 已解决（2026-12-24，M1.3）
**影响面**：原为客户端断线重连后收到重复/全量事件；现已具备基于数字序号的重放与跨重启续传
**首次定位**：2026-11-17（全仓审查）
**闭环方式**：带序号的事件重放缓冲 + 进程 boot epoch 编码

## 原现象

`SseQuery.last_event_id` 仅从 URL 解析、未参与过滤；事件 ID 是每次推送生成的随机 UUID，重连携带的 ID 无可匹配的历史，`?last_event_id=<uuid>` 仍收到全部实时事件，无断点续传语义。

## 解决方式

- **发布侧数字 ID**：每条 SSE 事件的 `id:` 为 `(boot_epoch << 32) | sequence`（`boot_epoch` 为进程启动 Unix 秒，`sequence` 进程内从 1 单调递增）。
- **有界重放缓冲**：`SsePublisher` 先记录后广播，维持最近 `sse_replay_capacity` 条事件（默认 256，可通过配置/环境变量 `SISYPHUS_SSE_REPLAY_CAPACITY` 调整）。
- **断点续传**：`Last-Event-ID` 请求头（优先）或 `?last_event_id=` 携带游标，服务端先补发 ID 严格大于游标且仍在缓冲内的事件，再接续实时流；边界重叠按已发送最大 ID 去重。
- **跨进程重启**：新进程 `boot_epoch` 通常增大，新进程事件 ID 必然大于旧进程游标，可继续续传；游标大于当前最新 ID（同秒重启高序号、未来 ID、时钟回拨）时保守回退实时流；旧版 UUID 游标按「未声明断点」处理。
- **可观测性**：`GET /api/events/health` 的 `replay` 对象暴露 `buffered` / `capacity` / `latest_id` / `boot_epoch`。

## 验证（可复跑）

```bash
cargo test -j 1 -p sisyphus-bridge --no-default-features --lib sse_replay
cargo test -j 1 -p sisyphus-bridge --no-default-features --lib test_replay_sends_events_after_last_event_id
cargo test -j 1 -p sisyphus-bridge --no-default-features --lib test_previous_process_cursor_replays_new_process_events
cargo test -j 1 -p sisyphus-bridge --no-default-features --lib test_stale_cursor_falls_back_to_live_stream
```

相关测试位于 `crates/sisyphus-bridge/src/http/sse_replay.rs` 与 `crates/sisyphus-bridge/src/http/sse_handlers/core.rs`；计数与结果以实跑输出为准。

文档已同步更新：`book/src/sse-events.md`「断线重连与事件重放」。
