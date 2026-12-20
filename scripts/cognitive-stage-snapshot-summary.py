#!/usr/bin/env python3
"""Render a markdown summary from a cognitive-stage-snapshot JSON file.

Usage:
  python3 scripts/cognitive-stage-snapshot-summary.py <snapshot.json>
"""
from __future__ import annotations

import json
import sys
from pathlib import Path


def fmt(v) -> str:
    if v is None:
        return "none"
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, float):
        return f"{v:.4f}"
    return str(v)


def main() -> None:
    if len(sys.argv) != 2:
        print("usage: cognitive-stage-snapshot-summary.py <snapshot.json>", file=sys.stderr)
        raise SystemExit(2)
    snap = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))

    out: list[str] = []
    out.append("# Cognitive Stage Snapshot Summary")
    out.append("")
    out.append(f"- captured_at_utc: {fmt(snap.get('captured_at_utc'))}")
    out.append(f"- commit: {fmt(snap.get('commit'))}")
    out.append(f"- bridge: {fmt(snap.get('bridge'))}")
    out.append(f"- sop_id: {fmt(snap.get('sop_id'))}")
    out.append("")

    tb = snap.get("token_budget")
    out.append("## Token budget (from /health/deep)")
    out.append("")
    if isinstance(tb, dict):
        out.append("| field | value |")
        out.append("|---|---:|")
        for k in ("cap", "usage", "exhausted", "status"):
            out.append(f"| {k} | {fmt(tb.get(k))} |")
    else:
        out.append("_unavailable (bridge did not expose token_budget)_")
    out.append("")

    stages = (snap.get("stage_metrics") or {}).get("stages") or []
    out.append("## Stage metrics")
    out.append("")
    out.append("| stage | count | duration_seconds_total | tokens_total |")
    out.append("|---|---:|---:|---:|")
    for s in stages:
        out.append(
            "| {} | {} | {} | {} |".format(
                fmt(s.get("stage")),
                fmt(s.get("count")),
                fmt(s.get("duration_seconds_total")),
                fmt(s.get("tokens_total")),
            )
        )
    out.append("")

    summary = snap.get("summary") or {}
    out.append("## Cognitive summary")
    out.append("")
    for k in (
        "total_decisions",
        "step_count",
        "reflection_count",
        "avg_deviation",
        "avg_confidence",
        "avg_stability",
        "avg_info_gain",
        "total_token_cost",
    ):
        out.append(f"- {k}: {fmt(summary.get(k))}")
    dc = summary.get("decision_counts")
    if isinstance(dc, dict) and dc:
        out.append("- decision_counts: " + ", ".join(f"{k}={v}" for k, v in sorted(dc.items())))
    out.append("")

    entries = (snap.get("trace_history") or {}).get("entries")
    out.append("## Trace history")
    out.append("")
    out.append(f"- entries: {len(entries) if isinstance(entries, list) else 0}")
    out.append("")

    print("\n".join(out))


if __name__ == "__main__":
    main()
