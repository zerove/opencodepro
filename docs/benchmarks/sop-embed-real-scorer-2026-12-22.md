# Real Embedding Scorer Probes (ADR-022 P3, local fastembed)

- captured_at_utc: 2026-12-21T21:51:47Z
- base commit: 2889e44c（向量生成脚本与本文证据随本次提交）
- branch: master
- 运行环境：Python 3.11.18, `fastembed==0.10.0`, `onnxruntime==1.32.0`, `numpy==2.4.6`
- 模型（本地 ONNX，无外部 API key）：
  - `BAAI/bge-small-en-v1.5`（384 维；HF repo `Qdrant/bge-small-en-v1.5-onnx-Q` rev `aa8f8b060edb00e03bfdd08813a2949946c8ba55`）
  - `sentence-transformers/all-MiniLM-L6-v2`（384 维；HF repo `Qdrant/all-MiniLM-L6-v2-onnx` rev `d13954661f83248295ba75c1ed411eef3b7b936e`）
- 方法：`scripts/sop_embed_vectors_fastembed.py` 对目录名与查询原文直接生成向量
  （未加 query instruction prefix）；用 `evals/sop_embed_eval.py --codec external` 做 cosine top-5 检索评测。
- 重要边界：这三组都是人工/确定性探针，**不是**真实用户流量、真实 held-out DAG 或任务级成功 A/B。

## Held-out results (k=5)

### 1. Task description → skill (`evals/task_skill_retrieval_manual.json`, split=heldout, n=15)

| codec | hit@5 | mAP@5 |
|---|---:|---:|
| none | 0.2667 | 0.1389 |
| name_hash | 0.2000 | 0.1467 |
| token_overlap (lexical baseline) | 0.7333 | 0.5356 |
| bge-small-en-v1.5 | 0.8667 | 0.7467 |
| all-MiniLM-L6-v2 | 0.9333 | 0.7833 |

### 2. Real repo skill paraphrases (`evals/real_skill_paraphrase_queries.json`, n=26)

| codec | hit@5 | mAP@5 |
|---|---:|---:|
| none | 0.1923 | 0.0878 |
| name_hash | 0.2308 | 0.1006 |
| token_overlap (lexical baseline) | 0.7692 | 0.7179 |
| bge-small-en-v1.5 | 0.9231 | 0.7821 |
| all-MiniLM-L6-v2 | 0.8846 | 0.8346 |

### 3. Held-out lexical paraphrases (`evals/ground_truth_synonym_heldout.json`, n=36)

| codec | hit@5 | mAP@5 |
|---|---:|---:|
| none | 0.0000 | 0.0000 |
| name_hash | 0.0833 | 0.0648 |
| token_overlap (lexical baseline) | 1.0000 | 0.9444 |
| bge-small-en-v1.5 | 1.0000 | 1.0000 |
| all-MiniLM-L6-v2 | 1.0000 | 1.0000 |

## Interpretation

- 两个真实预训练 embedding 模型在 task-description → skill held-out 上均超过
  词法基线 `token_overlap`（hit@5：0.8667 / 0.9333 vs 0.7333；mAP@5：0.7467 / 0.7833 vs 0.5356）。
- 在真实技能名改写集上同样有明显 lift（hit@5：0.9231 / 0.8846 vs 0.7692；
  mAP@5：0.7821 / 0.8346 vs 0.7179）。
- 在确定性词法扰动集上，`token_overlap` 已接近上限（hit@5=1.0, mAP@5=0.9444），
  两个 embedding 模型保持 hit@5=1.0 并把 mAP@5 提升到 1.0；没有退化。
- `name_hash` 在三组上均接近随机，仍不适合作为语义检索编码器。
- 结论边界：真实 embedding scorer 的缺口在**这三组人工探针**上已补齐，但 P3
  仍不满足生产接入决策条件——缺少真实任务流量/held-out DAG/结构相似度评测，
  以及接入后的任务级成功 A/B（检索是否改善 plan/selection outcome）。
  因此生产默认路径仍不接入节点 embedding。

## Reproduction

```bash
# 隔离环境（不修改仓库依赖）
python3.11 -m venv /tmp/opencode/embed-venv
/tmp/opencode/embed-venv/bin/pip install fastembed

# 生成向量（示例：task-skill + bge-small）
/tmp/opencode/embed-venv/bin/python scripts/sop_embed_vectors_fastembed.py \
  --truth evals/task_skill_retrieval_manual.json \
  --model BAAI/bge-small-en-v1.5 \
  --cache-dir /tmp/opencode/hf-cache \
  --out /tmp/opencode/task_skill_vectors_bge_small.json

# 评测
python3 evals/sop_embed_eval.py \
  --truth evals/task_skill_retrieval_manual.json \
  --codec external \
  --vectors /tmp/opencode/task_skill_vectors_bge_small.json \
  --k 5 --split heldout

# 基线对照
python3 evals/sop_embed_eval.py \
  --truth evals/task_skill_retrieval_manual.json \
  --codec token_overlap --k 5 --split heldout
```

（`real_skill_paraphrase_queries.json` 与 `ground_truth_synonym_heldout.json` 去掉 `--split heldout` 即可。）

## Related prior probes

- `docs/benchmarks/sop-embed-task-skill-retrieval-2026-12-19.md`
- `docs/benchmarks/sop-embed-real-skill-paraphrase-2026-12-19.md`
- `docs/benchmarks/sop-embed-heldout-paraphrase-2026-12-19.md`
