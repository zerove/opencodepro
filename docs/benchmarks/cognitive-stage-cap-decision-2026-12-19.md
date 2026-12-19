# P1 Static Token Cap Decision (ADR-022)

- date: 2026-12-19
- commits (evidence chain): f3926635, d3e8db0b, 0db2a967, 68f35527
- scope: static cap only (`cognitive_loop.token_budget.cap/reserve_ratio`); no adaptive quota

## Evidence

- 5-sample mock baseline (uncapped): `success_rate=0.8`, token usage 2037/2037/2037/4104/4104 (`docs/benchmarks/cognitive-stage-baseline-2026-12-19-f3926635.md`).
- Static cap control (cap=100,reserve=0, same matrix): `token_exhausted_count=5`, `success_rate=0.8` (exhaustion observed but no regression in this mock matrix).
- Candidate caps (cap=4096/8192/16384,reserve=0.1, same 5-sample structure): `token_exhausted_count=0`, `success_rate=0.8` (`docs/benchmarks/cognitive-stage-candidate-cap-2026-12-19-0db2a967.md`).
- Config knob already exists and defaults off (`cap=None`); metrics/snapshot observability exposed (`/api/cognitive/stage-metrics`, Prometheus counters).

## Decision

- **Keep default unchanged**: `token_budget.cap=None`.
- **Expose as experimental config knob only** (already exposed): operators may set cap for controlled experiments; no product-default enablement.
- **Do not implement adaptive token quota** (P1 follow-up remains blocked on real-workload evidence).

## Gaps before any default-on cap

- Real (non-mock) workload baseline with same fields (`success_rate`, iterations, token_usage, exhausted).
- Workload-specific cap sizing (reserve ratio + task size distribution).
- Regression gate on real SOP/goal flows.
