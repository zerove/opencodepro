#!/usr/bin/env bash
# 并行编码 S1-S5 确定性评测入口（M0/M1/M2，mock/本地确定性，不伪造模型结果）。
# 用法:
#   evals/parallel_coding_scenarios_eval.sh --list
#   evals/parallel_coding_scenarios_eval.sh [S1|S2|S3|S4|S5|M1.3|M2.1|all]...
#   evals/parallel_coding_scenarios_eval.sh --json-out <path> all
# 输出: 每个场景的命令与退出码；整体 exit code 为首个失败码（全通过为 0）。
# 聚合指标: 设置 --json-out <path> 或环境变量 PARALLEL_CODING_EVAL_JSON_OUT 时，
# 写入机器可读 JSON（每场景状态/退出码/耗时 + summary.pass_rate 等，值来自实跑）。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# Bridge 场景统一 --no-default-features：评测只需要 lib 单测，避免在 CI/本地
# 触发 wasmtime(sandbox) 重构建；与 CI 的 bridge (no sandbox) 作业口径一致。
cmd_s1='cargo test -j 1 -p sisyphus-tools-agent --lib test_execute_parallel_tasks -- --nocapture'
cmd_s2='cargo test -j 1 -p sisyphus-tools-agent --lib test_parallel_write_conflict_is_detected_and_serialized -- --nocapture'
cmd_s3='cargo test -j 1 -p sisyphus-tools-agent --lib test_parallel_read_write_conflict_is_detected -- --nocapture'
cmd_s4='cargo test -j 1 -p sisyphus-tools-agent --lib test_delegation_retry_succeeds_on_second_attempt -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_delegation_fallback_agent_takes_over -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_impact_retry_recovers_failed_pending_task -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_impact_retry_disabled_with_zero_rounds -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_impact_retry_skips_non_impact_failures -- --nocapture'
cmd_s5='cargo test -j 1 -p sisyphus-tools-agent --lib team::checkpoint::tests::checkpoint_round_trip_preserves_state -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_resume_plan_from_checkpoint_continues_remaining_tasks -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_interrupt_recovery_via_persisted_checkpoint_file -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_periodic_checkpoint_saved_during_execution -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_interrupt_after_batches_returns_partial_report_and_resumable_checkpoint -- --nocapture'
cmd_m13='cargo test -j 1 -p sisyphus-bridge --no-default-features --lib -- team_execute_handler_broadcasts_scoped_events forward_team_events_injects_scope_dimensions goal_filter every_route_is_documented'
cmd_m21='cargo test -j 1 -p sisyphus-tools-agent --lib recovery_retry -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib llm_remediation -- --nocapture && cargo test -j 1 -p sisyphus-bridge --no-default-features --lib -- team_execute_recovery_retry_rounds_retry_only_retryable team_execute_impact_retry_rounds_default_to_fail_affected_pending bridge_team_planner_decomposes_goal test_llm_remediation_event_maps_to_sse_payload'

usage() {
  cat <<EOF
Usage: evals/parallel_coding_scenarios_eval.sh [--list] [--json-out <path>] [SCENARIO...]

Scenarios: S1 S2 S3 S4 S5 M1.3 M2.1 all (default: all)
--json-out <path>        Write aggregate metrics JSON (also read from PARALLEL_CODING_EVAL_JSON_OUT)
EOF
}

list() {
  cat <<EOF
S1	no-conflict parallel baseline	$cmd_s1
S2	write-write conflict serialization	$cmd_s2
S3	read-write conflict detected	$cmd_s3
S4	delegation retry/fallback + workspace-impact auto retry	$cmd_s4
S5	interrupt/checkpoint deterministic recovery slice	$cmd_s5
M1.3	team SSE endpoint + goal filter + OpenAPI	$cmd_m13
M2.1	root-cause recovery retry + LLM remediation + bridge cross-path wiring	$cmd_m21
EOF
}

JSON_OUT="${PARALLEL_CODING_EVAL_JSON_OUT:-}"
SCENARIOS=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --list) list; exit 0 ;;
    --json-out)
      [[ $# -ge 2 ]] || { echo "--json-out requires a path" >&2; exit 2; }
      JSON_OUT="$2"; shift 2 ;;
    --json-out=*) JSON_OUT="${1#*=}"; shift ;;
    -h|--help) usage; exit 0 ;;
    all) SCENARIOS+=(S1 S2 S3 S4 S5 M1.3 M2.1); shift ;;
    S1|S2|S3|S4|S5|M1.3|M2.1) SCENARIOS+=("$1"); shift ;;
    *)
      echo "unknown scenario: $1" >&2
      list >&2
      exit 2 ;;
  esac
done

if [[ ${#SCENARIOS[@]} -eq 0 ]]; then
  SCENARIOS=(S1 S2 S3 S4 S5 M1.3 M2.1)
fi

TMP_ROOT="${TMPDIR:-/tmp}/opencode"
mkdir -p "$TMP_ROOT"
RESULTS_FILE="$(mktemp "$TMP_ROOT/parallel-coding-eval-results.XXXXXX")"
trap 'rm -f "$RESULTS_FILE"' EXIT

cmd_for() {
  case "$1" in
    S1) printf '%s' "$cmd_s1" ;;
    S2) printf '%s' "$cmd_s2" ;;
    S3) printf '%s' "$cmd_s3" ;;
    S4) printf '%s' "$cmd_s4" ;;
    S5) printf '%s' "$cmd_s5" ;;
    M1.3) printf '%s' "$cmd_m13" ;;
    M2.1) printf '%s' "$cmd_m21" ;;
    *) printf '' ;;
  esac
}

run_one() {
  local name="$1" cmd="$2"
  local start_ms end_ms duration_ms rc=0
  echo "=== SCENARIO $name ==="
  echo "CMD: $cmd"
  start_ms="$(date +%s%3N)"
  if bash -lc "$cmd"; then
    rc=0
  else
    rc=$?
  fi
  end_ms="$(date +%s%3N)"
  duration_ms=$((end_ms - start_ms))
  if [[ $rc -eq 0 ]]; then
    echo "RESULT[$name]=PASS"
  else
    echo "RESULT[$name]=FAIL exit_code=$rc"
  fi
  printf '%s\t%s\t%s\n' "$name" "$rc" "$duration_ms" >> "$RESULTS_FILE"
  return "$rc"
}

START_MS="$(date +%s%3N)"
OVERALL_RC=0
for scenario in "${SCENARIOS[@]}"; do
  cmd="$(cmd_for "$scenario")"
  if [[ -z "$cmd" ]]; then
    echo "unknown scenario: $scenario" >&2
    exit 2
  fi
  if run_one "$scenario" "$cmd"; then
    :
  else
    rc=$?
    if [[ $OVERALL_RC -eq 0 ]]; then
      OVERALL_RC=$rc
    fi
  fi
done
END_MS="$(date +%s%3N)"
TOTAL_DURATION_MS=$((END_MS - START_MS))

# 聚合指标（M2.4）：结果均来自本次实跑 exit code / 计时，不伪造。
GIT_HEAD="$(git rev-parse HEAD 2>/dev/null || echo unknown)"
GIT_DIRTY="$(git status --porcelain 2>/dev/null | wc -l | tr -d ' ' || echo unknown)"
COLLECTED_AT="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
RESULTS_FILE="$RESULTS_FILE" JSON_OUT="$JSON_OUT" GIT_HEAD="$GIT_HEAD" \
GIT_DIRTY="$GIT_DIRTY" COLLECTED_AT="$COLLECTED_AT" TOTAL_DURATION_MS="$TOTAL_DURATION_MS" \
python3 - <<'PY'
import json
import os
import sys

results_path = os.environ["RESULTS_FILE"]
json_out = os.environ.get("JSON_OUT", "").strip()
scenarios = []
for line in open(results_path, encoding="utf-8"):
    line = line.rstrip("\n")
    if not line:
        continue
    parts = line.split("\t")
    if len(parts) != 3:
        continue
    name, exit_code, duration_ms = parts
    scenarios.append({
        "id": name,
        "status": "PASS" if int(exit_code) == 0 else "FAIL",
        "exit_code": int(exit_code),
        "duration_ms": int(duration_ms),
    })

def maybe_int(name):
    raw = os.environ.get(name, "")
    try:
        return int(raw)
    except (TypeError, ValueError):
        return None

total = len(scenarios)
passed = sum(1 for s in scenarios if s["exit_code"] == 0)
failed = total - passed
doc = {
    "schema_version": 1,
    "kind": "parallel-coding-eval-aggregate",
    "collected_at": os.environ.get("COLLECTED_AT", ""),
    "commit": os.environ.get("GIT_HEAD", "unknown"),
    "git_dirty_files": maybe_int("GIT_DIRTY"),
    "scenarios": scenarios,
    "summary": {
        "total": total,
        "passed": passed,
        "failed": failed,
        "pass_rate": (passed / total) if total else None,
        "duration_ms": maybe_int("TOTAL_DURATION_MS"),
    },
}

if json_out:
    parent = os.path.dirname(json_out)
    if parent:
        os.makedirs(parent, exist_ok=True)
    with open(json_out, "w", encoding="utf-8") as handle:
        json.dump(doc, handle, indent=2)
        handle.write("\n")
    print(f"WROTE {json_out}")

summary = doc["summary"]
rate = summary["pass_rate"]
rate_text = f"{rate * 100:.1f}%" if rate is not None else "n/a"
print(
    "PARALLEL_EVAL_SUMMARY "
    f"total={summary['total']} passed={summary['passed']} failed={summary['failed']} "
    f"pass_rate={rate_text} duration_ms={summary['duration_ms']}"
)
PY

exit "$OVERALL_RC"
