# Cognitive Workload Runtime Baseline (real bridge run)

- captured_at_utc: 2026-12-21T09:43:00Z (approx capture window)
- commit: 784b89fb
- branch: master
- binary: ./target/debug/sisyphus-bridge (prebuilt local debug binary)
- runtime_config (env only, no repo config change, no key recorded):
  - `SISYPHUS_LLM_ENDPOINT=https://openrouter.ai/api/v1`
  - `SISYPHUS_LLM_MODEL=google/gemma-4-31b-it:free`
  - `SISYPHUS_LLM_API_KEY=<redacted>`
  - `SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true`
- cognitive_workload_executed: true (single API-triggered goal execution)

## Workload

Request:
```bash
curl -sS --max-time 120 -X POST http://[::1]:8080/api/execute/goal \
  -H 'Content-Type: application/json' \
  -d '{"goal":"Say hello in one short sentence.","sop_id":"default","event_tx":false}'
```

Response (truncated):
```json
{"output":"{\"content\":\"Example Domain\\nThis domain is for use in documentation examples without needing permission. This is not a service; avoid relying on it for testing and monitoring purposes.\",\"content_type\":\"text/html; charset=utf-8\"}","report":"Plan: Strategic selection (Score: 1000.00): Single-node task: fetch | Report: 1 iterations, converged=false\n\n### Execution Trace\n```mermaid\ngraph TD\n```"}
```

Observed: HTTP 200; response report indicated `1 iterations, converged=false` and a single-node plan/trace. Output content was an example-domain HTML page (unexpected for the goal), but the request completed through the cognitive loop.

## Real runtime metrics after workload

### GET /api/cognitive/stage-metrics
```json
{"stages":[{"count":1,"duration_seconds_total":0.007815,"stage":"predict","tokens_total":0},{"count":1,"duration_seconds_total":25.981976,"stage":"execute","tokens_total":0},{"count":1,"duration_seconds_total":0.855518,"stage":"reflect","tokens_total":61},{"count":1,"duration_seconds_total":0.003337,"stage":"evolve","tokens_total":0}]}
```

### GET /api/http-client/stats
```json
{"available":true,"errors_total":1,"in_flight":0,"requests_total":1,"shutdowns_total":0,"uptime_seconds":97}
```

### Prometheus cognitive stage lines (`/api/metrics`)
```text
(not captured by name in this run; manual grep used wrong prefix `sisyphus_cognitive_stage_*`)
```

Expected Prometheus metric names (from `sisyphus-metrics`):
- `cognitive_loop_stages_total{...}`
- `cognitive_loop_stage_duration_seconds{...}`
- `cognitive_loop_stage_tokens_total{...}`
- `cognitive_loop_stage_tokens{...}`

## Notes
- This is real runtime evidence (running bridge + real HTTP request + real cognitive stage metrics).
- It is **not** a stable performance baseline: single sample, free model, dummy embeddings, and goal quality/convergence were poor.
- The missing Prometheus `sisyphus_cognitive_stage_*` lines despite non-zero `/api/cognitive/stage-metrics` JSON should be treated as an observation to verify (possible naming/registry exposure mismatch), not as a confirmed product claim.
- P3 semantic A/B remains blocked: no confirmed usable embedding endpoint/model (OpenRouter key probed returned 402 on paid models; no free embedding model confirmed).
