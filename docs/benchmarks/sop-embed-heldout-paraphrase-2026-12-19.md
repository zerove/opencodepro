# SOP Embed Held-out Paraphrase Probe (ADR-022 P3)

- captured_at_utc: 2026-12-19
- commit: 0db2a967 (base; eval files added in working tree at capture time)
- command: `python3 evals/sop_embed_eval.py --truth evals/ground_truth_42.json --codec name_hash --k 5`
- command: `python3 evals/sop_embed_eval.py --truth evals/ground_truth_synonym_heldout.json --codec name_hash --k 5`
- command: `python3 evals/sop_embed_eval.py --truth evals/ground_truth_synonym_heldout.json --codec none --k 5`

## Dataset

- `evals/ground_truth_synonym_heldout.json`: 36 held-out lexical paraphrase/rewritten queries (deterministic token substitution + reorder + separator normalization), targets drawn from meaningful catalog names.
- 说明：这是词法扰动鲁棒性探针，不是真实用户语义查询/embedding 语义泛化真值集。

## Results

| dataset | codec | hit@5 | mAP@5 | n |
|---|---|---:|---:|---:|
| ground_truth_42 (identical self-match) | name_hash | 1.0000 | 1.0000 | 90 |
| held-out paraphrase (non-identical) | name_hash | 0.0833 | 0.0648 | 36 |
| held-out paraphrase (non-identical) | none | 0.0000 | 0.0000 | 36 |

## Conclusion

- `name_hash` 在同名精确匹配上保持满分，但对改写/同义扰动查询显著退化（仍略高于 none，但远不足以支持语义泛化结论）。
- 该证据支持 ADR-022 当前口径：词法融合已落地，节点 embedding 不接入；后续仍需真实同义查询/held-out DAG/任务级 A/B。
