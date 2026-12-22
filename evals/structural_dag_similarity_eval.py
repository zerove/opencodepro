#!/usr/bin/env python3
"""Evaluate structural-similarity scorers on structural DAG probes (ADR-022 P3).

Reads the payload from `evals/structural_dag_similarity_gen.py` and scores
candidate DAGs with offline structural feature bags (no model, no network):

- `kind_only`: node kind/tool tokens only (no topology).
- `kind_edges`: node kind/tool tokens + directed edge kind pairs.
- `kind_edges_degree`: adds per-node kind in/out-degree tokens.
- `anon_kind_only`, `anon_kind_edges`, `anon_kind_edges_degree`: same feature
  families after anonymizing tool ids / commands / branch labels to node type
  only, measuring pure type + topology + degree signal.

Similarity mirrors the production lexical fallback fusion shape:
`0.6 * containment(query -> candidate) + 0.4 * Jaccard`.

Reports hit@k, top1, mAP@k, pair-level AUC (target vs all negatives), and mean
top-1 margin per query split, over:
- golden base catalog (50 golden DAGs);
- golden hard catalog (base + near-neighbor distractors);
- synthetic repeated-node-type catalog (base + distractors).

This is an offline scorer comparison on repository golden fixtures and
deterministic synthetic DAGs, not production wiring and not task success.
"""

from __future__ import annotations

import argparse
import collections
import json
from pathlib import Path

DEFAULT_TRUTH = Path(__file__).resolve().parent / "structural_dag_similarity_truth.json"
MODES = (
    "kind_only",
    "kind_edges",
    "kind_edges_degree",
    "anon_kind_only",
    "anon_kind_edges",
    "anon_kind_edges_degree",
)


def kind_token(kind, anon: bool = False) -> str:
    if not isinstance(kind, dict):
        return "none"
    kind_type = kind.get("type")
    if anon:
        return str(kind_type).lower() if kind_type else "none"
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
    anon = mode.startswith("anon_")
    base_mode = mode[len("anon_") :] if anon else mode
    kinds = [kind_token(node.get("kind"), anon=anon) for node in graph["nodes"]]
    edges = [tuple(edge) for edge in graph["edges"]]
    counts: collections.Counter = collections.Counter()

    for k in kinds:
        counts[f"n:{k}"] += 1
    if base_mode == "kind_only":
        return counts

    indeg: collections.Counter = collections.Counter()
    outdeg: collections.Counter = collections.Counter()
    for u, v in edges:
        counts[f"e:{kinds[u]}->{kinds[v]}"] += 1
        outdeg[kinds[u]] += 1
        indeg[kinds[v]] += 1
    if base_mode == "kind_edges":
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


def evaluate(catalog: list[dict], queries: list[dict], mode: str, k: int) -> dict:
    catalog_feats = [(entry["id"], features(entry, mode)) for entry in catalog]
    hits = 0
    top1 = 0
    ap_sum = 0.0
    auc_sum = 0.0
    margin_sum = 0.0
    for query in queries:
        q_feats = features(query, mode)
        ranked = sorted(
            ((similarity(q_feats, feat), cid) for cid, feat in catalog_feats),
            key=lambda item: (-item[0], item[1]),
        )
        target = query["target"]
        ranked_ids = [cid for _, cid in ranked[:k]]
        target_score = next(score for score, cid in ranked if cid == target)
        negative_scores = [score for score, cid in ranked if cid != target]
        best_negative = max(negative_scores, default=0.0)
        margin_sum += target_score - best_negative
        auc_terms = [
            (1.0 if target_score > score else 0.5 if target_score == score else 0.0)
            for score in negative_scores
        ]
        auc_sum += sum(auc_terms) / len(auc_terms) if auc_terms else 1.0
        if target in ranked_ids:
            hits += 1
            rank = ranked_ids.index(target) + 1
            ap_sum += 1.0 / rank
            if rank == 1:
                top1 += 1
    n = len(queries)
    return {
        "scorer": mode,
        "n": n,
        "hit@k": hits / n if n else 0.0,
        "top1": top1 / n if n else 0.0,
        "mAP@k": ap_sum / n if n else 0.0,
        "auc": auc_sum / n if n else 0.0,
        "margin": margin_sum / n if n else 0.0,
    }


def _print_dataset(
    label: str, catalog: list[dict], queries: list[dict], k: int
) -> None:
    splits = []
    for q in queries:
        split = q.get("split", "all")
        if split not in splits:
            splits.append(split)
    print(f"dataset={label} catalog={len(catalog)} queries={len(queries)} k={k}")
    for split in splits:
        split_queries = [q for q in queries if q.get("split", "all") == split]
        for mode in MODES:
            result = evaluate(catalog, split_queries, mode, k)
            print(
                "{dataset} {split} {scorer}: hit@{k}={hit:.4f} top1={top1:.4f} "
                "mAP@{k}={map:.4f} auc={auc:.4f} margin={margin:.4f} (n={n})".format(
                    dataset=label,
                    split=split,
                    scorer=result["scorer"],
                    k=k,
                    hit=result["hit@k"],
                    top1=result["top1"],
                    map=result["mAP@k"],
                    auc=result["auc"],
                    margin=result["margin"],
                    n=result["n"],
                )
            )


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--truth", default=str(DEFAULT_TRUTH))
    ap.add_argument("--k", type=int, default=5)
    ap.add_argument(
        "--dataset",
        choices=("all", "golden-base", "golden-hard", "synthetic"),
        default="all",
    )
    args = ap.parse_args()

    truth = json.loads(Path(args.truth).read_text(encoding="utf-8"))
    if args.dataset in ("all", "golden-base"):
        _print_dataset("golden-base", truth["catalog"], truth["queries"], args.k)
    if args.dataset in ("all", "golden-hard"):
        _print_dataset(
            "golden-hard",
            truth["catalog"] + truth.get("distractor_catalog", []),
            truth["queries"],
            args.k,
        )
    if args.dataset in ("all", "synthetic"):
        synthetic = truth.get("synthetic", {})
        _print_dataset(
            "synthetic",
            synthetic.get("catalog", []),
            synthetic.get("queries", []),
            args.k,
        )


if __name__ == "__main__":
    main()
