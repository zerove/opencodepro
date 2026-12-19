# SOP/Skill Name Paraphrase Probe (ADR-022 P3, curated)

- captured_at_utc: 2026-12-19
- commit: 446fc032 (base)
- dataset: `evals/real_skill_paraphrase_queries.json` (26 curated paraphrase queries over 26 real repo skill names; manual, not user-traffic)
- command: `python3 evals/sop_embed_eval.py --truth evals/real_skill_paraphrase_queries.json --codec name_hash --k 5`
- command: `python3 evals/sop_embed_eval.py --truth evals/real_skill_paraphrase_queries.json --codec none --k 5`

## Results

| dataset | codec | hit@5 | mAP@5 | n |
|---|---|---:|---:|---:|
| real skill name paraphrases (curated) | name_hash | 0.2308 | 0.1006 | 26 |
| real skill name paraphrases (curated) | none | 0.1923 | 0.0878 | 26 |

## Interpretation

- `name_hash` 与 `none` 接近（仅略高），说明名称哈希对真实技能名的自然改写查询几乎无语义检索能力。
- 该探针测的是“名称检索鲁棒性”，不是任务级语义理解；但它强化了 P3 结论：在缺少真实 embedding/语义索引前，不应接入节点 embedding 作为语义泛化能力。
