# Real Embedding Scorer Probes (ADR-022 P3, local fastembed)

- captured_at_utc: 2026-12-21T21:51:47Z（初始探针）；2026-12-21T23:05:11Z（golden SOP 与生产路径补测）
- base commit: 2889e44c（初始向量脚本/探针）、c5fc9aae（golden SOP 探针）
- branch: master
- 运行环境：Python 3.11.18, `fastembed==0.10.0`, `onnxruntime==1.32.0`, `numpy==2.4.6`
- 模型（本地 ONNX，无外部 API key）：
  - `BAAI/bge-small-en-v1.5`（384 维；HF repo `Qdrant/bge-small-en-v1.5-onnx-Q` rev `aa8f8b060edb00e03bfdd08813a2949946c8ba55`）
  - `sentence-transformers/all-MiniLM-L6-v2`（384 维；HF repo `Qdrant/all-MiniLM-L6-v2-onnx` rev `d13954661f83248295ba75c1ed411eef3b7b936e`）
- 方法：`scripts/sop_embed_vectors_fastembed.py` 对目录名与查询原文直接生成向量
  （未加 query instruction prefix）；用 `evals/sop_embed_eval.py --codec external` 做 cosine top-5 检索评测。
- 重要边界：以下探针都是人工/确定性或仓库 golden 夹具，**不是**真实用户流量、真实 held-out DAG 或任务级成功 A/B；第 5 节虽走真实 `VectorExperienceBank` 检索路径，但衡量的仍是候选选择质量，不是端到端任务成功率。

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

### 4. Golden SOP goal → expected_sop retrieval (`evals/golden_sop_goal_retrieval_truth.json`, n=50)

- 来源：由 `evals/golden_sop/cases.json` 的 50 个用例生成
  （`evals/golden_sop_retrieval_gen.py`）；候选文本只由 `expected_sop`
  的节点名/kind/tool_id/边构造，不含 case id/category/notes，避免泄漏答案。
- 查询为 `goal` 原文，目录为 50 个 SOP 候选文本；`split` 取 difficulty。

| codec | hit@5 | mAP@5 |
|---|---:|---:|
| none | 0.1000 | 0.0457 |
| name_hash | 0.0800 | 0.0500 |
| token_overlap (lexical baseline) | 0.8800 | 0.7523 |
| bge-small-en-v1.5 | 0.9400 | 0.8707 |
| all-MiniLM-L6-v2 | 0.9600 | 0.8817 |

按 difficulty 拆分（n=7 / 24 / 19）：

| split | codec | hit@5 | mAP@5 |
|---|---|---:|---:|
| easy | token_overlap | 0.7143 | 0.6429 |
| easy | bge-small-en-v1.5 | 0.8571 | 0.6476 |
| easy | all-MiniLM-L6-v2 | 0.8571 | 0.6190 |
| medium | token_overlap | 0.8750 | 0.7743 |
| medium | bge-small-en-v1.5 | 0.9167 | 0.8542 |
| medium | all-MiniLM-L6-v2 | 0.9583 | 0.9167 |
| hard | token_overlap | 0.9474 | 0.7649 |
| hard | bge-small-en-v1.5 | 1.0000 | 0.9737 |
| hard | all-MiniLM-L6-v2 | 1.0000 | 0.9342 |

### 5. Production `VectorExperienceBank` retrieval path A/B (selection proxy)

- 新增 `evals/sop_embed_bank_bench.rs`（bin `sop_embed_bank_bench`）：把候选集
  通过 `ExperienceBank::record` 写入内存 `VectorExperienceBank`，再用
  `query_similar` 查询，对比两条真实生产路径：
  - `vector`：预计算真实向量经测试用 `EmbeddingClient` 注入，走
    `VectorMemoryStore::search_similar` + bank 过滤/排序/截断；
  - `lexical_fallback`：记录完成后强制 embedding 调用失败，触发生产
    `VectorExperienceBank::lexical_fallback`（`0.6×coverage + 0.4×Jaccard`）。
- 这验证了真实向量与生产经验库检索路径的端到端接通，但指标仍是
  top-k 候选选择质量，不是任务执行成功率的 A/B。

| dataset | path | hit@5 | mAP@5 |
|---|---|---:|---:|
| task→skill held-out (n=15) | vector / bge-small-en-v1.5 | 0.8667 | 0.7467 |
| | vector / all-MiniLM-L6-v2 | 0.9333 | 0.7833 |
| | lexical_fallback | 0.6000 | 0.5333 |
| real skill paraphrases (n=26) | vector / bge-small-en-v1.5 | 0.9231 | 0.7821 |
| | vector / all-MiniLM-L6-v2 | 0.8846 | 0.8346 |
| | lexical_fallback | 0.6923 | 0.6923 |
| synonym held-out (n=36) | vector / bge-small-en-v1.5 | 1.0000 | 1.0000 |
| | vector / all-MiniLM-L6-v2 | 1.0000 | 1.0000 |
| | lexical_fallback | 1.0000 | 0.9259 |
| golden SOP goal→SOP (n=50) | vector / bge-small-en-v1.5 | 0.9400 | 0.8707 |
| | vector / all-MiniLM-L6-v2 | 0.9600 | 0.8817 |
| | lexical_fallback | 0.8000 | 0.7617 |

- production vector 路径与第 1-4 节 `sop_embed_eval.py --codec external` 的离线 cosine
  结果逐项一致；`lexical_fallback` 与脚本里的 `token_overlap` 口径不同（生产融合
  公式含覆盖率和 Jaccard），因此数值不相同。四组上两个真实 embedding 模型仍高于
  生产词法回退路径。

## Interpretation

- 两个真实预训练 embedding 模型在 task-description → skill held-out 上均超过
  词法基线 `token_overlap`（hit@5：0.8667 / 0.9333 vs 0.7333；mAP@5：0.7467 / 0.7833 vs 0.5356）。
- 在真实技能名改写集上同样有明显 lift（hit@5：0.9231 / 0.8846 vs 0.7692；
  mAP@5：0.7821 / 0.8346 vs 0.7179）。
- 在确定性词法扰动集上，`token_overlap` 已接近上限（hit@5=1.0, mAP@5=0.9444），
  两个 embedding 模型保持 hit@5=1.0 并把 mAP@5 提升到 1.0；没有退化。
- 在 50 例 golden SOP 的 goal→expected_sop 检索上，两个 embedding 模型同样超过
  词法基线（hit@5：0.9400 / 0.9600 vs 0.8800；mAP@5：0.8707 / 0.8817 vs 0.7523），
  且在 easy/medium/hard 三个 difficulty 子集均未见退化。
- `name_hash` 在各组上均接近随机，仍不适合作为语义检索编码器。
- 第 5 节确认真实向量可通过生产 `VectorExperienceBank::query_similar` 走通并在四组
  候选选择上超过生产 `lexical_fallback`，但这仍是选择代理指标。
- 结论边界：真实 embedding scorer 的缺口在**上述人工/仓库 golden 探针**上已补齐，
  且已验证接入真实经验库检索路径的选择质量；但 P3 仍不满足生产接入决策条件——
  缺少真实任务流量/held-out DAG/结构相似度评测，以及接入后的任务级成功 A/B
  （检索是否改善 plan/selection outcome / 任务成功率）。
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

# Golden SOP goal→SOP 探针（truth 已随仓库提供；也可重生成）
python3 evals/golden_sop_retrieval_gen.py \
  --out evals/golden_sop_goal_retrieval_truth.json
python3 evals/sop_embed_eval.py \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --codec token_overlap --k 5

# Golden SOP 探针 + bge-small 向量
/tmp/opencode/embed-venv/bin/python scripts/sop_embed_vectors_fastembed.py \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --model BAAI/bge-small-en-v1.5 \
  --cache-dir /tmp/opencode/hf-cache \
  --out /tmp/opencode/golden_sop_vectors_bge.json
python3 evals/sop_embed_eval.py \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --codec external \
  --vectors /tmp/opencode/golden_sop_vectors_bge.json \
  --k 5

# 生产 VectorExperienceBank 检索路径 A/B（真实向量 vs lexical_fallback）
cargo run -q -p eval-runner --bin sop_embed_bank_bench -- \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --vectors /tmp/opencode/golden_sop_vectors_bge.json \
  --k 5
```

（第 5 节其余数据集把 `--truth` / `--vectors` 替换为对应文件即可：
`task_skill_retrieval_manual.json` + `task_skill_vectors_bge_small.json --split heldout`、
`real_skill_paraphrase_queries.json` + `real_skill_vectors_bge_small.json`、
`ground_truth_synonym_heldout.json` + `synonym_heldout_vectors_bge_small.json`。）

（`real_skill_paraphrase_queries.json` 与 `ground_truth_synonym_heldout.json` 去掉 `--split heldout` 即可。）

## Related prior probes

- `docs/benchmarks/sop-embed-task-skill-retrieval-2026-12-19.md`
- `docs/benchmarks/sop-embed-real-skill-paraphrase-2026-12-19.md`
- `docs/benchmarks/sop-embed-heldout-paraphrase-2026-12-19.md`
