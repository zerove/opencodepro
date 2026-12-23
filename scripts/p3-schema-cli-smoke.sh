#!/usr/bin/env bash
# ADR-022 P3 schema/validator CLI contract smoke (read-only).
# Exercises --json / --expect-sha256 / --require-approved / --max-invalid-ratio /
# --require-clean-flags / --require-selected-null-when-empty /
# --require-token-count-only / p3-audit-bundle unified summary success and
# fail-closed exit codes.
# No network, no model, no data collection.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

TMP_BASE="${TMPDIR:-/tmp/opencode}"
mkdir -p "$TMP_BASE"
TMP_DIR="$(mktemp -d "$TMP_BASE/p3-schema-cli.XXXXXX")"
cleanup() { rm -rf "$TMP_DIR"; }
trap cleanup EXIT

cargo build -q -p eval-runner --bin p3-shadow-check --bin p3-truth-check --bin p3-freeze-check --bin p3-audit-bundle
SHADOW_BIN="./target/debug/p3-shadow-check"
TRUTH_BIN="./target/debug/p3-truth-check"
FREEZE_BIN="./target/debug/p3-freeze-check"
BUNDLE_BIN="./target/debug/p3-audit-bundle"

python3 - "$TMP_DIR" <<'PY'
from pathlib import Path
import copy, hashlib, json, re, sys
tmp = Path(sys.argv[1])
doc = Path('docs/plans/adr022-p3-evaluation-protocol.md').read_text()
blocks = re.findall(r'```json\n(.*?)\n```', doc, re.S)
shadow = next(json.loads(b) for b in blocks if '"retrieval"' in b and '"sample_id"' in b)
freeze = next(json.loads(b) for b in blocks if '"primary_metric_formula"' in b)
truth_meta = next(json.loads(b) for b in blocks if '"split_rule"' in b and '"provenance"' in b)
truth = {
    "description": "CLI smoke fixture only; not collected data.",
    "catalog": ["node_a", "node_b"],
    "dags": [{"id": "dag-1", "node_names": ["node_a", "node_b"], "edges": [{"u": 0, "v": 1}]}],
    "queries": [{"id": "q-1", "query": "perform node a", "target": "node_a", "dag_id": "dag-1"}],
}
truth.update(truth_meta)
(tmp / 'shadow.jsonl').write_text(json.dumps(shadow) + '\n')

bad_flag = copy.deepcopy(shadow)
bad_flag['provenance']['flags']['embedding'] = 'on'
(tmp / 'shadow-bad-flag.jsonl').write_text(json.dumps(bad_flag) + '\n')

# control empty but selected present -> selected_present_when_control_empty violation
bad_selected = copy.deepcopy(shadow)
bad_selected['retrieval']['control']['candidates'] = []
bad_selected['retrieval']['selected'] = {"action_id": "opaque-id", "rank": 1, "deviation_score": 0.12}
(tmp / 'shadow-bad-selected.jsonl').write_text(json.dumps(bad_selected) + '\n')

# token-count-only positive: remove text, add token_count
token_only = copy.deepcopy(shadow)
token_only['query'].pop('text', None)
token_only['query']['token_count'] = 42
(tmp / 'shadow-token-only.jsonl').write_text(json.dumps(token_only) + '\n')

(tmp / 'freeze.json').write_text(json.dumps(freeze) + '\n')
(tmp / 'truth.json').write_text(json.dumps(truth) + '\n')
truth_sha = hashlib.sha256((tmp / 'truth.json').read_bytes()).hexdigest()
freeze_linked = copy.deepcopy(freeze)
freeze_linked['heldout_truth_sha256'] = truth_sha
(tmp / 'freeze-linked.json').write_text(json.dumps(freeze_linked) + '\n')
freeze_bad_hash = copy.deepcopy(freeze)
freeze_bad_hash['heldout_truth_sha256'] = '0' * 64
(tmp / 'freeze-bad-hash.json').write_text(json.dumps(freeze_bad_hash) + '\n')
truth_synthetic = copy.deepcopy(truth)
truth_synthetic['provenance'] = 'synthetic_dev_fixture'
(tmp / 'truth-synthetic.json').write_text(json.dumps(truth_synthetic) + '\n')
PY

run_json() {
  local out_file="$1"; shift
  "$@" >"$out_file"
}

expect_fail() {
  local out_file="$1"; shift
  if "$@" >"$out_file" 2>"$out_file.err"; then
    echo "expected failure but command succeeded: $*" >&2
    return 1
  fi
}

# Shadow: --json + strict clean pass
run_json "$TMP_DIR/shadow-ok.json" \
  "$SHADOW_BIN" \
    --schema docs/plans/adr022-p3-shadow-schema.json \
    --input "$TMP_DIR/shadow.jsonl" --audit --require-clean-flags --json
python3 - "$TMP_DIR/shadow-ok.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is True
assert d['audit']['flag_violations'] == 0
assert d['audit']['selected_present_when_control_empty'] == 0
assert d['audit']['query_text'] >= 1
PY

# Shadow: flag violation fails closed
expect_fail "$TMP_DIR/shadow-bad-flag.json" \
  "$SHADOW_BIN" \
    --schema docs/plans/adr022-p3-shadow-schema.json \
    --input "$TMP_DIR/shadow-bad-flag.jsonl" --audit --require-clean-flags --json
python3 - "$TMP_DIR/shadow-bad-flag.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert any('flag_violations' in e for e in d['strict_errors'])
PY

# Shadow: selected present when control empty fails closed
expect_fail "$TMP_DIR/shadow-bad-selected.json" \
  "$SHADOW_BIN" \
    --schema docs/plans/adr022-p3-shadow-schema.json \
    --input "$TMP_DIR/shadow-bad-selected.jsonl" --audit --require-selected-null-when-empty --json
python3 - "$TMP_DIR/shadow-bad-selected.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert any('selected_present_when_control_empty' in e for e in d['strict_errors'])
PY

# Shadow: token-count-only pass/fail
run_json "$TMP_DIR/shadow-token-only.json" \
  "$SHADOW_BIN" \
    --schema docs/plans/adr022-p3-shadow-schema.json \
    --input "$TMP_DIR/shadow-token-only.jsonl" --audit --require-token-count-only --json
python3 - "$TMP_DIR/shadow-token-only.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is True
assert d['audit']['token_count_only'] == 1
assert d['audit']['query_text'] == 0
PY
expect_fail "$TMP_DIR/shadow-token-bad.json" \
  "$SHADOW_BIN" \
    --schema docs/plans/adr022-p3-shadow-schema.json \
    --input "$TMP_DIR/shadow.jsonl" --audit --require-token-count-only --json
python3 - "$TMP_DIR/shadow-token-bad.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert any('query_text' in e for e in d['strict_errors'])
PY

# Shadow: max-invalid-ratio fails on invalid records
printf '{bad\n' > "$TMP_DIR/invalid.jsonl"
expect_fail "$TMP_DIR/shadow-invalid.json" \
  "$SHADOW_BIN" \
    --schema docs/plans/adr022-p3-shadow-schema.json \
    --input "$TMP_DIR/invalid.jsonl" --max-invalid-ratio 0.0 --json
python3 - "$TMP_DIR/shadow-invalid.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert d['invalid'] == 1
assert d['max_invalid_ratio'] == 0.0
PY

# Truth: sha256 print/match/mismatch
run_json "$TMP_DIR/truth.json.out" \
  "$TRUTH_BIN" \
    --schema docs/plans/adr022-p3-heldout-truth-schema.json \
    --truth "$TMP_DIR/truth.json" --json
TRUTH_SHA="$(python3 - "$TMP_DIR/truth.json.out" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is True
assert d['structure'] == 'ok'
print(d['sha256'])
PY
)"
run_json "$TMP_DIR/truth-match.json" \
  "$TRUTH_BIN" \
    --schema docs/plans/adr022-p3-heldout-truth-schema.json \
    --truth "$TMP_DIR/truth.json" --expect-sha256 "$TRUTH_SHA" --json
python3 - "$TMP_DIR/truth-match.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is True
assert d['sha256_match'] is True
PY
expect_fail "$TMP_DIR/truth-bad.json" \
  "$TRUTH_BIN" \
    --schema docs/plans/adr022-p3-heldout-truth-schema.json \
    --truth "$TMP_DIR/truth.json" --expect-sha256 00000000000000000000000000000000 --json

# Freeze: --json and require-approved fail-closed
run_json "$TMP_DIR/freeze.json.out" \
  "$FREEZE_BIN" \
    --schema docs/plans/adr022-p3-freeze-schema.json \
    --freeze "$TMP_DIR/freeze.json" --json
python3 - "$TMP_DIR/freeze.json.out" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is True
assert d['status'] == 'draft'
PY
expect_fail "$TMP_DIR/freeze-approved.json" \
  "$FREEZE_BIN" \
    --schema docs/plans/adr022-p3-freeze-schema.json \
    --freeze "$TMP_DIR/freeze.json" --require-approved --json
python3 - "$TMP_DIR/freeze-approved.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert d['require_approved'] is True
assert d['status'] == 'draft'
PY

# Audit bundle: schema-only summary
run_json "$TMP_DIR/bundle-schema.json" "$BUNDLE_BIN" --json
python3 - "$TMP_DIR/bundle-schema.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is True
assert d['mode'] == 'audit_bundle'
assert d['approval_implied'] is False
assert d['collection_writer'] == 'not_implemented'
assert all(v['ok'] for v in d['schemas'].values())
assert d['shadow']['present'] is False
PY

# Audit bundle: full read-only pass (shadow audit + truth gate/sha + linked freeze)
run_json "$TMP_DIR/bundle-ok.json" \
  "$BUNDLE_BIN" \
    --shadow "$TMP_DIR/shadow.jsonl" \
    --truth "$TMP_DIR/truth.json" \
    --freeze "$TMP_DIR/freeze-linked.json" \
    --expect-truth-sha256 "$TRUTH_SHA" \
    --require-clean-flags --json
python3 - "$TMP_DIR/bundle-ok.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is True
assert d['truth']['structure'] == 'ok'
assert d['truth']['real_gate'] == 'ok'
assert d['truth']['sha256_match'] is True
assert d['freeze']['status'] == 'draft'
assert d['freeze']['schema'] == 'ok'
assert d['shadow']['records'] == 1
assert d['shadow']['audit']['flag_violations'] == 0
assert d['cross_checks']['freeze_truth_sha256_match'] is True
PY

# Audit bundle: draft freeze fails --require-approved
expect_fail "$TMP_DIR/bundle-approved.json" \
  "$BUNDLE_BIN" \
    --shadow "$TMP_DIR/shadow.jsonl" \
    --truth "$TMP_DIR/truth.json" \
    --freeze "$TMP_DIR/freeze-linked.json" --require-approved --json
python3 - "$TMP_DIR/bundle-approved.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert d['freeze']['approved_ok'] is False
PY

# Audit bundle: freeze truth hash mismatch fails cross-check
expect_fail "$TMP_DIR/bundle-bad-hash.json" \
  "$BUNDLE_BIN" \
    --truth "$TMP_DIR/truth.json" \
    --freeze "$TMP_DIR/freeze-bad-hash.json" --json
python3 - "$TMP_DIR/bundle-bad-hash.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert d['cross_checks']['freeze_truth_sha256_match'] is False
assert d['cross_checks']['errors']
PY

# Audit bundle: bad shadow flags fail --require-clean-flags
expect_fail "$TMP_DIR/bundle-bad-shadow.json" \
  "$BUNDLE_BIN" \
    --shadow "$TMP_DIR/shadow-bad-flag.jsonl" \
    --require-clean-flags --json
python3 - "$TMP_DIR/bundle-bad-shadow.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert any('flag_violations' in e for e in d['shadow']['strict_errors'])
PY

# Audit bundle: synthetic truth fails schema and real gate
expect_fail "$TMP_DIR/bundle-synthetic.json" \
  "$BUNDLE_BIN" \
    --truth "$TMP_DIR/truth-synthetic.json" --json
python3 - "$TMP_DIR/bundle-synthetic.json" <<'PY'
import json,sys
d=json.load(open(sys.argv[1]))
assert d['ok'] is False
assert d['truth']['ok'] is False
assert d['truth']['schema'] == 'fail'
assert d['truth']['real_gate'] == 'fail'
PY

echo "p3-schema-cli-smoke: ok"
