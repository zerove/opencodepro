# Cognitive Stage Prometheus Exposure Smoke (real bridge)

- captured_at_utc: 2026-12-21T15:01:44Z (approx)
- commit: af6071aa
- branch: master
- binary: ./target/debug/sisyphus-bridge (freshly built)
- runtime_config: `SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true` (env only), no cognitive workload executed

## Verification

`GET /api/metrics` now exposes cognitive stage global snapshot lines (same source as `/api/cognitive/stage-metrics`):

```text
# HELP sisyphus_cognitive_stage_executions_total Cognitive loop stage executions (global snapshot)
# TYPE sisyphus_cognitive_stage_executions_total counter
# HELP sisyphus_cognitive_stage_duration_seconds_total Cognitive loop stage duration seconds (global snapshot)
# TYPE sisyphus_cognitive_stage_duration_seconds_total counter
# HELP sisyphus_cognitive_stage_tokens_total Cognitive loop stage token usage (global snapshot)
# TYPE sisyphus_cognitive_stage_tokens_total counter
sisyphus_cognitive_stage_executions_total{stage="predict"} 0
sisyphus_cognitive_stage_duration_seconds_total{stage="predict"} 0
sisyphus_cognitive_stage_tokens_total{stage="predict"} 0
sisyphus_cognitive_stage_executions_total{stage="execute"} 0
sisyphus_cognitive_stage_duration_seconds_total{stage="execute"} 0
sisyphus_cognitive_stage_tokens_total{stage="execute"} 0
sisyphus_cognitive_stage_executions_total{stage="reflect"} 0
sisyphus_cognitive_stage_duration_seconds_total{stage="reflect"} 0
sisyphus_cognitive_stage_tokens_total{stage="reflect"} 0
sisyphus_cognitive_stage_executions_total{stage="evolve"} 0
sisyphus_cognitive_stage_duration_seconds_total{stage="evolve"} 0
sisyphus_cognitive_stage_tokens_total{stage="evolve"} 0
```

`GET /api/cognitive/stage-metrics` (same moment, JSON):
```json
{"stages":[{"count":0,"duration_seconds_total":0.0,"stage":"predict","tokens_total":0},{"count":0,"duration_seconds_total":0.0,"stage":"execute","tokens_total":0},{"count":0,"duration_seconds_total":0.0,"stage":"reflect","tokens_total":0},{"count":0,"duration_seconds_total":0.0,"stage":"evolve","tokens_total":0}]}
```

## Result
- Prometheus `/api/metrics` now includes cognitive stage snapshot metrics (fix confirmed).
- Values are zero because no cognitive workload was executed in this smoke.
