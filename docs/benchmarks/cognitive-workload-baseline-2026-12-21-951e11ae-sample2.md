# Cognitive Workload Runtime Baseline - extra samples (real bridge run)

- captured_at_utc: 2026-12-21T12:04:00Z (approx capture window)
- commit: 951e11ae (local working tree was at this commit during run)
- branch: master
- binary: ./target/debug/sisyphus-bridge (prebuilt local debug binary)
- runtime_config (env only, no repo config change, no key recorded):
  - `SISYPHUS_LLM_ENDPOINT=https://openrouter.ai/api/v1`
  - `SISYPHUS_LLM_MODEL=google/gemma-4-31b-it:free`
  - `SISYPHUS_LLM_API_KEY=<redacted>`
  - `SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true`
- cognitive_workload_executed: true (1 additional API-triggered goal execution)

## Sample 2 (real)

Request: same as sample 1 (`POST /api/execute/goal`, `sop_id=default`, goal "Say hello in one short sentence.")

Response (truncated):
```json
{"error":"All 1 cognitive iterations ended in StrategicPivot without any real execution result; last pivot: Strategic Pivot: Node fetch produced output with deviation score 0.62 (effective threshold 0.15, base 0.15)","hint":"各轮均未产出可接受的真实执行结果：检查节点命令与显式成功状态、阈值/反思配置；可先用 `sisyphus sop run <id>` 验证直接执行路径。"}
```

Observed: HTTP 200 with error payload `AllIterationsPivoted` (no real execution result; deviation 0.62 > threshold 0.15). This is a real failure-path workload.

### /api/cognitive/stage-metrics (after sample 2)
```json
{"stages":[{"count":1,"duration_seconds_total":0.005675,"stage":"predict","tokens_total":0},{"count":1,"duration_seconds_total":35.099139,"stage":"execute","tokens_total":0},{"count":1,"duration_seconds_total":0.405531,"stage":"reflect","tokens_total":0},{"count":1,"duration_seconds_total":0.005787,"stage":"evolve","tokens_total":0}]}
```

### /api/http-client/stats (after sample 2)
```json
{"available":true,"errors_total":2,"in_flight":0,"requests_total":2,"shutdowns_total":0,"uptime_seconds":64}
```

## Prometheus exposure check (real)
- Queried `/api/metrics` and grepped for `cognitive_loop_stage|cognitive_loop_stages`: **no matching lines observed**.
- But `/api/cognitive/stage-metrics` JSON reported non-zero counts/durations/tokens.
- Conclusion (evidence-limited): in-process stage snapshot works; Prometheus exposition for these stage metrics was not observed in this run. Naming mismatch in earlier manual grep was corrected (`sisyphus_cognitive_stage_*` was wrong), but even correct names were not found. Needs code-path verification.

## Notes
- Real runtime evidence, single extra sample; not a stable performance baseline.
- Free model + dummy embeddings; convergence/quality poor.
- No secrets recorded.
