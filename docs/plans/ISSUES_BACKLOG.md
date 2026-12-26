# Sisyphus 优化演进任务列表

> 状态注记（2026-12-26）：Phase 1/2 条目全部完成，无活跃项；后续工作见 `TODO.md` 与 `docs/plans/parallel-coding-agent-maturity-roadmap.md`。

## Phase 1: 基础设施与审计
- [x] #01: 建立性能监测基准线（快照见 `docs/benchmarks/perf-baseline-2026-12-10.md` 与采样 `docs/benchmarks/perf-baseline-cli-2026-12-10.json`；无测试：基线由 `cargo bench -p sisyphus-core --bench lightweight_benches` 与 `scripts/single-node-bench-sample.sh cli` 实跑固化，门禁阈值仍用 `docs/benchmarks/perf-regression-baseline-2026-11-10.json`，高负载样本不作回归判定）
- [x] #02: 审计脚本逻辑迁移至 Rust 原生实现（`sisyphus-audit`，含 `todo` / `todo-semantic` / `orphans` / `ignored` / `bump-version` / `llm-spawns` / `test-paths` / `version` / `doc-counts` / `links` / `workflows` / `dockerfile` / `docker-release` / `test-global-state`；无测试：切换已由 `sisyphus-audit` 各子命令 `--self-check` 与 `make audit-*` 实跑覆盖，旧 Python 脚本已删除）

## Phase 2: 核心性能与架构
- [x] #03: TUI 异步渲染重构（脏标记按需绘制 `needs_redraw` + 消息行数缓存 `cached_msg_lines`/`set_session_detail` 失效；证据：`crates/sisyphus-cli/src/tui/mod_tests.rs::test_dirty_flag_initial_true_and_take_clears`、`crates/sisyphus-cli/src/tui/mod_tests.rs::test_cached_msg_lines_matches_direct_count`、`crates/sisyphus-cli/src/tui/mod_tests.rs::test_set_session_detail_invalidates_cache_on_switch`）
- [x] #04: 认知资产动态召回优化（评测基线 `recall-opt-benchmark` 实跑：向量 R@5=0.550、词法 R@5=0.725、覆盖率融合 hybrid R@5=0.725/MRR=1.000，向量延迟约 1.9ms/query@42docs，42 文档 10 查询标注集；优化：`VectorExperienceBank::lexical_score` 融合 0.6×覆盖率+0.4×Jaccard 替代纯 Jaccard，等权归一化融合实测负优化已弃；证据：`crates/sisyphus-mem/src/experience_bank.rs::test_lexical_score_coverage_dominates`、`crates/sisyphus-mem/src/experience_bank.rs::test_lexical_score_empty_query_zero`）
- [x] #05: SOP DSL 化设计与实现（文本 DSL `parse_sop_dsl`/`SOPGraphConfig::parse_dsl`/`to_dsl`/`validate` 落地于 `crates/sisyphus-types/src/graph_dsl.rs`：行式语法覆盖 wasm/test/retry/branch 四类节点，边与分支目标按名引用消除裸下标手写错位，解析后强制结构校验（空图/重名/边与分支越界）错误经 `TypesError::GraphError` 带行号；子图/视觉/人工节点刻意不做文本形式、显式拒绝。互证：`evals/golden_sop/cases.dsl` 为 50 例 JSON 语料的文本转写，`crates/sisyphus-types/tests/sop_dsl_corpus.rs::dsl_cases_match_json_corpus` 逐例等价断言；证据：`crates/sisyphus-types/src/graph_dsl.rs::tests::parse_all_four_kinds`、`crates/sisyphus-types/src/graph_dsl.rs::tests::validate_catches_out_of_bounds_branch_target`、`crates/sisyphus-types/src/graph_dsl.rs::tests::render_parse_roundtrip`）
