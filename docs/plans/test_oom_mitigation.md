# Sisyphus 测试套件隔离与 OOM 缓解计划

**日期**: 2026-11-22  
**状态**: 部分落地（2026-12-19 现状对齐；本文保留为规划背景）  
**目标**: 针对 `sisyphus-tests` 和 `evals` 等高资源消耗/重型测试套件，制定系统的隔离、条件编译（如 `#[ignore]` 策略）、内存剖析及并发度调优方案，彻底消除 CI 及本地开发中的 OOM 与资源争抢风险。

> **2026-12-19 现状摘要**：重型 crate 的默认排除与 CI 分 job 隔离已落地；
> 重型 Make 目标统一 `CARGO_BUILD_JOBS=1`，并新增 `make test-heavy` /
> `make test-bridge-heavy`（cargo-nextest hash 分区 + `--test-threads 1`）。
> 当前不以 `#[ignore]` 掩盖重型测试（忽略理由受 `make audit-ignored` 门禁
> 约束）。逐项对照见文末「六、现状对照」。

---

## 一、 背景与痛点分析

在 Sisyphus 认知引擎 Rust 工作区中，部分测试套件和评测组件（如 `sisyphus-tests`、`sisyphus-sandbox`、`evals` 中的高负载仿真与静态分析工具）具有以下资源特征：
1. **重型依赖引入**：`sisyphus-tests` 及沙箱相关 crate 涉及 `wasmtime`、`cranelift` 等庞大编译单元和运行时内存开销。
2. **状态共享与并发冲击**：集成测试（如 `single_node_full_stack.rs`、`cross_project_sharing.rs`）在并行执行时会产生大量并发任务、持久化文件 I/O 以及异步 runtime 线程池上下文切换，容易在资源受限环境（或标准 CI Runner）中触发 OOM（Out Of Memory）。
3. **CI 与默认构建门禁隔离**：当前 workspace 已将 `sisyphus-bridge`、`sisyphus-sandbox`、`sisyphus-sandboxd` 和 `sisyphus-tests` 从默认的 `cargo check-all` / `cargo test-all` 中排除（通过 `.cargo/config.toml` 和 `Makefile`），但开发者在全量验收或运行 `cargo test --workspace` 时仍可能遭遇内存峰值超出预期。

---

## 二、 核心优化策略

### 1. 测试套件级解耦与显式激活（Explicit Opt-in）
- **维护默认排除边界**：继续严格保持 `sisyphus-tests`、`sisyphus-sandbox` 等重型 crate 在日常快速检查（`cargo check-all`）中的排除状态。
- **分层执行标准**：
  - **L1 快速迭代**：`cargo test -p sisyphus-core --lib`（单元测试，秒级响应，低内存）。
  - **L2 业务集成**：`make test-tests`（`sisyphus-tests` lib）或 `make test-heavy`（nextest 分区 + 单测试线程跑完整集成测试）。
  - **L3 评测与稳定性**：`cargo run -p eval-runner`；flaky 复跑用 `make scan-flaky-tests`（串行）。

### 2. 大内存测试的 `#[ignore]` 口径（2026-12-19 修正）
- **不把 `#[ignore]` 当内存开关**：重型测试通过默认排除、CI 独立 job、`CARGO_BUILD_JOBS=1` 与串行分区运行；`#[ignore]` 只用于外部前置条件不满足的用例（理由受 `make audit-ignored` 门禁约束）。
- **例外**：纯耗时基准（如 `hook_overhead`）按需手动运行。

### 3. Cargo 编译与测试并发度调优（Profile & Concurrency Control）
- **Codegen Units 细粒度配置**：`Cargo.toml` `[profile.dev.package.*]` 已为 `wasmtime`、`cranelift-codegen`、`reqwest`、`hyper`、`h2`、`syn` 等重型依赖配置 `codegen-units`（如 `cranelift-codegen` 256、`wasmtime` 64），以平衡链接期内存和编译速度。
- **并发度压制（Jobserver Limit）**：重型 Make 目标统一带 `CARGO_BUILD_JOBS=1`；`make test-heavy` / `make test-bridge-heavy` 用 cargo-nextest 按 hash 分区并 `--test-threads 1` 串行执行；`make scan-flaky-tests` 默认串行。实测峰值见 `Makefile` 头部与 `make mem-probe` 注释。

### 4. 评测套件（`evals`）的内存隔离
- `evals` 下的各项静态检查（如 `no_panic_check.rs`、`metrics_coverage.rs`）与离线评测（如 `golden_sop/eval.rs`）采用零外部重型依赖设计（仅依赖 `regex` 等轻量库），应当与重量级运行时沙箱测试在执行流上解耦，避免交叉编译瓶颈。

---

## 三、 实施路线图

1. **阶段 1：基线盘点与清单记录**（部分完成）
   - 已有 `scripts/mem_probe.py` 与 `make mem-probe`，实测数字记录在 `Makefile` 头部与 mem-probe 注释；未建立逐测试内存热点台账。
2. **阶段 2：策略落地与并发加固**（主干完成）
   - 默认排除、CI 按 crate 分 job 隔离、重型目标 `CARGO_BUILD_JOBS=1`、nextest 分区串行已落地；不再批量给重型用例加 `#[ignore]`。
3. **阶段 3：监控与回归验证**（部分完成）
   - 文档指引见本文件与 `Makefile`/`AGENTS.md` 注释；尚无自动化内存回归门禁。

## 六、 现状对照（2026-12-19 核对）

| 规划项 | 当前状态 | 入口 |
|---|---|---|
| 重型 crate 默认排除 | 已落地 | `.cargo/config.toml` 的 `check-all` / `build-all` / `test-all` 排除 `sisyphus-bridge` / `sisyphus-sandbox` / `sisyphus-sandboxd` / `sisyphus-tests` |
| CI 分 job 隔离 | 已落地 | `.github/workflows/ci.yml`：`bridge-check`、`bridge-integration-test`、`test-sandbox`、`test-integration`、`test-sandboxd`、`bridge-test-full` 等独立 job |
| 编译/测试并发压制 | 已落地 | `Makefile` 重型目标 `CARGO_BUILD_JOBS=1`；`make test-heavy` / `make test-bridge-heavy`（nextest hash 分区 + `--test-threads 1`）；`make scan-flaky-tests` 串行 |
| `#[ignore]` 策略 | 口径修正 | 不以 ignore 掩盖重型测试；仅外部前置条件用例 ignore（`make audit-ignored` 校验理由） |
| codegen-units 调优 | 已落地 | `Cargo.toml` `[profile.dev.package.*]` |
| 内存探针 | 已落地 | `scripts/mem_probe.py` + `make mem-probe` |
| 逐测试内存热点台账 / 自动化内存回归门禁 | 未实施 | 按需用 `make mem-probe`、`make scan-flaky-tests` 观测（以实跑输出为准） |
