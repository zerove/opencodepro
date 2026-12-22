#!/usr/bin/env python3
"""Generate structural-similarity DAG probes from golden SOP fixtures.

ADR-022 P3 asks for structural similarity evidence beyond leaf node-name
retrieval. This generator derives probes from the 50
`evals/golden_sop/cases.json` DAGs plus a synthetic DAG set with repeated node
types (in the spirit of `evals/ground_truth_42.json`, but with unambiguous
index-based nodes):

Golden splits:
- `renamed_iso`: full DAG topology/kinds/edges, with every node name replaced
  by an opaque identifier. This tests structural invariance when node names
  carry no lexical or semantic signal.
- `partial_subgraph`: an induced BFS-prefix subgraph (about 60% of nodes, at
  least 2 and at most n-1; only for DAGs with >= 3 nodes), also with opaque
  node names. This tests retrieval via a shared subgraph.

Near-neighbor distractor catalog (golden):
- `mut_tool`: one node kind field changed (tool_id / retry count / test
  command / branch label).
- `mut_edge`: the last edge removed (shares nodes/kinds, different topology).
- `supergraph`: the full target plus one extra leaf node/edge (shares the
  whole target subgraph, but is a larger graph).

Synthetic splits (`evals/ground_truth_42.json`-style repeated node types):
- `synthetic_renamed_iso` / `synthetic_partial_subgraph` over deterministic
  14-37-node DAGs with five repeated node types, plus `mut_type`, `mut_edge`,
  and `supergraph` distractors.

It emits two deterministic files:

- `evals/structural_dag_similarity_truth.json`: graph payload for
  `evals/structural_dag_similarity_eval.py`.
- `evals/structural_dag_name_embedding_truth.json`: catalog/query text in the
  format consumed by `evals/sop_embed_eval.py` and
  `evals/sop_embed_bank_bench`, where catalog texts are the original node names
  joined by spaces and query texts are the opaque renamed names joined by
  spaces. That is the name-only embedding baseline control.

Boundary: these are curated structural probes over repository golden fixtures
and deterministic synthetic DAGs, not real user traffic, not held-out DAGs from
production, and not a task-level success A/B.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import json
import math
import random
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CASES = ROOT / "evals" / "golden_sop" / "cases.json"
DEFAULT_STRUCT_OUT = ROOT / "evals" / "structural_dag_similarity_truth.json"
DEFAULT_EMBED_OUT = ROOT / "evals" / "structural_dag_name_embedding_truth.json"

SYNTHETIC_NODE_TYPES = ["resource", "checkpoint", "action", "scanner", "evaluator"]


def _opaque_name(case_id: str, node_idx: int) -> str:
    digest = hashlib.blake2b(
        f"structural-probe:{case_id}:{node_idx}".encode(), digest_size=6
    ).hexdigest()
    return f"opaque{digest}"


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


def _make_query(case_id: str, query_id: str, split: str, kind: str, nodes, edges):
    renamed_nodes = []
    for idx, node in enumerate(nodes):
        renamed_nodes.append(
            {
                "name": _opaque_name(case_id, idx),
                "kind": copy.deepcopy(node.get("kind", {})),
            }
        )
    return {
        "id": query_id,
        "split": split,
        "kind": kind,
        "case_id": case_id,
        "target": f"base:{case_id}",
        "nodes": renamed_nodes,
        "edges": edges,
    }


def _mutate_tool(nodes: list[dict]) -> list[dict]:
    mutated = copy.deepcopy(nodes)
    for node in mutated:
        kind = node.setdefault("kind", {})
        kind_type = kind.get("type")
        if kind_type == "Wasm":
            kind["tool_id"] = f"{kind.get('tool_id')}_mut"
            return mutated
        if kind_type == "Retry":
            kind["max_retries"] = int(kind.get("max_retries") or 0) + 1
            return mutated
        if kind_type == "Test":
            kind["command"] = f"{kind.get('command')}_mut"
            return mutated
        if kind_type == "Branch":
            branches = dict(kind.get("branches") or {})
            branches["mut"] = 99
            kind["branches"] = branches
            return mutated
    mutated[0]["kind"] = {"type": "Wasm", "tool_id": "fallback/mut"}
    return mutated


def _mutate_edge(edges: list[list[int]]) -> list[list[int]]:
    copied = [list(edge) for edge in edges]
    if copied:
        return copied[:-1]
    return copied


def _supergraph(
    nodes: list[dict], edges: list[list[int]]
) -> tuple[list[dict], list[list[int]]]:
    new_nodes = copy.deepcopy(nodes)
    last = len(new_nodes)
    new_nodes.append(
        {
            "name": f"distractor_extra_{last}",
            "kind": {
                "type": "Wasm",
                "tool_id": "distractor/extra",
                "fuel_limit": 100000,
            },
        }
    )
    new_edges = [list(edge) for edge in edges]
    new_edges.append([last - 1, last])
    return new_nodes, new_edges


def _mutate_node_type(nodes: list[dict]) -> list[dict]:
    mutated = copy.deepcopy(nodes)
    if mutated:
        current = mutated[0].get("kind", {}).get("type", "action")
        mutated[0]["kind"] = {
            "type": "checkpoint" if current != "checkpoint" else "action"
        }
    return mutated


def _synthetic_supergraph(
    nodes: list[dict], edges: list[list[int]]
) -> tuple[list[dict], list[list[int]]]:
    new_nodes = copy.deepcopy(nodes)
    last = len(new_nodes)
    new_nodes.append(
        {"name": f"syn_distractor_extra_{last}", "kind": {"type": "action"}}
    )
    new_edges = [list(edge) for edge in edges]
    new_edges.append([last - 1, last])
    return new_nodes, new_edges


def _synthetic_dags() -> list[dict]:
    """Deterministic DAGs with repeated node types (no node-id collisions)."""
    rng = random.Random(20261222)
    dags = []
    for dag_idx in range(10):
        n = 14 + (dag_idx * 7) % 24
        nodes = []
        types = []
        for node_idx in range(n):
            node_type = rng.choice(SYNTHETIC_NODE_TYPES)
            if node_idx < 2 and rng.random() < 0.7:
                node_type = "resource"
            types.append(node_type)
            nodes.append(
                {
                    "name": f"syn_{dag_idx:02d}_{node_idx:02d}_{node_type}",
                    "kind": {"type": node_type},
                }
            )
        edge_set = {(i - 1, i) for i in range(1, n)}
        for i in range(n - 1):
            if rng.random() < 0.3:
                max_step = min(4, n - 1 - i)
                if max_step >= 2:
                    jump = rng.randint(2, max_step)
                    edge_set.add((i, i + jump))
        edges = [list(edge) for edge in sorted(edge_set)]
        dags.append(
            {
                "id": f"syn:{dag_idx:02d}",
                "case_id": f"syn-{dag_idx:02d}",
                "nodes": nodes,
                "edges": edges,
            }
        )
    return dags


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--cases", default=str(DEFAULT_CASES))
    ap.add_argument("--structural-out", default=str(DEFAULT_STRUCT_OUT))
    ap.add_argument("--embedding-out", default=str(DEFAULT_EMBED_OUT))
    args = ap.parse_args()

    cases = json.loads(Path(args.cases).read_text(encoding="utf-8"))
    structural_catalog = []
    golden_distractors = []
    structural_queries = []
    embed_catalog: list[str] = []
    embed_queries = []

    for case in cases:
        sop = case["expected_sop"]
        nodes = copy.deepcopy(sop["nodes"])
        edges = [[int(u), int(v)] for u, v in sop["edges"]]
        base_text = " ".join(node["name"] for node in nodes)
        if base_text in embed_catalog:
            raise SystemExit(f"duplicate base name text for {case['id']}")
        embed_catalog.append(base_text)
        base_entry = {
            "id": f"base:{case['id']}",
            "case_id": case["id"],
            "nodes": nodes,
            "edges": edges,
        }
        structural_catalog.append(base_entry)

        # Near-neighbor distractors sharing most of the target structure.
        mut_nodes = _mutate_tool(nodes)
        mut_edges = _mutate_edge(edges)
        super_nodes, super_edges = _supergraph(nodes, edges)
        golden_distractors.extend(
            [
                {
                    "id": f"mut_tool:{case['id']}",
                    "case_id": case["id"],
                    "kind": "mut_tool",
                    "nodes": mut_nodes,
                    "edges": copy.deepcopy(edges),
                },
                {
                    "id": f"mut_edge:{case['id']}",
                    "case_id": case["id"],
                    "kind": "mut_edge",
                    "nodes": copy.deepcopy(nodes),
                    "edges": mut_edges,
                },
                {
                    "id": f"supergraph:{case['id']}",
                    "case_id": case["id"],
                    "kind": "supergraph",
                    "nodes": super_nodes,
                    "edges": super_edges,
                },
            ]
        )

        iso = _make_query(
            case["id"],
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
                case["id"],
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

    # Synthetic repeated-node-type DAGs and their near-neighbor distractors.
    synthetic_catalog = []
    synthetic_queries = []
    for base in _synthetic_dags():
        case_id = base["case_id"]
        nodes = base["nodes"]
        edges = base["edges"]
        synth_base_text = " ".join(node["name"] for node in nodes)
        if synth_base_text in embed_catalog:
            raise SystemExit(f"duplicate synthetic base name text for {case_id}")
        embed_catalog.append(synth_base_text)
        synthetic_catalog.append(
            {
                "id": base["id"],
                "case_id": case_id,
                "kind": "base",
                "nodes": nodes,
                "edges": edges,
            }
        )
        mut_type_nodes = _mutate_node_type(nodes)
        super_nodes, super_edges = _synthetic_supergraph(nodes, edges)
        synthetic_catalog.extend(
            [
                {
                    "id": f"mut_type:{case_id}",
                    "case_id": case_id,
                    "kind": "mut_type",
                    "nodes": mut_type_nodes,
                    "edges": copy.deepcopy(edges),
                },
                {
                    "id": f"mut_edge:{case_id}",
                    "case_id": case_id,
                    "kind": "mut_edge",
                    "nodes": copy.deepcopy(nodes),
                    "edges": _mutate_edge(edges),
                },
                {
                    "id": f"supergraph:{case_id}",
                    "case_id": case_id,
                    "kind": "supergraph",
                    "nodes": super_nodes,
                    "edges": super_edges,
                },
            ]
        )

        iso = {
            "id": f"syn-iso-{case_id}",
            "split": "synthetic_renamed_iso",
            "kind": "isomorphic_renamed",
            "case_id": case_id,
            "target": base["id"],
            "nodes": [
                {
                    "name": _opaque_name(f"syn:{case_id}", idx),
                    "kind": copy.deepcopy(node["kind"]),
                }
                for idx, node in enumerate(nodes)
            ],
            "edges": copy.deepcopy(edges),
        }
        synthetic_queries.append(iso)
        embed_queries.append(
            {
                "id": iso["id"],
                "query": " ".join(node["name"] for node in iso["nodes"]),
                "target": synth_base_text,
                "split": iso["split"],
                "kind": iso["kind"],
            }
        )
        partial = _bfs_subset(nodes, edges)
        if partial is not None:
            sub_nodes, sub_edges = partial
            q = {
                "id": f"syn-partial-{case_id}",
                "split": "synthetic_partial_subgraph",
                "kind": "shared_subgraph_renamed",
                "case_id": case_id,
                "target": base["id"],
                "nodes": [
                    {
                        "name": _opaque_name(f"syn:{case_id}:partial", idx),
                        "kind": copy.deepcopy(node["kind"]),
                    }
                    for idx, node in enumerate(sub_nodes)
                ],
                "edges": sub_edges,
            }
            synthetic_queries.append(q)
            embed_queries.append(
                {
                    "id": q["id"],
                    "query": " ".join(node["name"] for node in q["nodes"]),
                    "target": synth_base_text,
                    "split": q["split"],
                    "kind": q["kind"],
                }
            )

    structural_payload = {
        "description": (
            "Structural similarity probes derived from golden SOP fixtures: "
            "renamed-node isomorphic DAGs, partial shared-subgraph queries, "
            "near-neighbor distractors (mut_tool/mut_edge/supergraph), and "
            "deterministic repeated-node-type synthetic DAGs. Curated fixture "
            "probe, NOT user traffic or task-level A/B."
        ),
        "generator": "evals/structural_dag_similarity_gen.py",
        "source": "evals/golden_sop/cases.json",
        "catalog": structural_catalog,
        "distractor_catalog": golden_distractors,
        "queries": structural_queries,
        "synthetic": {
            "catalog": synthetic_catalog,
            "queries": synthetic_queries,
        },
    }
    embedding_payload = {
        "description": (
            "Name-only embedding control for structural probes: candidate texts "
            "are original golden/synthetic SOP node names; query texts are "
            "opaque renamed names. Curated fixture probe, NOT user traffic."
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
        if "synthetic" in payload:
            print(
                f"wrote {path}: golden_catalog={len(payload['catalog'])} "
                f"golden_distractors={len(payload['distractor_catalog'])} "
                f"golden_queries={len(payload['queries'])} "
                f"synthetic_catalog={len(payload['synthetic']['catalog'])} "
                f"synthetic_queries={len(payload['synthetic']['queries'])}"
            )
        else:
            print(
                f"wrote {path}: catalog={len(payload['catalog'])} "
                f"queries={len(payload['queries'])}"
            )


if __name__ == "__main__":
    main()
