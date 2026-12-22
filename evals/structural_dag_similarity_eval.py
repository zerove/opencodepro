#!/usr/bin/env python3
"""Evaluate structural-similarity scorers on structural DAG probes (ADR-022 P3).

Reads the payload from `evals/structural_dag_similarity_gen.py` and scores
candidate DAGs with offline structural feature bags (no model, no network):

- `kind_only`: node kind/tool tokens only (no topology).
- `kind_edges`: node kind/tool tokens + directed edge kind pairs.
- `kind_edges_degree`: adds per-node kind in/out-degree tokens.

Similarity mirrors the production lexical fallback fusion shape:
`0.6 * containment(query -> candidate) + 0.4 * Jaccard`.

Reports hit@k and mAP@k per query split. This is an offline scorer comparison
on repository golden fixtures, not production wiring and not task success.
"""

from __future__ import annotations

import argparse
import collections
import json
from pathlib import Path

DEFAULT_TRUTH = Path(__file__).resolve().parent / "structural_dag_similarity_truth.json"


def kind_token(kind) -> str:
    if not isinstance(kind, dict):
        return "none"
    kind_type = kind.get("type")
    if kind_type == "Wasm":
        return f"wasm:{kind.get('tool_id')}"
    if kind_type == "Retry":
        child = kind_token(kind.get("child", {}))
        return f"retry{kind.get('max_retries')}({child})"
    if kind_type == "Test":
        return f"test:{kind.get('command')}"
    if kind_type == "Branch":
        labels = ",".join(sorted((kind.get("branches") or {}).keys()))
        return f"branch[{labels}]"
    return str(kind_type)


def features(graph: dict, mode: str) -> collections.Counter:
    kinds = [kind_token(node.get("kind")) for node in graph["nodes"]]
    edges = [tuple(edge) for edge in graph["edges"]]
    counts: collections.Counter = collections.Counter()

    for k in kinds:
        counts[f"n:{k}"] += 1
    if mode == "kind_only":
        return counts

    indeg: collections.Counter = collections.Counter()
    outdeg: collections.Counter = collections.Counter()
    for u, v in edges:
        counts[f"e:{kinds[u]}->{kinds[v]}"] += 1
        outdeg[kinds[u]] += 1
        indeg[kinds[v]] += 1
    if mode == "kind_edges":
        return counts

    for k in kinds:
        counts[f"d:{k}:in={indeg[k]}:out={outdeg[k]}"] += 1
    return counts


def similarity(query: collections.Counter, candidate: collections.Counter) -> float:
    inter = sum(min(v, candidate.get(k, 0)) for k, v in query.items())
    q_total = sum(query.values())
    c_total = sum(candidate.values())
    containment = inter / q_total if q_total else 0.0
    union = q_total + c_total - inter
    jaccard = inter / union if union else 0.0
    return 0.6 * containment + 0.4 * jaccard


def evaluate(truth: dict, mode: str, k: int, split: str) -> dict:
    catalog = truth["catalog"]
    catalog_feats = [(entry["id"], features(entry, mode)) for entry in catalog]
    queries = [q for q in truth["queries"] if q.get("split") == split]
    hits = 0
    top1 = 0
    ap_sum = 0.0
    for query in queries:
        q_feats = features(query, mode)
        ranked = sorted(
            ((similarity(q_feats, feat), cid) for cid, feat in catalog_feats),
            key=lambda item: (-item[0], item[1]),
        )
        ranked_ids = [cid for _, cid in ranked[:k]]
        target = query["target"]
        if target in ranked_ids:
            hits += 1
            rank = ranked_ids.index(target) + 1
            ap_sum += 1.0 / rank
            if rank == 1:
                top1 += 1
    n = len(queries)
    return {
        "scorer": mode,
        "split": split,
        "n": n,
        "hit@k": hits / n if n else 0.0,
        "top1": top1 / n if n else 0.0,
        "mAP@k": ap_sum / n if n else 0.0,
    }


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--truth", default=str(DEFAULT_TRUTH))
    ap.add_argument("--k", type=int, default=5)
    args = ap.parse_args()

    truth = json.loads(Path(args.truth).read_text(encoding="utf-8"))
    splits = []
    for q in truth["queries"]:
        split = q.get("split", "all")
        if split not in splits:
            splits.append(split)

    print(
        f"structural_dag_similarity_eval: catalog={len(truth['catalog'])} "
        f"queries={len(truth['queries'])} k={args.k}"
    )
    for split in splits:
        for mode in ("kind_only", "kind_edges", "kind_edges_degree"):
            result = evaluate(truth, mode, args.k, split)
            print(
                "{split} {scorer}: hit@{k}={hit:.4f} top1={top1:.4f} "
                "mAP@{k}={map:.4f} (n={n})".format(
                    split=result["split"],
                    scorer=result["scorer"],
                    k=args.k,
                    hit=result["hit@k"],
                    top1=result["top1"],
                    map=result["mAP@k"],
                    n=result["n"],
                )
            )


if __name__ == "__main__":
    main()
