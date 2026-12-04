# 单机优先收口验收（2026-12-04）

> 采集日期：2026-12-04（本地）
> 被测代码：`1f14374e`（`master`；本轮含 `69af70b4` / `c04bc97d` /
> `daee1e7e` / `df20fc17` / `1f14374e`）
> 2026-12-05 后续：P0 工具链验证 + P1 bridge flaky 覆盖，见 §7；
> P2 固定可写路径门禁 + P3 setup-java 升级 + P4 sandboxd 定向复跑，见 §8
> 环境：Linux x86_64；Rust 工具链由仓库 `rust-toolchain.toml` 固定；
> 本地 Go 1.27.4（CI 固定 Go 1.22）

## 判定

| 项 | 判定 | 证据 |
|---|---|---|
| `make test-ci` 单次完整运行 | **PASS** | 14/14 步，`TEST_CI_EXIT=0` |
| provider 失败路径（无真实端点） | **PASS** | `PASS=5 FAIL=0 SKIP=2`，exit 0 |
| provider 全链路（需鉴权 mock） | **PASS**（仅 mock） | `PASS=12 FAIL=0 SKIP=0`，exit 0 |
| sandboxd fuel 时序 flaky 修复 | **PASS** | 集成测试 12/12，含目标用例 |
| bridge 集成测试重复扫描（新增，见 §7） | **PASS** | 8 个二进制 × 3 轮，1m15s；发现并修复 registry 外部网络依赖 |
| 远程 CI | **PASS** | run `47359039834`（`1f14374e`）`success`；中途 run `47351164728` 暴露测试隔离缺陷，已修复并复验 |
| 真实云端 provider acceptance | **BLOCKED** | 无真实 endpoint/key/model，未执行 |

**真实 LLM/provider 仍未验证**：mock 与本地服务只覆盖 CLI/配置/HTTP 错误分支，
不能替代真实 provider 的 acceptance 结论。

## 复现

```bash
# 1. 本机完整 CI 模拟（14 步）
make test-ci

# 2. provider 验收（无真实端点时 A0/C1 记 SKIP）
make provider-acceptance

# 3. 真实 provider（需要有效凭据）
SISYPHUS_LLM_ENDPOINT=https://.../v1/chat/completions \
SISYPHUS_LLM_MODEL=<model> \
SISYPHUS_LLM_API_KEY=<key> \
make provider-acceptance
```

预期：真实 provider 可达时 `PASS=12 FAIL=0 SKIP=0`；不可达时 A 段与 C1
必须保留 `SKIP`，不得改写为 PASS。

## 1. `make test-ci`：单次 14/14

一次连续运行完成全部步骤，结尾输出：

```
━━━ 14/14 CLI Build ━━━
cargo build --release -p sisyphus-cli
    Finished `release` profile [optimized] target(s) in 3.28s
━━━ CI simulation complete ━━━
TEST_CI_EXIT=0
```

14 步依次为 Format、Lint Light、Lint Sandbox、Lint Sandboxd、Lint Tests、
Test Light、Test Core、Test Sandbox、Test Sandboxd、Bridge Full Test、
Test CLI Handlers、Test Integration、Bench Core、CLI Build，全部 exit 0。
工作区在运行后保持干净。

说明：Bench Core 的 criterion 输出包含若干 “Performance has regressed” 与
“Performance has improved”，`cargo bench` 不以性能回归作为失败条件；本次退出码
为 0，远程 CI 的 Bench Core job 亦为 success。这是基线噪声，不是测试失败。

## 2. provider 验收

### 2.1 无真实 provider（默认 ollama 端点不可达）

```
== A. 成功路径（真实调用） ==
SKIP  A0 真实 provider 不可达（http://127.0.0.1:11434/v1/chat/completions）
== B. 失败路径（mock 服务 :15987） ==
PASS  B1 401 密钥无效 失败 + 状态码 + 可执行 hint + 未写配置
PASS  B2 404 端点/模型不存在 失败 + 状态码 + 可执行 hint + 未写配置
PASS  B3 协议选错（HTML）失败 + hint 指向 kind + 未写配置
PASS  B4 端点不可达失败 + hint + 未写配置
== C. provider remove ==
SKIP  C1 provider remove 跳过（e2e-local 未注册）
PASS  C2 remove 不存在的 provider 报错可读
== 汇总 ==
PASS=5 FAIL=0 SKIP=2
```

`SKIP` 是正确结果：没有成功写入 `e2e-local` 时不能伪造 remove 成功路径。

### 2.2 需要鉴权的 OpenAI 兼容 mock

用临时 mock 验证 A0 探测确实携带 `Authorization: Bearer`：

```
anonymous probe (GET /v1/models)      -> 401
authorized probe (Bearer test-key)    -> 200
PASS  A0 真实 provider 可达
PASS  A1 provider login 通过真实连通性测试并写配置
PASS  A2 配置写入 [[llm.providers]] 且名称为 e2e-local
PASS  A3 含明文密钥的配置权限为 0600
PASS  A4 provider list 显示已注册 provider
PASS  A5 provider test 真实返回 completion
PASS  B1..B4（同上）
PASS  C1 provider remove 移除条目
PASS  C2 remove 不存在的 provider 报错可读
PASS=12 FAIL=0 SKIP=0
```

该 mock 仅用于证明认证头与 CLI 配置行为；它不构成真实 provider 验收。
临时 mock 未入库（行为：`/v1/models` 与 `/v1/chat/completions` 在缺少
`Bearer test-key` 时返回 401，否则返回 OpenAI 兼容响应）。

### 2.3 本轮修复

| commit | 修复 |
|---|---|
| `69af70b4` | C1 仅在 `e2e-local` 已写入配置时执行，未注册时记 SKIP |
| `daee1e7e` | A0 探测带 `Authorization: Bearer`；`SISYPHUS_LLM_*` 优先、兼容 `LLM_*`；Makefile 先构建 CLI；CLI 缺失时明确报错退出 2 |

## 3. sandboxd fuel 时序 flaky

`test_fuel_limit_actually_bounds_a_runaway_guest` 的根因是首次 WASM
编译/模块加载耗时被计入 `warmup`，导致小预算与冷启动比较不稳定。修复后先独立
编译预热，缓存命中后再比较小/大预算耗时（`c04bc97d`）。

保留原断言语义：`1000x` fuel、fuel-exhausted 错误、
`measured_large < wall_clock`、`measured_large > measured_small`；未放宽阈值、
未加重试、未关闭测试。

`make test-ci` 第 9 步输出：

```
running 12 tests
...
test test_fuel_limit_actually_bounds_a_runaway_guest ... ok
test test_wall_clock_bound_stops_runaway_guest_when_fuel_metering_fails ... ok
test test_without_wall_clock_bound_a_runaway_guest_hangs ... ok

test result: ok. 12 passed; 0 failed; 0 ignored
```

## 4. 远程 CI

### 4.1 最终 run

run `47359039834`（SHA `1f14374e`）最终 `success`（15m48s）：

- 全部 job 成功；Release 因非 tag push 跳过
- `Bridge Integration Tests (no sandbox)` 通过（8 个测试文件，含
  `cluster_integration` 25 例）
- `Go SDK` 通过，且不再出现 `Restore cache failed: Dependencies file is not
  found ... go.sum` 警告
- `Bench Core` 的 `Generate bench dashboard` 与 `Upload bench dashboard
  artifact` 均成功；上传步骤此时已改为 `if-no-files-found: error`
- `Build (macOS)` 3m32s、`Build (Windows)` 3m42s、Linux `Build` 2m21s 全部成功
- Chaos Engineering Test、E2E Smoke 成功

### 4.2 中途失败：测试隔离缺陷（run 47351164728）

run `47351164728`（SHA `1ae93919`）在
`Bridge Integration Tests (no sandbox)` 失败：

```
test test_two_node_strategy_weights_propagate_and_merge ... FAILED <20.601s>
thread '...' panicked at crates/sisyphus-bridge/tests/cluster_integration.rs:1597:6:
B 收策略快照超时: Elapsed(())
```

根因不是网络/时序抖动，而是测试共享落盘状态：`temp_meta_dir` 只按
`node_id + pid` 命名，同一测试二进制内多个用例并行复用 `node-a`，而
`MetaLearner::new` 会从目录读取已落盘样本、`record_outcome` 会写回。
三节点策略用例先在 `node-a` 写入 3 条 `depth-first` 样本，两节点用例随后
加载这些样本再写 2 条，`uses` 变成 5，等待 `uses == 2` 的断言永远不成立。
本地用 `--test-threads=1` 顺序跑两个用例可稳定复现同一 panic。

修复（`1f14374e`）：每个节点实例使用独立目录（`pid` + 原子序号），建前清空，
避免 pid 跨进程复用后读到旧样本。未放宽断言、未加重试、未跳过测试。验证：

- 修复前：两用例顺序运行 → `1 passed; 1 failed`，与 CI 同一 panic
- 修复后：两用例顺序运行 → `2 passed`
- 完整 `cluster_integration` → `25 passed; 0 failed`，耗时由 21.7s 降至 2.4s

### 4.3 更早的 run

run `47181309981`（SHA `df20fc17`）最终 `success`：

- 非 success / skipped job 数：0
- attempt 1、2 的 `Build (macOS)` 均为 GitHub 托管 runner 容量取消，
  注解原文：`The job was not acquired by Runner of type hosted even after
  multiple attempts`；零步骤执行即 cancelled，不是代码失败
- attempt 3 获得 runner，`Build (macOS)` 10m19s 成功
  （`cargo build --release -p sisyphus-cli --target aarch64-apple-darwin`）
- Linux、Windows、macOS 三平台构建、Bridge/Sandbox/Sandboxd/CLI/WebUI 测试、
  Audit sources、Supply-chain audit、Bench Core 全部 success；Release 因非 tag
  push 跳过

## 5. Bench dashboard 附带修复

CI 注解 `Process completed with exit code 1.` 暴露 `bench-dashboard.sh` 在
`set -u` 下引用未赋值的 `BENCH_COUNT`；`continue-on-error` 使 job 一直显示
success，dashboard 产物实际未生成。同脚本另有两处缺陷：读取不存在的
`estimate.json`（criterion 实际写 `new/estimates.json`），以及用两级目录枚举
导致嵌套 bench ID 丢失、`<group>/report` 目录被误列为 bench。

修复（`df20fc17`）后：

- 本地 `SKIP_BENCH_RUN=1`：`bench_count: 30`，exit 0，占位符 0
- CI artifact 下载检查：`Benchmarks (16)`、16 行、占位符 0；16 与 CI bench
  过滤条件一致（含 `convergence_ramp/5`、`observe_bulk/1000` 等嵌套 ID）
- 上传步骤改为 `if-no-files-found: error`：生成步骤仍不阻塞合并，但产物为空
  会让 job 变红，避免同类失败再次被静默吞掉；最终 run `47359039834` 中该步骤
  为 success，证明正常产物不会被误判

## 6. 未覆盖与阻塞

1. **真实云端 provider**：无有效 endpoint/key/model，A 段未获得真实
   completion。需要外部凭据后才能把该项判为 PASS。
2. **本地 ollama**：`~/.ollama/models` 有 `qwen2.5-coder:3b` 与 `gemma4:e4b`
   缓存，但系统内已无 `ollama` 可执行文件，端点 `127.0.0.1:11434` 不可达。
   安装 ollama 属于系统变更，未执行。
3. **macOS runner 容量**：属于 GitHub 托管基础设施波动，已在 attempt 3 通过；
   若再现，只重跑失败 job，不据此判定代码失败。

## 7. 2026-12-05 后续：P0 工具链验证 + P1 bridge flaky 覆盖

提交 `fccdd60f`，远程验证：

- CI run `47383612337`（push，`fccdd60f`）：**success**。含
  `Bridge (full features + sandboxd)` 的
  `bridge_integration_test` / `skill_market_rest_test`，
  以及 `Bridge Integration Tests (no sandbox)` 的 8 文件 job。
- Flaky Scan run `47383706662`（workflow_dispatch，rounds=2）：
  **success**。新增 `bridge-integration-scan` job 3m20s，日志为
  `参与扫描: 8 个 bridge 集成测试二进制 × 2 轮` → `进度 16/16` →
  `全部通过`；lib job 4m16s，`15 个 crate × 2 轮` → `30/30` → `全部通过`。

### 7.1 P0 工具链一致性

此前 `AGENTS.md` 记录 `nightly-2026-08-08` 因 TLS 失败未安装、与 stable
`1.100.0` 的一致性未验证。2026-12-05 已安装并实测：

```text
env -u RUSTUP_TOOLCHAIN rustc --version            # 1.99.0-nightly (771916f90 2026-08-08)
env -u RUSTUP_TOOLCHAIN cargo fmt --all --check    # exit 0
RUSTUP_TOOLCHAIN=1.100.1 cargo fmt --all --check   # exit 0
```

同时修正两处过时说明：

- `rust-toolchain.toml`：删除「日期必须与 ci.yml fmt job 的 `toolchain:`
  输入同步」的旧说法；实际由 `.github/actions/setup-rust` 读取本文件，
  工具链只有一个来源。
- `AGENTS.md`：把「1.100.0 未验证」改为已实测结论。

### 7.2 P1 bridge 集成测试纳入 flaky 扫描

`scan_flaky.py` 新增 `--suite bridge-integration`：

- 清单与 ci.yml 的 8 个 `--no-default-features` 集成测试文件一致；
- 用 `cargo test --no-run --message-format=json` 的 `compiler-artifact`
  精确取 executable 路径，不靠 mtime/文件名猜测（实测按文件名 glob 会把
  `.d` 依赖文件当成二进制，报不可执行）；
- 构建失败或产物缺失返回退出码 2，不假绿；
- 超时时保留 libtest 部分输出（原实现丢弃现场，只剩 `TIMEOUT`，无法判断
  卡在哪个用例）。

新增 `flaky-scan.yml` 的 `bridge-integration-scan` job 与
`make scan-flaky-bridge`。

### 7.3 扫描发现的第二个真实隔离缺陷

首次 2 轮扫描在 `test_negative_install_skill_invalid_name` 超过 180s。
根因：

- `bridge_integration_test.rs` 的 `setup_bridge_with_kernel()` 使用
  `Config::default()`，registry URL 是 `https://registry.sisyphus.ai`；
- `RemoteSkillRegistry::install_skill` 用 `reqwest::Client::new()`（无超时）
  请求该 URL。本机有 HTTP 代理时每个请求挂 30s，4 个非法名字 = 120s，
  两个实例并发时超过 180s；
- CI 无代理、DNS 失败很快，所以单次 CI 一直绿；本地/带代理环境会挂。

本机所有 loopback 端口被黑洞（`curl` 到 `127.0.0.1:1` / `:9` / `:8080`
均超时），因此不能靠「本地未监听端口」快速失败。修复：测试 setup 把
`config.registry.registry_url` 设为 `invalid://registry`——reqwest 立即
拒绝，不产生任何网络请求。`skill_market_rest_test.rs` 的 setup 同样处理
（`test_search_skills_unreachable_registry_returns_empty` 原本也依赖外部
registry）。未放宽断言、未跳过测试。

验证：

- 修复前：`test_negative_install_skill_invalid_name` 单跑 120.8s，
  `test_install_skill_with_dummy_llm` 30.2s；
- 修复后：两者均约 0.15s；
- `--suite bridge-integration --rounds 3 --jobs 2 --threads 4`：
  8 个二进制 × 3 轮全部通过，1m15s；
- 默认 `--suite lib --rounds 1`：14 个 crate 全部通过；
- `skill_market_rest_test`：5/5，0.16s；
- `cargo fmt --all --check`、bridge no-default-features test clippy、
  `make audit` 全部通过。

### 7.4 未做的生产变更

`RemoteSkillRegistry` 的 `reqwest::Client::new()` 仍无超时：真实用户在坏
代理/慢 registry 下调用 install/search 仍可能长时间挂起。本次只修测试
隔离，未改生产行为（功能冻结期）；如需硬化，应单独加 client timeout 并
补测试。

## 8. 2026-12-05 后续：P2 固定可写路径门禁 + P3 setup-java + P4 sandboxd 扫描

### 8.1 P2：测试固定可写路径门禁

新增 `scripts/audit_test_paths.py`：扫描测试区（`tests/` 目录与
`#[cfg(test)]` / `#[test]` 之后的代码）里的写调用（`fs::write` /
`create_dir(_all)` / `remove_dir(_all)` / `File::create` / `fs::copy` /
`fs::rename` 等），路径必须含唯一化成分（`tempdir()` / `process::id()` /
`SystemTime` / `rand` / `uuid`），或经同函数 `let` 链来自 `tempdir()`。
相对路径字面量（写入 crate 根）、固定绝对路径、`temp_dir().join("固定名")`
均报出；只读操作、纯数据断言、函数参数等静态无法判定的不报（宁可漏报，
不让门禁变成噪音）。负向测试可用 `// audit-test-paths: <理由>` 行级豁免，
空理由无效。

门禁抓出并修复 3 处真实违规：

- `crates/sisyphus-core/tests/router_test.rs`：`"test_router_verify.txt"`
  相对路径写入 crate 根——并发实例互踩，断言 panic 时 cleanup 被跳过、
  文件残留在源码树。改为 `tempfile::tempdir()`。
- `crates/sisyphus-cli/src/handle_metrics.rs`：两个用例使用固定
  `temp_dir().join("sisyphus_metrics_records_test")` /
  `"sisyphus_metrics_rotated_test"`，先 `remove_dir_all` 再建——同一二进制
  两个实例并发时互删目录。改为 `tempfile::tempdir()`。
- `crates/sisyphus-tools-executor/src/executor/util_cmds.rs`：git blame 注入
  marker 用固定名；改为追加 `process::id()` 后缀。

接入 `make audit`（`audit-test-paths`）与 CI `Audit sources` job。脚本内置
判别用例自检（`--self-check`，正例/反例/范围规则），扫描目录自动发现、
不硬编码清单。

验证：

- `make audit-test-paths`：扫描 0 违规 + 自检通过；
- `make audit`：全部审计通过；
- `cargo fmt --all --check`：通过；
- 定向测试：`router_test` 1/1、`sisyphus-cli` bins 54/54（含
  `handle_metrics` 两条聚合用例）、`util_cmds::security_tests` 1/1；
- 远程 CI run `47401708212`：`Audit sources` job 成功（新门禁在 CI 生效）。

### 8.2 P3：`actions/setup-java` v4 → v6

官方已将 setup-java v1–v4 标记 deprecated，当前最新为 v6.3.0。本仓库用法
（`distribution: temurin`、`java-version: '17'`、不启用 `cache`）不受 v6
breaking changes 影响（移除 AdoptOpenJDK、`jdkFile` → `jdk-file`）。变更仅
`ci.yml` 一行，由 `Toolchain E2E (go/python/maven)` job 验证。

验证：远程 CI run `47403483829`（`34fe151a`）的
`Toolchain E2E (go/python/maven)` job 成功——Maven 探针在 v6 下正常安装
JDK 17 并完成编译/测试。

### 8.3 P4：sandboxd 集成测试定向重复扫描

sandboxd 有 12 个真实 spawn daemon + wasmtime 的集成用例，其中 wall-clock
兜底与 fuel 限额属于时间敏感逻辑，恰是低频失败的高发区。但它被默认 lib
扫描排除（本机 19.5 GiB，构建 `-j 2` 就可能 OOM），此前只有 CI 单次覆盖。

- `scan_flaky.py` 新增 `--suite sandboxd-integration`：复用 bridge 套件的
  `cargo test --no-run --message-format=json` 精确定位二进制（不扫历史
  残留产物），默认 `threads=1` / `jobs=1` 串行复跑——并行负载会让计时断言
  测到机器负载而不是代码缺陷，制造假 flaky。
- `make scan-flaky-sandboxd`：`CARGO_BUILD_JOBS=1`，默认 8 轮。
- `flaky-scan.yml` 新增 `sandboxd-integration-scan` job（独立 runner，
  `threads=1`/`jobs=1`，轮数沿用 workflow 输入）。

本地验证：

- 单次运行：12/12 通过（构建 3m23s，测试 20.2s）；
- `make scan-flaky-sandboxd ROUNDS=8`：8 轮串行全部通过，206s（约 25.7s/轮）；
- 默认 lib 套件回归（`_integration_binaries` 重构后）：`--suite lib
  --rounds 1`，16 个 crate 全部通过，45s；
- 远程 Flaky Scan run `47403508770`（`workflow_dispatch`，rounds=4）：
  `Sandboxd integration flaky scan` job 成功——构建约 96s，4 轮串行约
  101s（约 25s/轮），全部通过；Summary step 正常输出，失败上传 step 按
  预期跳过（无失败）；
- 默认 lib 扫描对 sandboxd 的排除保持不变（构建内存约束真实存在），新 job
  只构建这一个 crate，不触碰 workspace 全量构建。

### 8.4 远程 CI 汇总

- CI run `47403483829`（`34fe151a`，P3+P4）：最终 **success**。首轮
  `Build (macOS)` 未分配到 runner（`runner_name` 为空、无任何 step 记录），
  排队 15 分钟后被 GitHub 取消——基础设施问题，与变更无关；`gh run rerun
  --failed` 重跑后该 job 成功。`Release` job 按设计跳过（非 tag 推送）。
- Flaky Scan run `47403508770`（`workflow_dispatch`，rounds=4）：三个 job
  （lib / bridge / sandboxd）全部 success。
- 注：P2 单独的 run `47401708212` 也遇到同一次 macOS runner 取消；其
  `Audit sources` 与 `Toolchain E2E` 等 job 均成功，且后续 run `47403483829`
  已包含 P2 全部变更并通过。
