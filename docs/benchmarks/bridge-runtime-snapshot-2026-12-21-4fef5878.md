# Bridge Runtime Snapshot (real process, no cognitive workload)

- captured_at_utc: 2026-12-21T01:31:31Z (approx, local capture window)
- commit: 4fef5878
- branch: master
- binary: ./target/debug/sisyphus-bridge (prebuilt local debug binary)
- start_env: `SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=true` (runtime-only; no repo config change)
- bind: http `[::1]:8080`, grpc `[::1]:50051` (from startup logs)
- cognitive_workload_executed: false

## Real endpoint snapshots

### GET /api/http-client/stats
```json
{"available":true,"errors_total":0,"in_flight":0,"requests_total":0,"shutdowns_total":0,"uptime_seconds":48}
```

### GET /api/health (wrong path)
- `curl -sS http://[::1]:8080/api/health` returned 0 bytes (wrong path; actual health endpoints are `/health`, `/health/live`, `/health/ready`, `/health/deep`).

### GET /api/metrics
- endpoint returned Prometheus text payload (1987 bytes at capture).
- `cognitive_stage` metric lines: none observed (expected: no cognitive workload executed).

## Notes
- This is real runtime evidence for bridge + shared HTTP stats endpoint availability.
- It does **not** satisfy ADR-022 P1 "real workload baseline" (no cognitive loop workload was executed).
- P3 semantic A/B remains blocked (no confirmed usable embedding endpoint/model).
