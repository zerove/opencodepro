#!/usr/bin/env python3
"""Generate evals external-vectors JSON using a local fastembed ONNX model.

This is an optional local-embedding helper for ADR-022 P3 evaluations. It does
not add a repository dependency; install `fastembed` in an isolated venv first:

  python3 -m venv /tmp/opencode/embed-venv
  /tmp/opencode/embed-venv/bin/pip install fastembed
  /tmp/opencode/embed-venv/bin/python scripts/sop_embed_vectors_fastembed.py \
    --truth evals/task_skill_retrieval_manual.json \
    --model BAAI/bge-small-en-v1.5 \
    --cache-dir /tmp/opencode/hf-cache \
    --out /tmp/opencode/task_skill_vectors_bge_small.json

Output format matches sop_embed_eval.py --codec external --vectors:
  {"catalog": {"name": [...]}, "queries": {"id": [...]}, "meta": {...}}
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from fastembed import TextEmbedding


def query_text(query: dict) -> str:
    return query.get("query") or (query.get("pattern_set") or [""])[0]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--truth", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--model", default="BAAI/bge-small-en-v1.5")
    ap.add_argument("--cache-dir", default="/tmp/opencode/hf-cache")
    args = ap.parse_args()

    truth = json.loads(Path(args.truth).read_text(encoding="utf-8"))
    names: list[str] = []
    for dag in truth.get("dags", []):
        names.extend(dag.get("node_names", []))
    catalog = truth.get("catalog")
    if isinstance(catalog, list):
        names.extend(catalog)
    names = sorted(set(names))
    queries = truth.get("queries", [])

    model = TextEmbedding(model_name=args.model, cache_dir=args.cache_dir)
    texts = names + [query_text(q) for q in queries]
    vectors = [v.tolist() for v in model.embed(texts)]
    out = {
        "catalog": {name: vectors[i] for i, name in enumerate(names)},
        "queries": {q["id"]: vectors[len(names) + i] for i, q in enumerate(queries)},
        "meta": {
            "model": args.model,
            "backend": "fastembed",
            "dtype": "float32",
            "dataset": args.truth,
            "catalog_count": len(names),
            "query_count": len(queries),
        },
    }

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(out, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"wrote {out_path} catalog={len(names)} queries={len(queries)}")


if __name__ == "__main__":
    main()
