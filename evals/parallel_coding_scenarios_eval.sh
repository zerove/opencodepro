#!/usr/bin/env bash
# 并行编码 S1-S5 确定性评测入口（M0/M1/M2，mock/本地确定性，不伪造模型结果）。
# 用法:
#   evals/parallel_coding_scenarios_eval.sh --list
#   evals/parallel_coding_scenarios_eval.sh [S1|S2|S3|S4|S5|M1.3|M2.1|all]
# 输出: 每个场景的命令与退出码；整体 exit code 为首个失败码（全通过为 0）。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

cmd_s1='cargo test -j 1 -p sisyphus-tools-agent --lib test_execute_parallel_tasks -- --nocapture'
cmd_s2='cargo test -j 1 -p sisyphus-tools-agent --lib test_parallel_write_conflict_is_detected_and_serialized -- --nocapture'
cmd_s3='cargo test -j 1 -p sisyphus-tools-agent --lib test_parallel_read_write_conflict_is_detected -- --nocapture'
cmd_s4='cargo test -j 1 -p sisyphus-tools-agent --lib test_delegation_retry_succeeds_on_second_attempt -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_delegation_fallback_agent_takes_over -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_impact_retry_recovers_failed_pending_task -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_impact_retry_disabled_with_zero_rounds -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_impact_retry_skips_non_impact_failures -- --nocapture'
cmd_s5='cargo test -j 1 -p sisyphus-tools-agent --lib team::checkpoint::tests::checkpoint_round_trip_preserves_state -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_resume_plan_from_checkpoint_continues_remaining_tasks -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_interrupt_recovery_via_persisted_checkpoint_file -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_periodic_checkpoint_saved_during_execution -- --nocapture && cargo test -j 1 -p sisyphus-tools-agent --lib test_interrupt_after_batches_returns_partial_report_and_resumable_checkpoint -- --nocapture'
cmd_m13='cargo test -j 1 -p sisyphus-bridge --lib -- team_execute_handler_broadcasts_scoped_events forward_team_events_injects_scope_dimensions goal_filter every_route_is_documented'
cmd_m21='cargo test -j 1 -p sisyphus-tools-agent --lib recovery_retry -- --nocapture && cargo test -j 1 -p sisyphus-bridge --lib -- team_execute_recovery_retry_rounds_retry_only_retryable team_execute_impact_retry_rounds_default_to_fail_affected_pending bridge_team_planner_decomposes_goal'

list() {
  cat <<EOF
S1	no-conflict parallel baseline	$cmd_s1
S2	write-write conflict serialization	$cmd_s2
S3	read-write conflict detected	$cmd_s3
S4	delegation retry/fallback + workspace-impact auto retry	$cmd_s4
S5	interrupt/checkpoint deterministic recovery slice	$cmd_s5
M1.3	team SSE endpoint + goal filter + OpenAPI	$cmd_m13
M2.1	root-cause recovery retry + bridge cross-path wiring	$cmd_m21
EOF
}

run_one() {
  local name="$1" cmd="$2"
  echo "=== SCENARIO $name ==="
  echo "CMD: $cmd"
  if bash -lc "$cmd"; then
    echo "RESULT[$name]=PASS"
    return 0
  else
    local rc=$?
    echo "RESULT[$name]=FAIL exit_code=$rc"
    return "$rc"
  fi
}

case "${1:-all}" in
  --list) list ;;
  S1) run_one S1 "$cmd_s1" ;;
  S2) run_one S2 "$cmd_s2" ;;
  S3) run_one S3 "$cmd_s3" ;;
  S4) run_one S4 "$cmd_s4" ;;
  S5) run_one S5 "$cmd_s5" ;;
  M1.3) run_one M1.3 "$cmd_m13" ;;
  M2.1) run_one M2.1 "$cmd_m21" ;;
  all)
    rc=0
    for s in S1 S2 S3 S4 S5 M1.3 M2.1; do
      case "$s" in
        S1) c="$cmd_s1";; S2) c="$cmd_s2";; S3) c="$cmd_s3";; S4) c="$cmd_s4";;
        S5) c="$cmd_s5";; M1.3) c="$cmd_m13";; M2.1) c="$cmd_m21";;
      esac
      run_one "$s" "$c" || rc=$?
    done
    exit "$rc"
    ;;
  *) echo "unknown scenario: $1" >&2; list >&2; exit 2 ;;
esac
