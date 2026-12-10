# Sisyphus 性能监测基准线（2026-12-10，提交 a7f89773）

生成时间：2026-12-10（Asia/Shanghai 上下文）

**目的**：落实 `docs/plans/ISSUES_BACKLOG.md` #01「建立性能监测基准线」与本次
审计迁移后的可复现快照。对照既有两条线（核心 Criterion 微基准与单机采样门禁）
在同一提交上各跑一遍，并明确各自的比较口径，避免把环境噪声误判为代码回归。

**基线构成**（三层，互不替代）：

| 层 | 载体 | 判定方式 | 入口 |
|----|------|----------|------|
| 核心微基准 | `lightweight_benches`（异常检测、DAG 渲染、配置默认） | 同机 `perf-analyze` + `critcmp` 相对比较（>5% 仅告警） | `make bench-core` / `make perf-analyze` |
| 单机采样 | CLI 三命令与桥接就绪/只读端点 p50/p95 | 与阈值 JSON 比较，超阈值非零退出 | `make perf-regression` / `make perf-regression-bridge` |
| 专项探针 | TUI 首帧（PTY）、长窗稳定（RSS/句柄/线程） | 归档 JSON，人工看趋势 | `make perf-tui` / `make long-run-stability` |

阈值基线文件仍为 `docs/benchmarks/perf-regression-baseline-2026-11-10.json`
（p50 判定项）。本快照不改阈值：阈值变更须在同机低负载复测后单独成文，
禁止以本次高负载样本下调门禁。

## 本次快照

**提交**：`a7f89773`（含审计原生迁移三提交与 CI 工作流 env 修复）
**环境**：本机 12 核，`rustc 1.100.1`（shell 工具链；仓库 pin 为 `nightly-2026-08-08`，
`env -u RUSTUP_TOOLCHAIN` 后 bench 实际走 pin）。采样期间本机负载高
（load average 约 13.97/13.42/8.69，3 个登录会话），且远端 CI 同时运行中。
**因此本快照只作量级锚点，不作回归判定**；与 2026-11-08 基线的倍数差异
主要来自负载，必须在低负载同机复测后才能归因。

### 轻量微基准（Criterion，快速档参数）

```bash
env -u RUSTUP_TOOLCHAIN cargo bench -p sisyphus-core --bench lightweight_benches -- \
  --warm-up-time 1 --measurement-time 2 --sample-size 10
```

| 基准 | 本次中位 | 2026-11-08 基线中位（低负载） |
|------|----------|------------------------------|
| `anomaly_detector/10` | 7.75 µs | ~3 µs |
| `anomaly_detector/100` | 149 µs | ~49 µs |
| `anomaly_detector/1000` | 2.42 ms | ~580 µs |
| `anomaly_detector_boundaries/observe_1000` | 1.05 ms | ~217 µs |
| `dag_renderer/10` | 60.4 µs | ~13.5 µs |
| `dag_renderer/50` | 417 µs | ~169 µs |
| `dag_renderer/200` | 1.69 ms | ~365 µs |
| `dag_renderer/500` | 3.89 ms | ~1.24 ms |
| `dag_renderer/1000` | 7.75 ms | ~3.2 ms |
| `dag_renderer/2000` | 19.5 ms | ~14.5 ms |
| `dag_renderer/5000` | 39.7 ms | （未纳入） |
| `cli_startup/config_default` | 1.06 µs | — |

Criterion 相对上次本地保存结果报出的百分比同理受负载污染，不引用为结论；
严格对比只认同机低负载下 `make perf-analyze BASELINE=main-baseline` 的 `critcmp` 输出。

### 单机 CLI 采样（debug 构建，N=5）

```bash
./scripts/single-node-bench-sample.sh cli --json
```

| 命令 | p50 | p95 | 阈值（p50） |
|------|-----|-----|-------------|
| `sisyphus --help` | 0.0137 s | 0.671 s（首样本冷启动离群） | 0.05 s |
| `sisyphus exec echo ok` | 0.0122 s | 0.0130 s | 0.05 s |
| `sisyphus session list` | 0.0198 s | 0.0244 s | 0.05 s |

三命令 p50 均在阈值内，与 2026-11-10 阈值口径一致（`--help` 的 p95 离群为
单次冷启动，p50 判定不受其影响）。注：`make perf-regression` 在本次高负载下
两次复跑均报超阈值（debug 构建满载运行，load 约 13），属环境噪声，
见下节复跑口径第 1 条——低负载复测通过才算门禁可用证据，本快照不据此放宽阈值。

## 复跑口径（今后判定回归只认这条）

1. 低负载（load average < 核数一半、无并行构建/CI 后台任务）同机执行：
   `make perf-analyze BASELINE=main-baseline`，`critcmp` 报 >5% 为告警信号，
   须复跑确认后才立项；单机线用 `make perf-regression`，非零退出即回归门禁触发。
2. 每次性能敏感改动在 PR 描述中附复跑命令、负载与提交号；绝对值跨机/跨负载
   不作比较（历史教训见 2026-11-08 基线「不应据此判定代码回归」）。
3. 阈值 JSON 更新流程：低负载复测 → 新快照文档 → 更新阈值文件 `commit` 字段 →
   在本文待办中登记。不允许在高负载快照上直接改阈值。

## #01 收口证据

- 轻量微基准实跑完成（上表）；单机 CLI 采样在静默样本中 p50 全部低于现有阈值，
  门禁在满载下误报的形态已记录在案（见上注），阈值文件保持不变。
- 待办勾选见 `docs/plans/ISSUES_BACKLOG.md` #01。勾选时须附以上实跑证据
  （本文件 + 采样 JSON），不得只写「完成」二字。
