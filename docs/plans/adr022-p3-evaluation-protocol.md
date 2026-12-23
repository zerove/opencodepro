# ADR-022 P3 评估预注册协议（真实任务级 A/B 门禁）

- 状态：Draft（未获批准、未采集数据、未启动在线实验）
- 日期：2026-12-22
- 关联：`docs/adr/022-cognitive-loop-v3-problem-statement.md`（P3）、
  `docs/benchmarks/sop-embed-real-scorer-2026-12-22.md`、
  `docs/plans/adr022-sop-embedding-experiment.md`、`TODO.md` §9.2.1

## 0. 目的与当前状态

本文件是 P3「节点/子图 embedding」进入生产之前，对**真实任务级 A/B** 的
预注册协议。它先冻结数据口径、主指标、门禁与回滚规则，再允许采集或查看真实
结果；避免看到结果后调整评价口径。

当前结论不变：

- 生产默认仍使用经验库词法融合检索；节点 embedding 未接入 `predict_phase`。
- 现有 golden、合成 held-out DAG、结构相似度探针与确定性执行代理只用于开发
  与回归，不是本协议的真实流量或任务成功率证据。
- 结构相似度方向已触发此前停止条件（难负样本 `partial_subgraph` 与
  `tool_anon` 退化），只记录负结果；未出现新表示假设前不继续推进接入。
- `TODO.md` §9.2.1 在下列 Phase 2 通过前保持未勾选。

本协议不构成生产接入批准；任何生产改动仍需独立的实现与评审。

## 1. 假设与终点

### 假设

- **H1（主假设）**：在同一冻结真实任务 workload 上，真实 embedding 检索 +
  选择相对于当前生产 `lexical_fallback` 提高任务级成功率，且护栏指标不出现
  不可接受回归。
- **H0**：无提升，或提升被护栏/风险抵消。

### 主要终点（Phase 2）

- 唯一主指标：**任务级成功**。必须在查看实验结果前，由产品与工程共同写成
  可执行字段/公式（例如：任务被接受且未被人工回滚/重跑覆盖；以既有
  `outcome_success`/用户接受信号为准，不得用检索 hit@k 或代理执行分数替代）。
- 分析单位：任务/请求（按预注册的 assignment 单位）；若同一项目内相关，
  使用按项目聚类的 bootstrap 区间或预先指定的分层模型。
- 统计口径：意向性分析（assignment 分组），不剔除失败样本；缺失结局按
  预注册规则处理并单独报告。

### 次指标（只作解释，不替代主指标）

- 检索/选择：hit@1、hit@5、mAP@5、selection match、收敛/重试次数；
- 代理执行：仅作为诊断，明确标注为确定性代理；
- 成本/性能：阶段 token 估算与实际计费、延迟、调用失败率。

### 护栏

- 安全/隐私事件、错误率、p95 延迟、token 成本、任务中止/回滚率、任何新
  增的人工干预。护栏不得用"主指标提升"抵消；阈值必须在 Phase 2 启动前冻结
  （见 §5 的冻结模板）。

## 2. 数据与可行性门禁

启动任何真实实验前必须同时具备：

1. **D1 真实脱敏任务样本**：真实用户/任务查询 → 检索候选 → 选中 SOP/节点
   → 实际执行结果与任务结局。不能由 golden/合成夹具代替。
2. **D2 真实生产 held-out DAG**：冻结的真实 SOP/DAG 结构，带来源与时间戳；
   线上与离线调参均不可使用该 split。合成 DAG 仅保留为开发回归。
3. **D3 provider 与成本预算**：真实 embedding provider 通过环境变量注入
   （密钥不入库、不回显），预算上限与故障回退策略已批准。
4. **D4 隐私与保留审批**：采集字段、脱敏、保留期、访问控制与用途（是否可
   用于调参/训练）已批准。

任一条件缺失时，状态仍为 no-go；只能继续做不涉及真实流量的离线验证。

### 2.1 影子采集 schema（设计草案，未实现）

采集为 JSON Lines，每条一个 assignment/请求；只记录必要字段，禁止密钥、
原始身份信息与未脱敏自由文本。字段草案的机器可读版本见
[`adr022-p3-shadow-schema.json`](./adr022-p3-shadow-schema.json)（未启用、
未接入任何写入路径）。示例：

```json
{
  "schema_version": 1,
  "sample_id": "<opaque-uuid>",
  "captured_at": "2026-12-22T00:00:00Z",
  "project_bucket": "<salted-hash>",
  "assignment_bucket": 0,
  "query": {"text": "<redacted-or-consented>", "lang": "en"},
  "retrieval": {
    "control": {"path": "lexical_fallback", "candidates": ["<opaque-id>"]},
    "shadow": {"path": "vector", "model": "<model-id>", "candidates": ["<opaque-id>"]},
    "selected": {"action_id": "<opaque-id>", "rank": 1, "deviation_score": 0.12}
  },
  "execution": {
    "status": "success",
    "accepted": true,
    "iterations": 2,
    "tokens_est": 1234,
    "latency_ms": 456,
    "rollback": false
  },
  "provenance": {
    "commit": "<git-sha>",
    "flags": {"embedding": "off", "shadow": "on"},
    "source": "production_shadow",
    "redaction_policy": "<approved-d4-policy-id>",
    "retention_class": "<approved-d4-retention-class>"
  }
}
```

示例中的占位值只说明字段，不是采集数据；`execution.status` 取值为 `success`、
`failure` 或 `aborted`。schema 以 JSON Schema Draft 2020-12 定义，
`evals/p3_shadow_check.rs` 对 schema 与上面的示例做只读编译/校验
（`make p3-shadow-schema-smoke`），并可对未来 JSONL 日志检查格式与重复
`sample_id`；加 `--audit` 时只读汇总 Phase 1 所需的 flag 违规、`selected=null`
比例、control/shadow top-1 一致率、执行状态/成本/延迟与文本保留情况。
可选严格检查 `--require-clean-flags`（要求 `embedding=off`/`shadow=on` 无违规）、
`--require-selected-null-when-empty`（控制候选为空时 `selected` 必须为 null）、
`--require-token-count-only`（D4 文本保留审计）与 `--max-invalid-ratio <0..1>`
（对应 §2.4 无效记录比例门禁）只在显式指定时 fail closed；默认行为不变。它不
实现采集或任何写入路径，审计输出也不能替代真实任务级 A/B。

约束：

- 自由文本必须按 D4 脱敏；若不能脱敏到可评审状态，则只记录日志中的 token
  计数（`query.token_count`）、结构化动作与结果，不采集原文。`redaction_policy`
  与 `retention_class` 必须指向已批准策略，具体保留时长由策略表/任务映射，
  不写死在每条记录里。
- 同一查询的 control/shadow 候选都记录时，候选顺序与分数用于离线复算；
  影子阶段不改变用户可见选出结果；控制路径未选出任何候选时 `selected` 记
  `null`（schema 草案允许），不伪造动作 id。
- 写入路径有采样率、单条大小上限与保留期；禁止把真实样本直接提交到仓库。

### 2.2 真实 held-out DAG truth（设计草案）

沿用现有 truth 的 `dags[] {node_names, edges}` + `queries[] {query, target,
dag_id}` 结构，额外强制：

```json
{
  "schema_version": 1,
  "provenance": "real_production_heldout",
  "freeze_id": "<opaque-freeze-id>",
  "frozen_at": "2026-12-22T00:00:00Z",
  "freeze_commit": "<git-sha>",
  "split_rule": "<time/project/domain rule>"
}
```

示例中的占位值只说明字段，不是冻结数据；`frozen_at` 必须是 RFC3339 date-time。

完整字段草案的机器可读版本见
[`adr022-p3-heldout-truth-schema.json`](./adr022-p3-heldout-truth-schema.json)
（Draft 2020-12，未批准、未采集）。只读校验器
`evals/p3_truth_check.rs`（`p3-truth-check --truth <file>`，
`make p3-truth-schema-smoke`）先按 schema 拒绝缺失/额外字段与非法类型，再执行
与 harness 相同的结构门禁：非空冻结元数据、唯一 catalog/DAG/query id、DAG
节点必须属于 catalog 且查询 `target` 属于所引用 DAG、边端点不越界、无重复边
且 DAG 无环。schema 与结构门禁不能替代 D1/D2 数据与隐私审批；合成/开发 truth
不能通过 `provenance` 与结构门禁。

- 冻结后文件只读并记录哈希；禁止用 held-out 结果调参。
- 节点名如需脱敏，必须保持 catalog、queries 与 DAG 共享同一映射，并保留
  边拓扑；映射表受控保存，不进入仓库。
- 合成/改写数据必须标注 `provenance != real_production_heldout`，不能进入
  本协议的 D2 门禁。
- 现有 `sop_embed_pipeline_bench` 与 `sop_embed_bank_bench` 均提供
  `--require-real-heldout` opt-in 门禁：开启时要求 truth 为
  `schema_version=1`、`provenance=real_production_heldout`、`freeze_id`/
  `frozen_at`/`freeze_commit`/`split_rule` 非空，并通过上述结构门禁，否则拒绝
  运行；不带该 flag 的 golden/合成运行不能作为 Phase 0 证据。

### 2.3 样本量与冻结

- Phase 2 启动前按基线成功率 `p`、最小可检测效应 `δ`、显著性 `α` 与检验效能
  `1-β` 计算每个分支所需任务数（双侧两比例近似
  `2 * (z_{1-α/2}+z_{1-β})^2 * p(1-p) / δ^2`），并考虑分配单位聚类后的
  设计效应；结果不足时延长固定窗口，不边看边加样本。
- 主/次指标、切片（至少按预注册 project/domain/difficulty 分层）、异常处理
  与护栏阈值在启动前写入同一冻结文件，并记录 commit/时间。禁止在查看结果后
  修改冻结口径；任何偏离作为偏离记录单独报告。

### 2.4 采样与分配规则（启动前冻结）

- 采样单位：按预注册 assignment 单位（请求或项目）；用加盐哈希分桶
  （`hash(salt + unit_id) mod N < 采样率*N`）进入 Phase 1，禁止按用户属性、
  任务难度或结果好坏挑选样本。盐值只以 freeze 文件中的 `bucket_salt_ref`
  引用（密钥库名称/位置）记录，禁止写入原始盐值、shadow log 或 truth 文件。
- 去重与缺失：同一 `sample_id` 只保留一条；重试/重放按预注册规则归属并
  单独计数；日志缺失、解析失败或 schema 校验失败的比例超过冻结阈值即停止
  采集（写入偏离记录）。
- 分组：Phase 2 使用独立于 Phase 1 采样桶的随机化分配（预注册比例与单位），
  控制组保持生产 `lexical_fallback`；若同一项目不可跨组，以项目整体分配并在
  `assignment_unit` 中写明。`flags` 必须记录 `embedding`/`shadow` 实际状态。

## 3. 分阶段门禁

### Phase 0：离线真实 held-out 复核（无生产影响）

- 输入：D1/D2 冻结数据 + D3 provider。
- 运行现有离线与生产经验库检索 harness；报告检索指标、代理指标和真实
  结构化结果，但只作为 Phase 1/2 的入选依据。
- 离线上线门槛（**待冻结**，必须在查看结果前填写）：在真实 held-out 上，
  hit@5 相对生产 `lexical_fallback` 不低于 `<填入阈值，例如 +5pp>`，且任一
  预注册切片不出现 `<填入阈值>` 以上退化。未达门槛不进入影子阶段。

### Phase 1：影子运行（无用户可见影响）

- 同一请求同时记录当前生产词法选择与候选 embedding 选择；用户仍只看到
  控制组结果。
- 运行固定窗口/固定样本数；核对日志完整性、隐私合规、延迟/成本与候选一致率。
- 影子期间若发生隐私、错误率或成本事件，立即停止并按 §4 处理。
- 触发 Phase 2 的条件：D1-D4 齐全、Phase 0 达标、影子日志校验通过。

### Phase 2：随机在线 A/B（唯一可产出任务级成功证据的阶段）

- 分配：按预注册单位（请求/项目，避免跨组串流）随机分流；控制组为当前
  生产 `lexical_fallback`，实验组为真实 embedding 检索 + 选择；其余 pipeline
  与版本冻结一致。
- 时长/样本量：按冻结的样本量计划固定窗口；不因早期数值提前宣布成功。
- 判定：主指标达到预注册阈值且置信区间排除负效应；所有护栏满足冻结阈值；
  无未处理安全/隐私事件。结果附完整切片与失败样本分析。
- 通过后仍需单独提交生产实现、回滚开关与评审；不自动等于接入批准。任何
  一项不满足即 no-go，记录原因。

## 4. 停止与回滚规则

- 采集/实验期间出现隐私泄露、安全事件或明显成本/错误率失控：立即停止采集
  或回滚实验分支，保留审计记录。
- 护栏越过冻结阈值：自动回退到控制路径，不使用主指标"抵消"。
- Kill switch：`embedding` 必须由独立的本地开关控制，默认关闭；任一停止条件
  触发时可在不依赖 provider/网络的路径上立刻回退到控制路径。Phase 2 启动前
  演练一次并记录 owner（§5 `rollback_owner`）。
- 结果为主指标无提升或负提升：记为负结果，节点 embedding 保持不接入；
  `TODO.md` §9.2.1 继续未勾选。
- 不在实验中途改变词法基线实现或 tie-break 顺序；当前离线探针已确认
  `lexical_fallback` 的 held-out 3 条 top-1 命中是并列分按时间戳顺序的产物：
  harness 按排序后 catalog 递增时间戳写入时，3 条命中落在 `hd-05-04/05/07`
  （ticket 域）；将时间戳顺序反转后 `top1_changed=24`，命中切换为 `hd-06-04/05/07`
  （backup 域），总数仍为 3，且两序列均 `dag_complete=0`（见 2026-12-22
  benchmark §9）。真实 A/B 必须冻结基线版本并报告该敏感性，不能把 tie-break
  当语义提升。

## 5. 冻结模板（启动前填写）

机器可读模板见 [`adr022-p3-freeze-schema.json`](./adr022-p3-freeze-schema.json)
（Draft 2020-12，未批准）；只读校验器 `evals/p3_freeze_check.rs`
（`p3-freeze-check --freeze <file>`，`make p3-freeze-schema-smoke`）校验字段
完整性、类型/范围、非空值与 date-time 格式。`--require-approved` 仅检查
`status=approved`，不证明 D1-D4 已批准，也不启动任何实验；可选审计链接字段
（如 `heldout_truth_sha256`、`truth_artifact_ref`、`shadow_log_artifact_ref`、
`assignment_sampling_rule_ref`）仅用于冻结记录关联，`bucket_salt_ref` 只能记录
密钥库引用/名称，禁止写入原始盐值。三个 P3 校验器均支持 `--json` 只读机器输出。
只读汇总命令 `evals/p3_audit_bundle.rs`（`p3-audit-bundle [--shadow <shadow.jsonl>]
[--truth <truth.json>] [--freeze <freeze.json>] [--expect-truth-sha256 <hex>]
[--max-invalid-ratio <0..1>] [--require-clean-flags]
[--require-selected-null-when-empty] [--require-token-count-only]
[--require-approved]`，`make p3-audit-bundle-schema-smoke`）输出统一 JSON，
聚合三个 schema 编译、可选 truth schema/structure/real_gate/sha256、可选 freeze
schema/status、可选 shadow 校验/audit/strict 与 freeze→truth 哈希交叉核对；任一
检查失败即非零退出。它不采集、不写入，也不能替代 D1-D4 批准。

```json
{
  "schema_version": 1,
  "status": "draft",
  "freeze_id": "<opaque-freeze-id>",
  "frozen_at_utc": "2026-12-22T00:00:00Z",
  "freeze_commit": "<git-sha>",
  "primary_metric_formula": "<task-success formula>",
  "baseline_success_rate": 0.0,
  "mde_delta": 0.05,
  "alpha": 0.05,
  "power": 0.8,
  "required_n_per_arm": 1,
  "assignment_unit": "<request-or-project>",
  "sampling_rate": 0.1,
  "exclusion_rules": ["<pre-registered exclusion rule>"],
  "frozen_slices": ["<project-or-domain-slice>"],
  "offline_gate_threshold": "<hit@5 delta and slice guard>",
  "shadow_duration_and_sample": "<fixed window / fixed N>",
  "guardrails": {
    "p95_latency_max": "<ms or relative bound>",
    "token_cost_max": "<budget bound>",
    "error_rate_max": "<rate bound>",
    "rollback_rate_max": "<rate bound>"
  },
  "kill_switch_path": "<config/flag path; default off>",
  "rollback_owner": "<owner/oncall>",
  "provider": {
    "name": "<provider>",
    "model_id": "<embedding-model-id>",
    "embedding_dim": 1
  },
  "notes": "Draft example only; fill with real approved values before Phase 1/2."
}
```

示例中的占位值只说明字段，不是批准后的冻结记录；未填写完整并评审前，不启动
Phase 1/2。

## 6. 当前完成度与下一步依赖

| 项目 | 状态 |
|---|---|
| golden / 合成 / 真实 embedding 离线探针 | 已完成，仅开发证据 |
| 生产 `VectorExperienceBank` 路径 A/B | 已完成，仅为选择代理 |
| 确定性 retrieval→selection→execution 代理 harness | 已完成，含 oracle/敏感性/tie-break 检查；见 benchmark §9 |
| 本预注册协议（Draft）与影子采集 schema 草案 | 已成文，未批准；shadow schema 经 Draft 2020-12 编译/示例/反例 smoke 校验（`make p3-shadow-schema-smoke`）；校验器支持 `--audit` 只读汇总与 opt-in 严格检查（`--require-clean-flags`、`--require-selected-null-when-empty`）；采集实现未开始 |
| Phase 0 held-out truth schema 与只读校验器（opt-in 门禁） | 已加入 `adr022-p3-heldout-truth-schema.json` 与 `p3-truth-check`（`make p3-truth-schema-smoke`）；支持只读 `--print-sha256`/`--expect-sha256` 冻结哈希证据；两个 harness 的 `--require-real-heldout` 执行 provenance+结构门禁；不改变 golden/合成默认运行 |
| 冻结模板 schema 与只读校验器 | 已加入 `adr022-p3-freeze-schema.json` 与 `p3-freeze-check`（`make p3-freeze-schema-smoke`，`make p3-schema-smoke` 聚合）；仅校验模板完整性/字段约束，不代表 D1-D4 批准或启动实验 |
| 只读审计汇总命令（统一 JSON） | 已加入 `p3-audit-bundle`（`make p3-audit-bundle-schema-smoke`，`make p3-schema-smoke` 聚合）；聚合 schema/structure/sha256/audit/strict 检查与 freeze→truth 哈希交叉核对，仍为只读草案，不采集不写入 |
| 结构相似度探针（含难负样本/tool 匿名化） | 负结果，停止推进接入 |
| D1 真实脱敏数据、D2 真实 held-out DAG | 缺失，阻塞 |
| D3 真实 provider/预算、D4 隐私审批 | 缺失，阻塞 |
| 影子采集实现与 schema 评审 | 未开始；需先批准 D4 |
| 任务级 A/B 与评审 | 未开始 |

在 D1-D4 与冻结模板完成前，唯一允许继续的是不改变生产默认的离线/合成回归
与既有 harness 维护；不得以更多 golden/合成指标替代真实任务级证据。待外部
提供的交接材料与只读验证方式见 §7。

## 7. D1–D4 外部依赖交接清单（待提供，不构成批准）

本节列出把状态从 no-go 推进到 Phase 1 前，需要数据/产品/法务/安全等外部
负责人提供的最小交接材料与只读验证方式。本节不新增采集写路径，不改变任何
schema，也不构成 D1-D4 批准；实际数据与密钥一律保存在仓库外，不得提交。

| 门禁 | 交接材料 | 只读验证 |
|---|---|---|
| D1 真实脱敏任务样本 | 真实生产任务流量的来源、导出时间窗、负责方与样本量口径说明；按已批准 D4 策略脱敏的 JSONL（字段对齐 §2.1 schema，或经评审批准的等价格式）；`redaction_policy`/`retention_class` 指向已批准策略 | 按 shadow schema 只读校验与审计：`p3-shadow-check --schema docs/plans/adr022-p3-shadow-schema.json --input <file> --audit --require-clean-flags --require-selected-null-when-empty`；若 D4 要求仅记录 token 计数，追加 `--require-token-count-only`；保留 `--json` 输出（仓库外） |
| D2 真实生产 held-out DAG truth | 仓库外 truth 文件，元数据按 §2.2：`schema_version=1`、`provenance=real_production_heldout`、`freeze_id`、`frozen_at`（RFC3339）、`freeze_commit`、`split_rule` 非空；另附 split/防泄漏说明与受控脱敏映射位置 | `p3-truth-check --truth <file>` 通过 schema、结构门禁与 real gate；`p3-truth-check --truth <file> --print-sha256` 记录哈希并用 `--expect-sha256 <hex>` 复核；把该哈希填入冻结模板 `heldout_truth_sha256` |
| D3 真实 provider 与预算 | 已批准的真实 embedding provider 接入说明（端点/模型通过环境变量注入，密钥不入库不回显）、预算上限、调用失败/回退与 kill switch 规则；需要冻结的字段写入 §5 模板 | 按 §5 模板填写后由 `p3-freeze-check --freeze <file>` 校验字段；不包含真实密钥；若后续需要改仓库内配置，按项目规则同步 `config.example.toml`、`apply_env_overrides()` 与 `book/` |
| D4 隐私与保留审批 | 已批准的 `redaction_policy`、`retention_class`、访问控制、保留期策略表与用途（是否可用于调参/训练）的审批引用；盐值只写 `bucket_salt_ref`（密钥库引用，禁止原始值） | 冻结模板与 shadow schema 校验字段引用；审批需独立评审记录；字段合法不代表 D4 已批准 |

交接材料齐备后的只读顺序：

1. 用 `p3-truth-check --truth <file> --print-sha256` 生成并记录 truth 哈希，
   将哈希与 D3/D4 引用写入冻结模板；评审通过前冻结记录 `status` 保持
   `draft`。
2. 运行 `p3-freeze-check --freeze <file> --json` 校验冻结模板；完成独立评审
   后才可标记 `status=approved`，并用 `--require-approved` 复核字段状态。
3. 用 `p3-audit-bundle --shadow <shadow.jsonl> --truth <truth.json>
   --freeze <freeze.json> --expect-truth-sha256 <hex> --require-clean-flags --json`
   生成 Phase 1 审计汇总留档；任一检查失败即不得进入 Phase 2。
4. 影子采集写入路径仍未实现；只有 D4 批准且冻结评审完成后，才以独立变更
   实现默认关闭、仅写脱敏记录的采集路径。Phase 2 任务级 A/B 与
   `TODO.md` §9.2.1 的勾选均以主指标结果为准。
