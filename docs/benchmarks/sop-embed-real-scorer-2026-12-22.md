# Real Embedding Scorer Probes (ADR-022 P3, local fastembed)

- captured_at_utc: 2026-12-21T21:51:47Z（初始探针）；2026-12-21T23:05:11Z（golden SOP 与生产路径补测）；2026-12-22T00:15:21Z（held-out 合成 DAG 与结构相似度探针）；2026-12-22T00:43:07Z（结构探针难负样本 / tool 匿名化 / 重复节点类型合成 DAG 补充）；2026-12-22T00:51:53Z（retrieval→selection→execution 代理 harness）；2026-12-22T07:55:46Z（§9 oracle 上界 / k 与阈值敏感性 / tie-break 顺序敏感性）
- base commit: 2889e44c（初始向量脚本/探针）、c5fc9aae（golden SOP 探针）、faaa9145（生产路径 A/B）、febb24d4（结构探针强化）、fd7f782e（代理 harness）
- branch: master
- 运行环境：Python 3.11.18, `fastembed==0.10.0`, `onnxruntime==1.32.0`, `numpy==2.4.6`
- 模型（本地 ONNX，无外部 API key）：
  - `BAAI/bge-small-en-v1.5`（384 维；HF repo `Qdrant/bge-small-en-v1.5-onnx-Q` rev `aa8f8b060edb00e03bfdd08813a2949946c8ba55`）
  - `sentence-transformers/all-MiniLM-L6-v2`（384 维；HF repo `Qdrant/all-MiniLM-L6-v2-onnx` rev `d13954661f83248295ba75c1ed411eef3b7b936e`）
- 方法：`scripts/sop_embed_vectors_fastembed.py` 对目录名与查询原文直接生成向量
  （未加 query instruction prefix）；用 `evals/sop_embed_eval.py --codec external` 做 cosine top-5 检索评测。
- 重要边界：以下探针都是人工/确定性或仓库 golden 夹具；第 6 节的 held-out DAG 是合成未见 DAG，第 7 节是 golden 派生结构探针，第 8 节是 golden/合成 workload 上的确定性 selection→execution 代理；均**不是**真实用户流量、真实生产 held-out DAG、真实执行或任务级成功 A/B。第 5 节虽走真实 `VectorExperienceBank` 检索路径，但衡量的仍是候选选择质量，不是端到端任务成功率。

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

### 6. Held-out synthetic DAG node retrieval (`evals/heldout_dag_retrieval_truth.json`, n=64)

- 由 `evals/heldout_dag_retrieval_gen.py` 生成 8 个此前未用过的合成领域
  DAG（每图 8 节点，固定含 fork/join 的拓扑），查询用领域/动作同义改写
  （如 `payment` 节点配 `transaction` 查询），刻意避开节点名 token。
- 目录 64 个节点、64 条查询；仍是合成探针，不是真实生产 DAG 或用户查询。

| codec | hit@5 | mAP@5 |
|---|---:|---:|
| none | 0.0781 | 0.0357 |
| name_hash | 0.0938 | 0.0482 |
| token_overlap (lexical baseline) | 0.2344 | 0.1070 |
| bge-small-en-v1.5 | 0.7969 | 0.5531 |
| all-MiniLM-L6-v2 | 0.9062 | 0.7263 |

- 生产 `VectorExperienceBank` 路径（`sop_embed_bank_bench`）复核：`vector` 与
  离线 cosine 逐项一致（bge 0.7969/0.5531，MiniLM 0.9062/0.7263），生产
  `lexical_fallback` 为 0.2344/0.1070。

### 7. Structural similarity probes (golden-derived + synthetic repeated types)

- 新增 `evals/structural_dag_similarity_gen.py` + `evals/structural_dag_similarity_eval.py`，
  从 50 个 golden SOP 夹具派生：
  - `renamed_iso`（n=50）：完整节点/kind/边不变，所有节点名替换为不透明 ID；
  - `partial_subgraph`（n=47，仅 ≥3 节点的用例）：约 60% 节点的确定性 BFS
    诱导子图，同样使用不透明节点名，测试共享子图匹配。
- 扩展结构探针：
  - golden 难负样本目录（200 个候选 = 50 基础 + 150 近邻干扰项）：
    `mut_tool`（改一个节点 kind 字段）、`mut_edge`（删一条边）、
    `supergraph`（保留完整子图并加一个叶子）；
  - tool 匿名化特征族 `anon_*`：剥离 tool_id / command / branch label，
    只保留节点类型、边拓扑与度数特征；
  - 合成重复节点类型 DAG（10 个 14-37 节点图 + 30 个干扰项，20 条查询）；
    合成图使用确定性生成、节点 ID 无碰撞，不是直接读取含重复 hash 的
    `ground_truth_42.json` 拓扑。
- 离线结构特征 scorer 相似度公式与生产词法回退同形：
  `0.6×containment + 0.4×Jaccard`。以下为 `hit@5 / top1 / mAP@5`：

Golden base catalog（50）:

| split | scorer | hit@5 | top1 | mAP@5 | AUC | margin |
|---|---|---:|---:|---:|---:|---:|
| renamed_iso | kind_only | 1.0000 | 1.0000 | 1.0000 | 1.0000 | +0.9814 |
| renamed_iso | kind_edges | 1.0000 | 1.0000 | 1.0000 | 1.0000 | +0.9898 |
| renamed_iso | kind_edges_degree | 1.0000 | 1.0000 | 1.0000 | 1.0000 | +0.9912 |
| renamed_iso | anon_kind_only | 0.7800 | 0.3200 | 0.4870 | 0.9498 | +0.0421 |
| renamed_iso | anon_kind_edges | 0.8200 | 0.4000 | 0.5553 | 0.9576 | +0.0621 |
| partial_subgraph | kind_edges | 1.0000 | 1.0000 | 1.0000 | 1.0000 | +0.8310 |
| partial_subgraph | anon_kind_edges | 0.3617 | 0.1489 | 0.2248 | 0.8276 | -0.0879 |

Golden hard catalog（200，含近邻干扰项）:

| split | scorer | hit@5 | top1 | mAP@5 | AUC | margin |
|---|---|---:|---:|---:|---:|---:|
| renamed_iso | kind_edges | 1.0000 | 1.0000 | 1.0000 | 0.9999 | +0.0985 |
| renamed_iso | kind_edges_degree | 1.0000 | 1.0000 | 1.0000 | 0.9999 | +0.2087 |
| renamed_iso | anon_kind_edges | 0.8200 | 0.4000 | 0.5553 | 0.9735 | 0.0000 |
| partial_subgraph | kind_only | 1.0000 | 1.0000 | 1.0000 | 0.9975 | 0.0000 |
| partial_subgraph | kind_edges | 1.0000 | 0.0213 | 0.5106 | 0.9950 | -0.0471 |
| partial_subgraph | kind_edges_degree | 1.0000 | 0.0213 | 0.5106 | 0.9950 | -0.1521 |
| partial_subgraph | anon_kind_edges | 0.1915 | 0.0000 | 0.0610 | 0.8442 | -0.1081 |

Synthetic repeated-type catalog（40，含近邻干扰项）:

| split | scorer | hit@5 | top1 | mAP@5 | AUC | margin |
|---|---|---:|---:|---:|---:|---:|
| synthetic_renamed_iso | kind_only | 1.0000 | 0.0000 | 0.5000 | 0.9872 | 0.0000 |
| synthetic_renamed_iso | kind_edges | 1.0000 | 1.0000 | 1.0000 | 1.0000 | +0.0159 |
| synthetic_renamed_iso | kind_edges_degree | 1.0000 | 1.0000 | 1.0000 | 1.0000 | +0.1411 |
| synthetic_partial_subgraph | kind_only | 0.7000 | 0.0000 | 0.2417 | 0.9385 | -0.0123 |
| synthetic_partial_subgraph | kind_edges | 1.0000 | 0.0000 | 0.4667 | 0.9718 | -0.0052 |

- 对照：只依赖节点名称的真实 embedding（目录文本=60 个基础 DAG 原始节点名
  拼接，查询文本=不透明改写名拼接；不含干扰项）接近随机（hit@5/mAP@5）：

| split | token_overlap | bge-small-en-v1.5 | all-MiniLM-L6-v2 |
|---|---:|---:|---:|
| renamed_iso (n=50) | 0.1000 / 0.0457 | 0.0200 / 0.0100 | 0.1200 / 0.0370 |
| partial_subgraph (n=47) | 0.1064 / 0.0486 | 0.0213 / 0.0106 | 0.1489 / 0.0535 |
| synthetic_renamed_iso (n=10) | 0.0000 / 0.0000 | 0.4000 / 0.2083 | 0.5000 / 0.2917 |
| synthetic_partial_subgraph (n=10) | 0.0000 / 0.0000 | 0.4000 / 0.2333 | 0.4000 / 0.2667 |

- 生产 `VectorExperienceBank` 路径复核：vector 结果与离线 cosine 一致，
  `lexical_fallback` 在四组上均为 0.0000/0.0000（查询名与目录名无词法交集）。
- 探针结论：保留 tool/kind token 时结构 scorer 在 golden 上区分度很高；但
  难负样本下 `partial_subgraph` 的 top1/mAP 显著下降（近子图候选因
  containment/Jaccard 偏向更小图），tool 匿名化后 golden 同构 hit@5 降到
  0.82、partial 降到 0.36；合成重复类型图上 `kind_edges` 比 `kind_only`
  有明确增益（iso top1 0→1.0），但 partial top1 仍为 0。结构信号有效但
  对部分子图/匿名 tool 的排序仍不稳，不能据此直接接入生产；也不是真实
  DAG/任务级成功证据。

### 8. Retrieval → selection → execution proxy harness (golden SOP + synthetic held-out DAG)

- `evals/golden_sop_retrieval_gen.py` 现在额外输出 `graphs`（候选文本 →
  `{case_id, nodes, edges}`），用于将 top-k 候选映射回 `cases.json` 的 SOP 图；
  `catalog` 与 `queries` 与旧 truth 逐项一致，仍兼容 `sop_embed_eval.py` 与
  `sop_embed_bank_bench`。
- 新增 `evals/sop_embed_pipeline_bench.rs`（bin `sop_embed_pipeline_bench`），
  复用生产 `VectorExperienceBank::record/query_similar` 检索路径：
  - `vector`：预计算真实向量经 `EmbeddingClient` 注入；
  - `lexical_fallback`：catalog 记录完成后强制 embedding 失败，触发生产
    `VectorExperienceBank::lexical_fallback`。
  - golden SOP workload：top-1 候选图先做确定性 DAG 合法性校验（无环、边索引
    有效），再与 expected graph 计算命名节点/命名边 Jaccard（阈值 0.5）；
    retry 模式按 top-k 顺序尝试，首次通过阈值即收敛。
  - held-out DAG workload：按确定性拓扑序（最小 ready 索引优先）逐节点“执行”；
    该节点的查询检索候选节点，top-1 命中则执行该节点并继续，首个不匹配即停止。
    retry 模式在每个节点上按 top-k 顺序尝试，命中即继续，否则停止；统计执行
    节点比例、执行节点/边 Jaccard、整图完成率与 DAG 级候选尝试次数。
- 代理边界：「执行」是确定性结构校验/节点匹配，不是真实 tool 或 LLM 调用；
  `avg_retry_attempts` / `retry dag_avg_attempts` 是 top-k 候选尝试次数
  （lexical 回退返回空列表时为 0），不是认知循环迭代；token 是
  `ceil(chars/4)` 估算，不是真实 tokenizer。golden 的 50 个 SOP 节点名全局唯一，
  因此 top-1 节点/边 Jaccard 与 `pass@1` 数值上等于 `hit@1`，不提供独立的
  结构质量信号。以下均为选择/执行代理指标，不代表真实任务成功率。

Golden SOP workload（n=50, catalog=50, k=5, threshold=0.5）:

| path | hit@1 | convergence@5 | avg_retry_attempts | pass@1 / pass@5 | top1 node/edge Jaccard | token top1/loop | top1_miss / not_converged |
|---|---:|---:|---:|---:|---:|---:|---:|
| vector / bge-small-en-v1.5 | 0.8200 | 0.9400 | 1.4400 | 0.8200 / 0.9400 | 0.8200 / 0.8200 | 74.0 / 105.7 | 9 / 3 |
| vector / all-MiniLM-L6-v2 | 0.8200 | 0.9600 | 1.3600 | 0.8200 / 0.9600 | 0.8200 / 0.8200 | 73.9 / 99.3 | 9 / 2 |
| lexical_fallback | 0.7400 | 0.8000 | 1.9000 | 0.7400 / 0.8000 | 0.7400 / 0.7400 | 71.4 / 133.5 | 13 / 10 |

Held-out synthetic DAG workload（n=64, dags=8, catalog=64, k=5）:

| path | hit@1 | convergence@5 | avg_retry_attempts | token top1/loop | top1_miss / not_converged |
|---|---:|---:|---:|---:|---:|
| vector / bge-small-en-v1.5 | 0.3906 | 0.7969 | 2.5312 | 12.6 / 31.3 | 39 / 13 |
| vector / all-MiniLM-L6-v2 | 0.5938 | 0.9062 | 1.8750 | 12.7 / 23.3 | 26 / 6 |
| lexical_fallback | 0.0469 | 0.2344 | 1.4062 | 9.5 / 18.8 | 61 / 49 |

| path | top1 dag_complete | top1 executed_nodes | top1 node/edge Jaccard | retry dag_complete | retry executed_nodes | retry node/edge Jaccard | retry dag_avg_attempts | retry incomplete_dags |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| vector / bge-small-en-v1.5 | 0.0000 | 0.0000 | 0.0000 / 0.0000 | 0.2500 | 0.2812 | 0.2812 / 0.2500 | 8.1250 | 6 |
| vector / all-MiniLM-L6-v2 | 0.0000 | 0.0781 | 0.0781 / 0.0278 | 0.7500 | 0.7656 | 0.7656 / 0.7500 | 10.1250 | 2 |
| lexical_fallback | 0.0000 | 0.0000 | 0.0000 / 0.0000 | 0.0000 | 0.0000 | 0.0000 / 0.0000 | 0.0000 | 8 |

- 退化/反例（`sop_embed_pipeline_bench` 输出）：
  - golden：bge 相对 lexical 有 `vector_miss_lexical_hit=4`（`gs-dep-006`、
    `gs-sec-037`、`gs-an-044`、`gs-syn-045`）、`vector_slower=3`、
    `vector_not_converged_lexical_converged=1`；MiniLM 为
    `vector_miss_lexical_hit=3`（`gs-file-002`、`gs-fmt-008`、`gs-an-044`）、
    `vector_slower=3`、`vector_not_converged_lexical_converged=0`。
  - held-out DAG：两模型均为 `vector_miss_lexical_hit=3`
    （`hd-05-04`、`hd-05-05`、`hd-05-07`）、`vector_slower=1`，
    `vector_not_converged_lexical_converged` 为 3（bge）/ 2（MiniLM）；
    `dag_degradation (vector < lexical executed) count=0`。这 3 条 lexical top-1
    “命中”只是查询与候选共享 `entry`/`owner`/`record` 等通用词后跨域同分并列，
    按 `list_recent_experiences` 的 `timestamp DESC` 顺序（harness 按排序后 catalog
    递增时间戳写入，ticket 域最靠后）恰好选到 ticket 节点，不是语义命中；
    其余 61 条查询 lexical 回退无任何词法命中，返回空列表。
  - held-out DAG 的 top-1 执行整图完成率为 0：拓扑序首节点 top-1 失配即停止，
    即使整体 hit@1 为 0.3906/0.5938。retry 模式把 top-k 候选逐个尝试后可恢复
    部分 DAG（bge 2/8、MiniLM 6/8；lexical 0/8）。

### 9. Oracle 上界、k/阈值敏感性与 tie-break 顺序检查

- `evals/sop_embed_pipeline_bench.rs` 在同一生产 `VectorExperienceBank::query_similar`
  路径上新增检查开关（不改变默认输出与检索实现）：
  - `--oracle`：构造“每条查询的 top-1 都是其精确 target”的理论选择上界，并
    输出与 `vector` / `lexical_fallback` 的差距。**这是不可检索的理论天花板，
    不是系统结果或预期收益。**
  - `--sensitivity-ks 1,3,5,10`：同一候选排序在不同 k 下的收敛/重试代理；
    `--sensitivity-thresholds 0.3,0.5,0.7`（仅 golden SOP，固定 k=5）：改变
    `golden_match` 的 Jaccard 阈值，观察 pass/Jaccard 变化。
  - `--tie-break-check`：以排序后 catalog 递增时间戳写入作为 `ascending`，
    再反转为递减时间戳写入（反转 `list_recent_experiences` 的 `timestamp DESC`
    并列顺序）比较 `lexical_fallback`。这不是新的检索方法。
- 边界不变：oracle 直接假设 target 可由 oracle 给出；敏感性与 tie-break 只
  测试确定性代理与词法基线实现，不是真实任务成功率 A/B。golden 的
  `top1_node_jaccard` 仍与 `hit@1` 数值相同。

#### 9.1 Oracle 选择上界（theoretical，n=50 / 64）

Golden SOP（k=5）：

| path | hit@1 | convergence@5 | avg_retry | pass@1 / pass@5 | oracle gap (hit@1 / convergence / pass@5) |
|---|---:|---:|---:|---:|---:|
| oracle (theoretical) | 1.0000 | 1.0000 | 1.0000 | 1.0000 / 1.0000 | — |
| vector / bge-small-en-v1.5 | 0.8200 | 0.9400 | 1.4400 | 0.8200 / 0.9400 | +0.1800 / +0.0600 / +0.0600 |
| vector / all-MiniLM-L6-v2 | 0.8200 | 0.9600 | 1.3600 | 0.8200 / 0.9600 | +0.1800 / +0.0400 / +0.0400 |
| lexical_fallback | 0.7400 | 0.8000 | 1.9000 | 0.7400 / 0.8000 | +0.2600 / +0.2000 / +0.2000 |

Held-out synthetic DAG（k=5, 8 DAG）：

| path | retry dag_complete | retry executed_nodes | top1 executed_nodes | oracle gap (retry complete / retry executed / top1 executed) |
|---|---:|---:|---:|---:|
| oracle (theoretical) | 1.0000 | 1.0000 | 1.0000 | — |
| vector / bge-small-en-v1.5 | 0.2500 | 0.2812 | 0.0000 | +0.7500 / +0.7188 / +1.0000 |
| vector / all-MiniLM-L6-v2 | 0.7500 | 0.7656 | 0.0781 | +0.2500 / +0.2344 / +0.9219 |
| lexical_fallback | 0.0000 | 0.0000 | 0.0000 | +1.0000 / +1.0000 / +1.0000 |

- oracle 的 `top1_dag_complete=1.0`、`retry_incomplete_dags=0`、held-out
  `retry_dag_avg_attempts=8.0`（8 条 DAG 各一次尝试；bge=8.1250、MiniLM=10.1250、
  lexical=0.0000）。`token_estimate` 仍是 `ceil(chars/4)`：golden `top1/loop`
  oracle=73.2/73.2，bge/MiniLM/lexical 的 loop 差为 -32.5/-26.0/-60.3；
  held-out oracle=12.7/12.7，loop 差为 -18.6/-10.6/-6.1。
- oracle 上界只说明当前检索距离理想选择还有多少代理缺口；它不表示真实系统
  能获得该收益，也不能当作任务级成功率的替代。

#### 9.2 k 与阈值敏感性（代理/基线，不是任务成功率）

Golden SOP（threshold=0.5；表为 `convergence@k / avg_retry_attempts`）：

| path | k=1 | k=3 | k=5 | k=10 |
|---|---:|---:|---:|---:|
| vector / bge-small-en-v1.5 | 0.8200 / 1.0000 | 0.9200 / 1.2800 | 0.9400 / 1.4400 | 0.9600 / 1.6600 |
| vector / all-MiniLM-L6-v2 | 0.8200 / 1.0000 | 0.9400 / 1.2600 | 0.9600 / 1.3600 | 1.0000 / 1.4200 |
| lexical_fallback | 0.7400 / 1.0000 | 0.7800 / 1.5000 | 0.8000 / 1.9000 | 0.8800 / 2.5000 |

- 三者的 `hit@1` 随 k 固定（bge/MiniLM=0.8200，lexical=0.7400）；golden 的
  `pass_within_k` 等于 `convergence@k`，`top1_node_jaccard` 固定为
  bge/MiniLM=0.8200、lexical=0.7400。
- 阈值敏感性（golden SOP，k=5）：threshold=0.3/0.5/0.7 的全部统计一致——
  bge/MiniLM 均为 `pass@1=0.8200`，`pass_within_k` 分别为 0.9400 / 0.9600，
  `top1_node_jaccard=0.8200`；lexical 为 `pass@1=0.7400`、
  `pass_within_k=0.8000`、`top1_node_jaccard=0.7400`。该夹具上未观察到阈值
  敏感性，不能外推到真实数据。

Held-out synthetic DAG（threshold=0.5；表为
`convergence@k / retry_dag_complete / retry_executed_nodes`）：

| path | hit@1 | k=1 | k=3 | k=5 | k=10 |
|---|---:|---:|---:|---:|---:|
| vector / bge-small-en-v1.5 | 0.3906 | 0.3906 / 0 / 0 | 0.7031 / 0 / 0.1562 | 0.7969 / 0.2500 / 0.2812 | 0.8594 / 0.3750 / 0.4219 |
| vector / all-MiniLM-L6-v2 | 0.5938 | 0.5938 / 0 / 0.0781 | 0.8594 / 0.6250 / 0.6406 | 0.9062 / 0.7500 / 0.7656 | 0.9688 / 0.8750 / 0.8750 |
| lexical_fallback | 0.0469 | 0.0469 / 0 / 0 | 0.1406 / 0 / 0 | 0.2344 / 0 / 0 | 0.3750 / 0 / 0 |

- k 增加只改善 top-k 重试代理；top-1 执行仍被首步失配截断
  （`top1_dag_complete=0`，bge/lexical `top1_executed_nodes=0`，MiniLM 恒为
  0.0781）。`retry_dag_avg_attempts` 随 k 上升：bge 1.0→14.5、MiniLM
  1.6250→11.7500、lexical 恒为 0。

#### 9.3 tie-break 顺序敏感性（`lexical_fallback` 基线卫生）

- Golden SOP：递增 vs 递减时间戳写入的 `hit@1` 均为 0.7400、`convergence@5`
  均为 0.8000、`pass@1/pass@5` 均为 0.7400/0.8000，`top1_changed=0`；
  仅 `avg_retry_attempts` 为 1.9000 vs 1.8800（delta -0.0200，影响 rank>1
  的并列顺序）。
- Held-out synthetic DAG：两种时间戳顺序的 `hit@1` 均为 0.0469、
  `convergence@5` 均为 0.2344、`avg_retry_attempts` 均为 1.4062、执行指标
  均为 0；但 `top1_changed=24`、`asc_hit_only=3`、`desc_hit_only=3`。默认
  （递增时间戳）命中的 3 条是 `hd-05-04`、`hd-05-05`、`hd-05-07`（ticket 域），
  反转后换成 `hd-06-04`、`hd-06-05`、`hd-06-07`（backup 域），且两种顺序均
  `dag_complete=0`。这确认 §8 中 lexical 的 3 条 held-out top-1 “命中”是并列分
  按 `timestamp DESC` 的 tie-break 产物，不是语义检索能力；任何后续 A/B 必须
  冻结基线及 tie-break 规则。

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
- 第 6 节合成的未见 DAG 上，两个真实 embedding 模型相对生产词法回退有大幅 lift
  （hit@5：0.7969 / 0.9062 vs 0.2344），但查询由生成器同义改写，仍非真实生产
  DAG/流量。
- 第 7 节结构探针中，结构特征 scorer 在 golden 基础/难负样本目录上仍明显优于
  只依赖节点名的真实 embedding；但难负样本下 `partial_subgraph` 的 top1/mAP
  下降、tool 匿名化后同构/部分子图检索也明显退化，说明结构信号有效但排序仍不
  稳定，且该探针基于 golden/合成夹具且结构 scorer 尚未接入生产。
- 第 8 节把生产检索路径的 top-k 结果送入确定性 selection→execution 代理：在
  golden SOP 上，两个真实 embedding 模型的 `pass@5`（0.9400 / 0.9600 vs 0.8000）
  与更少重试次数优于词法回退；在合成 held-out DAG 上，retry 整图完成率为
  2/8（bge）与 6/8（MiniLM）vs 0/8（lexical），但 top-1 首步失配会截断执行
  （top-1 整图完成率均为 0）。同时 golden 的 Jaccard 与 `hit@1` 重合、held-out
  仍是合成 DAG，且 3 条 lexical top-1 命中是并列分 tie-break 产物；这些是
  选择/执行代理指标，不是真实任务成功率 A/B。
- 第 9 节补充 oracle 上界、k/阈值敏感性与 tie-break 顺序检查：oracle 是不可达
  的理论天花板（golden oracle pass@5=1.0，held-out oracle retry complete=1.0）；
  k 增大能改善代理收敛，阈值 0.3/0.5/0.7 在 golden 夹具上无差异；反转时间戳
  顺序使 held-out lexical `top1_changed=24`，3 条命中从 ticket 域切到 backup 域，
  总命中数与整图执行仍为 3 与 0，确认其为 tie-break 产物。它们只是代理与基线
  卫生指标，不改变 P3 生产接入 no-go 的结论。
- 结论边界：真实 embedding scorer 的缺口在**上述人工/仓库 golden 与合成探针**
  上已补齐，也已在真实经验库检索路径上验证选择质量并补上确定性 selection→execution
  代理；但 P3 仍不满足生产接入决策条件——缺少真实用户/任务流量、真实生产
  held-out DAG、生产级结构相似度实现，以及接入后的任务级成功 A/B（检索是否改善
  plan/selection outcome / 任务成功率）。因此生产默认路径仍不接入节点 embedding。
- 真实任务级 A/B 门禁、影子采集 schema 草案与冻结模板见
  `docs/plans/adr022-p3-evaluation-protocol.md`（Draft；D1–D4 缺失，未批准、未采集）。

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

# Held-out 合成 DAG 探针（truth 可重生成）
python3 evals/heldout_dag_retrieval_gen.py
/tmp/opencode/embed-venv/bin/python scripts/sop_embed_vectors_fastembed.py \
  --truth evals/heldout_dag_retrieval_truth.json \
  --model BAAI/bge-small-en-v1.5 \
  --cache-dir /tmp/opencode/hf-cache \
  --out /tmp/opencode/heldout_dag_vectors_bge_small.json
python3 evals/sop_embed_eval.py \
  --truth evals/heldout_dag_retrieval_truth.json \
  --codec external \
  --vectors /tmp/opencode/heldout_dag_vectors_bge_small.json \
  --k 5 --split heldout_dag
cargo run -q -p eval-runner --bin sop_embed_bank_bench -- \
  --truth evals/heldout_dag_retrieval_truth.json \
  --vectors /tmp/opencode/heldout_dag_vectors_bge_small.json \
  --k 5 --split heldout_dag

# 结构相似度探针（golden 派生改名/部分子图 + 名称 embedding 对照）
python3 evals/structural_dag_similarity_gen.py
python3 evals/structural_dag_similarity_eval.py --k 5
/tmp/opencode/embed-venv/bin/python scripts/sop_embed_vectors_fastembed.py \
  --truth evals/structural_dag_name_embedding_truth.json \
  --model BAAI/bge-small-en-v1.5 \
  --cache-dir /tmp/opencode/hf-cache \
  --out /tmp/opencode/structural_dag_name_vectors_bge_small.json
python3 evals/sop_embed_eval.py \
  --truth evals/structural_dag_name_embedding_truth.json \
  --codec external \
  --vectors /tmp/opencode/structural_dag_name_vectors_bge_small.json \
  --k 5 --split renamed_iso
python3 evals/sop_embed_eval.py \
  --truth evals/structural_dag_name_embedding_truth.json \
  --codec external \
  --vectors /tmp/opencode/structural_dag_name_vectors_bge_small.json \
  --k 5 --split partial_subgraph

# Retrieval → selection → execution 代理 harness
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload golden-sop \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --vectors /tmp/opencode/golden_sop_vectors_bge.json \
  --k 5 --threshold 0.5
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload golden-sop \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --vectors /tmp/opencode/golden_sop_vectors_minilm.json \
  --k 5 --threshold 0.5
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload heldout-dag \
  --truth evals/heldout_dag_retrieval_truth.json \
  --vectors /tmp/opencode/heldout_dag_vectors_bge_small.json \
  --k 5
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload heldout-dag \
  --truth evals/heldout_dag_retrieval_truth.json \
  --vectors /tmp/opencode/heldout_dag_vectors_minilm.json \
  --k 5

# §9 oracle / k 与阈值敏感性 / tie-break 顺序检查（代理与基线卫生，不是任务成功率）
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload golden-sop \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --vectors /tmp/opencode/golden_sop_vectors_bge.json \
  --k 5 --threshold 0.5 --oracle \
  --sensitivity-ks 1,3,5,10 --sensitivity-thresholds 0.3,0.5,0.7 \
  --tie-break-check
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload golden-sop \
  --truth evals/golden_sop_goal_retrieval_truth.json \
  --vectors /tmp/opencode/golden_sop_vectors_minilm.json \
  --k 5 --threshold 0.5 --oracle \
  --sensitivity-ks 1,3,5,10 --sensitivity-thresholds 0.3,0.5,0.7 \
  --tie-break-check
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload heldout-dag \
  --truth evals/heldout_dag_retrieval_truth.json \
  --vectors /tmp/opencode/heldout_dag_vectors_bge_small.json \
  --k 5 --oracle --sensitivity-ks 1,3,5,10 --tie-break-check
cargo run -q -p eval-runner --bin sop_embed_pipeline_bench -- \
  --workload heldout-dag \
  --truth evals/heldout_dag_retrieval_truth.json \
  --vectors /tmp/opencode/heldout_dag_vectors_minilm.json \
  --k 5 --oracle --sensitivity-ks 1,3,5,10 --tie-break-check

# 纯函数 smoke（不依赖 /tmp 向量）
make sop-embed-pipeline-smoke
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
