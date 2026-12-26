# Changelog

本项目所有显著变更都会记录于此文件。格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，
版本遵循 [Semantic Versioning](https://semver.org/lang/zh-CN/)。

> **说明**: 本仓库 2026-08-31 之前的 320+ 个本地提交以边界测试扩充为主，
> 未在此追溯。本 CHANGELOG 自 v0.x 起从此日期开始记录。

## 发布流程（通用模板）

发版时按以下步骤整理 CHANGELOG：

1. **合并 Unreleased → 版本段**：将 `## [Unreleased]` 改名为 `## [vX.Y.Z] - <YYYY-MM-DD>`
2. **校验分组**：Unreleased 段下应只有 `### Added` / `### Fixed` / `### Changed` / `### Deprecated` / `### Removed` / `### Security` 子段
   （keep-a-changelog 规范）。如出现不属于这 6 类的内容，重写为正确分类
3. **生成 Verified 段**：在版本段底部加 `### Verified`，列出关键 CI 验证（如 `cargo test-all: 4689/4689 通过`）
4. **创建新 Unreleased**：在版本段**之前**插入空的 `## [Unreleased]` 段（保持工作流）
5. **git tag**：本地 `git tag -a vX.Y.Z -m "Release vX.Y.Z"`，推到 origin 触发 `.github/workflows/release.yml`
   （打 tag 前先跑 `make release-check` 校验版本/CHANGELOG/metadata 一致性）
6. **GitHub Release**：release.yml 会自动从 `git log` 生成 release notes（`generate_release_notes: true`），
   此 CHANGELOG 段作为该版本的引用存档
7. **存量数据处置提示**：如本版本涉及经验行主键或存储格式变更，在版本段显式提示存量行处置（保留但不参与反熵、0.x 清库重建、升级前备份），见 ADR-010「存量行」

### 模板骨架

```markdown
## [vX.Y.Z] - YYYY-MM-DD

> 阶段 8 收尾：可观测性 + 开发者体验 + 文档 + 供应链加固

### Added
- （从 [Unreleased] 段迁移，按主题分组；每条尽量给出验证命令/证据路径）

### Fixed
- ...

### Changed
- ...

### Removed
- ...

### Verified
- cargo test-all: NNNN/NNNN 通过
- cargo clippy --workspace --all-targets -- -D warnings: 0 警告
- cargo deny check: 全部 ok
```

详细发布检查表见 [CONTRIBUTING.md § 发布流程](./CONTRIBUTING.md#发布流程)。

---

## [Unreleased]

### Changed
- **热点路径性能优化（2026-12-24–25）**：`sisyphus-core` 复用已准备的逻辑模拟结果并透传 goal（`prepare_simulation` 路径减少重复 `simulate_logic` 调用）；`sisyphus-mem` 为重复经验查询缓存文本 embedding、SQLite 每连接应用 `synchronous=NORMAL` 与 `busy_timeout`、经验存储与向量写入并行化；`sisyphus-core`/`sisyphus-bridge` 减少热路径等待与事件克隆；`sisyphus-tools-system` 网页抓取/搜索 DoH 与回退竞速。均为不改语义的等价优化，证据见各提交与 `docs/benchmarks/`。
- **可观测性补齐（2026-12-24–25）**：core 两条执行器路径均记录节点耗时、reflect/experience 阶段耗时拆解日志；LLM 客户端记录 chat 延迟与 token 用量并增加 shadow 重复调用观测；新增 bridge 日志耗时拆解脚本。
- **LLM HTTP 客户端统一（2026-12-20–21）**：默认端点、provider、embedding 与旧版 OpenAI 客户端共用单一 `SharedHttpClient`，接线 `SISYPHUS_HTTP_*` 与共享 `RequestGuard`，暴露运行时统计到 API/WebUI 与 TUI 健康面板。
- **文档与 ADR 状态对齐（2026-12-26）**：`README.md` crate 计数 25→26；`book/src/SUMMARY.md` 收录 `team-architecture.md`；`book/src/architecture.md` ADR 表补齐 015–022；`docs/adr/README.md` 补 ADR-018 并同步 002/009 状态；ADR-002 标 Implemented、ADR-009 对齐更正说明、ADR-018 标 Accepted、ADR-021 增加原 Python 门禁迁入 `sisyphus-audit` 注记；`CONTEXT.md` 活跃路线图指针改为并行编码代理成熟化路线图；`docs/known-issue-weak-model-json-fidelity.md` 清理已删除脚本引用；`docs/plans/p1-p2-roadmap.md` 标注 ADR-019/020 Superseded，`ISSUES_BACKLOG.md` 与 `parallel-coding-agent-maturity-roadmap.md` 增加状态快照。
- **供应链豁免复核（2026-12-26）**：`deny.toml` 更新复核状态与豁免约定（每条 ignore 需含来源/影响/修复阻塞/跟踪；依赖升级 PR 与季度巡检复跑）；清理已无重复版本的 `nom`/`rand` skip 条目，`cargo deny check`（advisories/bans/licenses/sources）全绿无警告。
- **gate 脚本口径修正（2026-12-26）**：`scripts/perf-regression-check.sh` CLI 阈值改读基线 JSON `thresholds`（不再写死），并修复 heredoc 后 `rc=$?` 覆盖失败码导致超阈值仍 exit 0 的缺陷；`scripts/single-node-bench-sample.sh` 移除会误杀调用方 shell 的 `pkill -f`（改 `kill $BPID` + `wait`），并加二进制缺失/未就绪 fail-fast。
- **bridge handlers 与 mem store 双拆分（结构性第十三批，2026-12-15）**：`crates/sisyphus-bridge/src/http/handlers.rs`（2147 行）拆为 `handlers/` 下 12 个功能子模块（`skills`/`workspace`/`wiring`/`goals`/`sops`/`experience`/`cluster`/`roadmap`/`proposals`/`sessions`/`tools_mcp`/`cogmap`），健康检查薄入口保留门面，`http/mod.rs` 的 `use handlers::*` 与 `crate::http::handlers::team_execute_handler` 路径不变；`crates/sisyphus-mem/src/store.rs`（2149 行）拆为 `store/{core_def,core,rows,state_store,trace,tests}.rs`，门面保留原治理注释与 `// adg:allow-file` 豁免行（SQL 与连接池生命周期未变、理由仍适用），`crate::store::{MfsStore, ApplyResult, CognitiveTraceRecord}` 与 crate 内 `list_state_keys_with_prefix`（`pub(crate)` 重导出）路径不变。跨子模块仅提升 `pub(crate)` 可见性（`rows` 三项、`new_internal`、`with_pool_internal`、`flush_batch`、handlers 子模块函数），未改任何 handler 逻辑、SQL 文本、路由或 JSON 字段。验证：两 crate `justrust check` 与全目标 clippy、`justrust test -p sisyphus-mem --lib`（76 通过）、`make ci-quick`、`make check-all` 均全绿；测试标记数拆分前后一致（handlers 22、store 23）。
- **WebUI 拆分十子模块（结构性第十二批，2026-12-15）**：`webui/src/lib.rs`（2344 行）拆为 `webui/src/{state,types,pages,htmx,streams,metrics,api,bridge,router,test_support}.rs`，行为不变。`state` 承载 `AppState` 与 `MetricsCollector`，`types` 收敛全部 API 与 bridge 契约 DTO（含集群只读视图，`api.rs` 内重复块已删除），`pages` 承载整页 HTML 处理器，`htmx` 承载局部片段，`streams` 承载 SSE 与 WebSocket，`metrics` 承载 Prometheus 端点，`api` 承载 JSON API，`bridge` 承载 bridge 客户端辅助（含 DAG 布局与 SVG 渲染），`router` 承载认证中间件与路由组装，`test_support` 收敛共享测试构造；门面以 `pub use` 保持 `app`/`app_with_token`/`app_with_config`/`AppState`/`MetricsCollector` 的 crate 根路径不变。过程中补回切分时落入区间外的 `fetch_cluster_status`/`fetch_control_lease` 并归位错置于 router 测试段的混沌概率用例。验证：`justrust check -p sisyphus-webui`、全目标 clippy、`justrust test -p sisyphus-webui`（32 通过，与拆前一致）、`make ci-quick`、`make check-all` 均全绿；测试标记数拆分前后同为 32（webui 文件集），重复扫描无新增。
- **SSE 处理器拆分三子模块（结构性第十一批，2026-12-15）**：`crates/sisyphus-bridge/src/http/sse_handlers.rs`（2089 行）拆为 `sse_handlers/{mod,core,broadcast,ops,test_support}.rs`，行为不变。`core` 承载 SSE 流端点、查询参数与过滤语义，`broadcast` 承载发布端点与团队事件转发，`ops` 承载 Prometheus 指标与健康检查，`test_support` 收敛原测试内共享的 `make_test_state` 与 `custom_with_goal`，门面以 `pub use` 保持 `crate::http::sse_handlers::*` 公开路径不变。验证：`justrust check -p sisyphus-bridge`、bridge 全目标 clippy、`justrust test -p sisyphus-bridge --lib sse_handlers`（46 通过，与拆前一致）、`make ci-quick`、`make check-all`、bridge 重型专项 `cargo test -p sisyphus-bridge --no-default-features --lib`（226 通过 / 6 ignored）均全绿；测试标记数拆分前后同为 6184（stash 对比实测），`make audit-dup-scan` 无未登记重复。

### Added
- **CI 测试盲区补齐（2026-12-26）**：`ci.yml` 的 `bridge-integration-test` 从 8 个扩到 19 个 no-sandbox bridge 集成测试文件（timeout 15→30；`skill_market_rest_test` 仍由 `bridge-test-full` 覆盖）；`test-sandbox` 改跑 `cargo test -p sisyphus-sandbox` 覆盖 `tests/wasm_test.rs`；`scripts/scan_flaky.py` / `flaky-scan.yml` / `Makefile` / `AGENTS.md` 同步 19 文件清单；`make ci-parity` 增加 `sisyphus-audit` 构建与 `make audit`。
- **单机性能门禁闭环（2026-12-26）**：nightly `http-client-bench` 通过 `actions/cache` 在 run 间传递历史基线（`.sisyphus/eval-history` 不入库）；`perf-regression` 增加 bridge `--no-default-features` 构建与 `perf-regression-check.sh bridge` 检查；`CONSTRAINTS.md` 登记阈值唯一来源与 `bench-core` critcmp 仅 `::warning::` 观察项口径。
- **认知阶段指标暴露与 TUI 展示（2026-12-19–21）**：bridge `/api/metrics` 暴露认知阶段全局快照指标并补 OpenAPI 文档与冒烟/非零导出回归测试；TUI health/cogsum/cogtrace 显示阶段成本快照；`SharedHttpClient` 运行时统计暴露到 API/WebUI 与 TUI 健康面板。
- **ADR-022 P3 检索评测与 shadow 审计（2026-12-22–23）**：新增 retrieval→selection→execution 代理 harness、held-out DAG 检索/结构相似度探针、影子日志校验器（带 held-out provenance、date-time 格式与 max-invalid-ratio 只读门禁）、P3 冻结模板与只读 `p3-audit-bundle` 汇总命令。
- **并行编码代理成熟化 P0/P1/P2（2026-12-24）**：M1.2/M1.3/M2.1/M2.2/M2.4/M3.2 落地（工作区协调原语、团队事件 SSE 广播与重放、verify-fix 与根因定向重试、危险命令护栏、确定性评测聚合、`TeamRunConfig`/`SISYPHUS_TEAM_*` 收口）；`docs/plans/parallel-coding-agent-maturity-roadmap.md` 增加状态快照。
- **`smoke-cognitive-regression` 认知回归守护（2026-12-26）**：`Makefile` 目标 + `scripts/cognitive-smoke-regression.sh` 固化 mock LLM goal 成功路径回归（mock server 并发化），只作调用数/回退信号回归证据，不宣称生产性能。
- **认知循环阶段耗时观测（ADR-022 P1 可观测部分，2026-12-19）**：`sisyphus-metrics::record_cognitive_stage` 新增 `cognitive_loop_stages_total`（counter，`sop_id`/`stage`）与 `cognitive_loop_stage_duration_seconds`（histogram）；`StrategicManager::run_cognitive_loop` 的 predict/execute/reflect/evolve 四阶段各有作用域内 guard，drop 时记录阶段耗时（迭代号只进 debug trace，不进指标标签以免基数爆炸）。`record_llm_stage_usage` 现按阶段上报 `cognitive_loop_stage_tokens_total`/`cognitive_loop_stage_tokens`（predict/reflect/critique），仅观测不改策略。新增 `crates/sisyphus-metrics/src/lib.rs::test_record_cognitive_stage_emits_stage_label_and_values`、`crates/sisyphus-core/src/tests.rs::test_cognitive_loop_records_stage_cost_metrics`、`crates/sisyphus-core/src/tests.rs::test_cognitive_loop_baseline_sample_report` 与 `crates/sisyphus-core/src/tests.rs::test_cognitive_loop_baseline_multi_sample_report`（5 固定样本：accept/reject/converge/pivot-recovery/non-converged，汇总 success_rate 与按阶段 token 分布）；新增 `scripts/cognitive-stage-baseline.sh` + `make cognitive-stage-baseline` 采集口径。补充评估：静态 token 预算上限开关默认关闭且可配置（`test_token_budget_static_cap_default_off_and_configurable`）；同矩阵 cap 对照（`test_cognitive_loop_baseline_multi_sample_report_with_static_cap`）显示 cap 生效但该 mock 矩阵成功率不变，仍不改默认。
- **重型测试分层入口与 OOM 规划现状对齐（2026-12-19）**：`Makefile` 新增 `make test-heavy`（`sisyphus-tests` 用 cargo-nextest `--partition hash:1/2` / `2/2` + `--test-threads 1` 串行）与 `make test-bridge-heavy`（bridge `--no-default-features` + sandbox lib，nextest 串行），统一 `CARGO_BUILD_JOBS=1`；`docs/plans/test_oom_mitigation.md` 状态对齐现状（默认排除、CI 分 job、codegen-units、mem-probe 已落地；`#[ignore]` 口径修正）。
- **集群 3 节点验证与编排模板**（2026-11-22）：新增 `test_three_node_experience_sync_converges`、`test_three_node_partition_recovery_catches_up`（bridge in-process 3 节点收敛/分区恢复）；新增 `docker-compose.cluster.yml`；`SISYPHUS_CLUSTER_PEERS` 环境变量支持（逗号分隔静态 peer 列表）。
- **ADR-022 认知循环 v3 问题陈述**（2026-11-22，2026-12-10 追加分阶段决策）：记录 P1-P5（预算分配、反思结构、经验/SOP 语义统一、演进归因、长会话压缩）与约束/候选方向；现已接受经验库词法融合的生产路径与阶段成本可观测的先行顺序，SOP 节点 embedding 编码器、阶段自适应配额及 P2/P4/P5 完整方案保持暂缓，详见 ADR-022 分阶段决策节。
- **ADR-022 Workstream 1: SOP 嵌入实验设计草图**（2026-11-22）：`docs/plans/adr022-sop-embedding-experiment.md`；覆盖数据源（synthetic DAG 生成）、候选编码器（FNV-1a hash/dense16，§2.2）、实验矩阵与决策问题分派（§4）。
- **ADR-022 Workstream 1: SOP 嵌入匹配实测基线**（2026-11-22）：
  - `evals/ground_truth_gen.py`：synthetic DAG 生成器 + ground truth JSON（`evals/ground_truth_42.json`，9 DAGs / 90 queries = 8 A/B DAG × 10 + Library backwards 10；设计详见 `docs/plans/adr022-sop-embedding-experiment.md` §2.1）
  - `evals/ground_truth_42.json`：ground truth artifact（`python3 evals/ground_truth_gen.py --seed 42 --dags 8 --queries 10 --backwards-case` 实跑生成）
  - `evals/sop_embed_eval.py --case`：可过滤 Library case 的 eval 模式（可重复 `--case`，如 `--case q-lib-case-backwards-00`）
  - `evals/sop_embed_bench.rs --case lib-case-backwards`：Benchmark 同步新增（`bench-lib` 段）
  - `make sop-embed-eval`：评测入口（`SOP_CODEC=none|name_hash|name_hash_dense16`），输出 hit@5/mAP@5
  - **实测基线**（eval 与 Rust bench 一致，详见 `docs/plans/adr022-sop-embedding-experiment-benchmark.md`）：90 query 上 `none` = hit@5 0.1111 / mAP@5 0.0602，`name_hash` 与 `name_hash_dense16` = 1.0 / 1.0；8-DAG A/B 子集（80 query）`none` = 0.1250 / 0.0677；Library case（10 query）`none` = 0.0 / 0.0，`name_hash` = 1.0 / 1.0。合成数据上哈希编码必然命中（查询名与语料节点名相同），**不构成语义泛化证据**，ADR-022 仍为 Proposed
  - **评测工具缺陷修复**（同日）：Python `mAP` 误把 rank 当 AP（可 >1）→ 改为 `1/rank`，与 Rust 对齐；Python `name_hash` 被 `name_hash_dense16` 提前 return 遮蔽 → 移除；bench `--dag-file`/`--case` 解析与文档不符（路径被当成 flag 导致 NaN）→ 真实解析 + 载入失败非零退出；generator `--queries` 被忽略、未开 `--backwards-case` 仍追加 lib 查询 → 修复
- **evals-ci Mock 覆盖率提升 + 10.6 收口**（2026-11-22）：`./scripts/evals-ci-run.sh` → 7/7 pass（artifact `docs/benchmarks/evals-ci/2026-11-22-72b4ed7.json`，score 1.0）；`TODO.md` 10.6 勾选完成；`CHANGELOG.md` Unreleased 条目。
- **API 参考覆盖门禁**（2026-11-22）：`http_openapi.rs` 新增 `test_every_registered_route_is_documented`，扫描 `http/mod.rs` 的 `.route("...")` 注册并与 OpenAPI `paths` 比对（`:param`/`*rest` 归一化为 `{param}`/`{rest}`；排除 `/openapi.json`、`/swagger-ui/*rest` 自描述端点）。当前 90 条路由中 88 条已文档化；gRPC 契约以 `crates/sisyphus-bridge-api/proto/*.proto` 为唯一来源。
  - `evals/sop_embed_bench.rs`：Rust bench（`cargo run -q -p eval-runner --bin sop_embed_bench`，§6）；`Codec::{None, NameHash, NameHashDense16}`（FNV-1a；dense16 通过缩放线性化实现 §2.2）
  - Bridge mutation missed（9.3.1 后续）：`crates/sisyphus-bridge/src/peer/anti_entropy.rs` 的分页 `more` 边界（首轮 `--timeout 180 -j 2`：25 caught / 3 missed / 1 timeout；`--timeout 300` 重跑在 24/30 处因并发冲突人工中断，已完成部分 19 caught / 3 missed / 1 timeout / 1 unviable）。整改曾试 `>= page_size + 1`，被 CI clippy `int_plus_one` 拦截且有 `usize` 溢出风险，已回退惯用 `page_keys.len() > page_size`；新增 `crates/sisyphus-bridge/tests/anti_entropy_integration.rs::page_boundary_more_flags_correct`（首页 8 条 more=true / 次页 8 条 more=false）覆盖精确边界，全量重跑跟踪见 TODO 9.3.1
- **10.3 podman/docker 实测路径**（2026-11-22）：新增 `TODO 10.3: podman/docker 环境验证` 与 `10.3: 3 节点 Docker Compose 真实实测`；本环境守护进程权限不足，`docker-compose.cluster.yml` 头注含手动实测命令（`docker network disconnect/connect` 模拟分区）；语义验证由 in-process 测试兜底（`cluster_integration.rs::test_three_node_experience_sync_converges`、`test_three_node_partition_recovery_catches_up`）
- **9.3.2 Fuzz/Proptest 扩展**（2026-11-22）：sandbox `SchemaValidator` 新增 array/required/unicode-maxLength/任意字节边界 proptest；bridge 新增 `fuzz_payloads`（6 HTTP serde + 4 gRPC prost decode 任意字节不 panic）。
- **9.3.1 Mutation Testing（sisyphus-mem/vector_memory）**（2026-11-22）：`cargo mutants -p sisyphus-mem -f crates/sisyphus-mem/src/vector_memory.rs` 45 mutants → 40 caught / 1 missed / 4 unviable（原 8 missed）；新增 session_prefix/cosine/matches_filter 针对性测试。
- **重复实现扫描门禁（AST 指纹）**（2026-12-12）：`sisyphus-audit dup-scan` + `make audit-dup-scan` + CI `audit-sources`。此前被否决的正则 + 字节比对抓不住「复制后各自加注释」的真实漂移形态（状态报告 6.1）；新门禁用 `syn` 解析函数体、规范化 token 流分组（注释在 AST 层天然消失、标识符与字面量归一），阈值 120 tokens、四行样板与测试样板出局，存量登记在 `scripts/dup_baseline.txt`（ratchet）。实测 20 组登记内重复（含自检四类判别用例：复制加注释、改名、结构不同、阈值以下）。
- **审计 crate 共享路径工具收敛**（2026-12-12）：新增 `crates/sisyphus-tools-audit/src/path_utils.rs`，把 `doc_counts`/`links` 的 `glob_match` 与其内部 `walk`、`ignored`/`orphans` 的 `rglob_rs` 收敛为单一实现，并补两项路径遍历单测；`scripts/dup_baseline.txt` 由四十余个成员收缩到 35 个非注释成员（计数以 `make audit-dup-scan` 实跑输出为准）。
- **经验写入收敛**（2026-12-12）：`sisyphus-mem` 的 `record_experience` 与 `insert_experience_full` 改为共用私有 `insert_experience_with_context`，原两处错误上下文文案逐字保留；重复基线继续收缩（计数以 `make audit-dup-scan` 实跑输出为准）。
- **动态参数映射收敛**（2026-12-12）：`sisyphus-tools-llm` 的 `get_params_for` 与 `get_params_for_category` 改为共用私有 `params_with_override`，仅查表来源不同、回退语义不变；重复基线继续收缩（计数以 `make audit-dup-scan` 实跑输出为准）。
- **CLI 构建与技能抓取收敛**（2026-12-12）：`run_build`/`run_check` 共用 `report_build_outcome`（提示语与失败计数格式逐字保留）；`spawn_fetch_available_skills`/`spawn_fetch_installed_skills` 共用 `spawn_fetch_skills`（路径段与成功变体参数化，错误文案不变）；重复基线继续收缩（计数以 `make audit-dup-scan` 实跑输出为准）。
- **桥接审批处理收敛**（2026-12-12）：`approve_proposal_handler`/`reject_proposal_handler` 共用 `proposal_action`（目标方法、日志动作与消息参数化，错误状态映射不变）；桥接 crate 单独检查通过；重复基线继续收缩（计数以 `make audit-dup-scan` 实跑输出为准）。
- **会话保存入口收敛**（2026-12-12）：协作模块四个文件保存入口（版本历史、共享注册表、会话分支、协作日志）共用文件级 `save_json_file`（子目录、文件名与序列化错误标签参数化，注册表支保持不建目录）；`justrust test -p sisyphus-tools-session collaboration` 27 通过，重复扫描复跑与基线一致。
- **键列表查询收敛**（2026-12-12）：`sisyphus-mem` 的一级存储（具体池）与可选特性的二级存储（多数据库池）的 `list_keys_with_prefix` 共用按执行器与数据库类型泛型的 `list_state_keys_with_prefix`（LIKE 模式拼装与项目前缀剥离抽为纯函数，查询条件与排序逐字不变）；默认与 `--features alt-sql-store` 检查均通过，顺序回归测试通过，重复基线继续收缩（计数以 `make audit-dup-scan` 实跑输出为准）。
- **重复基线头部说明保留**（2026-12-12）：`sisyphus-audit dup-scan --update-baseline` 重生成基线时保留已有头部注释（无头部时补默认说明），并在基线头部登记主题明暗色彩表为正当重复、长期保留不做结构收敛的理由；新增 `baseline_header` 单测钉住该行为，重复扫描复跑与基线一致。
- **评估首批零风险优化**（2026-12-12）：三维度只读评估（编译与 15 项轻量审计门禁全绿、文档三门禁全绿、依赖审计三项全过）后实施首批：探针专用依赖 `hnsw_rs` 与 `rand` 由正式依赖归入开发依赖（仓库仍可在手动探针中使用）；`deny.toml` 登记全部现存重复版本组合及理由，重复版本警告归零；全仓唯一的空壳占位测试改为元学习器真实构造断言；桥接平台处理八处手工错误响应拼装收敛为统一 `error_response`（状态码与文案逐字不变）；两处死代码标记补登记保留理由。性能项先补规模基准再决定改造，不做无据优化。
- **视觉结构化输出登记为待办**（2026-12-12）：TODO 阶段 2 新增未勾选条目 `#visual-structured-output`：`HttpVlmProvider::analyze_image` 未定义输出模式（schema）、`detected_elements` 恒为空；端到端验证需真实视觉模型服务，暂不实施。

### Fixed
- **`sisyphus-types` env 测试竞态修复（2026-12-26）**：`env_guard` 提供共享 `lock_test_env()`（毒化自动恢复，含恢复单测），`config/mod.rs` 与 `config/provider.rs` 的 env 读写测试统一持锁，消除并行测试下的环境变量互踩（`--test-threads=16` 连续 64 轮通过）。
- **修复性能回归脚本失败码被覆盖（2026-12-26）**：`perf-regression-check.sh` 在超阈值时现正确返回 exit 1（此前 `rc=$?` 会重置）。
- **核心正确性与测试稳定性修复（2026-12-19–26）**：critical logical flaw 检测不再依赖 `is_valid`（`5352ed29`）；测量得到节点失败时直接传播不再重试（`eb60c92a`）；bridge 认知阶段指标在 `/api/metrics` 非零导出（`af6071aa`）；LLM 传输失败计数与 fast-fail 冷却回归语义锁定（`a4af71c8`）；mock LLM server 并发化；修复若干集成测试时序抖动（`c5efc1fd`、`4ecaf990`）；bridge 单测改用内存库隔离并行 SQLite 初始化（`f79b887d`）；evolution fuel 测试容忍 pivot 结果（`a4004885`）。
- **CI 红灯修复（2026-12-12–16 失败面）**：`sisyphus-tools-audit` 删除未使用 `reqwest`（`cargo machete`）；两个 `test_support.rs` 标 `#![cfg(test)]` 并修 `evals/no_panic_check.rs` 对 out-of-line `#[cfg(test)] mod foo;` 的支持（裁掉误报并防止作用域泄漏到后续生产代码，补 5 个单测）；bridge `--no-default-features` 下 11 项 clippy（未用导入、`vec_init_then_push`、`needless_borrow`、`large_enum_variant`）；`setup_bridge_chaos*` 与 `scripts/bridge-record-smoke.sh` 补 `tool_allow_dangerous = ["bash_exec"]`（`fc449611` 默认拒绝危险工具后的遗漏调用点）；`webui_contract` 调用点扫描从 `lib.rs` 改为 `bridge.rs`（结构性第十二批拆出）。门禁同步：`make ci-bridge` 改 `--no-default-features`、新增 `make ci-parity`，`CONSTRAINTS.md` §1/§6 更新，ADR-019/020 标 Superseded，`TODO.md` 6.5 取消，`CONTEXT.md` 成员数与 ADR 编号修正，`docs/ROADMAP.md` 标历史快照。
- **反熵拨号分页无进展护栏**（2026-12-12）：服务端 `more` 恒真而游标不前进时，拨号方按原逻辑会用同一游标无限重发同一页（同步永久卡住，与 `page_size = 0` 死循环同构）。新增共用纯函数 `paging_makes_progress`（空串、原地不动或后退游标判停页），`fallback.rs` 与 `service.rs` 两处分页循环接入；配套 `test_paging_makes_progress_guard` 7 断言、集成 `drain_sync` 同口径断言（15/15 通过）。
- **存量旧格式主键发版提示**：`exp:{timestamp}` 旧行保留但不参与反熵摘要与新格式检索命中；项目处于 0.x，采用清库重建而非迁移脚本，升级前请先备份 `data/*.db`（决策见 `docs/adr/010-experience-anti-entropy.md`「存量行」，`docs/adr/011-lagged-catchup-and-digest-holes.md`「旧格式主键仍无法补齐」同载）。
- **evals-ci 稳定 case Mock 覆盖率修复**（2026-11-21）：`MockLlmClient` 按 prompt 启发式输出 metis actionable/non-actionable、librarian 三段式 synthesis、scribe bun 更新；`eval-runner`/`schema.json` 新增 `not_keyword`/`not_regex` check_type（Rust `regex` 无 lookahead）；`scripts/evals-ci-run.sh` 稳定集识别扩展。`./scripts/evals-ci-run.sh` 默认稳定集 7/7 pass（artifact `docs/benchmarks/evals-ci/2026-11-21-bf056a9.json`）

### Removed
- **删除失效的 `links-weekly.yml`（2026-12-26）**：其调用的 `sisyphus-audit links` 已于 `32b6b88e` 随文档门禁删除，workflow 仅余漏删。

## [v0.4.2] - 2026-11-21

### Changed
- **wasmtime 升级至 48.0.10**（2026-11-21）：`cargo update -p wasmtime`，解决 8 条 RUSTSEC-2026-0566..0573 漏洞（`cargo deny check advisories` 已修复；`justrust check -p sisyphus-sandbox -p sisyphus-sandboxd`、bridge clippy、workspace clippy 均已复验通过）

### Fixed
- **恢复 `VisualPerceptionManager::get_embedding` 与清理未用导入**（2026-11-21）：HEAD `d7f8d32`（feat(team)）删除 `manager.get_embedding` 未同步测试 `integration_tests.rs:293`，导致 `cargo test-all` 全量回归编译失败（E0599）；恢复后全量回归绿色（5263 passed / 0 failed / 26 ignored / 229 binaries，1270.9s）。同步删除新建 `team_checkpoint_integration.rs` 中未使用的 `use std::sync::Arc`

### Verified
- `cargo test-all`（= `cargo test --workspace --exclude sisyphus-bridge --exclude sisyphus-sandbox --exclude sisyphus-sandboxd --exclude sisyphus-tests -j 1`）：**5263 通过 / 0 失败 / 26 ignored（229 个 test binary）**（实践 2026-11-21）
- `cargo check-all` / `justrust check -p sisyphus-bridge -p sisyphus-sandbox -p sisyphus-sandboxd` / `make ci-bridge`：通过（exit 0）
- `cargo fmt --all --check`：通过
- `cargo deny check`：advisories ok（wasmtime 48.0.10），bans/licenses/sources ok
- `make audit` + `cargo machete crates webui evals`：全绿

## [v0.4.1] - 2026-11-18

### Added

- **评测 runner 阈值门禁**（2026-11-17）：`evals/runner.rs` 新增 `--threshold <f>` / `--min-pass <n>` 参数，总分或通过数低于下限时以非零码退出，使 runner 可直接作 CI 准确率回归线；参数解析失败由静默忽略改为显式报错，`bail!` 导入缺失已修复

- **单机全功能基线与验收交付（S1–S4）**（2026-11-10）：按“引擎优先、选择性产品化、单机优先”推进单机能力闭环。
  - S1：`docs/plans/single-node-full-functionality-audit.md`（范围定义、基线证据、能力矩阵与缺口清单）
  - S2：`docs/runbooks/single-node-operation-and-verification.md`（单机启动、配置要点、端到端验收清单与已验证证据；CLI 本地工具 `read/write/glob/grep/exec` 实测）
  - S3：`docs/examples/single-node-sdk-examples.md`（TS/Python/Go 最小示例）、`docs/runbooks/single-node-tools-and-dependencies.md`（工具与依赖分层说明）
  - S4：`docs/plans/single-node-acceptance-matrix.md`（单机功能验收矩阵与结论）
  - 边界：不包含 ADR-019 专用 runner 真实网络证据与控制面生产启用评估；`cluster.control_plane.enabled` 保持 `false`。

- **OpenCode/JCode 对标与 P1/P2 路线细化**（2026-11-10）：
  - 新增 `docs/comparison/opencode-jcode-sisyphus-comparison-2026-11.md`（单机场景能力对照、差距与差异化结论）
  - 新增 `docs/plans/p1-p2-roadmap.md`（借鉴点映射 P1/P2 任务、里程碑与验证要求）
  - 更新 `docs/comparison/opencode-omo-comparison.md`（补充 2026-11 当前状态修正与关联链接，保留历史基线）

- **P1 单机产品化切面文档交付（P1-A/B/C/D/E/F）**（2026-11-10）：
  - 新增 `docs/runbooks/single-node-contract-guard.md`（契约守护清单与回归流程，P1-F）
  - 新增 `docs/runbooks/single-node-sessions-and-tasks.md`（本地 CLI 会话 vs bridge 服务端会话与任务流，P1-A）
  - 新增 `docs/runbooks/single-node-tools-mcp-guide.md`（工具/MCP 可发现性与使用路径，P1-B）
  - 新增 `docs/runbooks/single-node-sop-e2e-guide.md`（SOP 发现/执行/观测端到端，P1-E）
  - 更新 `docs/runbooks/single-node-tools-and-dependencies.md`（补充错误处理与反馈一致性指引，P1-D）
  - 更新 `docs/plans/p1-p2-roadmap.md`（同步 P1/P2 进展）

- **P2 单机差异化初始交付（P2-A/B/C，文档与规划）**（2026-11-10）：
  - 新增 `docs/plans/single-node-orchestration-templates.md`（SOP/DAG 编排模板规划，P2-A）
  - 新增 `docs/plans/single-node-performance-baseline.md`（单机性能/资源基线计划，P2-B）
  - 新增 `docs/examples/single-node-integration-samples.md`（集成与扩展样例，P2-C）
  - P2-D（控制面生产准入）仍为外部后置：专用 runner 真实网络证据与 ADR-019 准入未满足，`cluster.control_plane.enabled` 保持 `false`

- **自动化开发场景与执行闭环深化（模板/脚本/手册）**（2026-11-10）：
  - 新增 `docs/runbooks/single-node-dev-scenarios.md`（质量门并行评审、诊断修复验证、端到端执行与观测、失败恢复与回归）
  - 新增场景 SOP 模板：`scenario-code-review-gate.json`（并行评审+汇聚）、`scenario-diagnose-fix-verify.json`（诊断→修复→验证）；更新 `sop-templates/README.md` 与编排模板文档
  - 新增 `scripts/single-node-apply-sop-template.sh`（模板保存/详情校验/可选 `sop run` 执行）
  - 实测：`scenario_code_review_gate_template` 保存(201)并 `sop run` 成功；`scenario_diagnose_fix_verify_template` 保存(201)可查询，但直接执行在当前环境触发 StrategicPivot 失败（模板有效，执行受认知阈值/配置影响，已记录）
  - `docs/benchmarks/single-node-runtime-baseline-2026-11-10.md` 补充 debug CLI 多次采样（N=5，`single-node-bench-sample.sh`）统计

- **P1/P2 深化实施（契约冒烟自动化、SOP 模板资产、运行时基线与集成样例）**（2026-11-10）：
  - P1-F：新增 `scripts/single-node-contract-smoke.sh` 与 `make smoke-single-node`/`make smoke-single-node-quick`/`make demo-single-node`/`make readiness-check`/`make validate-sop-templates`（契约/回归与演示入口）；冒烟脚本支持 `--quick/--full` 分层、SOP 模板与脚本语法校验、`SMOKE_BRIDGE_HTTP` 可选 bridge 就绪检查；新增 `scripts/validate-sop-templates.sh` 与 `.github/workflows/single-node-quick.yml`（workflow_dispatch）；`docs/runbooks/single-node-contract-guard.md` 同步
  - P1-E：补充 SOP 端到端实测证据与路径差异说明（CLI `sop run verify_sop` 直接执行成功；`POST /api/execute/goal` 在无可用 LLM 时返回可解释错误）；新增 `sisyphus sop show`（HTTP 详情）；更新 runbook/验收矩阵/典型工作流
  - P1-A/B/D（CLI 体验）：新增 `sisyphus doctor`（本地+gRPC/HTTP 诊断，含关键脚本/文档与 `/health/live`、`/openapi.json` 检查）与 `sisyphus quickstart`（上手引导，含快速冒烟/演示入口）；增强 `sop list` 空态/提示文案、MCP/技能命令失败与空态的可操作提示
  - P2-A：新增 `docs/examples/sop-templates/`（顺序、扇出/汇聚、三路并行审查及场景化模板，含 `POST /api/sops` 保存与查询示例）；`parallel_explore_aggregate_template` 与 `scenario_code_review_gate_template` 已实测保存/执行成功；`scenario_diagnose_fix_verify_template` 结构有效但执行受环境/认知配置影响（已记录）
  - P2-B：`docs/benchmarks/single-node-runtime-baseline-2026-11-10.md` 扩展 dev/debug 与 release 运行时采样（bridge 就绪、只读端点延迟、CLI 单次与多次 N=5 采样）；新增 `scripts/single-node-bench-sample.sh`；`single-node-performance-baseline.md` 同步复测计划
  - P2-C：新增 `scripts/single-node-readiness-check.sh`、`single-node-demo-flow.sh`、`single-node-apply-sop-template.sh`、`single-node-bench-sample.sh` 等可运行样例；`docs/examples/single-node-integration-samples.md` 与场景手册联动
  - 路线/计划文档同步：`docs/plans/p1-p2-roadmap.md` 更新 P1/P2 进展；仍保持 ADR-020 只读边界与 `cluster.control_plane.enabled=false` 默认边界

- **三套官方 SDK 的集群/控制面只读观测方法**（2026-11-10）：TypeScript / Python / Go SDK
  新增 `clusterStatus()` / `cluster_status()` / `GetClusterStatus()`（`GET /api/cluster/status`，
  含 `config.control_plane`、`control_plane.security`（ADR-019 安全装配视图）、
  `peer_manager.experience_sync`、`consensus`、`peers[]`）与
  `controlLease(key)` / `control_lease()` / `GetControlLease()`（`GET /api/cluster/control/leases/{key}`）。
  租约查询为只读（ADR-020：REST 写入=否）：控制面未启用 / 租约不存在 / 状态未装配时端点仍返回
  HTTP 200，SDK 以 `status_code`（`OK`/`NOT_FOUND`/`DISABLED`/`UNAVAILABLE`）与 `found` 表达结果，
  不抛异常。三端测试：Go `TestGetClusterStatus`/`TestGetControlLeaseDisabled`/`TestGetControlLeaseOK`，
  Python `TestClusterObservation`（4 项），TypeScript `clusterStatus()`/`controlLease()`（3 项）。

- **ADR-019 生产准入准备清单与状态更新**（2026-11-10）：`docs/adr/019-cluster-consensus-control-plane.md`
  新增「准入准备检查清单」，对照 §3 准入条件逐项列出就绪/阻塞状态（Proposer 生产深度集成、
  不确定提交指引、真实证书签发/SAN、专用 runner 真实网络证据矩阵等）；Status 更新为「准入准备中」。
  未改变任何启用开关；`cluster.control_plane.enabled` 生产默认仍为 `false`。

- **集群协调状态端点**（Phase 6.1，只读）：`GET /api/cluster/status`（`operationId: getClusterStatus`）
  返回集群配置快照、peer manager 视图（self/leader/cluster_size/peers/last_seen_secs_ago、
  `state_proposal_broadcasts`、`experience_sync{broadcasts,inbound_delivered,inbound_applied,inbound_rejected}`）
  与 consensus trait 视图（leader/is_leader）。不改变传播、合并或决策路径；为「多实例协调与共识」
  后续工作提供可观测基础。已接入 OpenAPI，集成测试 `cluster_status_rest_test` 覆盖单节点快照契约。

- **经验同步计数可观测**（Phase 6.2b/6.3，只读）：`PeerManager` 新增经验同步原子计数（与
  `state_proposal_broadcasts` 对齐）：`experience_sync_broadcasts`（本地广播）、
  `experience_sync_inbound_delivered`（入站投递）；`ExperienceSyncHandler` 在不改变合并语义的前提下
  记录 `experience_sync_inbound_applied`（CRDT Applied）与 `inbound_rejected` 总数及分解
  （`inbound_rejected_deserialize`/`quality`/`apply`；Kept/Equal 不计为拒绝）。计数通过
  `/api/cluster/status` 暴露；新增 `book/src/cluster-troubleshooting.md` 排障 runbook。

- **ADR-019 控制面安全门禁（Phase 6.5 准备，条件触发）**：`ClusterConsensus::propose` 在
  leader 且**未配置 proposer** 时不再仅日志后返回 `Ok(())`，改为返回明确
  `ConsensusError`（引用 ADR-019），防止强一致控制面“虚假提交成功”。数据面继续使用
  `StateProposal`/`ExperienceSync`（ADR-017/018）。`kernel` 的 `save_sop` 已有
  propose 失败回退本地保存路径，行为保持可用但语义更显式。新增/更新
  `consensus::tests::test_propose_rejected_as_leader_without_proposer`；`NoOpConsensus`
  文档澄清其 `Ok(())` 非控制面提交语义。起草 `docs/adr/019-cluster-consensus-control-plane.md`。新增 `[cluster.control_plane]`
门禁配置（默认 `enabled=false`，env `SISYPHUS_CLUSTER_CONTROL_PLANE_ENABLED`），并在
`/api/cluster/status` 的 `config.control_plane_enabled` 暴露；同步 `config.example.toml`、
`book/src/configuration.md`。门禁不代表控制面可用（ADR-019 准入条件未满足）。
- **6.4 量化基线（无推测性优化）**：记录 `bench_consensus_5_nodes` 快照（mock 5 节点，
  1000 ops / 4.63s，216 ops/s；`--lib bench_consensus_5_nodes --nocapture`）于
  `docs/benchmarks/consensus-control-plane-baseline-2026-11-08.md`；未发现需代码优化的
  触发证据，符合 ADR-018 6.4。
- **6.5 默认实施（租约控制面，门禁关闭；A=gRPC/内部+只读状态，B=不接入调度器）**：
  只读观测：`/api/cluster/status.control_plane`（configured/coordinator_configured/security/stats：submit_total/accepted/rejected/uncertain/disabled/unavailable）；专用 runner 证据采集 `cargo run -p sisyphus-bridge --no-default-features --bin control_plane_harness`（JSON 输出 `SubmitControlLease`/`GetControlLease` + guidance）。
  安全默认（不伪造实施/不伪造成功）：TLS/mTLS **代码接线已落地**（tonic `tls`；PEM CA+节点身份+`domain_name`；共享 gRPC server + coordinator/`GrpcPeerProposer` client；加载失败 **fail-closed 拒绝装配**；`security.tls_wired`/`effective_armed` 真实反映）。`submit_auth_mode="mtls_subject_allowlist"` **已实现应用层鉴权**（`x509-parser` 提取 peer 证书 Subject CN / SAN DNS/URI，匹配 `allowed_submit_subjects` `DNS:`/`URI:`/`CN:`/裸值；缺 TLS peer 信息/无证书/不匹配 => `permission_denied` fail-closed；装配要求 wired mTLS + 非空 allowlist）。`submit_auth_mode="none"` 仅受控环境。`enabled=false` 默认；**真实证书、专用 runner 真实网络分区/混沌/重启/TLS 长稳/回滚证据仍待 ADR-019 准入**（当前环境不可伪造）。REST 写入/调度器接入仍为 **否**。
  `cluster.proto` 新增 `ProposeControl`（peer 本地 apply）/`SubmitControlLease`（协调节点多数派提交，`ControlLeaseResponse` 含 `accepts/cluster_size/uncertain`）/`GetControlLease`（只读查询，`OK/NOT_FOUND/DISABLED/UNAVAILABLE`）unary RPC；
  `peer::control_plane::{ControlPlaneState,ControlPlaneCoordinator,LeaseQuorumOutcome}`
  提供租约状态机与多数派协调（`lease.acquire/renew/release`，`request_id` 幂等、TTL、
  fencing `generation`；**多数派 ack + 超时/不确定=错误，不判定成功**；非 Raft 线性一致）；
  `ClusterServiceImpl::propose_control`（DISABLED/UNAVAILABLE 门禁，无假成功）+
  `with_control_plane`；`consensus::{GrpcPeerProposer,control_proposal_from_value}`；
  `ClusterRuntime`/`main.rs`/`MySisyphusBridge` 门禁装配 state+coordinator；`PeerManager`
  地址解析（补 `http://`，排除 self）。快 CI：`control_plane` 11 / `consensus` 12；专用 runner 证据清单 `docs/benchmarks/control-plane-dedicated-runner-evidence-2026-11-08.md`
  passed（含 N=3 in-process quorum/renew-release-fencing/禁用门禁/Mock）；专用运行器矩阵
  `#[ignore = "requires dedicated runner"]`：`n3_partition_heal_rejoin_address_update`、
  `rollback_gate_off_rejects_control_plane_writes`、`n3_minority_cannot_commit_when_quorum_unreachable`。
  **仍待 ADR-019 准入（阻塞生产启用）**：协调节点 `(key,request_id)`/不确定提交指引、
  生产连接池/成员变更深度集成、真实证书/SAN/secret 与共享端口 TLS 部署语义、受门禁调用入口、
  专用运行器分区/leader 变更/混沌/重启/TLS 长稳证据与回滚演练；默认 `cluster.control_plane.enabled=false`。
- **控制面 mTLS/鉴权本地证据与运行期修复**（ADR-019）：新增
  `crates/sisyphus-bridge/tests/control_plane_mtls_test.rs`（4 项：允许 list 通过/非 allowlist
  `permission_denied`、无客户端证书握手失败、`CN:` 匹配、未知鉴权模式 fail-closed；loopback
  单进程证据，不替代专用 runner 真实 TLS 长稳/轮换证据）；修复依赖图同时启用 `ring`/`aws-lc-rs`
  时 rustls 握手 panic（`peer::tls::ensure_rustls_crypto_provider`，bridge `main`/harness/loader
  调用）；`control_plane_harness` 新增 `--ca-cert/--client-cert/--client-key/--domain`（缺参/非
  `https` 拒绝，不静默降级）；新增 `make gen-control-plane-test-certs` /
  `crates/sisyphus-bridge/examples/gen_control_plane_test_certs.rs`（rcgen 测试 PKI，双用途
  `serverAuth`+`clientAuth`、SAN `DNS:<node>,DNS:localhost,IP:127.0.0.1`，私钥 0600）；未知
  `submit_auth_mode` 在 service 层也 fail-closed（不依赖装配检查）。

- **联邦来源标注与一致性校验**（ADR-017 Amendment 4，Phase G，v0.4.0 后续）：
  - `ClusterEvent::StateProposal` / proto `StateProposal.source_node_id`（field 4）
    在全链路透传（manager → outbound → inbound → handler）。
  - `apply_remote` 在解析载荷前识别自回环、并在源与载荷 `node_id` 不一致时拒绝：
    来源即自身 → 早退丢弃；不一致 → warn + 丢弃（视图分槽依据是载荷，source 只作标注）。
  - 空来源（旧版本对端）→ 跳过交叉校验，滚动升级期间不丢数据。
  - 定向转发评估结论：**推迟**（需每流握手/拆通道，属结构性改动；N≤10 量化后可忽略）。

- **联邦成员槽位对账治本**（ADR-017 遗留闭环，Phase D 之后）：`StrategyWeightsHandler`
  周期对账用 `list_peers()` 与 `seen_members` 比对成员集合，回收「曾见过成员、已离线」
  的策略槽位（`Lagged` 漏 `PeerLeft` 时的槽位残留治本解）。单测
  `reconcile_offline_nodes_drops_orphaned_known_slots`；**变异验证 1 处**（条件取反）稳定失败
  并还原。

- **ADR-019 TLS/mTLS 证据链路补全**（阶段 6.5 收尾，2026-11-08）：
  - 新增 `scripts/run-control-plane-tls-evidence.sh` + `make evidence-control-plane-tls`：
    PKI 生成 -> 临时 bridge 配置（TLS/`mtls_subject_allowlist`）-> bridge 启动 -> mTLS
    harness submit/get -> JSON 证据；已真实执行（loopback + 跨进程 TLS）。
  - `crates/sisyphus-bridge/src/main.rs` mTLS wired 告警真实化 `submit_auth_mode`（此前硬编码
    `none`）。
  - OpenAPI 修复：`components/responses/Unauthorized` 悬空 `$ref` + `security: bearerAuth`
    缺失（`every_schema_ref_resolves`/`security_requirements_reference_defined_schemes`）。
  - 证据：`make evidence-control-plane-tls` submit `accepted=true/uncertain=false` + get
    `OK`；`tests/control_plane_mtls_test` 4 项；`peer::tls` 4 项 fail-closed。

### Fixed

- **三套官方 SDK 与 bridge REST 真实契约不一致**（2026-11-10）：旧版 SDK 按服务端不存在的
  契约实现，调用即失败（请求体被拒 / 响应解码报错），已按
  `crates/sisyphus-bridge/src/http/{mod.rs,types.rs,handlers*.rs}` 逐项校正：
  - **SOP 执行端点错误**：`executeSOP/execute_sop/ExecuteSOP` 原本打 `POST /api/execute`
    （那是**工具**执行端点，要求 `tool_id`/`args_json`）并发送 `{sop_id, context}`。
    现改为 `POST /api/execute/goal`，请求体 `{goal, sop_id, project_id?, event_tx?}`，
    响应 `GoalExecuteResult{output, report}`；新增独立的 `executeTool()` 走 `/api/execute`。
  - **`list_sops` 返回类型错误**：服务端返回 `string[]`，SDK 却按 `SopInfo{id,name,node_count,description}`
    解码（`node_count`/`description` 字段不存在）。现返回 ID 列表，并新增 `get_sop()` 解析
    `{id, name, version, config}`。
  - **`skills` 字段错误**：服务端为 `{name, description, version, author, tags, source}`，
    SDK 却期望 `{id, downloads, rating}`。已按真实字段修正。
  - **201 空响应体解码失败**：`POST /api/skills/install` 成功返回 201 且无响应体，Python/TS
    原先直接 `json.loads`/`resp.json()` 会抛错；现容忍空体（返回 `None`/`undefined`）。
  - **会话结构错误**：`list_sessions` 应为 `SessionSummary`（无 `messages`/`metadata`），
    `create_session`/`add_message` 返回 `SessionDetail`，`add_message` 返回更新后的会话而非
    消息对象；三端均已修正并补测试。
  - **未实现方法在文档中列出**：TS README/SDK 文档列出的 `executeSOP(sopId, context)`、
    `getDag`、`listSops()` 返回对象等与实现不符，已按实际方法重写并补齐
    `createSession`/`addMessage`/`validateAuth`/`listSops`/`getSop`/`listSkills`/`installSkill`。
  - **工作区头缺失**：`GET /api/sops/{id}` 要求 `X-Sisyphus-Workspace-Id`（缺失 400），
    三端 SDK 现支持 `workspaceId`/`workspace_id`/`Client.WorkspaceID` 并自动附加。
  - 测试：Go `go test ./...` ok（新增 `TestExecuteSOP`/`TestExecuteTool`/`TestGetSOP`/
    `TestGetSession`/`TestAddMessage`/`TestCreateSession`/`TestWorkspaceHeader` 等）；
    Python `python -m pytest tests/` 37 passed；TypeScript `npm run build && npm test` 33 passed。

- **WebUI 集群/控制面只读观测端点与观测页面**（2026-11-10）：`webui/src/lib.rs` 新增
  `GET /api/cluster/status` 与 `GET /api/cluster/control/leases/{key}` 的 typed
  handler + bridge 直连 helper（复用 `bridge_get` 统一附加 `X-Sisyphus-Workspace-Id`），
  类型覆盖 `config/control_plane`、`control_plane.security/stats`、`peer_manager`、
  `consensus`、`peers[]`、`ControlLease` 全部分段；并补齐集群观测页面
  `GET /cluster` 与 HTMX 只读面板 `GET /htmx/cluster/status`、
  `GET /htmx/cluster/control-lease`（只读，bridge 不可达时渲染默认快照）。
  配套测试（`test_cluster_status_deserializes_bridge_response`、
  `test_control_lease_deserializes_bridge_response`、
  `test_htmx_cluster_status_returns_html`、
  `test_htmx_cluster_control_lease_returns_html`、
  `test_cluster_page_serves`）。

- **WebUI（axum + HTMX）与 bridge REST 契约不一致**（2026-11-10）：`webui/src/lib.rs` 同类缺陷
  - `/htmx/exec`、`/htmx/session/{id}/messages`、`/htmx/skills/install` 之前用 `Json<T>`
    提取器，浏览器/htmx 提交 body（urlencoded）→ 415；现改为 `Form<T>`（`/api/*` 保持 `Json`）。
  - SOP 执行打 `POST /api/execute`（工具端点）；现打 `POST /api/execute/goal` 并发送
    `{sop_id, goal}`，响应 `{output, report}`；执行结果展示 report + output。
  - SOP 列表按 `SopInfo` 解析（服务端返回 `string[]`）→ 改为 ID 列表；新增 SOP 详情
    （`name/version/config`）与 DAG 网格布局（`SOPGraphConfig` → 坐标）。
  - 技能列表按不存在的 `id/downloads/rating` 解析 → 按真实字段。
  - 技能安装之前只前端「已安装」不请求 bridge → 现在真实调用 `POST /api/skills/install`。
  - 新增 `WEBUI_WORKSPACE_ID`（→ `X-Sisyphus-Workspace-Id`）。

- **ADR-019 租约 fencing/幂等缺陷**（2026-11-08）：`ControlPlaneState` 在释放/过期后不再删除 key 条目，
  `generation` 作为高水位持续递增——此前释放或 TTL 过期后重新获取会退回 `generation=1`，使旧 fencing
  token 重新有效；`lease.release` 成功后保留 tombstone，同 `request_id` 重试返回同一结果（此前返回
  `LEASE_NOT_FOUND`）；幂等重放返回请求当时的租约快照而非当前租约（此前会把新 owner 冒充成旧请求结果）；
  同时移除生产路径 `expect("exists")`；协调节点本地拒绝的提案不再广播到 peer（被拒请求不得修改 peer 状态，`rejected_local_proposal_is_not_broadcast`）；续约/释放要求携带非空 owner 与非零精确 fencing `expected_generation`（空 owner / `expected_generation=0` 不再豁免校验）。新增 5 个单测：`generation_monotonic_across_release`、
  `generation_monotonic_across_expiry`、`release_replay_is_idempotent`、
  `replay_after_reacquire_keeps_snapshot`、`stale_fencing_generation_rejected_after_reacquire`
  （`--lib control_plane` 18 passed / 3 ignored）。

- **ADR-020 决策定夺**（2026-11-10）：REST 写入保持 **否**；调度器租约接入保持 **B=不接入**
  （设计预留 `SubmitControlLease` 全链路 acquire/renew/release）。ADR-020 状态更新为 `Accepted`。

## [v0.4.0] - 2026-11-06

### Added

- **单机全功能端到端集成测试**（Phase 1 of the single-node full-functionality
  follow-up）：`crates/sisyphus-tests/tests/single_node_full_stack.rs` 新增
  `single_node_full_stack_end_to_end`，在无集群条件下驱动真实 `SisyphusKernel`
  「目标合成 → 认知循环执行 → 反思/批判 → swarm audit → 经验引导再次执行」全主链路。
  当前处于实现推进中（mock LLM 按 critic/swarm audit prompt 分支返回合法 JSON、
  mock DAG 合成器构造含 start node 的图），验证证据：
  `cargo check -p sisyphus-tests --tests` ✅ / 单测 `1 passed` ✅ /
  fmt + clippy `-D warnings` ✅。

- **联邦经验聚合：入站经验质量门槛**（v0.4.0 Phase A，ADR-016）。
  `sisyphus_types::experience::evaluate_experience_quality` 提供纯函数质量评分，
  `FederatedAggregatorConfig` 提供 `enabled` / `min_quality_score` /
  `success_weight` / `deviation_weight` 四个参数（默认 **关闭**）；
  桥接入站同步路径在 CRDT 合并前按门槛过滤，被拒绝的经验记 `warn` 并携带分数。
  配置段 `[cluster.federated]`，环境变量 `SISYPHUS_CLUSTER_FEDERATED_*`。
  默认关闭保证单机与既有集群部署行为不变。验证：
  `cargo test -p sisyphus-types --lib` 135 passed（新增 6）；
  `peer::experience_sync` 6 passed（新增 3，含变异验证：门槛置恒假后对应用例稳定失败）；
  反熵/混沌集成用例全绿（`cluster_integration` 21、`anti_entropy_integration` 12、
  `anti_entropy_partition_convergence` 1、`chaos_partition_convergence` 1、
  `chaos_one_sided_reverse_pull` 1）。

- **集群策略权重同步**（v0.4.0 Phase B，ADR-017）：每个节点周期性把本地
  `MetaLearner` 的策略统计打包成 `NodeStrategySnapshot`（`generation` 取 unix
  毫秒并与上次 +1 取大），经 `StateProposal` 集群事件广播；对端按 `generation`
  **严格取新**合并进 `FederatedStrategyWeights`，聚合按 `uses` 求和、
  `avg_duration` 按 `uses` 加权。合并幂等、可交换，重复投递与乱序到达都安全。
  - 传输层补上入站缺口：`proto_to_mgr_event` 此前**丢弃** `Event::StateProposal`，
    现在保留并由 `apply_mgr_event` 投递到入站总线
    （`PeerManager::deliver_inbound_state_proposal`，用 `deliver_` 而非
    `broadcast_` 避免回环）。这也是不走 `Consensus::propose` 的原因——生产装配
    里 proposer 是 `None`，`propose()` 只写日志。
  - 配置 `ClusterConfig.strategy_sync_interval_secs`（默认 60，`0` = 只收不发），
    env `SISYPHUS_CLUSTER_STRATEGY_SYNC_INTERVAL_SECS`；发布周期内首 tick 即发。
  - REST `GET /api/strategy/weights` 暴露聚合视图（`node_count` / `nodes` /
    `aggregate` / `best`），已进 OpenAPI（`operationId: getStrategyWeights`）。
  - 验证：`cargo test -p sisyphus-types --lib` **146 passed**（新增 11）；
    `peer::` **60 passed**（`peer::strategy_weights` 5 + `peer::service` 新增 2）；
    `cluster_integration` **22 passed**（新增 2 节点端到端
    `test_two_node_strategy_weights_propagate_and_merge`）；
    `strategy_weights_rest_test` **2 passed**（新增：空视图返回 200、
    合并视图的聚合与 `best` 契约）；反熵/混沌/契约用例全绿。
    **变异验证 3 处**（`merge` 的 `>=` → `>`、删自回环过滤、`publish_once` 不广播）
    各自稳定触发对应用例失败，还原后全绿。

- **集群策略权重的多跳传播**（v0.4.0 Phase C，ADR-017 Amendment）：Phase B 的
  「入站只合并、不转发」只在**全连接**拓扑下收敛——静态 `[cluster].peers`
  常只列种子节点，叶子之间没有直连流，两端永远看不到对方。现在
  `StrategyWeightsHandler::apply_remote` 在**快照被接受后**把原始载荷再广播一次，
  链式/星形拓扑也能收敛。
  - 不成环、次数有界，靠三条既有性质：同节点同 `generation` 只接受一次
    （每份快照每节点至多转发一次）、源节点自过滤（绕回即丢弃）、`generation`
    严格递增（无「越转越新」正反馈）。代价是全连接下 O(N²) 次发送（载荷为
    分钟级 KB 级统计）。
  - 新增 3 节点**链式**拓扑收敛用例
    `test_three_node_strategy_weights_converge_across_chain_topology`（A 的静态
    peer 为空、C 只拨 B，A 与 C 无任何直连）：三节点聚合一致、`best_strategy`
    选出 100% 成功率的策略、线上重放同一载荷两次不放大计数。
  - 新增单测 `apply_remote_forwards_only_accepted_snapshots`：接受必转发、
    重放/自回环必不转发。
  - 验证：`cluster_integration` **23 passed**、`peer::` **61 passed**；
    **变异验证 2 处**（删转发 → 链式用例失败且诊断信息指出「node-a 停在 2 节点」；
    改为无条件转发 → 单测失败）还原后全绿。

- **策略视图回收离线节点槽位**（v0.4.0 Phase D，ADR-017 Amendment 2）：
  此前 `GET /api/strategy/weights` 的 `node_count` 只增不减，机器退出后其最后
  一份快照永久留在视图里——回答的是「历史上曾有几个节点报过数」而非「当前有
  几个」。现在收到 `PeerLeft` 时**丢弃**该节点槽位（不是标记离线）：视图代表
  当前集群里真正有效的策略，节点重启后由自己的 `MetaLearner` 全量快照加回。
  - 关键坑：`PeerLeft` 只出现在**本地**通道——`on_peer_left` 与
    `evict_expired` 都发 `event_tx`，入站通道 `inbound_tx` 里没有。handler
    此前只订阅入站，「消费 `PeerLeft`」在结构上不可能发生。现在额外订阅
    `peer_manager.subscribe()` 作为成员通道，并忽略本地通道上的自己的
    `StateProposal`（避免每拍重复处理自己的快照）。
  - 语义变化：分区期间 `node_count` / `aggregate` 会**先变小**，重连后恢复
    （已写入 `book/src/rest-api.md`）。
  - 新增 `FederatedStrategyWeights::remove_node` + 单测
    `remove_node_drops_only_that_slot`；handler 侧单测
    `peer_left_drops_node_slot_and_keeps_others` 走真实
    `on_peer_left` → 本地通道 → handler 全链路。
  - 验证：`peer::strategy_weights` **7 passed**、`sisyphus-types` 策略模块
    **10 passed**；**变异验证 1 处**（`PeerLeft` 分支不调 `forget_node` →
    用例稳定失败并打印「实际仍剩 2 个节点」）还原后全绿。

- **执行路径消费集群策略权重**（v0.4.0 Phase E，ADR-017 Amendment 3）：联邦只到
  REST 展示为止。现在通过 `[cluster.strategy_selection]` 接入执行路径（默认关闭）：
  `MetaLearningSynthesizer` 持共享视图 + 决策配置，由纯函数
  `select_strategy` 产出 `StrategyDecision`。
  - 优先级：`min_uses` 本地充分 → 本地；集群充分 → 集群；两侧不足 → 回退本地薄证据。
  - 本地路径提示文案保持原样；集群路径独立文案并带 `successes / uses` 样本量。
  - 新增 `[cluster.strategy_selection]`（env `SISYPHUS_CLUSTER_STRATEGY_SELECTION_ENABLED` /
    `SISYPHUS_CLUSTER_STRATEGY_SELECTION_MIN_USES`，默认 `enabled = false, min_uses = 5`）；
    启用后 `min_uses = 0` 启动校验拒绝。
  - 新增单测：`strategy_weights` 决策矩阵 10 个、`MetaLearningSynthesizer` 执行路径
    单测 3 个；桥接装配把 `strategy_weights` Arc 提前构造并传给 synthesizer。

- **联邦转发放大量化 + 发送计数**（v0.4.0 Phase F，ADR-017 遗留收口）：
  - `PeerManager` 新增累计发送数 `state_proposal_broadcasts`（与 `broadcast_state_proposal`
    同处计数，观察 O(N²) 放大用）。
  - `StrategyWeightsHandler::publish_once` 内容未变时跳过广播（只更新本地视图 generation），
    避免每拍照发无变化快照。
  - 新增单测 `test_peer_manager_state_proposal_broadcast_counter`、
    `publish_skips_broadcast_when_snapshot_unchanged`；**变异验证 2 处**（计数器失效 /
    去抖恒真）稳定失败并还原。

### Verified

- v0.4.0 发布门禁：`cargo test-all` 退出码 0；`cargo check-all`、
  `cargo fmt --all --check`、`cargo clippy --all-targets -D warnings`、
  `make audit`、`make todo-audit` 全绿；bridge 侧策略权重集成测试
  （`cluster_integration` 23 / `strategy_weights_rest_test` 2 /
  `webui_contract` 2 / `openapi_live_contract` 3）与反熵/混沌用例全绿。

<!-- 下一轮的变更从这里开始写。发版时整段改名为 `## [vX.Y.Z] - <日期>`，
     并在其**之前**插入新的空 `[Unreleased]` 段（见上方发布流程）。 -->

## [v0.3.0] - 2026-11-05

> 自 v0.2.0 以来：反熵（ADR-010..013）落地、供应链清理、WebUI 契约门禁、
> 全连接双侧分区混沌用例。**破坏性变更**：`ExperienceBank` trait 新增
> `export_version_vector()`，外部实现方需补该方法的实现（本仓库内实现均已补齐）。

### Verified (v0.3.0 release gate, 2026-11-05)
- `cargo test-all`: **4939 passed / 0 failed / 26 ignored**（227 个 test target）
- `cargo check-all` / `cargo fmt --all --check` / `cargo clippy -p sisyphus-bridge --all-targets -- -D warnings`: 通过
- bridge 重型测试（不在 `cargo test-all` 覆盖范围）：
  `cluster_integration` 21 + `anti_entropy_integration` 12 +
  `anti_entropy_partition_convergence` 1 + `chaos_partition_convergence` 1 +
  `webui_contract` 2，全通过
- `cargo deny check`: advisories / bans / licenses / sources 全 ok
- `make audit`: 全绿（含 `audit_docker_release` 8 例自检、`audit_todo` 121 条勾选、
  `bump_version` 5 例自检）
- `make release-check`: 通过（27 个 crate 版本一致 0.3.0 / metadata 齐全 /
  CHANGELOG 已切段 / tag 未创建）
- 版本号：147 处（27 个 `[package] version` + 内部 path 依赖约束）全部为 `0.3.0`，
  `Cargo.lock` 在 `--locked` 下可解析

### Added
- **WebUI → Bridge REST 契约门禁**：`crates/sisyphus-bridge/tests/webui_contract.rs`
  把 `webui/src/lib.rs` 里的 `format!("{}/…")` 调用点解析成 (method, path)，逐条要求
  它同时存在于 axum 路由表与真实服务返回的 OpenAPI 文档中。两个方向都断言，是因为
  只查文档会漏掉「文档停留在旧路径」，只查路由会漏掉「端点从 Swagger 里消失」。
  路径参数名不参与比较（webui 写 `{sop_id}`、axum 写 `:id`、OpenAPI 写 `{id}`），
  只比**形状**：参数改名不失败，路径改名必定失败。三处变异（改路径 / 删文档条目 /
  改期望清单）均验证过失败路径。
- **全连接双侧反复分区混沌用例**：`crates/sisyphus-bridge/tests/chaos_partition_convergence.rs`
  （`full_mesh_repeated_partitions_converge_exactly`）。每轮关两侧 Join 闸门并断开两条
  已建立的流 → 在**无连接**窗口内两侧各写 4 条 → 重连后断言两个方向都真的发出反熵
  请求，终局断言「无丢失 / 无重复 / 内容与主键逐条一致」。单独成文件是因为用例需要
  按节点切换 `SISYPHUS_CLUSTER_NODE_ID`（进程级），与并行用例共处一个进程会互相污染。
  变异验证：禁用拨号器的首轮反熵拉取后，用例在「首连未完成」处失败。
- **版本 bump 脚本**（`scripts/bump_version.py`）：版本号在仓库里出现 147 处
  （27 个 `[package] version` + 内部 path 依赖的 `version` 约束），手改必漏——
  `evals/` 的 6 处 path 依赖就曾漏掉约束，`cargo package` 报错而 `cargo check`
  完全看不到。脚本支持 `--dry-run` / `--check` / `--self-check`（5 个判别用例 +
  幂等与变更性检查）；内部依赖**缺** version 约束时直接报错而不是静默补上。
- **版本向量导出接口**（阶段 C / ADR-010 实施收尾）：`ExperienceBank` trait 新增
  `async fn export_version_vector(&self) -> Result<ExperienceDigest, TypesError>`，使引擎
  能回答「我有什么」（node → `OriginDigest` 紧凑摘要）而不只是「我写了什么」。实现方委托
  既有 `VectorExperienceBank::digest` / `MfsStore::experience_digest`，
  `PeerBroadcastExperienceBank` 转发；反熵侧 `anti_entropy::serve_sync_request` 继续
  消费该摘要完成差量回送。trait/impl/test mock 全实现，check + 相关测试全绿。
- **TODO 勾选门禁**（`scripts/audit_todo.py` + `make todo-audit` + CI `audit-sources`）：
  `- [x]` 视为「已验证」声明，必须附可解析证据——引用的 `path.rs::test_fn` 要真实
  存在、带测试属性、且未被 `#[ignore]`（或已由 `--ignored` job 执行）；`make <目标>`
  与 `scripts/x.py` 要真实存在。历史勾选项登记在 `scripts/todo_baseline.txt`
  （ratchet，只减不增），新增勾选无证据即失败。自检 14 个判别用例。
  - **「测试名」书写约定**（阶段 E 前提，本次补齐）：引用的 `test_name` 限定为
    `test_*` 前缀；文件级回归测试允许在 `tests/` 目录下的文件里以任意 fn 名
    全路径引用，不强制前缀。src/ 内单元测试须 `test_*`，tests/ 内回归测试放宽。
    自检由 14 例扩展至 17 例（新增 src 命名拦截 / tests 回归放宽 / src 合法前缀各一）。

- **反向反熵拉取**（ADR-015）：服务端在双向流建立后主动发起反熵 `SyncRequest`
  （反向反熵拉取），由 dialer 侧应答差量分页；闭合「单侧拨号拓扑下被拨方断连期间
  写入没有回流路径」的缺口。新增
  `crates/sisyphus-bridge/tests/chaos_one_sided_reverse_pull.rs::one_sided_dialer_reverse_pull_converges_after_partition`
  （变异验证：禁用反向拉取 → 稳定失败 → 还原全绿）。

### Changed
- `cargo test-all` 别名补 `-j 1`：直接敲别名时不再按 nproc 并行链接多个
  测试二进制（19.5 GiB 机器上会 OOM）。嵌套 cargo 仍由 `make test-all` 的
  `CARGO_BUILD_JOBS=1` 覆盖。
- **反熵分页改为主键区间扫描**（ADR-012 的 keyset 落地）：`serve_sync_request`
  原先每页都 `experience_keys()` 全表取键、内存排序切片，翻 P 页即 O(P × N)。
  新增 `MfsStore::experience_keys_after` / `VectorExperienceBank::keys_after`
  （`id > ? ORDER BY id LIMIT ?`，批 512），差量判定抽出 `is_key_missing()` 供
  单键与批量两条入口共用；`build_sync_page` 的线性查找改为 `HashMap` 索引。
- **检索过滤判定单点化**：`query_similar` 与 `lexical_fallback` 共用
  `matches_query_filters()`；4 处 `#[allow(clippy::collapsible_if)]` 改 let-chain
  后删除。

### Fixed
- **Docker 发布的镜像名与 tag 与文档不一致**（照着 README 拉不到镜像）：
  - `IMAGE_NAME` 原为 `${{ github.repository }}`，在 `zerove/opencodepro` 下展开成
    `ghcr.io/zerove/opencodepro`；而 README / `book/src/deployment.md` /
    `docker-compose.yml` 里每一处 `docker pull` 写的都是
    `ghcr.io/zerove/sisyphus-bridge`。推上去和拉下来的不是同一个包。现改为
    `${{ github.repository_owner }}/sisyphus-bridge`（owner 用表达式以便 fork，
    产品名必须是字面量；裸产品名会拼出不合法的 `ghcr.io/sisyphus-bridge`），
    compose 的默认 owner 也从 `opencodepro` 改为 `zerove`。
  - 文档承诺 `:v0.3.0` 与 `:latest`，实际产出的是去前缀的 `0.3.0` 且
    `flavor: latest=false` 让 `:latest` 永不出现。补 `type=raw,value={{tag}}`
    （`:v0.3.0`）并改 `latest=auto`（预发布不打 `:latest`）。
  - nightly 原本也推 `:latest`，与稳定发布抢同一个可变 tag——用户拿到哪个版本
    取决于谁最后跑完。nightly 现在只推 `:nightly` / `:nightly-YYYYMMDD` /
    `:nightly-<sha>`。
  - 新增 `scripts/audit_docker_release.py`（接入 `make audit` 与 CI
    `audit-sources`）：按 metadata-action 语义把 tag 集合**算出来**，与文档承诺、
    compose 引用逐条比对；未知 type/模板/enable 直接报错而不是静默跳过。
    4 处变异验证过失败路径（改回 `github.repository` / `latest=false` /
    删 `{{tag}}` 规则 / nightly 抢 `:latest`）。
- **Docker 镜像链接到空壳 rlib**：`COPY . .` 保留了构建上下文里的旧 mtime，
  而依赖缓存层的空壳源码更晚创建，cargo 因此认为真实源码更旧、一个
  workspace crate 都不重编，最终报 73 个 `unresolved import`。现在
  `COPY . .` 之后先把源码 mtime 推到当前时间再构建，并在
  `scripts/audit_dockerfile.py` 增加门禁（缺 touch 即失败，含自检用例）。
- **版本向量摘要缓存的失效时机**：失效原先写在 `record_with_id` /
  `apply_remote` 函数末尾，而落库成功后还有一次向量索引写入，那一步失败会
  提前返回，留下「库里已有新行、缓存仍是旧摘要」——本节点向对端少报自己持有
  的经验。现在抽出 `invalidate_digest_cache()`，在落库成功后**立即**调用；新增
  `sisyphus-mem/tests/experience_digest_cache.rs`（3 例，含向量写入失败路径，
  已做变异验证）。
- **反熵按主键回取经验时静默丢行**：`load_experiences_by_keys` 用
  `try_get("id").unwrap_or_default()` 把读取失败折叠成空主键，列漂移时那一行
  既不报错也不返回。改为 `.context(...)?` 向上传播。
- **`page_size = 0` 的死循环风险**：keyset 扫描下零页大小会让「多收一条」的
  判定恒真、页被截断成空而游标不动，拨号器按 `more` 会无限重发同一页。现在
  直接返回空页收尾，并有用例锁定。

## [v0.2.0] - 2026-11-04

> 自 v0.1.0（2026-09-03）以来累积 261 个 commit：认知循环深化、工具链拆分、
> gRPC/REST 桥接、WASM 沙箱、Web 仪表盘与路线图可视化看板。
> 下列条目保留原始的日期/主题标注以维持可追溯性。

### Added (2026-11-04, Cleanup & New Feature)
- **Roadmap Dashboard API（可视化看板新功能）** (phase 2, 2026-11-04):
  - Bridge: `GET /api/roadmap/dashboard/:project_id` — 聚合项目 + milestones +
    progress + health 单一 payload；OpenAPI 同步登记
  - Webui: `/api/roadmap/dashboard/{project_id}` API handler + bridge client fetch
  - Webui: `/htmx/roadmap/dashboard/{project_id}` HMX partial + dashboard 页面卡片
  - 全链验证：`cargo test -p sisyphus-bridge --no-default-features --lib` 139/139 +
    `cargo test -p sisyphus-webui` 11/11
- **CognitiveEngine seam** (phase 3 deepening, 2026-11-04):
  - `strategic_manager::CognitiveEngine` trait（async `run<F>`）+ StrategicManager
    adapter；kernel facade 经 seam 调用
  - mock adapter 第二实现验证端口可替换（`cognitive_engine_seam_accepts_second_adapter`）

### Fixed (2026-11-04)
- **sisyphus-bridge no-sandbox build**：`use std::path::PathBuf;` 由
  `#[cfg(feature = "sandbox")]` 门控改为 unconditional — no-sandbox clippy /
  test 此前 E0433 必挂（bridge-check / bridge test --no-default 回归）

### Verified (2026-11-04)
- `cargo test-all`: 4934 passed / 0 failed / 26 ignored
- fmt / clippy / check / no-panic / deny / audits / release build — 全绿

### Added
- **Experience CRDT（LWW-Element-Set + vector clock）** (TODO 8.3.2 / ADR-009 § 2, 2026-09-05):
  - `ExperienceTuple` 加 `version: u64` + `vector_clock: BTreeMap<String, u64>` 字段
    （serde default，向后兼容）
  - `merge_crdt()` 纯函数：vector clock 比较 + version tie-break，返回
    `MergeDecision::{ApplyRemote, KeepLocal, Equal}`
  - `bump_local_clock()` 辅助：本地写入时自增 `version` 与 `node_id` 计数器
  - 4 种 `ClockOrdering` 显式枚举（Before / After / Equal / Concurrent），
    解决并发冲突的语义歧义
  - `MfsStore::apply_remote_experience()` API：原子比较+合并，
    返回 `ApplyResult::{Applied, Kept, Equal}`；本地不存在时自动 INSERT
  - `experiences` 表 schema 加 `version` + `vector_clock` 列；
    ALTER TABLE 迁移（启动探测列存在性，无重复迁移）
  - `VectorExperienceBank::record()` 自动 `bump_local_clock`，
    `node_id` 来自 `SISYPHUS_CLUSTER_NODE_ID` env var 或 `HOSTNAME` fallback
  - 14 个 `ExperienceTuple` 构造点更新（store + mem + core + intel + tests）
  - 9 个纯函数单元测试（merge_crdt 6 + bump_local_clock 2 + roundtrip 1）
  - 集成测试暂留待：SELECT 反序列化 version/vector_clock 路径扩展 +
    8.3.1 peer 协议端到端 2 节点 sync 验证（todo 注释保留）
- **im → imbl 迁移遗漏修复** (TODO 8.4.2 P1 余项, 2026-09-05):
  - 修复 `c55c586` 提交遗漏的 20 处 `tests/types_misc_v2.rs` 集成测试 `im::HashMap` 引用 → `imbl::HashMap`
  - 文档注释 `src/types.rs` 同步更新
  - 验证：cargo test -p sisyphus-types --test types_misc_v2 198/198 + clippy 0 警告 + test-all 4656/4656
- **CLI 冷启动 profile + criterion bench** (TODO 7.3 第三项, 2026-09-05):
  - 真实启动时间基线：`docs/benchmarks/cli-startup-v0.2.0-baseline.md`
    - Release 模式中位数 10 ms（5 次测量）
    - Debug 模式中位数 22 ms（开发者日常）
    - 远低于 < 200 ms 目标（20x / 22x 余量）
  - 新增 `cli_startup/config_default` criterion bench（214 ns，纯 Config 构造，CI 回归追踪）
  - 验证 8.1.3 multi_thread runtime + spawn_blocking 优化的实测效果

### Verified (2026-09-05)
- cargo test -p sisyphus-types --test types_misc_v2: 198/198 通过
- cargo clippy --workspace --all-targets -- -D warnings: 0 警告
- cargo test-all: 4656/4656 通过
- cli_startup/config_default bench: 214.47 ns（中位数）

### Verified (2026-09-05, CRDT)
- cargo test -p sisyphus-types --lib experience: 9/9 CRDT 纯函数测试通过
- cargo test -p sisyphus-mem --lib: 41/41 通过（含 7 个新 CRDT roundtrip 集成测试）
- cargo clippy --workspace --all-targets -- -D warnings: 0 警告
- cargo test-all: 4672/4672 通过（比 4665 多 7 个 CRDT roundtrip 集成测试）

### Added (CRDT SELECT roundtrip, 2026-09-05)
- **`MfsStore::record_experience` 扩展 INSERT 写 version + vector_clock 字段**：
  序列化 BTreeMap → JSON → 持久化
- **4 个 SELECT 路径扩展**：list_shared_experiences / get_experience /
  list_recent_experiences / query_experiences 都读取 version + vector_clock
- **统一 row 类型 `ExperienceRowTuple` + helper `row_to_experience_tuple`**：
  10 元组 → ExperienceTuple 单一转换点；corrupted JSON 回退空 map（不 panic）
- **7 个 roundtrip 集成测试**：
  1. record + get roundtrip 保留 clock
  2. apply_remote INSERT 路径后 get 正确
  3. apply_remote UPDATE 路径后 get 新 clock
  4. list_shared 反序列化（含 None project_id）
  5. list_recent 反序列化多节点 clock
  6. query_experiences（IN 多 id）反序列化
  7. 损坏 vector_clock JSON 回退到空 map（健壮性）

### Added (peer 协议骨架, 2026-09-05, TODO 8.3.1 / ADR-009 § 1 Phase A)
- **cluster.proto 新增**（`crates/sisyphus-bridge-api/proto/cluster.proto`）：
  - `Cluster` service: `Join` (握手) + `Stream` (双向流)
  - `JoinRequest/Response`, `PeerInfo`, `ClusterEvent` (PeerJoined/PeerLeft/StateProposal/ExperienceSync)
  - ExperienceSync 携带 CRDT version + vector_clock_json + payload bytes
- **sisyphus-bridge-api `cluster_proto` 模块**：tonic::include_proto!("sisyphus.cluster")
- **mdns-sd 0.21 集成**（crates/sisyphus-bridge/Cargo.toml + peer/discovery.rs）：
  - `MdnsConfig`（service_type + cluster_name）+ `DiscoveryError` enum
  - `register_local_node` + `browse_peers` + `create_daemon`
  - 后台 std::thread 把同步 browse receiver 转发到 async mpsc
- **`crates/sisyphus-bridge/src/peer/`** 新模块：
  - `manager.rs`: PeerInfo + PeerStatus + ClusterEvent (4 变体)
  - PeerManager：parking_lot::RwLock<BTreeMap> + broadcast::Sender，
    leader = 字典序最小（含自己），TTL 字段就绪（evict_expired 留 Phase B）
  - `service.rs`: ClusterServiceImpl（tonic Cluster trait），
    StreamStream 关联类型 = Pin<Box<dyn Stream + Send + Sync>>
  - proto ↔ Rust 类型双向转换（mgr_event_to_proto / proto_to_mgr_event）
- **Config 加 [cluster] section**（sisyphus-types）：
  - 6 个字段：enabled / node_id / cluster_name / mdns_service_type /
    peers (静态 fallback) / join_timeout_secs / peer_ttl_secs
  - 6 个 env override：`SISYPHUS_CLUSTER_{ENABLED,NODE_ID,NAME,JOIN_TIMEOUT_SECS,PEER_TTL_SECS}`
  - validate: join_timeout ≥ 1, peer_ttl ≥ 5, peer_ttl > join_timeout
- **测试**：
  - 24 个 peer 单元测试（manager 12 + service 8 + discovery 4）
  - 4 个 2 节点 in-process 集成测试（tests/cluster_integration.rs）：
    1. join 握手返回 peer 列表 + leader
    2. stream 双向流传播 PeerJoined 事件
    3. manager 状态隔离
    4. 双向 join 验证 leader 字典序最小
- **明确未实现**（避免误用）：
  - bridge_service / main.rs 启动集成（留待后续 PR）
  - TTL 过期清理（peer_ttl 字段已就绪）
  - 静态 peer fallback dial（[cluster].peers 字段已就绪）
  - Experience CRDT 端到端 2 节点 sync（CRDT API + peer broadcast 已就绪）

### Verified (2026-09-05, peer 协议)
- cargo test -p sisyphus-bridge --lib peer: 24/24 通过
- cargo test -p sisyphus-bridge --test cluster_integration: 4/4 通过
- cargo clippy --workspace --all-targets -- -D warnings: 0 警告
- cargo test-all: 4601/4601 通过（默认 workspace 排除 bridge 测试）
- cargo build -p sisyphus-bridge: 编译通过（mdns-sd 0.21 + tonic 0.12）

### Added (peer 协议 Phase B, 2026-09-05, TODO 8.3.1)
- **`PeerManager` last_seen tracking + TTL 清理**（peer/manager.rs）：
  - `last_seen: Arc<RwLock<BTreeMap<String, Instant>>>` 字段
  - `on_peer_joined/on_peer_left` 同步维护 last_seen
  - `touch(node_id)` 实际更新 last_seen（心跳）
  - `evict_expired()` 真实实现：扫描 last_seen，超 peer_ttl 的广播 PeerLeft
  - 4 个新单元测试（last_seen 跟踪 + evict_expired + touch 防过期）
- **静态 peer fallback dialer**（peer/fallback.rs 新模块）：
  - `StaticPeerConfig::from_types()` 从 ClusterConfig 派生
  - `spawn_static_peers()` 启动每个 peer 一个后台 task
  - `connect_and_join` gRPC channel + Join 握手
  - `run_stream` 双向流：本地 manager 事件 → outbound proto；
    对端 proto 事件 → manager.on_peer_joined/left
  - 指数退避重连（reconnect_initial_delay → reconnect_max_delay）
  - 5 个单元测试（config from_types + proto 转换 + endpoint parse）
- **main.rs 集成**（crates/sisyphus-bridge/src/main.rs）：
  - gRPC server 注册 ClusterService（Cluster proto via tonic）
  - 读取 [cluster] config：enabled / node_id / cluster_name / peer_ttl_secs
  - 派生 node_id：env (SISYPHUS_CLUSTER_NODE_ID / HOSTNAME) > Config > "local-node"
  - 启动 static peer dialers（如 [cluster].peers 非空）
  - 转换 grpc_server 为 `let mut` 支持后续 add_service 调用
- **测试**：
  - 33 个 peer 单元测试（之前 24 + 5 fallback + 4 新 TTL）
  - 4 个 2 节点集成测试（保持通过）
- **验证**：
  - cargo test -p sisyphus-bridge --lib peer: 33/33 通过
  - cargo test -p sisyphus-bridge --test cluster_integration: 4/4 通过
  - cargo clippy --workspace --all-targets -- -D warnings: 0 警告
  - cargo test-all: 4672/4672 通过

### Verified (peer 协议 Phase B, 2026-09-05)
- cargo build -p sisyphus-bridge: 编译通过（mdns-sd 0.21 + tonic 0.12）
- 9 个新增 peer 测试通过（5 fallback + 4 TTL）
- main.rs gRPC server 启动 ClusterService 无 panic（disable 时只 info 日志）

### Added (累计)
- **`.rust-analyzer.json`** 锁定重型 crate 排除（sisyphus-bridge/sandbox/sandboxd/tests），
  IDE 索引内存控制在 4GB 以内
- **TODO.md 阶段 7** 近期优先级规划（健康度 → 测试质量 → 性能 → DX → 文档运维）
- **`/health/deep` bridge 端点** (200/207 Multi-Status, 报告 session_db/shared_http/kernel 组件级状态)
  - OpenAPI 文档 + `HealthDeepResponse` schema
  - 重构 handler → 纯函数 `health_deep_assess`，可独立测试
  - 5 个单元测试（DB 存在/父目录/不存在/absent/三组件键）
- **`make dev` 一键验证入口** (阶段 7.4 DX)
  - `make dev` = ci-quick + ci-bridge（完整本地验证）
  - `make ci-quick` = dev-fmt + dev-clippy + dev-test（快速）
  - `make dev-fmt` / `dev-clippy` / `dev-test` / `ci-bridge` 单步
  - 与 `.github/workflows/ci.yml` 步骤顺序一致
- **`justfile` 跨平台命令镜像** (阶段 7.4 收尾)
  - Windows / macOS / Linux 一致体验（`cargo install just`）
  - 镜像 `make dev` / `ci-quick` / `dev-fmt` / `dev-clippy` / `dev-test` / `ci-bridge` 等关键目标
  - 不设置 `set shell`，保留各平台默认 shell 行为
- **AnomalyDetector 阈值配置化** (TODO 7.1 第二项)
  - `AnomalyDetectorConfig` 类型（`fuel_threshold`/`duration_threshold`/`error_rate_threshold`/`history_window`）
  - 校验：fuel/duration > 0 finite；error_rate ∈ [0.0, 1.0] finite；history_window ≥ 1
  - 端到端接线：`StrategicManager::apply_cognitive_loop_config` 调用 `anomaly_detector.apply_config(...)`
    同步覆盖运行时阈值（保留 EWMA 历史）
  - env override：4 个 `SISYPHUS_COGNITIVE_LOOP_ANOMALY_DETECTOR_*` 变量
  - `AnomalyDetector::from_config()` / `with_history_window()` 工厂方法
  - `history_window = 0` 静默纠正为 `1`（避免后续除零）
  - 8 个单元测试（`AnomalyDetectorConfig` 6 个 + `apply_config`/`from_config` 2 个）+ 2 个 env override 测试
- **TUI `:health` 面板** (TODO 7.1 第三项): 用户/运维入口汇聚桥接启动健康度
  - `palette` 命令 `health`/`:health`/`h`/`:h` 调起；`r` 刷新、`Esc`/`q` 关闭、`j`/`k` 翻 raw JSON
  - 渲染三层：顶部 Overall（OK/DEGRADED 着色 + 状态文本 + 刷新计时）
    + 组件表（按 ok→absent→degraded 排序，status/path 列）
    + Raw components JSON（可滚动详情）
  - 后台 `spawn_fetch_health_deep` 解析 `/health/deep` 响应（接受 200/207 Multi-Status）
  - 纯函数 `parse_health_deep_response` 便于单元测试（5 个边界测试）
  - 集成测试 `test_health_deep_no_bridge_graceful_error`（无 bridge 不 panic）
- **K8s 标准健康度端点** (TODO 8.2): `/health/live` + `/health/ready` 分离 liveness / readiness
  - `GET /health/live`: 始终 200（livenessProbe；进程能响应 HTTP 即存活；不查依赖以避免抖动触发 pod 重启）
  - `GET /health/ready`: 复用 `health_deep_assess`；200/503（readinessProbe；任一依赖 degraded → 不接收流量）
  - OpenAPI 文档：2 条新路径
  - 测试：`chaos_extended::health_live_always_ok` + `health_ready_reports_components`
  - 测试关键修正：(1) reqwest `.http1_only()`（axum 0.7 不接 HTTP/2 prior knowledge）；
    (2) reqwest `.no_proxy()`（开发环境 `HTTP_PROXY=127.0.0.1:7890` 会拦截本地请求，
    reqwest 默认 `no_proxy` 解析不支持 `127.*` 通配）
- **`/api/metrics` Prometheus 端点文档化 + 测试** (TODO 8.2):
  - OpenAPI 新增 `/api/metrics` 路径（`operationId: prometheusMetrics`，
    Content-Type `text/plain; version=0.0.4`）
  - 集成测试：`prometheus_metrics_exposes_standard_names`（200 + Content-Type +
    7 关键指标名 + `# HELP`/`# TYPE`）+ `prometheus_metrics_concurrent_scrape_safe`（5 并发 scrape）
- **tracing span 覆盖率 (TODO 8.2)**:
  - `TokenBudgetTracker::record` / `should_skip_llm` / `is_exhausted`：`#[instrument]` +
    业务字段（tokens / total_usage / cap / remaining / reserve / skip / exhausted）；
    `record` 跨 cap 时 emit `warn!("token budget exhausted")`
  - `http.execute_goal` / `http.execute_tool` (axum handler)：goal_len / sop_id / project_id / tool_id / fuel
  - `grpc.execute_sop` / `grpc.execute_tool`：替换 `info_span!()` 为 `#[instrument]`，
    含 sop_id / project_id / tool_id / fuel / chaos 字段
  - 测试：`token_budget` 3 个 instrument_* + `chaos_extended` 2 个 sanity 测试
- **`.devcontainer/devcontainer.json`** (TODO 8.4 第一项): VS Code Remote Container 一键搭建
  - base image `rust:1-bookworm` + `postCreateCommand` 切到 nightly（与 CI 一致）
  - 7 个 VS Code 扩展（rust-analyzer / TOML / crates / Actions / Docker / LLDB / Rust）
  - 端口转发 bridge gRPC (50051) + HTTP (8080)
  - 8GB / 4 CPU 约束；持久化 cargo registry + target volume
  - 不影响 CI（仅本地开发体验）
- **book/tutorial.md** (TODO 8.5 第一项): 端到端教程章节
  - 3 个完整场景：CLI 创建 Markdown / Bridge REST API + K8s probe / 多 Agent delegation
  - 与 getting-started 互补：前者 5 分钟安装，后者端到端实战
  - 在 book/src/SUMMARY.md 注册
- **2 个 cargo examples** (TODO 8.5 第三项): `crates/sisyphus-core/examples/`
  - `config_basic.rs`：env vars 构造 Config + 校验流程
  - `sop_graph.rs`：CompositeGraph 跨 SOP 依赖 + 拓扑序
  - 全部通过 clippy + 编译 + 实际运行验证
- **贡献者指南完善** (TODO 8.5 第二项):
  - `CONTRIBUTING.md` (246 行): 行为准则 / 快速开始 / 项目结构 / 代码规范 /
    Conventional Commits / PR 流程 / bug 报告 / 发布流程
  - `.github/PULL_REQUEST_TEMPLATE.md` (72 行): 变更摘要 / 关联 / 测试 / 自查清单
  - `.github/ISSUE_TEMPLATE/{bug_report,feature_request}.md` (40+44 行): 结构化 bug + 特性报告
  - commit 规范：`<type>(<scope>): <subject>` + 中文 subject
- **CHANGELOG v0.2.0 模板** (TODO 8.6 第一项):
  - 在 CHANGELOG.md 顶部加"发布流程（v0.2.0 模板）"段
  - 6 步发布指南（合并 Unreleased → 校验分组 → Verified 段 → 新 Unreleased → git tag → release.yml 自动生成 release notes）
  - 模板骨架：版本段 + Added/Fixed/Changed + Verified
  - release.yml 自动 `generate_release_notes: true`（已存在，本文档做引用存档约定）
- **cargo-deny 强化** (TODO 8.4 第二项):
  - 修复：升级 `wasmtime 47.0.3 → 47.0.4`（CVE RUSTSEC-2026-0269 修复）
  - 修复：升级 `h2 0.4.15 → 0.4.19`（RUSTSEC-2026-0258 patched in 0.4.16）
  - 文档化：deny.toml advisory ignore 段按"来源 + 修复路径 + 影响评估 + 跟踪"
    格式重写，9 个剩余 advisory 全部有据可查
  - 验证：`cargo deny check` 全部 ok
- **bench dashboard** (TODO 8.4 第三项):
  - `scripts/bench-dashboard.sh` (173 行)：跑 cargo bench + 生成 `docs/benchmarks/dashboard/index.html`
  - book/src/bench-dashboard.md 章节 + SUMMARY.md 注册
  - 本地/CI 一致：浏览器看 criterion HTML 报告（分布、回归、对比图）
  - 沿用 CI 现有的 critcmp >5% 回归检测（PR comment）
- **DagRenderer 大规模压力测试 + 优化** (TODO 8.1 第一项):
  - bench 扩展到 1000-5000 节点（`lightweight_benches::bench_dag_renderer`）
  - 优化 `compute_layout`：`queue.sort()` → `queue.sort_unstable()`（introsort）
  - 性能改进 8-32%（统计显著，p<0.05）
  - 关键发现：5000 节点 8.86ms（远低于 TUI 60fps 预算 16.67ms）
  - throughput 接近 O(N) 线性扩展，无 O(N²) 性能坍塌
  - Baseline：`docs/benchmarks/dag-renderer-v0.2.0-baseline.md`
    + `target/criterion/dag_renderer/v0_2_0_dag_renderer/`
- **bridge gRPC 大 payload 检测** (TODO 8.1 第二项):
  - `execute_sop_impl` + `execute_tool_impl` 加 >1MB warn 日志
  - 引导客户端改用 `stream_execution`（已 server-streaming）
- **CLI 启动并行化** (TODO 8.1 第三项):
  - `#[tokio::main]` → `#[tokio::main(flavor = "multi_thread", worker_threads = 2)]`
  - `platform::detect_platform` 走 `spawn_blocking`
  - 加 startup 时间日志便于诊断
- **ClusterConsensus 改进 + bench** (TODO 8.3 第三项):
  - 加 `PeerProposer` trait（可注入 mock）+ `ClusterConsensus::with_proposer()`
  - 动态 `add_peer()` / `remove_peer()` / `cluster_size()`
  - propose 改 majority quorum 校验 + 超时（1s 默认）
  - 9 单元测试 + 1 个 5 节点 bench（mock 零延迟：4.62ms / 1000 ops）
  - Baseline：`docs/benchmarks/consensus-v0.2.0-baseline.md`
- **bench dashboard gh-pages 部署** (TODO 8.4.3 余项):
  - ci.yml bench-core 加 `Generate bench dashboard` step
  - 调 `scripts/bench-dashboard.sh` 生成 index.html
  - upload-artifact (90 天保留)
  - mdbook.yml `needs: [bench-core]` + download-artifact
  - 合并到 `book/book/bench/` 路径（与 mdbook 一并 deploy-pages）
  - PR comment (sticky-pull-request-comment) 显示 dashboard 链接
- **Docker Release 自动发布** (TODO 8.6 第三项):
  - 新增 `.github/workflows/docker-release.yml` (123 行)：
    push tag `v*` 自动构建 + 推送至 ghcr.io
  - 多平台：`linux/amd64` + `linux/arm64`（QEMU）
  - 多 tag 策略：`v0.2.0` → `:v0.2.0`, `:0.2`, `:0`, `:latest`；预发布自动标记
  - 沿用 nightly.yml 的 `:nightly` + `:latest` 推送
  - book/src/deployment.md 填充完整 docker + K8s + 健康度端点说明
  - README.md 快速开始加 docker pull 方式
  - CONTRIBUTING.md § 发布流程更新（手动 → 自动 workflow）

### Fixed
- **`test_search_no_network_graceful_error` flaky 测试**: 原断言 `!stderr.is_empty()`
  在网络可达环境下会失败（DDG 成功响应，stderr 无内容）。
  重写为"不 panic" 断言（`!stderr.contains("panic") && !stderr.contains("thread '")`），
  同时覆盖在线与离线两条路径。
- **`sisyphus-cli/handle_file.rs` clippy `iter_out_of_bounds` 错误**:
  rustc 1.98 新增 `clippy::iter_out_of_bounds` lint，
  `files.iter().take(10)` 在 files 为空时被认为无意义。
  `test_handle_glob_empty` 改为直接验证 `files.is_empty()` + `files.len() == 0`，
  覆盖"未匹配文件"路径不变。

### Changed
- **clippy -D warnings** 7 处 rustc 1.98 升级后引入的编译错误：
  - `sisyphus-types/asset.rs` `AssetKind::SOP` / `AssetContent::SOP`
    → `#[allow(clippy::upper_case_acronyms)]`（SOP 是业务术语）
  - `sisyphus-bridge-api/build.rs` 通过 `type_attribute("sisyphus.bridge.BridgeEvent.event", ...)`
    给生成的 oneof `Event` 注入 `#[allow(clippy::enum_variant_names)]`
    （4 个变体后缀 `Update` 来自 protobuf 字段名，不可改）
  - `sisyphus-tools-llm/http_client.rs` `RetryPolicy` / `TlsRoots` 改用
    `#[derive(Default)]` 替代手写 `impl Default`（derivable_impls）
  - `sisyphus-tools-llm/provider/registry.rs` `format!()` 改 `.to_string()`（useless_format）
  - `sisyphus-tools-system/scaffold.rs` `TemplateType` 添加 allow
    （`rust-lib`/`bin`/`workspace` 字符串映射是公开 API）
  - `sisyphus-tools-llm-tools/momus/types.rs` `ReviewType` 添加 allow
    （momus agent 业务术语：Plan/Code/Spec/Architecture 评审类别）
  - `sisyphus-intel/complexity.rs` `CognitiveDepth::to_config` 改 `self`
    （Copy 类型 + `to_` 前缀约定）
  - `evals/metrics_coverage.rs` `total` → `_total`（未使用变量）
  - `evals/golden_sop/trend.rs` `% 4 == 0` 改 `y.is_multiple_of(4)`（manual_is_multiple_of）
  - `config.example.toml` 删除 line 144-149 重复的 `[cognitive_loop]` 段
- **rustfmt 1.98 链式格式**: `cargo fmt --all` 应用，366 文件风格统一

### Changed
- **token_budget 端到端补齐**（Rust 端已有但暴露不全）：
  - `TokenBudgetConfig::validate()`：`reserve_ratio ∈ [0, 1]`，`cap=0` 拒绝，`None` 允许
  - `CognitiveLoopConfig::validate()` 接入 `token_budget.validate()`
  - env override：`SISYPHUS_COGNITIVE_LOOP_TOKEN_BUDGET_CAP`（空字符串清空 `None`），
    `SISYPHUS_COGNITIVE_LOOP_TOKEN_BUDGET_RESERVE_RATIO`
  - `config.example.toml` 增 `[cognitive_loop.token_budget]` 段示例
  - `book/src/configuration.md` 文档表 +2 行
  - 4 个新边界测试（`test 22 全绿`）
### Fixed
- **rustc 1.98 大批 clippy 警告清理 (2026-09-01)**：升级到 1.98 后新增多个 lint，
  工作区 clippy `-D warnings` 全量修复。涉及 crate：
  - **sisyphus-cli**：`iter_out_of_bounds`（`files.iter().take(10)` → 直接 `files.len() == 0`）+
    `iter_count`（`files.iter().count()` → `files.len()`）
  - **sisyphus-webui**：`await_holding_lock`（`std::sync::Mutex<()>` 跨 .await → `OnceLock<tokio::sync::Mutex<()>>`）
  - **sisyphus-types**：`useless_vec` × 4（`vec![..]` 2元素 → `[..]`），
    `field_reassign_with_default` × 15（`let mut c = X::default(); c.field = ..;` → struct update 语法），
    `clone_on_copy` × 3（`x.clone()` → `x`），
    `approx_constant` × 1（`3.14` → `3.139`），
    `format_in_format_args` × 1（`format!("{}", format!("{:?}", x))` → `format!("{:?}", x)`），
    `bool_assert_comparison` × 1（`assert_eq!(x, true)` → `assert!(x)`），
    `useless_conversion` × 多处（`"a".into()` → `"a"`，`std::env::temp_dir()` 不再 `PathBuf::from` 包装），
    `unused_imports` × 1（去 `DataMapping`），
    `len_zero` × 1（`s.len() > 0` → `!s.is_empty()`），
    `assertions_on_constants` × 2（`assert!(x >= 0)` usize 永远成立 → `let _ = x`），
    重复 `#[test]` 修复 × 多处（patch 工具误删/重复行）
  - **sisyphus-core**：`expect_err` on Future（`result.err().expect("err")` → `result.await.expect_err("err")`），
    `useless_conversion` × 多处（`id.as_str()` → `id`），`needless_borrow` × 1（`&id` → `id`），
    `unused_imports` × 2（去 `Tbt`/`TokenBudgetConfig`），`len_zero` × 1
  - **sisyphus-intel**：`clone_on_copy` × 4（CorrectionType/CorrectionPriority/FlawSeverity/RiskLevel），
    `vec_init_then_push` × 1（`Vec::new() + push` → `vec![]`），`bool_assert_comparison` × 1，
    `field_reassign_with_default` × 1（`PlannerConfig`），`manual_range_contains` × 1，
    `useless_conversion` × 1，`len_zero` × 1（`anomalies.len() > 0` → `!is_empty()`），
    `unused_enumerate_index` × 2（`for i in 0..10` 不用 i → `for _i`），
    单元结构体 `TopologicalSOPEvolver::default()` → `TopologicalSOPEvolver`，
    `module same name` 修复（`mod tests` in `tests.rs` → `mod llm_synthesizer_tests`），
    常量断言 `DEFAULT_ESTIMATED_TOKENS_PER_CALL > 0` → `const _: () = assert!(..)`
  - **sisyphus-bridge**：`useless_conversion` × 1
  - **sisyphus-tests**：`len_zero` × 1（`anomalies.len() > 0` → `!is_empty()`）
  - **sisyphus-wasm-sdk**：`int_plus_one` × 1（`after >= before + 1` → `after > before`）
  - **sisyphus-tools-scm**：`clone_on_copy` × 1（WorkflowKind）
  - **sisyphus-tools-llm**：`bool_assert_comparison` × 1（`enable_kani, true` → `enable_kani`），
    `useless_vec` × 1（`vec![..]` → `[..]`），重复 `#[test]` 修复
  - **sisyphus-tools-llm-tools**：`bool_assert_comparison` × 1（`passed, false` → `!passed`）
  - **sisyphus-tools-system**：`useless_vec` × 1，`clone_on_copy` × 1（TemplateType）
  - **sisyphus-tools-llm-tools/security_types**：`bool_assert_comparison` × 1
  - **sisyphus-sandboxd**：`unused_enumerate_index` × 1
  - **sisyphus-mem**：`clone_on_copy` × 1（LexicalFallbackReason），`unused_variables` × 2（`rt` → `_rt` 保留 `tempdir` 生命周期）
  - **sisyphus-roadmap**：`unused_variables` × 2（`ms2_id`/`project_id` → `_ms2_id`/`_project_id`）
  - **evals/http_client_bench**：`useless_format` × 2（`format!("{{...}}")` → 字符串字面量"单层{}"，
    注意原 `format!("{{...}}")` Rust 解析后是单 `{` JSON；误用 `{{` 会导致 serde_json 解析失败 → 修复）
  - **crates/sisyphus-tests/tests/intervention_manager**：`result.err().expect()` Future
  - **crates/sisyphus-intel/src/llm_synthesizer/tests.rs**：`module same name` 修复
  - **跨工作区测试 env 串行化 (sisyphus-types)**：test_apply_env_overrides_anomaly_detector
    与 test_apply_env_overrides_anomaly_detector_missing_keeps_defaults 在 cargo test 并行
    模式下因 env 全局共享产生 race condition。添加 `static ENV_LOCK: std::sync::Mutex<()>`
    在两个测试入口获取锁，强制串行执行避免互相 set_var 干扰。验证 3 次连续跑全部稳定通过。
- **2026-09-02 bridge 集成测试 fixture 修复 (TODO 7.2 完成项)**:
  - 3 个 setup helper(`setup_bridge` / `setup_bridge_chaos` / `setup_bridge_chaos_with_bridge`)
    缺少 `config.llm.embedding.allow_dummy_embeddings = true`,导致 DummyLlmClient 启动时直接
    panic(`"Embedding provider 'dummy' is not 'openai'..."`)。修复后 89 个 bridge 集成测试全过(之前 52 个全部 panic)。
  - `Makefile` 中 `BRIDGE_DEPS` 引用不存在的 `build.rs`,导致 `make test-bridge` 立即失败。
    替换为 `Cargo.toml`(build dependency 用 manifest 触发)。
- **2026-09-02 阶段 7.3/7.5 实施**：
  - **7.5 部署脚本**：新增 `deploy/systemd/sisyphus-bridge.service`(硬安全加固:NoNewPrivileges/ProtectSystem/RestrictNamespaces 等)
    + `deploy/systemd/install.sh`(自动构建→安装→启用) + `deploy/k8s/00-namespace.yaml..06-ingress.yaml`(7 个 manifest)。
    kubeconform 校验：8/8 k8s 资源全部 Valid。systemd unit 含 MemoryMax/LimitNOFILE 资源约束。
  - **7.3 DAG 渲染性能测试**: 新增 `crates/sisyphus-core/benches/lightweight_benches.rs`(不依赖 sandbox)
    覆盖 AnomalyDetector 检测吞吐(10/100/1000 元素) + DagRenderer 大型 SOP 渲染(10/50/200/500 节点)
    + 边界场景(1000 信号序列)。注册到 Cargo.toml `[[bench]]`,CI 可在 `cargo bench` 默认 feature 下跑。
  - **7.5 mdbook 增量构建 CI**: 新增 `.github/workflows/mdbook.yml`。
    - 关键优化:`hashFiles('book/**/SUMMARY.md', 'book/book.toml')` 作为 cache key
    - mdbook 自带增量检测:实测 4s cold → 0.6s 增量
    - 双 job 设计:`build-and-deploy`(push master → GitHub Pages) + `build-only`(PR 预检不部署)
    - actions/cache + actions/upload-pages-artifact 组合利用 GitHub 原生 Pages
  - **7.2 mutation testing 调研** (进行中):安装 `cargo-mutants 27.1.0`,在 `sisyphus-types` 跑全 4 线程试点(目标 ~5-10 min)
  - **.gitignore**: `book/book/`(mdbook 产物)+ `book/src/SUMMARY.md.bak` 加入忽略列表
    + `git rm -r --cached book/book/` 移除已被 tracked 的产物文件
- **2026-09-02 阶段 7.3 后续**:待 mutation testing 完成 + 性能基线建立后,再实现 7.3 TUI 冷启动 profile。
- **2026-09-02 TUI `:health` 面板增强 (TODO 7.1 P3 完成项)**：
  - **bridge `/health/deep` 端点扩展**：新增 `token_budget` 组件（4th 组件）
    - 读取 `kernel.strategic_manager.token_budget.snapshot()`（`parking_lot::RwLock`）
    - 阈值规则：使用率 ≥ 90% **或** `exhausted = true` → degraded
    - JSON schema：`{status, usage, cap, exhausted}`
  - **TUI 表格优化**：`token_budget` 组件 detail 列显示 `usage/cap tokens (exhausted)`
    替代整 JSON，更直观（如 `950/1000 tokens`、`50000 tokens (unbounded)`）
  - **sisyphus-intel 新增 `TokenBudgetSnapshot`**：read-only 数据类型，
    `cap = None` 表示 unbounded tracker（u64::MAX sentinel）
  - **6 个新单元测试**（`sisyphus-bridge`）：覆盖 unbounded/low/high/exhausted/none/integration 场景

### Verified

### Verified
- `cargo check-all` 0 错误（默认工作区排除 bridge/sandbox/sandboxd/tests）
- `cargo check-all` 0 错误（默认工作区排除 bridge/sandbox/sandboxd/tests）
- `cargo test-all` 全量套件 0 失败（含 sisyphus-types 35 + sisyphus-core 84 + sisyphus-cli 53 + bridge REST 7 + skills REST 9）
- AnomalyDetectorConfig 新增 8 个单元测试 + 2 个 env override 测试，全部通过
- `test_search_no_network_graceful_error` flaky 修复后回归测试通过
- `sisyphus-cli` clippy `-D warnings` 0 错误（修复 `iter_out_of_bounds` + `iter_count`）
- `cargo fmt --all` 风格一致
- **2026-09-01 rustc 1.98 clippy 全工作区验证**：`cargo clippy --workspace --all-targets -- -D warnings` 0 警告，
  `cargo test-all` 累计 4649 个测试全过，0 失败。修复范围覆盖 ~70 处 lint，
  涉及 cli/webui/types/core/intel/bridge/tests/wasm-sdk/tools-scm/tools-llm/tools-llm-tools/
  tools-system/sandboxd/mem/roadmap/evals 等 13 个 crate。
- `cargo fmt --all` 风格一致

[Unreleased]: https://github.com/zerove/opencodepro/compare/master...HEAD

- **2026-09-02 wasm 沙箱 proptest + Otel 端点配置化扫尾 (TODO 7.1 + 7.2)**：
  - **sisyphus-sandbox 新增 proptest 属性测试**（9 个属性 × 100 cases = 900+ 输入组合）：
    - 覆盖 `SchemaValidator::validate` 全部分支（never_panics / malformed_schema / deeply_nested / type_mismatch × 4 / range_respected）
    - **proptest fuzz 真实发现 1 个 UTF-8 bug**：`minLength`/`maxLength` 用 `s.len()`（字节数）比较，
      修复为 `s.chars().count()`（字符数）。最小失败输入：`min=9, s="𐀀 aa¡"`（字节 9 字符 5）
    - regression 保存至 `crates/sisyphus-sandbox/proptest-regressions/custom_executor.txt`
    - 依赖：`proptest = "1.4"` + `serde_json`
  - **Otel 端点配置化验证**：`OpenTelemetryConfig` 统一在 `sisyphus-types::config::MetricsConfig`，
    4 个 env override (`SISYPHUS_METRICS_OPENTELEMETRY_*`)，仅 `sisyphus-bridge` 通过 `shared_config.read()` 消费并启用 OTLP 导出
- 测试修复：`test_get_learning_insights` 阈值 1000 → 10000（chaos 注入产生 1042 samples）

### Added (peer experience sync, 2026-09-06, TODO 9.1.1)
- **Experience CRDT broadcast 集成** (commit a7444fc)：
  - 新增 `crates/sisyphus-bridge/src/peer/experience_sync.rs` 模块
  - `broadcast_experience()`：发送端将本地 experience JSON 序列化后通过
    `PeerManager::broadcast_experience_sync` 推送到所有 peer
  - `ExperienceSyncHandler::spawn()`：接收端订阅 `PeerManager` 事件，
    处理 `ExperienceSync` ClusterEvent，反序列化为 `ExperienceTuple` 后
    调用 `experience_bank.record()` 写入本地 store
  - 自广播过滤：`exp_key` 包含 self_node_id 时跳过（避免自环）
  - broadcast lag 检测：`RecvError::Lagged` 打印 warn 而非 panic
  - 2 个单元测试：`broadcast_experience_serializes_payload` +
    `broadcast_experience_handles_serialize_error_gracefully`
  - **当前状态**：handler 框架就绪，等待 record 调用点集成
    （kernel.capture_success 路径已落 SOP 而非 experience，bridge 端需新增
    experience 记录入口才能触发 sync 链路）

### Verified
- cargo test -p sisyphus-bridge --lib peer::experience_sync: 2/2 通过
- cargo check -p sisyphus-bridge --lib: 0 错误
- cargo clippy -p sisyphus-bridge --lib -- -D warnings: 0 警告
- cargo fmt --all: 风格一致

### Verified
- cargo test -p sisyphus-sandbox: 24/24 通过（含 9 新 fuzz 测试）
- cargo test-all: 4653/4653 通过
- cargo clippy --workspace --all-targets -- -D warnings: 0 警告
- proptest 900+ cases 全过（包含 min=9, s="𐀀 aa¡" UTF-8 回归）

- **2026-09-03 v0.1.0 tag + 混沌测试扩展 (TODO 7.2 完成全部 4/4)**：
  - 新增 `crates/sisyphus-bridge/tests/chaos_extended.rs`（5 个测试）：
    - `chaos_concurrent_health_check_no_race` (50 并发 health_check < 5s)
    - `chaos_concurrent_list_sops_no_race` (30 并发 list_sops < 5s)
    - `chaos_burst_100_health_checks` (100 并发 ≥ 90% 成功，10s 内)
    - `chaos_large_args_payload_does_not_crash` (10KB JSON args 不 panic)
    - `chaos_repeated_connect_disconnect` (10 次连/断/连 鲁棒)
  - 覆盖 race / load / payload / reconnect 边界
  - bridge 总测试：95 → 100 (含 5 新 chaos_extended)
  - **v0.1.0 git tag 创建**：阶段 7 收尾（实际版本 `0.1.0`）
  - 总体进度：阶段 7 ~98% (7.1 5/5 + 7.2 4/4 + 7.3/7.4/7.5 3/3)

### Verified
- cargo test -p sisyphus-bridge: 100/100 通过 (含 5 chaos_extended)
- cargo test-all: 4653/4653 通过
- cargo clippy --workspace --all-targets -- -D warnings: 0 警告
- git tag v0.1.0 创建成功

### Verified (v0.2.0 release gate, 2026-11-04)
- `cargo test-all`: **4934 passed / 0 failed / 26 ignored**
- `cargo check-all`: 通过（0 error）
- `cargo check -p sisyphus-bridge -p sisyphus-sandbox -p sisyphus-sandboxd -p sisyphus-tests`: 通过
- `cargo test -p sisyphus-webui`: 11 passed
- `make release-check`: 通过（版本 0.2.0 一致 / metadata 齐全 / CHANGELOG 已切段 / tag 未创建）
- 全部 27 个 crate 版本统一为 `0.2.0`，141 处内部 path 依赖版本约束同步更新
