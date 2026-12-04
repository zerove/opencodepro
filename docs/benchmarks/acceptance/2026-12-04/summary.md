# 单机优先收口验收（2026-12-04）

> 采集日期：2026-12-04（本地）
> 被测代码：`df20fc17`（`master`，含 `69af70b4` / `c04bc97d` / `daee1e7e`）
> 环境：Linux x86_64；Rust 工具链由仓库 `rust-toolchain.toml` 固定；
> 本地 Go 1.27.4（CI 固定 Go 1.22）

## 判定

| 项 | 判定 | 证据 |
|---|---|---|
| `make test-ci` 单次完整运行 | **PASS** | 14/14 步，`TEST_CI_EXIT=0` |
| provider 失败路径（无真实端点） | **PASS** | `PASS=5 FAIL=0 SKIP=2`，exit 0 |
| provider 全链路（需鉴权 mock） | **PASS**（仅 mock） | `PASS=12 FAIL=0 SKIP=0`，exit 0 |
| sandboxd fuel 时序 flaky 修复 | **PASS** | 集成测试 12/12，含目标用例 |
| 远程 CI | **PASS** | run `47181309981` attempt 3 `success` |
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
  会让 job 变红，避免同类失败再次被静默吞掉

## 6. 未覆盖与阻塞

1. **真实云端 provider**：无有效 endpoint/key/model，A 段未获得真实
   completion。需要外部凭据后才能把该项判为 PASS。
2. **本地 ollama**：`~/.ollama/models` 有 `qwen2.5-coder:3b` 与 `gemma4:e4b`
   缓存，但系统内已无 `ollama` 可执行文件，端点 `127.0.0.1:11434` 不可达。
   安装 ollama 属于系统变更，未执行。
3. **macOS runner 容量**：属于 GitHub 托管基础设施波动，已在 attempt 3 通过；
   若再现，只重跑失败 job，不据此判定代码失败。
