# Task-Description → Skill Retrieval Probe (ADR-022 P3 harness)

- captured_at_utc: 2026-12-19
- commit: (this working tree; see git log)
- dataset: `evals/task_skill_retrieval_manual.json` (30 manually curated task descriptions → real repo skill names; 15 train / 15 heldout; NOT user traffic)
- purpose: pluggable retrieval A/B harness for P3 decision gate ("node embedding 是否接入"). This is **not** semantic ground truth.

## Held-out results (k=5)

| codec | hit@5 | mAP@5 | n |
|---|---:|---:|---:|
| none | 0.2667 | 0.1389 | 15 |
| name_hash | 0.2000 | 0.1467 | 15 |
| token_overlap (lexical baseline) | 0.7333 | 0.5356 | 15 |

Commands:

```bash
python3 evals/sop_embed_eval.py --truth evals/task_skill_retrieval_manual.json --codec none --k 5 --split heldout
python3 evals/sop_embed_eval.py --truth evals/task_skill_retrieval_manual.json --codec name_hash --k 5 --split heldout
python3 evals/sop_embed_eval.py --truth evals/task_skill_retrieval_manual.json --codec token_overlap --k 5 --split heldout
```

External embedding scorer (real vectors, A/B) format:

```bash
python3 evals/sop_embed_eval.py --truth evals/task_skill_retrieval_manual.json --codec external --vectors /path/to/vectors.json --k 5 --split heldout
# vectors.json: {"catalog": {"skill-name": [..]}, "queries": {"rt-01": [..]}}
```

## Interpretation (decision boundary)

- `name_hash` is no better than `none` on task descriptions (worse hit@5), confirming it is unsuitable for semantic/intent retrieval.
- `token_overlap` is a cheap lexical baseline and performs much better on this curated set because many queries share words with skill names; it is **not** a semantic embedding.
- Missing for P3 go/no-go: real user/task traffic queries, held-out DAG/skill targets from real execution, task-level success A/B (did retrieval improve plan/selection outcome), and a real embedding scorer compared against lexical baselines on the same held-out set.
- Decision remains: **do not wire node embedding into default path** until real embedding scorer shows clear held-out lift over lexical baseline on real task queries.
