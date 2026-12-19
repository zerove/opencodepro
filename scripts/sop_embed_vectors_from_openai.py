#!/usr/bin/env python3
"""Generate evals external-vectors JSON from an OpenAI-compatible embeddings endpoint.

Usage:
  ENDPOINT=http://127.0.0.1:11434/v1/embeddings MODEL=nomic-embed-text \
    python3 scripts/sop_embed_vectors_from_openai.py \
      --truth evals/task_skill_retrieval_manual.json \
      --out /tmp/opencode/task_skill_vectors.json

Output format matches sop_embed_eval.py --codec external --vectors:
  {"catalog": {"name": [...]}, "queries": {"id": [...]}}
"""
from __future__ import annotations

import argparse
import json
import os
import urllib.request
from pathlib import Path


def embed(endpoint: str, model: str, text: str, api_key: str | None) -> list[float]:
    body = json.dumps({"model": model, "input": text}).encode()
    headers = {"Content-Type": "application/json"}
    if api_key:
        headers["Authorization"] = f"Bearer {api_key}"
    req = urllib.request.Request(endpoint, data=body, headers=headers)
    with urllib.request.urlopen(req, timeout=60) as r:
        data = json.loads(r.read().decode())
    # OpenAI-compatible: data[0].embedding
    return [float(x) for x in data["data"][0]["embedding"]]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--truth", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--endpoint", default=os.environ.get("ENDPOINT", "http://127.0.0.1:11434/v1/embeddings"))
    ap.add_argument("--model", default=os.environ.get("MODEL", "nomic-embed-text"))
    ap.add_argument("--api-key-env", default="OPENAI_API_KEY")
    args = ap.parse_args()

    truth = json.loads(Path(args.truth).read_text(encoding="utf-8"))
    api_key = os.environ.get(args.api_key_env)
    catalog = sorted(set(truth.get("catalog", [])))
    queries = truth.get("queries", [])

    out = {"catalog": {}, "queries": {}, "meta": {"endpoint": args.endpoint, "model": args.model}}
    for name in catalog:
        out["catalog"][name] = embed(args.endpoint, args.model, name, api_key)
    for q in queries:
        qid = q["id"]
        text = q.get("query") or q.get("pattern_set", [""])[0]
        out["queries"][qid] = embed(args.endpoint, args.model, text, api_key)

    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(out, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"wrote {args.out} catalog={len(out['catalog'])} queries={len(out['queries'])}")


if __name__ == "__main__":
    main()
