#!/usr/bin/env python3
"""Generate a held-out synthetic DAG node-retrieval probe (ADR-022 P3).

Creates 8 fresh, never-used-before SOP DAGs over 8 domains and 64 node
retrieval queries whose wording uses domain/action synonyms rather than the
node-name tokens. This is a curated synthetic probe, not user traffic; it is
intended to test semantic node retrieval on unseen DAGs (held-out DAGs).

Output conforms to `evals/sop_embed_eval.py --truth` and
`evals/sop_embed_bank_bench --truth` (catalog + queries with query/target).
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUT = ROOT / "evals" / "heldout_dag_retrieval_truth.json"

DOMAIN_SYNONYMS = {
    "payment": "transaction",
    "refund": "reimbursement",
    "shipment": "delivery",
    "subscription": "membership",
    "invoice": "bill",
    "ticket": "issue",
    "backup": "snapshot",
    "report": "summary",
}

# (node-name template, query template); `{d}` is the domain token, `{s}` its
# synonym, so queries avoid most lexical overlap with the node names.
ACTION_TEMPLATES = [
    ("validate_{d}_request", "check the {s} submission"),
    ("authorize_{d}", "approve the {s}"),
    ("capture_{d}", "collect the {s}"),
    ("send_{d}_receipt", "deliver the {s} confirmation"),
    ("record_{d}_ledger_entry", "store the {s} accounting entry"),
    ("notify_{d}_owner", "alert the {s} owner"),
    ("retry_failed_{d}", "attempt the {s} again after failure"),
    ("archive_{d}_record", "file the {s} record"),
]

# One fixed DAG topology (acyclic, with a fork/join) reused across domains.
EDGES = [
    (0, 1),
    (1, 2),
    (1, 4),
    (2, 3),
    (2, 4),
    (3, 5),
    (4, 5),
    (5, 6),
    (6, 7),
]


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", default=str(DEFAULT_OUT))
    args = ap.parse_args()

    dags = []
    queries = []
    for dag_idx, (domain, synonym) in enumerate(DOMAIN_SYNONYMS.items()):
        node_names = [tpl.format(d=domain) for tpl, _ in ACTION_TEMPLATES]
        dag_id = f"heldout-dag-{dag_idx:02d}"
        dags.append(
            {
                "id": dag_id,
                "domain": domain,
                "node_names": node_names,
                "edges": [{"u": u, "v": v} for u, v in EDGES],
            }
        )
        for node_idx, (node_name, (_, query_tpl)) in enumerate(
            zip(node_names, ACTION_TEMPLATES)
        ):
            queries.append(
                {
                    "id": f"hd-{dag_idx:02d}-{node_idx:02d}",
                    "query": query_tpl.format(s=synonym),
                    "target": node_name,
                    "quality": "a",
                    "split": "heldout_dag",
                    "kind": "synthetic_domain_synonym",
                    "dag_id": dag_id,
                }
            )

    catalog = sorted({name for dag in dags for name in dag["node_names"]})
    if len(catalog) != len(queries):
        raise SystemExit(
            f"expected unique node names for all queries, got {len(catalog)} vs {len(queries)}"
        )
    payload = {
        "description": (
            "Held-out synthetic SOP DAG node-retrieval probe: 8 fresh domain DAGs "
            "(64 nodes) and 64 synonym-worded queries. Curated/synthetic, NOT user traffic."
        ),
        "generator": "evals/heldout_dag_retrieval_gen.py",
        "catalog": catalog,
        "dags": dags,
        "queries": queries,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(
        json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )
    print(
        f"wrote {out_path} dags={len(dags)} catalog={len(catalog)} queries={len(queries)}"
    )


if __name__ == "__main__":
    main()
