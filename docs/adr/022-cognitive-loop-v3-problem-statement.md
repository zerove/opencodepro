# ADR-022: 认知循环 v3 问题陈述与候选方向（Problem Statement）

状态：**Accepted（分阶段决策，2026-12-10）**（原始问题陈述为 Proposed 阶段产出；本节追加决策结论，不重写历史问题陈述）

日期：2026-11-22
关联：`crates/sisyphus-core/src/cognitive_loop.rs`、`crates/sisyphus-core/src/strategic_manager/cognitive_loop.rs`、`crates/sisyphus-core/src/cognitive_loop_v2.rs`、TODO 9.2

## 背景

当前认知循环（v2，见 `CognitiveEngine::run` / `StrategicManager::run_cognitive_loop`）实现了
**predict → execute → reflect → evolve** 的迭代闭环，并已具备：

- `AdaptiveDepthController` + `AnomalyDetector`（`cognitive_loop_v2.rs`）的深度/异常自适应；
- 基于 `ComplexityAnalyzer` 的模拟跳过与深度估计；
- `max_iterations` / `convergence_threshold` 的用户上限包络（有效值由 adaptive budget 与用户配置共同裁决）；
- 反思/演进阶段的 LLM 调用与 `record_llm_stage_usage` 成本记录；
- MicroReflector 抽象与认知事件流（TUI/SSE）。

v2 在单机、默认配置和现有评测集上可用，但随着 SOP 规模、上下文长度、长会话经验积累增长，
出现了若干**结构性张力**。本 ADR 只记录问题与约束，不选择方案。

## 问题陈述

### P1：token / 上下文预算是粗粒度的，无法按阶段最优分配

- 反思阶段把执行轨迹拼成字符串传入 `reflect_on_trace`，并以轨迹字节数近似记录输入侧成本（`record_llm_stage_usage(Some(trace.len()))`）。
- 预测、反思、演进三个 LLM 阶段共享同一循环预算语义，但没有“本轮该把多少 token 给 predict/reflect/evolve”的显式分配策略。
- 结果：复杂 SOP 可能在早期迭代耗尽有效上下文/预算，导致后期反思深度下降或演进信号质量退化；简单 SOP 又可能过度分配。

**待回答的问题**：预算应按阶段静态分配、按迭代动态分配、还是按偏差/异常信号自适应分配？预算单位是 token、字节、调用次数还是成本金额？

### P2：反思输入是线性 trace 摘要，难以承载大图结构

- 当前反思以节点名与输出的线性拼接作为 trace 主体。对小图足够，但对 >100 节点 SOP、并行分支、失败重试路径，线性 trace 会丢失结构信息或膨胀上下文。
- `CognitiveReport` 记录迭代历史，但反思主要消费当前轨迹而非结构化跨迭代记忆。

**待回答的问题**：反思应消费原始 trace、结构化图摘要、还是检索式证据包？如何在不超过预算的前提下保留因果链？

### P3：经验检索与 SOP 结构语义未统一

- 经验库（sisyphus-mem）与 SOP 图执行目前是相邻系统：经验可用于复杂度/提示，但 SOP 节点本身没有统一的向量语义表示。
- 相似 SOP/子图复用、跨项目经验迁移、节点级策略推荐缺少共同的 embedding 基底。

**待回答的问题**：是否需要 SOP 节点/子图 embedding？embedding 的对象是节点、边、子图还是完整 SOP？如何评估检索质量而非只看相似度？

### P4：演进信号与执行证据的因果归因较弱

- 反思产出 `suggested_improvements` / `improvement_signals` / 可能的 `evolved_sop_structure`；演进阶段应用后进入下一迭代。
- 当演进失败或带来回归时，难以把“哪条证据导致哪个图变更”做细粒度归因，也难以做跨会话的演进效果审计。

**待回答的问题**：演进是否应产出可审计的 patch/intent 对象？回滚单位是整图、子图还是单条 mutation？

### P5：长会话/跨会话的认知状态缺少压缩策略

- 迭代历史、trace、事件流在单次循环内可管理；跨会话经验增长后，检索和提示注入会面临噪声与成本问题。
- 现有 memory/experience 机制已有存储能力，但“哪些认知状态应压缩、哪些应保留原样”缺少明确策略。

**待回答的问题**：压缩对象是反思记录、经验元组、SOP 演进历史还是事件流？压缩后的可追溯性如何保证？

## 约束

- **不破坏 v2 行为默认值**：任何 v3 实验应在 feature flag / 独立路径后启用，默认单机行为不变。
- **可观测性优先**：新策略必须能解释“为什么分配了这些预算 / 为什么检索了这些经验 / 为什么演进了这个节点”。
- **可回滚**：SOP 演进必须有回滚/拒绝路径；不能把不可解释的图变更直接写入生产 SOP。
- **成本可计量**：token/调用次数/时延/质量必须能被 benchmark 或 eval 观测，不能只靠主观判断。
- **不引入隐式网络依赖**：单机离线/Mock 环境下仍可运行核心路径（与 evals-ci 稳定集原则一致）。

## 候选方向（仅候选，非决策）

| 方向 | 可能解决 | 主要风险 | 验证方式 |
|------|----------|----------|----------|
| SOP 节点/子图 embedding | P3, 部分 P2 | 嵌入质量不稳；维护成本；检索噪声 | 与现有 experience bank A/B，对检索命中率/任务成功率做对比 |
| 自适应 token 预算分配 | P1 | 预算控制复杂；可能饿死关键阶段 | 固定预算下的成功率、收敛迭代数、成本回归基准 |
| 结构化反思证据包（graph-aware trace） | P2, P4 | 摘要丢信息；实现复杂 | 大图 SOP 回归集 + 反思质量评测 |
| 演进 patch/intent 审计对象 | P4 | schema 演进成本；兼容性 | 回放/回滚测试、演进审计日志 |
| 长期记忆压缩与分层检索 | P5 | 压缩失真；召回下降 | 长会话 benchmark、检索召回/精度、成本对比 |

## 不在本 ADR 中决定

- 不选择 v3 的最终架构。
- 不承诺 embedding 模型、向量库或检索算法。
- 不修改现有认知循环默认行为。
- 不定义 v3 的发布日期或版本号。

## 下一步（进入决策前必须完成）

1. **基线测量**：为典型 SOP（小/中/大图）采集迭代数、阶段耗时、token 成本、反思触发率、演进接受率。
2. **问题复现集**：构造能稳定暴露 P1-P5 的 eval/benchmark cases（Mock 可跑，真实 LLM 可选）。
3. **方案草图**：每个候选方向写 1 页 design sketch，含接口、数据流、回滚策略、指标。
4. **ADR-022 决策更新**：在证据齐备后，将本 ADR 从 Proposed 更新为 Accepted/Rejected，并拆分实施 ADR。

## 验收标准（问题陈述阶段）

- [x] 问题陈述明确区分“现象、约束、候选方向、未决事项”。
- [x] 每个问题可映射到代码位置或可观测信号。
- [x] 未做架构决策，不引入默认行为变更。

## 分阶段决策（2026-12-10）

本节是 ADR-022 从问题陈述进入决策后的增量记录。它不改变上文 P1-P5 的问题定义，
只把截至 2026-12-10 已有生产实现、评测与实验能支持的结论分开记录：
已经落地的方向不再重复列为“待选方案”；证据不足的方向继续保持未决，
不能因为同属一个 ADR 就被一并宣称为已接受。

### 已接受并落地：经验检索优先词法融合，向量语义与 SOP 节点嵌入后置（P3）

- 生产经验库继续复用 `VectorExperienceBank` 既有向量检索主路径；向量生成失败时，
  词法回退采用 `0.6 × query 词元覆盖率 + 0.4 × Jaccard` 融合分，见
  `crates/sisyphus-mem/src/experience_bank.rs::VectorExperienceBank::lexical_score`
  与 `crates/sisyphus-mem/src/experience_bank.rs::VectorExperienceBank::lexical_fallback`。
- #04 召回标注集（42 文档、10 查询）的实跑口径是：向量 `R@5=0.550`、纯词法
  `R@5=0.725`、覆盖率融合 `R@5=0.725 / MRR=1.000`；等权归一化融合实测为负优化，
  不采用。证据见 `docs/plans/ISSUES_BACKLOG.md` #04 条目与
  `evals/golden_sop/recall_opt_benchmark.rs`。
- SOP 节点/子图 embedding 实验已经证明「编码 → 检索 → 指标」管线可运行：
  `evals/sop_embed_bench.rs` 与 Python eval 在 90 条合成查询上结果一致，
  `none` 基线 `hit@5=0.1111 / mAP@5=0.0602`，两种哈希编码均为 `1.0000 / 1.0000`。
  但该评测的查询名与语料节点名完全相同，精确匹配必然得到最高余弦相似度；
  因此它只支持管线结论，不支持“哈希编码具有语义泛化能力”的结论，详见
  `docs/plans/adr022-sop-embedding-experiment-benchmark.md` §4。
- **决策**：现阶段不选择 SOP 节点 embedding 编码器，不把 SOP 节点向量接入
  `predict_phase` 或生产经验检索。后续若重启该方向，必须先补齐：查询改写/同义节点名、
  结构相似度、held-out DAG、以及接入真实经验库后的任务级 A/B；在此之前，
  P3 的可交付部分按上述词法融合方案收口。

### 部分接受、可观测预算先行：阶段成本已可计量，但自适应分配未决（P1）

- 当前生产路径已经通过 `record_llm_stage_usage` 按实际 payload 字节数估算每阶段
  token 用量并写入 `token_budget`，payload 不可见时使用默认单次调用估算，见
  `crates/sisyphus-core/src/strategic_manager/mod.rs::StrategicManager::record_llm_stage_usage`。
  这解决了“预算配置存在但从不记账”的问题，使既有预算门控真正生效。
- `AdaptiveDepthController` 仍负责基于置信度与收敛速度控制迭代深度，不等同于
  “按偏差/异常在 predict/reflect/evolve 之间重分配 token”的策略。
- **决策**：接受“先可观测、后分配”的顺序：保留现有字节级估算与总预算门控；
  不在本 ADR 中批准阶段间自适应配额算法。P1 的后续实施必须以固定预算下的成功率、
  收敛迭代数和阶段成本回归基准为入口证据，再单独形成实施决策。

### 暂缓：没有足够证据批准完整方案（P2、P4、P5）

- **P2 结构化反思证据包**：当前反思仍主要消费线性 trace；`CognitiveReport` 保存了
  迭代与偏差等结构化结果，但尚未证明图摘要、原始 trace 或检索证据包哪一种在
  大图、并行分支和重试路径上更优。此项暂缓，不能以小图回归结果外推到大图。
- **P4 演进 patch/intent 审计对象**：当前演进结果仍以建议、信号和可选演进结构表示；
  尚未定义稳定的 patch/intent schema、回滚单位与回放语义。此项暂缓为独立设计项。
- **P5 长期记忆压缩与分层检索**：现有 `ContextCompressor` 是上下文值级截断/截键
  工具，`cognitive_trace_summary` 是聚合统计接口；二者都不是跨会话经验的保留、
  压缩、淘汰与可追溯恢复策略。此项暂缓，不能用单次上下文截断替代长期记忆治理。
- **决策**：P2、P4、P5 保持未决；不选择最终 schema、压缩对象或保留策略。
  各自重启时必须先满足上文“下一步”中对应的基线或问题复现集要求。

### 对 TODO 候选方向条目的收口口径

- SOP 节点/子图 embedding（P3）：管线实验与词法融合生产路径已完成；节点 embedding
  的语义泛化验证转为后续独立验证项，不再与本 ADR 的已接受部分捆绑。
- 自适应 token 预算分配（P1）：只接受阶段成本可观测与总预算门控已落地的部分；
  阶段间自适应配额仍为后续实施项。
- 长期记忆压缩与检索（P5）：现有截断与摘要工具不构成长期记忆策略，仍为后续实施项。

### 未决事项

- P2：结构化反思证据包的表示、信息损失界限与大图评测集。
- P4：演进 patch/intent schema、回滚单位、回放与审计日志格式。
- P5：压缩对象、保留/淘汰规则、召回回归门槛与可追溯恢复方式。
- P1：阶段间自适应配额的预算单位、触发信号与防饿死规则（静态预算上限开关已存在：`CognitiveLoopConfig.token_budget.cap/reserve_ratio` 默认 `cap=None` 关闭；`apply_cognitive_loop_config` 可配置生效；`record_llm_stage_usage` 已记录估算用量并阻断 `should_skip_llm()`，默认不改变现有行为。固定样本对照（同一 5 样本矩阵，实验 cap=100/reserve=0）显示 `token_exhausted_count=5` 但 `success_rate` 与未封顶组一致（0.8）；说明静态 cap 可作为受控实验开关，但真实收益/风险仍需按 workload 设定 cap，暂不改变默认。证据：`crates/sisyphus-core/src/tests.rs::test_token_budget_static_cap_default_off_and_configurable`、`crates/sisyphus-core/src/tests.rs::test_cognitive_loop_baseline_multi_sample_report_with_static_cap`）。
- P3 后续验证：同义/改写查询、结构相似度、held-out DAG 与真实经验库任务级 A/B。已做三组探针（均非真实用户流量/任务成功率 A/B）：(1) 合成名词法扰动 36 条：`name_hash` hit@5/mAP@5=0.0833/0.0648，`none`=0.0000（同名基线 1.0）；(2) 真实仓库技能名人工改写 26 条：`name_hash` 0.2308/0.1006，`none`=0.1923/0.0878（接近随机）；(3) 人工任务描述→技能 held-out 15 条（harness）：`name_hash` 0.2000/0.1467，`none`=0.2667/0.1389，`token_overlap`(lexical baseline)=0.7333/0.5356。评测脚本已支持外部向量输入（`--codec external --vectors`）用于真实 embedding scorer A/B，配套向量生成脚本 `scripts/sop_embed_vectors_from_openai.py`。2026-12-21 补做本地真实 embedding 模型 A/B（`fastembed`：`BAAI/bge-small-en-v1.5` / `sentence-transformers/all-MiniLM-L6-v2`，无外部 API key，新增 `scripts/sop_embed_vectors_fastembed.py`）：上述 (3) held-out hit@5/mAP@5=0.8667/0.7467 与 0.9333/0.7833（对 `token_overlap` 0.7333/0.5356）；(2) 0.9231/0.7821 与 0.8846/0.8346（对 `token_overlap` 0.7692/0.7179）；(1) 均 1.0000/1.0000（对 `token_overlap` 1.0000/0.9444）；另在 50 例 golden SOP goal→expected_sop 检索探针（`evals/golden_sop_goal_retrieval_truth.json`，由 `evals/golden_sop_retrieval_gen.py` 生成）上：`token_overlap` 0.8800/0.7523，两模型 0.9400/0.8707 与 0.9600/0.8817。继续用 `evals/sop_embed_bank_bench.rs` 经生产 `VectorExperienceBank::query_similar` 路径复核：golden 探针两模型 0.9400/0.8707 与 0.9600/0.8817（对生产 `lexical_fallback` 0.8000/0.7617），其余三组生产路径也均高于词法回退；这仍是候选选择代理，不是任务成功率 A/B。2026-12-22 补做合成 held-out DAG 节点检索探针（`evals/heldout_dag_retrieval_truth.json`，8 个未见域 DAG/64 同义改写查询，`evals/heldout_dag_retrieval_gen.py` 生成）：`token_overlap` 0.2344/0.1070（生产 `lexical_fallback` 同值），bge 0.7969/0.5531、MiniLM 0.9062/0.7263（离线与生产经验库路径一致）。2026-12-22 补做 retrieval→selection→execution 代理 harness（`evals/sop_embed_pipeline_bench.rs`，复用生产 `VectorExperienceBank::query_similar`，top-k 结果进入确定性结构校验/拓扑执行代理；golden truth 补 `graphs` 映射）：golden SOP（n=50）上 bge/MiniLM/lexical_fallback 的 hit@1=0.8200/0.8200/0.7400，pass@5=0.9400/0.9600/0.8000，平均重试次数=1.4400/1.3600/1.9000；合成 held-out DAG（8 图/64 查询）上 retry 整图完成率 bge 2/8、MiniLM 6/8、lexical 0/8，但 top-1 执行因首步失配均为 0/8（lexical 在 held-out 仅 3 条通用词并列命中，按时间戳 tie-break 产生；其余 61 条返回空）。该指标是确定性的选择/执行代理，不是真实 tool/LLM 执行或任务成功率 A/B。另做结构相似度探针（`evals/structural_dag_similarity_gen.py` / `evals/structural_dag_similarity_eval.py`，50 例 golden 派生 `renamed_iso` + 47 例 `partial_subgraph`，并加入 `mut_tool`/`mut_edge`/`supergraph` 近邻干扰项、`anon_*` tool 匿名化特征与 10 个重复节点类型合成 DAG）：golden base 上 `kind_edges` 两 split 均 hit@5/top1/mAP@5=1.0000；golden hard（200 候选）上 `renamed_iso` 仍 1.0000，但 `partial_subgraph` top1=0.0213/mAP@5=0.5106，tool 匿名化后 `renamed_iso` hit@5=0.8200、`partial_subgraph` anon_kind_edges hit@5=0.1915；合成重复类型图上 `kind_edges` iso top1=1.0（`kind_only` 0.0）但 partial top1=0.0；只依赖节点名的真实 embedding 对照接近随机（名称对照目录为 60 个基础 DAG：50 golden + 10 synthetic；bge/MiniLM 的 golden `renamed_iso` hit@5=0.0200/0.1200，synthetic `renamed_iso` 为 0.4000/0.5000；生产 `lexical_fallback` 0.0000）。说明结构信号有效但部分子图/匿名 tool 排序不稳，结构 scorer 尚未接入生产且探针基于 golden/合成夹具。证据见 `docs/benchmarks/sop-embed-heldout-paraphrase-2026-12-19.md`、`docs/benchmarks/sop-embed-real-skill-paraphrase-2026-12-19.md`、`docs/benchmarks/sop-embed-task-skill-retrieval-2026-12-19.md`、`docs/benchmarks/sop-embed-real-scorer-2026-12-22.md`。结论：`name_hash` 不适合作为语义检索；真实 embedding 在人工/仓库 golden 与合成探针及生产经验库检索路径上较词法基线有 lift，但结构相似度仅有离线 golden 探针、仍缺真实生产 held-out DAG/用户任务流量/任务级成功 A/B，故不接入节点 embedding。2026-12-22 同日扩展确定性代理 harness：oracle 理论上界（golden pass@5=1.0，对 bge/MiniLM/lexical 的收敛 gap=+0.06/+0.04/+0.20；held-out retry 整图完成 oracle=1.0，对 bge/MiniLM gap=+0.75/+0.25）、k 敏感性（golden/held-out 的 k=1→10 代理收敛上升而 top-1 执行不变，如 lexical golden 0.74→0.88、bge held-out 0.39→0.86）、golden 阈值 0.3/0.5/0.7 在该夹具上无差异；时间戳顺序反转使 held-out lexical `top1_changed=24`、3 条“命中”由 `hd-05-*`（ticket）切换为 `hd-06-*`（backup）且执行仍为 0，确认其为并列分 tie-break 产物。均为理论/代理/基线卫生指标，不是任务级成功率 A/B，不改变 no-go。真实任务级 A/B 预注册协议（D1–D4 门禁、影子采集 schema 草案、样本量与冻结模板、kill switch）见 `docs/plans/adr022-p3-evaluation-protocol.md`（Draft，未批准、未采集），机器可读字段草案见 `docs/plans/adr022-p3-shadow-schema.json`（由 `evals/p3_shadow_check.rs` 只读校验 Draft 2020-12 编译、协议示例与反例，`make p3-shadow-schema-smoke`；`--audit` 支持只读汇总与 opt-in 严格检查）；真实 held-out truth schema 见 `docs/plans/adr022-p3-heldout-truth-schema.json`（`evals/p3_truth_check.rs`，`make p3-truth-schema-smoke`，支持只读 `--print-sha256`/`--expect-sha256`）；冻结模板 schema 见 `docs/plans/adr022-p3-freeze-schema.json`（`evals/p3_freeze_check.rs`，`make p3-freeze-schema-smoke`；`make p3-schema-smoke` 聚合；只读汇总 `evals/p3_audit_bundle.rs`（`p3-audit-bundle`）输出统一 JSON 的 schema/structure/sha256/audit/strict 摘要，不采集不写入）。两个检索 harness 保留 opt-in `--require-real-heldout` provenance+结构门禁；以上均为预注册/fail-closed 检查，不代表 D1-D4 批准或数据已采集，生产默认 no-go 不变，`TODO.md` §9.2.1 保持未勾选。
