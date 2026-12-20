#!/usr/bin/env bash
# Capture real-workload cognitive stage/summary/trace snapshots from a running bridge.
# Also records token_budget (cap/usage/exhausted) from /health/deep for P1 baseline.
# Does NOT run workloads and does NOT change default config.
#
# Usage:
#   scripts/cognitive-stage-snapshot.sh
#   BRIDGE=http://127.0.0.1:8080 SOP_ID=sop-main scripts/cognitive-stage-snapshot.sh
set -euo pipefail

BRIDGE="${BRIDGE:-http://127.0.0.1:8080}"
SOP_ID="${SOP_ID:-}"
STAMP="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
COMMIT="$(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
OUT="${OUT:-/tmp/opencode/cognitive-stage-snapshot-${COMMIT}.json}"

mkdir -p "$(dirname "$OUT")"

summary_url="$BRIDGE/api/cognitive/summary?limit=1000"
trace_url="$BRIDGE/api/cognitive/trace/history?limit=100"
if [ -n "$SOP_ID" ]; then
  summary_url="${summary_url}&sop_id=${SOP_ID}"
  trace_url="${trace_url}&sop_id=${SOP_ID}"
fi

python3 - "$OUT" "$BRIDGE" "$summary_url" "$trace_url" "$STAMP" "$COMMIT" "$SOP_ID" <<'PY'
import json, sys, urllib.request
out, bridge, summary_url, trace_url, stamp, commit, sop_id = sys.argv[1:]

def get(url):
    req = urllib.request.Request(url, headers={"Accept": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read().decode())

def get_optional(url):
    # Best-effort: older bridges may not expose the endpoint.
    try:
        return get(url)
    except Exception as e:
        return {"_error": str(e)}

health = get_optional(bridge + "/health/deep")
doc = {
    "captured_at_utc": stamp,
    "commit": commit,
    "bridge": bridge,
    "sop_id": sop_id or None,
    # P1 baseline 需要 token_budget 的 cap/usage/exhausted 口径。
    "token_budget": (health.get("components") or {}).get("token_budget")
    if isinstance(health, dict)
    else None,
    "health_deep": health,
    "stage_metrics": get(bridge + "/api/cognitive/stage-metrics"),
    "summary": get(summary_url),
    "trace_history": get(trace_url),
}
open(out, "w", encoding="utf-8").write(json.dumps(doc, ensure_ascii=False, indent=2) + "\n")
print(out)
PY
