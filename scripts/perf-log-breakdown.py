#!/usr/bin/env python3
"""Aggregate Sisyphus bridge debug logs into a latency breakdown report.

Reads one or more bridge log files containing the instrumentation emitted by
`sisyphus-core`, `sisyphus-tools-llm` and `sisyphus-mem` (RUST_LOG=...debug) and
prints a human-readable summary plus JSON. Read-only: does not touch runtime
state and does not require external services.

Typical usage:
    scripts/perf-log-breakdown.py /tmp/opencode/bridge.log
    scripts/perf-log-breakdown.py /tmp/opencode/run1.log /tmp/opencode/run2.log --json-out out.json
"""

import argparse
import json
import re
import statistics
import sys
from collections import defaultdict

# key=value pairs at end of structured log lines. Values may be quoted.
KV_RE = re.compile(r'([A-Za-z_][A-Za-z0-9_]*)=(?:"([^"]*)"|([^\s,]+))')
DUR_RE = re.compile(r"\b(?:elapsed_ms|duration_ms|total_prepare_ms|embed_ms|store_ms|vector_ms|total_ms)=([0-9]+)")

PATTERNS = {
    "prepare_signal": re.compile(r"Prepare cacheability signal"),
    "prepare_intent": re.compile(r"Intent\+experience ready"),
    "prepare_synthesis": re.compile(r"Synthesis complete"),
    "prepare_refinement": re.compile(r"Refinement loop complete"),
    "stage": re.compile(r"cognitive stage completed"),
    "node": re.compile(r"Node execution completed"),
    "dag": re.compile(r"DAG execution completed"),
    "llm_chat": re.compile(r"llm\.chat completed"),
    "llm_shadow": re.compile(r"llm\.chat shadow"),
    "reflect_base": re.compile(r"base reflector completed"),
    "reflect_expert": re.compile(r"expert reviewer completed"),
    "reflect_experience": re.compile(r"reflection experience recorded"),
    "experience_record": re.compile(r"experience_bank\.record: embed\+store\+vector"),
}

STAGE_DURATION_RE = re.compile(r'duration_ms=([0-9]+)')


def parse_kv(line: str) -> dict:
    out = {}
    for m in KV_RE.finditer(line):
        key = m.group(1)
        val = m.group(2) if m.group(2) is not None else m.group(3)
        out[key] = val
    return out


def to_int(value):
    if value is None:
        return None
    try:
        return int(value)
    except (TypeError, ValueError):
        return None


def add_duration(bucket, value):
    if value is not None:
        bucket.append(value)


def stats(values):
    if not values:
        return None
    vs = sorted(values)
    p50 = statistics.median(vs)
    idx95 = min(len(vs) - 1, int(round(0.95 * (len(vs) - 1))))
    return {
        "count": len(vs),
        "total": sum(vs),
        "min": vs[0],
        "p50": p50,
        "p95": vs[idx95],
        "max": vs[-1],
    }


def parse_file(path: str, run: dict) -> None:
    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        for line in fh:
            kind = None
            for name, pattern in PATTERNS.items():
                if pattern.search(line):
                    kind = name
                    break
            if kind is None:
                continue

            kv = parse_kv(line)
            if kind == "prepare_signal":
                run["prepare_signals"].append({
                    "calls": to_int(kv.get("prepare_calls")),
                    "repeated": kv.get("repeated_prepare"),
                    "repeat_calls": to_int(kv.get("repeated_prepare_calls")),
                    "strict_calls": to_int(kv.get("strict_prepare_calls")),
                    "strict_repeated": kv.get("repeated_strict_prepare"),
                    "strict_repeat_calls": to_int(kv.get("repeated_strict_prepare_calls")),
                })
            elif kind == "prepare_intent":
                add_duration(run["durations"]["prepare_intent"], to_int(kv.get("elapsed_ms")))
                mode = kv.get("mode")
                if mode is not None:
                    run["modes"].append(mode)
                run["prepare_mode_signals"].append({
                    "calls": to_int(kv.get("mode_prepare_calls")),
                    "repeated": kv.get("repeated_mode_prepare"),
                    "repeat_calls": to_int(kv.get("repeated_mode_prepare_calls")),
                })
            elif kind == "prepare_synthesis":
                add_duration(run["durations"]["prepare_synthesis"], to_int(kv.get("elapsed_ms")))
            elif kind == "prepare_refinement":
                add_duration(run["durations"]["prepare_refinement"], to_int(kv.get("elapsed_ms")))
                add_duration(run["durations"]["prepare_total"], to_int(kv.get("total_prepare_ms")))
            elif kind == "stage":
                stage = kv.get("stage", "unknown")
                dur = to_int(kv.get("duration_ms"))
                add_duration(run["durations"][f"stage_{stage}"], dur)
            elif kind == "node":
                add_duration(run["durations"]["node"], to_int(kv.get("duration_ms")))
                run["nodes"].append({
                    "node": kv.get("node"),
                    "ok": kv.get("ok"),
                    "duration_ms": to_int(kv.get("duration_ms")),
                })
            elif kind == "dag":
                add_duration(run["durations"]["dag"], to_int(kv.get("duration_ms")))
            elif kind == "llm_chat":
                dur = to_int(kv.get("duration_ms"))
                add_duration(run["durations"]["llm_chat"], dur)
                run["llm_chats"].append({
                    "model": kv.get("model"),
                    "json_mode": kv.get("json_mode"),
                    "duration_ms": dur,
                    "response_chars": to_int(kv.get("response_chars")),
                    "prompt_tokens": to_int(kv.get("prompt_tokens")),
                    "completion_tokens": to_int(kv.get("completion_tokens")),
                })
            elif kind == "llm_shadow":
                run["llm_shadows"].append({
                    "model": kv.get("model"),
                    "json_mode": kv.get("json_mode"),
                    "calls": to_int(kv.get("llm_calls")),
                    "repeated": kv.get("repeated"),
                    "repeat_calls": to_int(kv.get("llm_repeat_calls")),
                })
            elif kind == "reflect_base":
                add_duration(run["durations"]["reflect_base"], to_int(kv.get("elapsed_ms")))
            elif kind == "reflect_expert":
                add_duration(run["durations"]["reflect_expert"], to_int(kv.get("elapsed_ms")))
            elif kind == "reflect_experience":
                add_duration(run["durations"]["reflect_experience"], to_int(kv.get("elapsed_ms")))
            elif kind == "experience_record":
                add_duration(run["durations"]["exp_embed"], to_int(kv.get("embed_ms")))
                add_duration(run["durations"]["exp_store"], to_int(kv.get("store_ms")))
                add_duration(run["durations"]["exp_vector"], to_int(kv.get("vector_ms")))
                add_duration(run["durations"]["exp_total"], to_int(kv.get("total_ms")))


def summarize_run(run: dict) -> dict:
    durations = {k: stats(v) for k, v in sorted(run["durations"].items()) if v}

    # Duplicate signal summary: take max counters observed (monotonic counters)
    def max_or_none(items, field):
        vals = [i[field] for i in items if i.get(field) is not None]
        return max(vals) if vals else None

    def true_count(items, field):
        return sum(1 for i in items if i.get(field) == "true")

    duplicate = {
        "prepare_calls": max_or_none(run["prepare_signals"], "calls"),
        "prepare_repeated_true": true_count(run["prepare_signals"], "repeated"),
        "prepare_repeat_calls": max_or_none(run["prepare_signals"], "repeat_calls"),
        "strict_prepare_calls": max_or_none(run["prepare_signals"], "strict_calls"),
        "strict_prepare_repeated_true": true_count(run["prepare_signals"], "strict_repeated"),
        "strict_prepare_repeat_calls": max_or_none(run["prepare_signals"], "strict_repeat_calls"),
        "mode_prepare_calls": max_or_none(run["prepare_mode_signals"], "calls"),
        "mode_prepare_repeated_true": true_count(run["prepare_mode_signals"], "repeated"),
        "llm_chat_calls": max_or_none(run["llm_shadows"], "calls"),
        "llm_chat_repeated_true": true_count(run["llm_shadows"], "repeated"),
        "llm_chat_repeat_calls": max_or_none(run["llm_shadows"], "repeat_calls"),
    }

    return {
        "durations": durations,
        "duplicates": duplicate,
        "nodes": run["nodes"],
        "llm_chat_count": len(run["llm_chats"]),
        "llm_chat_total_ms": sum(x["duration_ms"] or 0 for x in run["llm_chats"]),
        "llm_chat_json_mode_ms": {
            "true": sum(x["duration_ms"] or 0 for x in run["llm_chats"] if x["json_mode"] == "true"),
            "false": sum(x["duration_ms"] or 0 for x in run["llm_chats"] if x["json_mode"] == "false"),
        },
        "modes": sorted(set(run["modes"])),
    }


def print_human(report: dict) -> None:
    for path, summary in report["runs"].items():
        print(f"=== {path} ===")
        print("durations_ms:")
        for name, s in summary["durations"].items():
            print(
                f"  {name:22s} count={s['count']:3d} total={s['total']:8.1f} "
                f"p50={s['p50']:8.1f} p95={s['p95']:8.1f} max={s['max']:8.1f}"
            )
        dup = {k: v for k, v in summary["duplicates"].items() if v is not None}
        if dup:
            print("duplicates:")
            for k, v in dup.items():
                print(f"  {k:30s} {v}")
        print(
            f"llm_chat: count={summary['llm_chat_count']} total_ms={summary['llm_chat_total_ms']}"
        )
        print(f"nodes: {summary['nodes']}")
        print()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+", help="bridge log files")
    parser.add_argument("--json-out", help="optional path to write JSON report")
    args = parser.parse_args()

    report = {"runs": {}, "aggregate": {}}
    all_durations = defaultdict(list)
    for path in args.logs:
        run = {
            "durations": defaultdict(list),
            "prepare_signals": [],
            "prepare_mode_signals": [],
            "llm_chats": [],
            "llm_shadows": [],
            "nodes": [],
            "modes": [],
        }
        parse_file(path, run)
        report["runs"][path] = summarize_run(run)
        for name, values in run["durations"].items():
            all_durations[name].extend(values)

    report["aggregate"] = {
        "durations": {k: stats(v) for k, v in sorted(all_durations.items()) if v},
    }

    print_human(report)
    print("=== aggregate ===")
    for name, s in report["aggregate"]["durations"].items():
        print(
            f"  {name:22s} count={s['count']:3d} total={s['total']:8.1f} "
            f"p50={s['p50']:8.1f} p95={s['p95']:8.1f} max={s['max']:8.1f}"
        )

    if args.json_out:
        with open(args.json_out, "w", encoding="utf-8") as fh:
            json.dump(report, fh, indent=2)
    return 0


if __name__ == "__main__":
    sys.exit(main())
