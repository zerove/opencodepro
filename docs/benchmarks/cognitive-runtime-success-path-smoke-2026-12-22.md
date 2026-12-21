# 认知循环成功路径运行时 smoke（本地 mock LLM，真实 bridge 进程）

- captured_at_utc: 2026-12-21T20:41:51Z（运行窗口约 20:41:23Z–20:41:51Z）
- commit: c718a9bc（bridge 二进制在该提交后构建；mock 脚本随本次提交）
- branch: master
- binary: `./target/debug/sisyphus-bridge`
- mock: `scripts/cognitive-smoke-mock-llm.py --port 11510`（本地 OpenAI 兼容服务）
- runtime_config (env only, no repo config change, no real key):
  - `SISYPHUS_LLM_ENDPOINT=http://127.0.0.1:11510/v1/chat/completions`
  - `SISYPHUS_LLM_MODEL=mock-tailored`
  - `SISYPHUS_LLM_API_KEY=mock`
  - `SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true`
- workload: 1x `POST /api/execute/goal`
  (`goal="Say hello in one short sentence."`, `sop_id="default"`, `event_tx=false`)

## 结果

- Goal 返回 HTTP 200 且响应体无 `error`，keys = `["output", "report"]`。
- Report 首行：
  `Plan: Strategic selection (Score: 1000.00): Single-node task: fetch | Report: 1 iterations, converged=true`
- `/api/http-client/stats` 增量：

| 指标 | before | after | delta |
|---|---:|---:|---:|
| `requests_total` | 0 | 10 | +10 |
| `errors_total` | 0 | 0 | 0 |
| `in_flight` | 0 | 0 | 0 |

- `/api/cognitive/stage-metrics` 增量（四阶段均执行）：

| stage | count | duration_seconds_total | tokens_total |
|---|---:|---:|---:|
| predict | 1 | 0.046828 | 0 |
| execute | 1 | 26.30862 | 0 |
| reflect | 1 | 0.14851 | 61 |
| evolve | 1 | 0.004443 | 0 |

- `/api/metrics` 导出的 Prometheus 文本（节选原始输出）：

```text
sisyphus_cognitive_stage_executions_total{stage="predict"} 1
sisyphus_cognitive_stage_duration_seconds_total{stage="predict"} 0.046828
sisyphus_cognitive_stage_tokens_total{stage="predict"} 0
sisyphus_cognitive_stage_executions_total{stage="execute"} 1
sisyphus_cognitive_stage_duration_seconds_total{stage="execute"} 26.30862
sisyphus_cognitive_stage_tokens_total{stage="execute"} 0
sisyphus_cognitive_stage_executions_total{stage="reflect"} 1
sisyphus_cognitive_stage_duration_seconds_total{stage="reflect"} 0.14851
sisyphus_cognitive_stage_tokens_total{stage="reflect"} 61
sisyphus_cognitive_stage_executions_total{stage="evolve"} 1
sisyphus_cognitive_stage_duration_seconds_total{stage="evolve"} 0.004443
sisyphus_cognitive_stage_tokens_total{stage="evolve"} 0
```

- Bridge 日志中无 `HTTP request failed` / `fast-fail cooling`。
  仅有两条非阻断 WARN：DummyEmbeddingClient 提示、trace 行解析告警
  （`skipping unparsable trace line ... preview=fetch:...`）。

## 对照意义

- 成功路径下共享 HTTP 计数器准确表现为 `requests_total +10 / errors_total +0`，
  说明 `docs/benchmarks/http-client-errors-total-investigation-2026-12-22.md`
  中的 `errors_total +1` 不是"成功请求被误计"，而是矩阵样本中的真实传输失败。
- 本证据使用**本地 mock LLM**，仅用于验证真实 bridge 进程的成功路径与指标链路；
  不替代真实外部 LLM workload 基线，也不构成性能/模型质量基线。

## 复现命令

```bash
python3 scripts/cognitive-smoke-mock-llm.py --port 11510 &
SISYPHUS_LLM_API_KEY=mock \
SISYPHUS_LLM_ENDPOINT=http://127.0.0.1:11510/v1/chat/completions \
SISYPHUS_LLM_MODEL=mock-tailored \
SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true \
  ./target/debug/sisyphus-bridge &

curl -sS http://[::1]:8080/api/http-client/stats
curl -sS -X POST http://[::1]:8080/api/execute/goal \
  -H 'Content-Type: application/json' \
  -d '{"goal":"Say hello in one short sentence.","sop_id":"default","event_tx":false}'
curl -sS http://[::1]:8080/api/http-client/stats
curl -sS http://[::1]:8080/api/cognitive/stage-metrics
```
