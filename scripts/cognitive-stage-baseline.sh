#!/usr/bin/env bash
# ADR-022 P1 阶段成本基线采集（单机/默认配置，不改策略）。
#
# 目的：固定采集口径，记录认知循环阶段耗时观测是否可用（predict/execute/reflect
# 指标 + sop_id/stage 标签）。本脚本不做自适应预算决策，只产出可复现证据。
#
# 用法：
#   scripts/cognitive-stage-baseline.sh
#   OUT=docs/benchmarks/cognitive-stage-baseline.local.md scripts/cognitive-stage-baseline.sh
set -euo pipefail

# 避免环境中的 sccache/rustc wrapper 抖动影响基线采集。
export RUSTC_WRAPPER=""
export CARGO_BUILD_RUSTC_WRAPPER=""

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

STAMP="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
COMMIT="$(git rev-parse --short HEAD)"
OUT="${OUT:-/tmp/opencode/cognitive-stage-baseline-${COMMIT}.md}"

mkdir -p "$(dirname "$OUT")"

{
  echo "# Cognitive Stage Baseline"
  echo
  echo "- captured_at_utc: ${STAMP}"
  echo "- commit: ${COMMIT}"
  echo "- branch: $(git branch --show-current)"
  echo "- command: justrust test -p sisyphus-metrics --lib test_record_cognitive_stage_emits_stage_label_and_values"
  echo "- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_records_stage_cost_metrics"
  echo "- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_sample_report -- --nocapture"
  echo "- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report -- --nocapture"
  echo "- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_static_cap -- --nocapture"
  echo "- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_candidate_caps -- --nocapture"
  echo "- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_graph_size_report -- --nocapture"
  echo "- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_failure_mode_report -- --nocapture"
  echo "- command: justrust test -p sisyphus-tools-llm --lib http_client::tests::test_http_client_retry_timeout_baseline_report -- --ignored --nocapture"
  echo
  echo "## Metrics smoke (sisyphus-metrics)"
  echo '```text'
  justrust test -p sisyphus-metrics --lib test_record_cognitive_stage_emits_stage_label_and_values 2>&1 | tail -20
  echo '```'
  echo
  echo "## Cognitive loop stage guard baseline (sisyphus-core)"
  echo '```text'
  justrust test -p sisyphus-core --lib tests::test_cognitive_loop_records_stage_cost_metrics 2>&1 | tail -20
  echo '```'
  echo
  echo "## Fixed-sample baseline report (sisyphus-core)"
  echo '```text'
  justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_sample_report -- --nocapture 2>&1 | tail -30
  echo '```'
  echo
  echo "## Fixed-sample multi-baseline report (sisyphus-core)"
  echo '```text'
  justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report -- --nocapture 2>&1 | tail -40
  echo '```'
  echo
  echo "## Fixed-sample static-cap control group (sisyphus-core, experimental cap)"
  echo '```text'
  justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_static_cap -- --nocapture 2>&1 | tail -40
  echo '```'
  echo
  echo "## Fixed-sample candidate-cap comparison (sisyphus-core, experimental caps)"
  echo '```text'
  justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_candidate_caps -- --nocapture 2>&1 | tail -60
  echo '```'
  echo
  echo "## Fixed-sample graph-size baseline (sisyphus-core)"
  echo '```text'
  justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_graph_size_report -- --nocapture 2>&1 | tail -40
  echo '```'
  echo
  echo "## Fixed-sample failure-mode baseline (sisyphus-core)"
  echo '```text'
  justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_failure_mode_report -- --nocapture 2>&1 | tail -40
  echo '```'
  echo
  echo "## HTTP retry/timeout failure-path baseline (sisyphus-tools-llm, mock)"
  echo '```text'
  justrust test -p sisyphus-tools-llm --lib http_client::tests::test_http_client_retry_timeout_baseline_report -- --ignored --nocapture 2>&1 | tail -40
  echo '```'
  echo
  echo "## Notes"
  echo "- 本基线验证阶段耗时观测链路可用，并记录固定样本的迭代/收敛/偏差/token 预算快照与多样本汇总。"
  echo "- 候选 cap（4096/8192/16384, reserve=0.1）对照用于评估是否值得暴露实验开关；本样本不触发耗尽，默认仍为 off，不启用自适应配额。"
} > "$OUT"

echo "[baseline] wrote $OUT"
