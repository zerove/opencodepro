# Sisyphus 优化演进任务列表

## Phase 1: 基础设施与审计
- [ ] #01: 建立性能监测基准线
- [x] #02: 审计脚本逻辑迁移至 Rust 原生实现（`sisyphus-audit`，含 `todo` / `todo-semantic` / `orphans` / `ignored` / `bump-version` / `llm-spawns` / `test-paths` / `version` / `doc-counts` / `links` / `workflows` / `dockerfile` / `docker-release` / `test-global-state`；无测试：切换已由 `sisyphus-audit` 各子命令 `--self-check` 与 `make audit-*` 实跑覆盖，旧 Python 脚本已删除）

## Phase 2: 核心性能与架构
- [ ] #03: TUI 异步渲染重构
- [ ] #04: 认知资产动态召回优化
- [ ] #05: SOP DSL 化设计与实现
