# `errors_total +1` 异常定位（真机矩阵样本）

- captured_at_utc: 2026-12-21T19:27:19Z
- investigated_commit: 75cec0df (调查基线；修复测试随本次提交)
- 关联证据：`docs/benchmarks/cognitive-workload-matrix-2026-12-21-af6071aa.md`

## 现象

3 个真实 goal 样本（HTTP 200，`sop_id=default`）每样本都出现：

- `/api/http-client/stats`: `requests_total +1`，`errors_total +1`

但 goal 请求本身返回 200，容易被怀疑为"成功请求被误计为错误"。

## 结论

**不是误计。** `errors_total` 准确记录了一次真实的传输层失败；每个 goal 只产生 1 次实际 HTTP 尝试，是因为首次失败后触发了按模型的 fast-fail 冷却，后续 LLM 调用全部本地拒绝、不再触网。

成功路径对照（真实 bridge + 本地 mock LLM，`requests_total +10 / errors_total +0`）见
`docs/benchmarks/cognitive-runtime-success-path-smoke-2026-12-22.md`。

## 代码路径

1. 每个 goal 的第一次 LLM 调用来自 `IntentGate::analyze`
   （`crates/sisyphus-core/src/kernel/execution.rs:60` → `crates/sisyphus-core/src/intent_gate.rs:37`）。
   它调用 `llm.generate(&prompt)` 并静默降级：`match ... { Ok(ultrawork) => UltraWork, _ => Standard }`，
   因此这次失败不会出现在 WARN 日志里。
2. `DynamicLlmClient::chat` 在实际发送前 `on_request_start()`（`crates/sisyphus-tools-llm/src/http_client.rs:373`），
   发送期间持有 `RequestGuard`；传输错误路径 `mark_errored()` 后返回
   `HTTP request failed: {e}`（`crates/sisyphus-tools-llm/src/llm/dynamic.rs:593`），
   同时 `trip_fast_fail(&model)` 打开冷却窗口。
3. `RequestGuard` drop 时 `on_request_end(true)`（`http_client.rs:383`）→ `errors_total +1`。
4. 冷却期内（默认 30s）后续 LLM 调用在 `dynamic.rs:446-452` 直接返回
   `Model <model> unavailable (fast-fail cooling, previous call failed)`，**不进入 HTTP 客户端**，
   所以不再增加 `requests_total` / `errors_total`。

## 日志证据（矩阵样本运行）

- 样本 2 反射阶段（冷却已过期，重新尝试网络）：
  `2026-12-21T18:00:03.784169Z ... LLM reflection failed, degrading to standard report: Internal system error: HTTP request failed: error sending request for url (https://openrouter.ai/api/v1)`
- 样本 3 演化阶段：
  `2026-12-21T18:00:35.313770Z ... LLM evolution failed: Internal system error: HTTP request failed: error sending request for url (https://openrouter.ai/api/v1)`
- 其余 LLM 调用均记录 `fast-fail cooling, previous call failed`（不触网）。
- 样本 1 的首次失败发生在 `IntentGate::analyze`（静默降级），随后首个可见 WARN 已是 fast-fail 拒绝，与"每样本恰好 +1 request/+1 error"一致。

## 环境侧复现（无密钥）

```text
GET  https://openrouter.ai/api/v1                      => 404  {"error":{"message":"Not Found","code":404}}
POST https://openrouter.ai/api/v1                      => 404  {"error":{"message":"Not Found","code":404}}
POST https://openrouter.ai/api/v1/chat/completions     => curl: (35) TLS connect error: unexpected eof while reading
```

说明两点：

- 该环境到 `openrouter.ai` 存在间歇性 TLS 连接失败（`error sending request` 的真实来源）。
- 矩阵证据运行时 `SISYPHUS_LLM_ENDPOINT` 填的是 base URL（`https://openrouter.ai/api/v1`），
  而文档语义要求完整端点 URL（`.../chat/completions`，见 `config.example.toml` / `book/src/configuration.md`）。
  即使 TLS 成功，POST base URL 也会得到 404（同样计入 `errors_total`）。后续真实 workload 样本应使用完整
  `https://openrouter.ai/api/v1/chat/completions`。

## 修复/回归

- 生产计数器无需修改（行为正确）。
- 新增回归测试 `crates/sisyphus-tools-llm/src/llm/dynamic.rs`：
  `transport_failure_counts_one_request_one_error_and_trips_fast_fail`
  锁定三点：
  1. 传输失败恰好 `requests_total +1`、`errors_total +1`、`in_flight` 归零；
  2. 失败触发该模型 fast-fail 冷却；
  3. 冷却期内再次调用本地拒绝，计数保持不变（不触网）。

## 备注

- 因此前矩阵样本的 LLM 调用全部降级为启发式（无成功 LLM 响应），这些样本只能作为
  "失败路径 + 指标/遥测链路" 真实运行时证据，不能视作有效模型推理基线。
