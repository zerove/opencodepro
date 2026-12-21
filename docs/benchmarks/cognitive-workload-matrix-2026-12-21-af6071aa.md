# Cognitive Workload Matrix (real bridge, post-fix)

- captured_at_utc: 2026-12-21T17:58:00Z (approx)
- commit: af6071aa (running build contained fix)
- branch: master
- binary: ./target/debug/sisyphus-bridge
- runtime_config (env only, no repo config change, no key recorded):
  - `SISYPHUS_LLM_ENDPOINT=https://openrouter.ai/api/v1`
  - `SISYPHUS_LLM_MODEL=google/gemma-4-31b-it:free`
  - `SISYPHUS_LLM_API_KEY=<redacted>`
  - `SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true`
- workload: 3x `POST /api/execute/goal` same request (`goal="Say hello in one short sentence."`, `sop_id="default"`, `event_tx=false`)

## Samples (per-run deltas)

| sample | iterations/converged (report) | http req/err delta | predict c/dur/tok | execute c/dur/tok | reflect c/dur/tok | evolve c/dur/tok |
|---:|---|---:|---:|---:|---:|---:|
| 1 | Plan: Strategic selection (Score: 1000.00): Single-node task: fetch / Report: 1 iterations, converged=false | 1/1 | 1/0.0369/0 | 1/26.0492/0 | 1/0.3032/61 | 1/0.0053/0 |
| 2 | Plan: Strategic selection (Score: 1000.00): Single-node task: fetch / Report: 1 iterations, converged=false | 1/1 | 1/0.0044/0 | 1/25.8466/0 | 1/2.2219/61 | 1/0.0156/0 |
| 3 | Plan: Strategic selection (Score: 1000.00): Single-node task: fetch / Report: 1 iterations, converged=false | 1/1 | 1/0.0184/0 | 1/27.0432/0 | 1/1.3338/61 | 1/1.4579/0 |

## Notes
- Real runtime evidence (not mock). Single fixed goal, 3 sequential samples.
- All 3 samples: 1 iteration, converged=false; stage deltas show all 4 stages executed (count +1).
- Reflect token delta was +61 per sample; predict/execute/evolve token deltas 0 in this run.
- Shared HTTP client reported +1 request / +1 error per sample (same as earlier observations; cause not isolated here).
- Not a stable performance baseline: free model, dummy embedding, goal quality/convergence poor.
