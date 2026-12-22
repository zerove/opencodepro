#!/usr/bin/env python3
"""Generate goal -> expected_sop retrieval truth from evals/golden_sop/cases.json.

This probe evaluates whether a retrieval codec can select the matching golden
SOP graph from the 50-case fixture given only the goal text. Candidate text is
derived solely from `expected_sop` (node names, kinds/tool ids, edges), never
from case id/category/notes, to avoid leaking the answer.

Output conforms to `evals/sop_embed_eval.py --truth`:
  catalog: unique SOP candidate texts
  queries: {id, query: goal, target: candidate text, split: difficulty, category}
  graphs: candidate text -> {case_id, nodes, edges} for pipeline/execution probes
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CASES = ROOT / "evals" / "golden_sop" / "cases.json"
DEFAULT_OUT = ROOT / "evals" / "golden_sop_goal_retrieval_truth.json"


def kind_tokens(kind: object) -> list[str]:
    if not isinstance(kind, dict):
        return []
    kind_type = kind.get("type")
    tokens: list[str] = []
    if kind_type == "Wasm":
        tokens += ["wasm", str(kind.get("tool_id", ""))]
    elif kind_type == "Retry":
        tokens += ["retry", str(kind.get("max_retries", ""))]
        tokens += kind_tokens(kind.get("child", {}))
    elif kind_type == "Test":
        tokens += ["test", str(kind.get("command", ""))]
        if kind.get("workdir") not in (None, "None"):
            tokens.append(str(kind.get("workdir")))
    elif kind_type == "Branch":
        tokens += ["branch"]
        branches = kind.get("branches") or {}
        if isinstance(branches, dict):
            tokens += sorted(str(k) for k in branches)
    else:
        tokens += [str(k) for k in sorted(kind)]
    return tokens


def sop_text(sop: dict) -> str:
    parts: list[str] = []
    for i, node in enumerate(sop.get("nodes", [])):
        tokens = [str(node.get("name", ""))] + kind_tokens(node.get("kind", {}))
        parts.append(f"node{i} " + " ".join(tokens))
    edge_text = " ".join(f"edge{edge[0]}to{edge[1]}" for edge in sop.get("edges", []))
    if edge_text:
        parts.append(edge_text)
    return " | ".join(parts)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--cases", default=str(DEFAULT_CASES))
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    args = ap.parse_args()

    cases = json.loads(Path(args.cases).read_text(encoding="utf-8"))
    catalog: list[str] = []
    graphs: dict[str, dict] = {}
    queries: list[dict] = []
    for case in cases:
        candidate = sop_text(case["expected_sop"])
        catalog.append(candidate)
        expected_sop = case["expected_sop"]
        graphs[candidate] = {
            "case_id": case["id"],
            "nodes": expected_sop.get("nodes", []),
            "edges": expected_sop.get("edges", []),
        }
        queries.append(
            {
                "id": case["id"],
                "query": case["goal"],
                "target": candidate,
                "split": case.get("difficulty", "unknown"),
                "category": case.get("category", ""),
                "kind": "golden_sop_goal_to_expected_sop",
            }
        )

    unique_catalog = sorted(set(catalog))
    if len(unique_catalog) != len(cases):
        raise SystemExit(
            f"expected unique candidate texts, got {len(unique_catalog)} / {len(cases)}"
        )
    payload = {
        "description": (
            "Goal -> expected_sop retrieval probe derived from "
            "evals/golden_sop/cases.json (50 cases). Not user traffic; "
            "candidate text excludes case id/category/notes."
        ),
        "catalog": unique_catalog,
        "dags": [],
        "queries": queries,
        "graphs": graphs,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(
        json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(
        f"wrote {out_path} cases={len(cases)} catalog={len(unique_catalog)} "
        f"queries={len(queries)} graphs={len(graphs)}"
    )


if __name__ == "__main__":
    main()
