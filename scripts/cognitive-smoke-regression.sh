#!/usr/bin/env bash
set -euo pipefail

# 本地/CI 可选回归守护：固定 mock 认知 smoke，检查调用数与关键回退信号。
# 不宣称生产性能；用于防止 logical_predict_node / embed 重复和 prepare 伪影回归。

BIN="${1:-$(pwd)/target/debug/sisyphus-bridge}"
case "$BIN" in
  /*) ;;
  *) BIN="$(pwd)/$BIN" ;;
esac
MOCK_PORT="${MOCK_PORT:-11511}"
HTTP_PORT="${HTTP_PORT:-18091}"
GRPC_PORT="${GRPC_PORT:-15061}"
OUT="${OUT:-/tmp/opencode/cognitive-smoke-regression}"
MOCK_LOG="${OUT}/mock_requests.jsonl"

mkdir -p "$OUT"
: > "$MOCK_LOG"

CONFIG="${SISYPHUS_CONFIG:-/tmp/opencode/smoke-config.toml}"
if [ ! -f "$CONFIG" ]; then
  mkdir -p "$(dirname "$CONFIG")"
  cat > "$CONFIG" <<TOML
bridge_address = "http://[::1]:${GRPC_PORT}"
http_address = "http://[::1]:${HTTP_PORT}"
max_iterations = 5
convergence_threshold = 0.01
llm_stage_timeout_secs = 30
tool_allow_dangerous = ["bash_exec"]
[cluster]
enabled = false
TOML
fi

python3 scripts/cognitive-smoke-mock-llm.py --port "$MOCK_PORT" --log "$MOCK_LOG" > "$OUT/mock.log" 2>&1 &
MOCK_PID=$!
cd "$OUT"
env \
  SISYPHUS_CONFIG="$CONFIG" \
  SISYPHUS_BRIDGE_ADDRESS="http://[::1]:${GRPC_PORT}" \
  SISYPHUS_HTTP_ADDRESS="http://[::1]:${HTTP_PORT}" \
  SISYPHUS_LLM_API_KEY=mock \
  SISYPHUS_LLM_ENDPOINT="http://127.0.0.1:${MOCK_PORT}/v1/chat/completions" \
  SISYPHUS_LLM_MODEL=mock-tailored \
  SISYPHUS_LLM_EMBEDDING_PROVIDER=openai \
  SISYPHUS_LLM_EMBEDDING_ENDPOINT="http://127.0.0.1:${MOCK_PORT}/v1" \
  SISYPHUS_LLM_EMBEDDING_MODEL=mock-embed \
  SISYPHUS_LLM_EMBEDDING_ALLOW_DUMMY=false \
  RUST_LOG="info,sisyphus_core=debug,sisyphus_intel=debug,sisyphus_tools_llm=debug,sisyphus_mem=debug,sisyphus_bridge=debug" \
  "$BIN" > "$OUT/bridge.log" 2>&1 &
BRIDGE_PID=$!
cleanup() {
  kill "$BRIDGE_PID" 2>/dev/null || true
  kill "$MOCK_PID" 2>/dev/null || true
  wait "$BRIDGE_PID" 2>/dev/null || true
  wait "$MOCK_PID" 2>/dev/null || true
}
trap cleanup EXIT

ready=0
for _ in $(seq 1 150); do
  if curl -fsS --max-time 1 "http://[::1]:${HTTP_PORT}/api/http-client/stats" >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 0.2
done
if [ "$ready" != "1" ]; then
  echo "bridge not ready" >&2
  tail -40 "$OUT/bridge.log" >&2 || true
  exit 1
fi

curl -sS --max-time 120 -X POST "http://[::1]:${HTTP_PORT}/api/execute/goal" \
  -H 'Content-Type: application/json' \
  -d '{"goal":"Say hello in one short sentence.","sop_id":"default","event_tx":false}' \
  > "$OUT/response.json"

python3 - "$OUT/response.json" "$MOCK_LOG" "$OUT/bridge.log" <<'PY'
import json, sys
resp = json.load(open(sys.argv[1]))
report = str(resp.get("report", ""))
assert "error" not in json.dumps(resp).lower()[:2000] or report, "response looks like error"
assert report, "missing report"
reqs = [json.loads(l) for l in open(sys.argv[2]) if l.strip()]
chat = [r for r in reqs if r.get("kind") == "chat"]
embed = [r for r in reqs if r.get("kind") == "embed"]
logical = []
for r in chat:
    p = r.get("prompt", "")
    if "Predict the output of this node" in p and "logical auditor" in p.lower():
        logical.append(r)
print(f"chat_count={len(chat)} embed_count={len(embed)} logical_predict_node={len(logical)}")
# 关键回归守护：逻辑仿真不重复、embedding 不重复。
assert len(logical) == 1, f"expected 1 logical_predict_node, got {len(logical)}"
assert len(embed) == 1, f"expected 1 embed, got {len(embed)}"
log = open(sys.argv[3]).read()
assert "Embedding failed; falling back to lexical" not in log, "unexpected embedding fallback"
assert "Intent+experience ready" in log, "missing prepare intent/experience log"
assert "total_prepare_ms=" in log, "missing prepare total timing"
# chat 总数允许小幅波动（由反思/策略分支决定），但不应回到重复逻辑仿真前的基线形态。
assert len(chat) <= 12, f"unexpectedly high chat count: {len(chat)}"
print("cognitive-smoke-regression: PASS")
PY
