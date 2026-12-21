#!/usr/bin/env bash
# 采集运行中 bridge 的真实运行时基线快照（不触发认知负载，不改策略）。
# 用法：
#   BASE_URL=http://127.0.0.1:8080 scripts/capture-bridge-runtime-baseline.sh
#   OUT=docs/benchmarks/bridge-runtime-snapshot.local.md scripts/capture-bridge-runtime-baseline.sh
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

BASE_URL="${BASE_URL:-http://127.0.0.1:8080}"
STAMP="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
COMMIT="$(git rev-parse --short HEAD)"
OUT="${OUT:-/tmp/opencode/bridge-runtime-snapshot-${COMMIT}.md}"

mkdir -p "$(dirname "$OUT")"

health_code=$(curl -sS -o /tmp/opencode/bridge-health.out -w '%{http_code}' --max-time 5 "$BASE_URL/health" || true)
stats_code=$(curl -sS -o /tmp/opencode/bridge-http-stats.json -w '%{http_code}' --max-time 5 "$BASE_URL/api/http-client/stats" || true)
stage_code=$(curl -sS -o /tmp/opencode/bridge-stage-metrics.json -w '%{http_code}' --max-time 5 "$BASE_URL/api/cognitive/stage-metrics" || true)
metrics_code=$(curl -sS -o /tmp/opencode/bridge-metrics.txt -w '%{http_code}' --max-time 5 "$BASE_URL/api/metrics" || true)

{
  echo "# Bridge Runtime Snapshot"
  echo
  echo "- captured_at_utc: ${STAMP}"
  echo "- commit: ${COMMIT}"
  echo "- branch: $(git branch --show-current)"
  echo "- base_url: ${BASE_URL}"
  echo "- cognitive_workload_executed: false (snapshot only)"
  echo
  echo "## Endpoints"
  echo "- GET /health => HTTP ${health_code}"
  echo "- GET /api/http-client/stats => HTTP ${stats_code}"
  echo "- GET /api/cognitive/stage-metrics => HTTP ${stage_code}"
  echo "- GET /api/metrics => HTTP ${metrics_code}"
  echo
  echo "## /api/http-client/stats"
  echo '```json'
  if [ "$stats_code" = "200" ]; then cat /tmp/opencode/bridge-http-stats.json; else echo "{\"error\":\"http_${stats_code}\"}"; fi
  echo
  echo '```'
  echo
  echo "## /api/cognitive/stage-metrics"
  echo '```json'
  if [ "$stage_code" = "200" ]; then cat /tmp/opencode/bridge-stage-metrics.json; else echo "{\"error\":\"http_${stage_code}\"}"; fi
  echo
  echo '```'
  echo
  echo "## /health (truncated)"
  echo '```text'
  if [ -f /tmp/opencode/bridge-health.out ]; then head -c 2000 /tmp/opencode/bridge-health.out; else echo "(missing)"; fi
  echo
  echo '```'
  echo
  echo "## cognitive_stage metrics (from /api/metrics)"
  echo '```text'
  if [ "$metrics_code" = "200" ]; then
    rg "sisyphus_cognitive_stage_" /tmp/opencode/bridge-metrics.txt || echo "(no cognitive_stage metrics observed)"
  else
    echo "(metrics unavailable: http_${metrics_code})"
  fi
  echo '```'
  echo
  echo "## Notes"
  echo "- 本脚本只采集运行中 bridge 的真实运行时快照，不触发认知负载，不修改默认策略。"
  echo "- Prometheus `/api/metrics` 的认知阶段指标名为 `sisyphus_cognitive_stage_*`（全局快照，无 sop_id 标签）；JSON 口径见 `/api/cognitive/stage-metrics`。"
  echo "- 若要 ADR-022 P1 真实 workload 基线，需在可用 LLM 配置下执行固定认知任务后再采集对比。"
} > "$OUT"

echo "[snapshot] wrote $OUT"
