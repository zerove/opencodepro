#!/usr/bin/env python3
"""Generate structural-similarity DAG probes from the golden SOP fixtures.

ADR-022 P3 asks for structural similarity evidence beyond leaf node-name
retrieval. This generator derives two query families from each of the 50
`evals/golden_sop/cases.json` DAGs:

- `renamed_iso`: the full DAG topology/kinds/edges, with every node name
  replaced by an opaque identifier. This tests structural invariance when node
  names carry no lexical or semantic signal.
- `partial_subgraph`: an induced BFS-prefix subgraph (about 60% of nodes,
  at least 2 and at most n-1; only for DAGs with >= 3 nodes), also with opaque
  node names. This tests retrieval via a shared subgraph.

It emits two deterministic files:

- `evals/structural_dag_similarity_truth.json`: graph payload for
  `evals/structural_dag_similarity_eval.py`.
- `evals/structural_dag_name_embedding_truth.json`: catalog/query text in the
  format consumed by `evals/sop_embed_eval.py` and
  `evals/sop_embed_bank_bench`, where catalog texts are the original node names
  joined by spaces and query texts are the opaque renamed names joined by
  spaces. That is the name-only embedding baseline control.

Boundary: these are curated structural probes over repository golden fixtures,
not real user traffic, not held-out DAGs from production, and not a task-level
success A/B.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CASES = ROOT / "evals" / "golden_sop" / "cases.json"
DEFAULT_STRUCT_OUT = ROOT / "evals" / "structural_dag_similarity_truth.json"
DEFAULT_EMBED_OUT = ROOT / "evals" / "structural_dag_name_embedding_truth.json"


def _opaque_name(case_id: str, node_idx: int) -> str:
    digest = hashlib.blake2b(
        f"structural-probe:{case_id}:{node_idx}".encode(), digest_size=4
    ).hexdigest()
    return f"q_{digest}_{node_idx}"


def _bfs_subset(nodes: list[dict], edges: list[list[int]], frac: float = 0.6):
    n = len(nodes)
    if n < 3:
        return None
    target = max(2, min(n - 1, math.ceil(n * frac)))
    adj: list[list[int]] = [[] for _ in range(n)]
    for u, v in edges:
        adj[u].append(v)
        adj[v].append(u)
    seen = {0}
    order = [0]
    queue = [0]
    while queue and len(order) < target:
        u = queue.pop(0)
        for v in sorted(adj[u]):
            if v not in seen:
                seen.add(v)
                order.append(v)
                queue.append(v)
                if len(order) >= target:
                    break
    order = sorted(order)
    reindex = {old: new for new, old in enumerate(order)}
    sub_nodes = [nodes[old] for old in order]
    sub_edges = [
        [reindex[u], reindex[v]] for u, v in edges if u in reindex and v in reindex
    ]
    return sub_nodes, sub_edges


def _make_query(case: dict, query_id: str, split: str, kind: str, nodes, edges):
    renamed_nodes = []
    for idx, node in enumerate(nodes):
        renamed_nodes.append(
            {
                "name": _opaque_name(case["id"], idx),
                "kind": node.get("kind", {}),
            }
        )
    return {
        "id": query_id,
        "split": split,
        "kind": kind,
        "case_id": case["id"],
        "target": f"base:{case['id']}",
        "nodes": renamed_nodes,
        "edges": edges,
    }


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--cases", default=str(DEFAULT_CASES))
    ap.add_argument("--structural-out", default=str(DEFAULT_STRUCT_OUT))
    ap.add_argument("--embedding-out", default=str(DEFAULT_EMBED_OUT))
    args = ap.parse_args()

    cases = json.loads(Path(args.cases).read_text(encoding="utf-8"))
    structural_catalog = []
    structural_queries = []
    embed_catalog: list[str] = []
    embed_queries = []

    for case in cases:
        sop = case["expected_sop"]
        nodes = sop["nodes"]
        edges = [[int(u), int(v)] for u, v in sop["edges"]]
        base_text = " ".join(node["name"] for node in nodes)
        if base_text in embed_catalog:
            raise SystemExit(f"duplicate base name text for {case['id']}")
        embed_catalog.append(base_text)
        structural_catalog.append(
            {
                "id": f"base:{case['id']}",
                "case_id": case["id"],
                "nodes": nodes,
                "edges": edges,
            }
        )

        iso = _make_query(
            case,
            f"iso-{case['id']}",
            "renamed_iso",
            "isomorphic_renamed",
            nodes,
            edges,
        )
        structural_queries.append(iso)
        embed_queries.append(
            {
                "id": iso["id"],
                "query": " ".join(node["name"] for node in iso["nodes"]),
                "target": base_text,
                "split": iso["split"],
                "kind": iso["kind"],
            }
        )

        partial = _bfs_subset(nodes, edges)
        if partial is not None:
            sub_nodes, sub_edges = partial
            q = _make_query(
                case,
                f"partial-{case['id']}",
                "partial_subgraph",
                "shared_subgraph_renamed",
                sub_nodes,
                sub_edges,
            )
            structural_queries.append(q)
            embed_queries.append(
                {
                    "id": q["id"],
                    "query": " ".join(node["name"] for node in q["nodes"]),
                    "target": base_text,
                    "split": q["split"],
                    "kind": q["kind"],
                }
            )

    structural_payload = {
        "description": (
            "Structural similarity probes derived from golden SOP fixtures: "
            "renamed-node isomorphic DAGs and partial shared-subgraph queries. "
            "Curated repository fixture probe, NOT user traffic or task-level A/B."
        ),
        "generator": "evals/structural_dag_similarity_gen.py",
        "source": "evals/golden_sop/cases.json",
        "catalog": structural_catalog,
        "queries": structural_queries,
    }
    embedding_payload = {
        "description": (
            "Name-only embedding control for structural probes: candidate texts "
            "are original golden SOP node names; query texts are opaque renamed "
            "names. Curated repository fixture probe, NOT user traffic."
        ),
        "generator": "evals/structural_dag_similarity_gen.py",
        "catalog": embed_catalog,
        "queries": embed_queries,
    }

    for path_str, payload in (
        (args.structural_out, structural_payload),
        (args.embedding_out, embedding_payload),
    ):
        path = Path(path_str)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(
            json.dumps(payload, ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )
        print(
            f"wrote {path}: catalog={len(payload['catalog'])} "
            f"queries={len(payload['queries'])}"
        )


if __name__ == "__main__":
    main()
