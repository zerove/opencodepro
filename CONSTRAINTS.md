# opencodepro 质量约束契约（机器可验，冲突时以本文件数字与命令为准）

> 本文件是全项目唯一门禁口径。`Makefile`、`justfile`、`AGENTS.md`、`DEVELOPMENT_STANDARD.md`、CI 与本文件冲突时，以本文件为准并回改冲突方。
> 流程与角色见全局 `~/.jcode/AGENTS.md` 第 5、5.1 节与全局技能 `role-coordination`；本文件只写本项目数字与命令，不重复全局条文。
> 历史教训：本仓曾因 `rust-toolchain.toml` 缺 `[toolchain]` 表头导致 CI 连续 40 次全红而本地全绿（见该文件头注）；改工具链后必须用 `env -u RUSTUP_TOOLCHAIN cargo --version` 验证解析。

## 1. 唯一门禁入口（宣称完成前必跑）

```bash
make check-all
```

现行定义分两段，缺一不可：① 本地 `make check-all` 即项目 `.cargo/config.toml` 别名 `check-all`（`cargo check --workspace` 并排除 sisyphus-bridge、sisyphus-sandbox、sisyphus-sandboxd、sisyphus-tests 四个重型 crate，改别名须同步本节）；② CI 段另跑 `cargo fmt --check`、`cargo clippy -D warnings`、`cargo deny check`、`cargo machete crates webui evals` 与重型 crate 专项（步骤见 `.github/workflows/ci.yml`，别名本身不含 lint/审计）。任一步非零退出即失败，禁止以本地 check-all 代替 CI 段。

开发中窄门禁（不算完成证据）：

```bash
make ci-quick       # fmt --check + clippy（排除重型）+ lib tests
justrust check -p <crate>
justrust test -p <crate>
```

重型 crate 专项（本地全绿不等于全量，见第 6 节）：sisyphus-bridge / sisyphus-sandbox / sisyphus-sandboxd / sisyphus-tests 因编译开销大被 `test-all` 排除，须单独跑对应 CI 段：

```bash
cargo check -p sisyphus-bridge --no-default-features
cargo clippy -p sisyphus-bridge --no-default-features -- -A clippy::double-must-use -D warnings
cargo test -p sisyphus-bridge --no-default-features --lib
cargo test -p sisyphus-bridge --no-default-features --test webui_contract
cargo run -p eval-runner --bin no-panic-check -- --baseline .sisyphus/quality/panic-baseline.json crates/ webui/
CARGO_BUILD_JOBS=1 make smoke-bridge-record
cargo clippy -p sisyphus-sandbox -- -A clippy::double-must-use -D warnings
cargo clippy -p sisyphus-sandboxd -- -A clippy::double-must-use -D warnings
cargo clippy -p sisyphus-tests -- -A clippy::double-must-use -D warnings
```

CI 红灯面一键复现（`.github/workflows/ci.yml` 的 fmt/审计/桥接/契约/冒烟合集，详见 `Makefile`）：`make ci-parity`。`make ci-quick` 与旧版 `make ci-bridge` 不含 machete、no-panic、bridge no-sandbox clippy 与 smoke，不得作为完成证据。

测试覆盖口径补充：`sisyphus-tests` 的完整跨 crate 集成测试（`crates/sisyphus-tests/tests/` 下 11 个文件）因 wasmtime 重型依赖只在 `nightly.yml` 的 `integration-tests` job 全量运行，PR CI 的 `test-integration` 仅跑 `--lib`；`sisyphus-sandbox` 的集成测试 `tests/wasm_test.rs` 随 PR CI `test-sandbox` job（`cargo test -p sisyphus-sandbox`）运行；`sisyphus-bridge` 的 no-sandbox 集成测试清单（19 个文件）与 `scripts/scan_flaky.py` 的 `BRIDGE_INTEGRATION_TESTS` 必须同步（`skill_market_rest_test` 由 full-features job 覆盖）。

## 2. 数值门禁（唯一来源，禁止双写）

| 项 | 当前值 | 唯一来源 | 守则 |
|---|---|---|---|
| 工具链 | `nightly-2026-08-08`，profile=default | `rust-toolchain.toml` `[toolchain]` | workflow 经 `./.github/actions/setup-rust` 读取，禁止在 workflow 写死版本；升级只改此文件再双版本跑 fmt --check |
| 测试标记数 | 6202（2026-12-15 实测，排除 target） | 本文件基线 | 只增不减；删测试须 PR 说明并由验证者确认等价覆盖 |
| workspace 成员 | 28（26 crate + webui + evals） | `Cargo.toml` `[workspace] members` | 新增 crate 须同步本表、AGENTS 结构节与 book/src/crates.md |
| clippy | `-D warnings`（全量）与分 crate `-A double-must-use -D warnings`（重型） | 本节命令 + `clippy.toml` | 新增 allow 须限期登记（第 5 节）；禁止以 `-A` 掩盖存量警告而不回填 |
| 依赖审计 | `cargo deny check`、`cargo machete crates webui evals` | `deny.toml` + CI | machete 误报只许在对应 crate 的 `[package.metadata.cargo-machete] ignored` 声明（先例 bridge-api prost），不许关全仓扫描 |
| 格式化 | `cargo fmt --all --check`（nightly rustfmt） | rust-toolchain 锁定 | 浮动 nightly 会造成本地绿 CI 红，禁止改回浮动 channel |

覆盖率：本仓 CI 未设行覆盖率阈值（无 tarpaulin/coverage job，`mutants.out` 为变异测试产物非覆盖率），故不虚构百分比；以测试标记数、矩阵用例与 deny/machete 门禁为可验替代。引入覆盖率工具时在本节登记后才生效。

性能门禁口径：自动回归门禁是 nightly 的 `perf-regression` job（`scripts/perf-regression-check.sh cli` 与 `bridge`，阈值唯一来源 `docs/benchmarks/perf-regression-baseline-2026-11-10.json`）与 `http-client-bench`（共享 client 加速比 <1.5x 或相对上次基线 <0.8x 判失败；`.sisyphus/eval-history` 不入库，历史 jsonl 经 actions/cache 在 nightly 间传递）。`bench-core` 的 critcmp >5% 回归只输出 `::warning::`，不阻塞合并，属观察项而非门禁；`mutants.out` 仅为手动变异测试工件。

## 3. 接口与错误模型契约（设计者与实现者共用）

- 错误类型：thiserror 定义的 `CoreError`/`TypesError` 等强类型，禁止 `String` 错误与 `unwrap()`/`expect()`（非测试代码）；失败发声原则：静默回退点须改为显式 warn 或错误传播（近期批次 17-29 为正例，不许回退为吞错）。
- 契约单源：trait 签名改动须审计全部实现者（AGENTS 反模式节）；配置项变更须同步 `config.example.toml`、`apply_env_overrides()` 与 `book/src/configuration.md` 三处，缺一驳回。
- 存储锁：配置与状态写入走存储锁做整写（lock config whole writes 系列提交），禁止无锁快照覆盖窗口（读-改-写须在同一临界区）。
- 沙箱：guest 工具只经 `sisyphus-wasm-sdk` 契约与 sandboxd gRPC，禁止在 core 内直执未沙箱化代码路径；bridge 地址默认 `Config.bridge_address`，CLI `--bridge` 可覆盖。
- 文档计数：活文档禁止硬编码会漂移的计数，须标注「以实跑输出为准」（AGENTS 约定节）；本文件基线计数带日期同理，过期须复测更新。

## 4. 测试矩阵要求

每个新接口、存储路径或调度改动至少覆盖三类，缺一驳回（CI 注明单次全绿证明不了无竞态）：

1. 正常路径：精确断言（状态/Session/序列化整串全等，参照 app-state 与 shared-types 矩阵风格）；
2. 边界：空值 fail-fast、损坏数据回退、分页/版本向量边界、并发整写无覆盖；
3. 错误可见性：解析失败、路径缺失、坏行须发声（warn/错误），并有断言锁定「不静默」。

抗负载/竞态类用例须带日志诊断（参照 server SIGTERM drain 10s 用例）， flaky 须进 `scan-flaky` 而非直接删除或标记忽略。

## 5. 豁免登记（禁止静默放宽）

当前豁免：重型 crate 的 `double-must-use` allow（第 1 节四条）与 machete 的 crate 级 ignored 声明（各 crate 元数据）。新增豁免须逐条登记：规则名、位置、理由、到期日、回填任务编号；到期未处理即视为门禁失败。

## 6. 完成定义

- 日常变更：`make check-all` 全绿 + 验证者原始输出；
- 触及桥接/沙箱/跨进程：另加第 1 节重型 crate 专项全绿（含 no-panic 扫描、`webui_contract` 与 `smoke-bridge-record`；或直接跑 `make ci-parity` 留下原样输出）；
- 仅 `ci-quick`、仅单 crate 或仅本地绿，均不许宣称完成；`DEVELOPMENT_STANDARD.md` 的六步闭环为流程正本，与全局分级冲突时按本文件门禁节裁定流程细节。
