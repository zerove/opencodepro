BRIDGE_DEPS = crates/sisyphus-bridge/src/main.rs crates/sisyphus-bridge/Cargo.toml crates/sisyphus-bridge-api/proto/bridge.proto
# Build targets for crates excluded from workspace commands.
#
# Memory notes:
#   Full `cargo check --workspace` OOMs on <16GB machines due to wasmtime/cranelift deps.
#   Three crates pull in wasmtime: sisyphus-sandbox (direct), sisyphus-tests (direct),
#   and sisyphus-bridge (default features enable optional sandbox).
#
# Strategy: never use `cargo check --workspace` in CI. Instead:
#   - Lightweight batch: `--workspace --exclude <3 heavy crates>`
#   - Heavy crates get per-crate jobs (isolated, no OOM)
#
# sisyphus-bridge  — rustc 1.96.0 type-checking ICE (SIGTERM during `cargo check`).
#                    RESOLVED in nightly 1.98.0+; ships with 1.97.0 stable on 2026-07-09.
#                    While on 1.96.0: `make check-bridge-160` uses -C lto=off.
# sisyphus-sandbox — heavy wasmtime/cranelift deps; rarely needs recompiling.
# sisyphus-core   — wasmtime transitive dep; full test needs CARGO_BUILD_JOBS=1.
# sisyphus-tools-* — 10 sub-crates, lightweight, fast to check individually.
#
# 内存约束（2026-10-02 实测）：在 19.5 GiB 机器上并行链接多个重型测试二进制会
# OOM，报 `linking with cc failed` 或 `could not exec the linker cc`。因此所有会产生
# 多个测试二进制的目标都显式带 CARGO_BUILD_JOBS=1。直接敲 `cargo test` 不受此保护，
# 需自行加 -j 1。
#
# ⚠ 修正（2026-10-08 再核）：当时记录的 `vm.overcommit_memory=2`（严格模式）**已不成立**。
#   2026-10-08 实测 `/proc/sys/vm/overcommit_memory` = **0**（启发式宽松模式）。
#   那条观察本身没造假——2026-10-04 那天确实可能是 2——但它是**环境状态**，
#   不是仓库属性，写死在注释里会误导后来的人。
#   保留原结论：链接期撞上限仍会抛 EAGAIN（`what(): Resource temporarily unavailable`）
#   → SIGABRT，即便 free available 还有 10 GiB。**排查务必看 Committed_AS，
#   别拿 free available 当「已排除 OOM」的依据**（我犯过这个错）。
#   `make rustc-abort-forensics` 会实时打印提交内存占限比。
#   换机器或改 sysctl 后，请用下面的命令重新核对再下结论：
#     cat /proc/sys/vm/overcommit_memory
#
# 内存实测（2026-10-08，用 scripts/mem_probe.py 采样，**冷编译**
#   sisyphus-sandbox 含 cranelift/wasmtime 全套）：
#
#     并行度   rustc 并发驻留峰值   进程数   冷编译耗时
#     默认 12        2.22 GB         12      411.9s
#     -j 1           633 MB          1      >600s（未跑完）
#
#   两个要点：
#   1. **单个** rustc 峰值就有 633 MB（cranelift），所以这不是「多进程才有的问题」；
#      -j 1 也不能保证安全，只是把风险从 2.22 GB 降到 633 MB。
#   2. **别把 Committed_AS 绝对值当成编译的影响**——本机 IDE 的 7 个 java 进程
#      就占了 22.9 GB（基线就已 106.9% of CommitLimit），编译根本没参与。
#      真正的编译增量只有 1.58 GB。第一次测量就踩了这个坑，得出「编译导致
#      超限」的错误结论，进而想去调一个根本不相关的旋钮。
#      用 mem_probe.py 看的是**增量**，不是绝对值。
#
#   真正的瓶颈是常驻进程而非编译。但编译侧的 12 并行仍会额外吃掉 2.22 GB，
#   所以本文件里所有会产生多个测试二进制的目标都显式带 CARGO_BUILD_JOBS=1。
#   注意：**裸敲 `cargo` 不受此保护**（.cargo/config.toml 无 [build] jobs 兜底），
#   会用 nproc=12 并行。改并行度请用 make 目标，不要裸敲。
#
# 磁盘约束（2026-10-08 实测）：多套构建变体（--no-default-features、--features sandbox）
#   并存会让 target/ 累积大量陈旧产物，实测涨到 130 GB（deps 下 11003 个 rlib，
#   libtower 一个包就有 184 个不同 hash 的副本）。用 `make target-gc` 回收，
#   默认只删 14 天前的产物且保护 bridge/sandbox 等单独构建的 crate。
#
# Usage:
#   make check-all         # lightweight batch (alias: --exclude bridge/sandbox/tests)
#   make ci-parity         # 复现 CI 红灯面（fmt/check-all/clippy/deny/machete/no-panic/bridge/契约/smoke）
#   make check-sandbox     # sandbox alone (wasmtime, isolated)
#   make check-tests       # integration tests alone (wasmtime, isolated)
#   make check-bridge      # bridge alone
#   make check-bridge-160 # check bridge only (1.96.0 fallback with -C lto=off)
#   make build-bridge     # build bridge only
#   make test-bridge      # test bridge only
#   make test-bridge-dedicated  # manual: ignore 标记的专用 runner 用例 (单任务/串行)
#   make test-core        # full sisyphus-core test suite
#   make test-core-quick  # lib-only sisyphus-core tests (~2s)
#   make test-heavy       # sisyphus-tests integration tests, nextest partitions, serial
#   make test-bridge-heavy # bridge (no-default-features) + sandbox lib, nextest, serial
#   make test-tools       # test all 11 sisyphus-tools-* sub-crates (lib only, fast)
#   make check-tools      # check all 11 tools sub-crates
#   make target-gc        # 预览可回收的磁盘空间（不会删除）
#   make target-gc-apply  # 真正回收 14 天前的产物


TOOLS_PACKAGES = \
	sisyphus-tools-agent sisyphus-tools-build sisyphus-tools-core \
	sisyphus-tools-executor sisyphus-tools-llm sisyphus-tools-llm-tools \
	sisyphus-tools-mcp sisyphus-tools-scm sisyphus-tools-session \
	sisyphus-tools-system sisyphus-tools-audit

HEAVY_PACKAGES = sisyphus-sandbox sisyphus-sandboxd sisyphus-tests

.PHONY: all check-all build-all test-all test-all-chunk test-all-chunk-reset test-chunk-selfcheck scan-flaky scan-flaky-bridge scan-flaky-sandboxd scan-flaky-tests flaky-replay rustc-abort-forensics
.PHONY: check-bridge build-bridge test-bridge check-bridge-160
.PHONY: check-bridge-nosandbox test-bridge-nosandbox
.PHONY: check-sandbox build-sandboxd test-sandbox check-sandboxd test-sandboxd test-tests check-tests test-heavy test-bridge-heavy
.PHONY: test-bridge-full test-bridge-dedicated test-cli-handlers smoke-bridge-record smoke-cognitive-regression
.PHONY: test-ci
.PHONY: perf-analyze
.PHONY: perf-regression perf-regression-bridge perf-tui long-run-stability cognitive-stage-baseline cognitive-stage-snapshot cognitive-stage-snapshot-summary
.PHONY: target-gc target-gc-apply target-size
.PHONY: dev-tui run-tui clean
.PHONY: dev ci-quick dev-fmt dev-clippy dev-test ci-bridge ci-parity

all: check-all

# — 一键开发入口（阶段 7.4 DX）—

# make dev: 完整本地验证流水线 (轻量级 + bridge)
# 跳过重型 crate (sandbox/tests)，按依赖顺序:
#   1) fmt 校验     → 防止风格漂移
#   2) clippy 严格  → 提前抓 lint
#   3) lib 单元测试  → 快速回归
#   4) bridge 单独   → 单独验证（重型 crate）
dev: ci-quick ci-bridge
	@echo ""
	@echo "✅ 完整本地验证通过（fmt + clippy + lib tests + bridge clippy）"

# make ci-quick: 不含重型 crate 的快速检查（默认开发循环）
ci-quick: dev-fmt dev-clippy dev-test
	@echo "✅ ci-quick: fmt + clippy + lib tests"

# make dev-fmt: 仅 fmt 校验
dev-fmt:
	@echo "━━━ 1/4 fmt check ━━━"
	cargo fmt --all --check

# make dev-clippy: 全工作区 clippy 严格（排除重型）
dev-clippy:
	@echo "━━━ 2/4 clippy ━━━"
	cargo clippy --workspace --exclude sisyphus-bridge --exclude sisyphus-sandbox --exclude sisyphus-sandboxd --exclude sisyphus-tests -- -D warnings

# make dev-test: lib 单元测试
dev-test:
	@echo "━━━ 3/4 lib tests ━━━"
	cargo test --workspace --exclude sisyphus-bridge --exclude sisyphus-sandbox --exclude sisyphus-sandboxd --exclude sisyphus-tests --lib

# make ci-bridge: bridge 单独 clippy（与 CI `Bridge (no sandbox)` 同参数）
# 必须带 `--no-default-features`：默认 features 会启用 sandbox/wasmtime，
# 且 CI 是在 no-sandbox 口径下跑 `-A clippy::double-must-use -D warnings`。
ci-bridge:
	@echo "━━━ 4/4 bridge clippy (CI: --no-default-features) ━━━"
	cargo clippy -p sisyphus-bridge --no-default-features -- -A clippy::double-must-use -D warnings

# make ci-parity: 本地复现 CI 的“红灯面”（与 .github/workflows/ci.yml 对齐）。
#
# 为什么需要它：`make check-all` / `ci-quick` / 旧版 `ci-bridge` 都不覆盖
# `cargo machete`、no-panic 扫描、bridge `--no-default-features` clippy、
# bridge 集成契约测试与 smoke-bridge-record。结构性拆分（搬文件）或默认行为
# 变更漏改一个调用点时，本地全绿而 CI 红（2026-12-12–16 连续失败即此模式）。
# 较重但确保与 CI 失败面一致；改动 bridge / tools-executor / 权限默认值后必跑。
ci-parity:
	@echo "━━━ 1/5 fmt + check-all + 轻量 clippy ━━━"
	cargo fmt --all --check
	$(MAKE) check-all
	cargo clippy --workspace --exclude sisyphus-sandbox --exclude sisyphus-sandboxd --exclude sisyphus-tests --exclude sisyphus-bridge -- -A clippy::double-must-use -D warnings
	@echo "━━━ 1b/5 p3 schema 契约 smoke（只读） ━━━"
	$(MAKE) p3-schema-smoke
	@echo "━━━ 2/5 deny + machete + structural audit ━━━"
	cargo deny check
	cargo machete crates webui evals
	cargo build -q -p sisyphus-tools-audit --bin sisyphus-audit
	$(MAKE) audit AUDIT_BIN=./target/debug/sisyphus-audit
	@echo "━━━ 3/5 no-panic 扫描 ━━━"
	cargo run -p eval-runner --bin no-panic-check -- --baseline .sisyphus/quality/panic-baseline.json crates/ webui/
	@echo "━━━ 4/5 bridge (no sandbox) ━━━"
	cargo check -p sisyphus-bridge --no-default-features
	cargo clippy -p sisyphus-bridge --no-default-features -- -A clippy::double-must-use -D warnings
	cargo test -p sisyphus-bridge --no-default-features --lib
	@echo "━━━ 5/5 webui 契约 + bridge record smoke ━━━"
	cargo test -p sisyphus-bridge --no-default-features --test webui_contract
	CARGO_BUILD_JOBS=1 $(MAKE) smoke-bridge-record

# — workspace commands (exclude heavy crates) —
#
# 2026-10-04 补：`check-all` / `build-all` 原先没带 CARGO_BUILD_JOBS=1，
# 与 `test-all` 不一致。实测本机会在 `cargo check-all` 默认并行下撞
# rustc SIGABRT（ICE 标记 `0x0`），与 Makefile 头部记录的 OOM 现象同源。
# `check` 虽然不链接最终二进制，但 rustc 前端的 codegen 峰值同样吃内存。
#
# ⚠ 实测修正（2026-10-04 晚）：`test-all` **已带** `-j 1` 仍出现过一次 SIGABRT，
# 同一条命令重跑即通过。**根因已查明**（详见头部注释与取证目标）：
# 链接期 rust-lld 撞 `Committed_AS` 上限抛 EAGAIN。`-j 1` 把并行链接数
# 降到 1，确实降低提交峰值——它**不是**无效，只是无法消除单链接器的占用。
# 遇到 SIGABRT：**直接重跑**，并用 `make rustc-abort-forensics` 留现场。

check-all:
	CARGO_BUILD_JOBS=1 cargo check-all

build-all:
	CARGO_BUILD_JOBS=1 cargo build-all

test-all:
	CARGO_BUILD_JOBS=1 cargo test-all
	@echo ""
	@echo "━━━ ⚠️  本次未覆盖的 crate ━━━"
	@echo "sisyphus-bridge / sisyphus-sandbox / sisyphus-sandboxd / sisyphus-tests"
	@echo "因编译开销大被排除。它们是本仓**唯一做跨进程/跨组件验证**的地方"
	@echo "（tonic / gRPC / wasmtime / TcpListener），本地全绿 ≠ 全量验证。"
	@echo "这四个 crate 在 CI 中有对应 job："
	@echo "  .github/workflows/ci.yml — bridge_integration_test / skill_market_rest_test / sisyphus-tests --lib"
	@echo "本地需单独验证请用： cargo test -p sisyphus-bridge --no-default-features --lib"

# 逐 crate 跑 test-all 的每个成员，每跑完一个就把「状态 + 耗时」追加到
# .testall-state（单行 "<crate> <ok|timeout|fail> <秒>"）。
#
# 为什么要这个而不是直接用 `make test-all`：
# `cargo test --workspace` 是一次性调用，23 个 crate 串在同一进程里，
# 任一环节卡住（或被 600s 外部超时打断）就**全部白跑**，且 `tail` 缓冲
# 让你看不到中间进度，只能看到最后几行。
# 实测 2026-10-08：`make test-all` 跑满 600s 被杀，已完成 24 个测试
# 二进制却一条结论都拿不到。
#
# 而 `make test-all` 内部那条超时用例（cognitive_trace_persist_test）
# 在隔离复跑时只要 29.29s，在全量并发下却要 306.47s —— 逐 crate 跑
# 既能拿到完整结论，也能看出哪些用例对负载敏感。
#
# 实测耗时（2026-10-09，回收 93.4 GB 磁盘之后）：23 个 crate 全部通过，
# 0 失败 0 超时。**总计约 2650s（44 分钟）**，而不是早期记的 2405s ——
# 那个数字只是 22 个 crate 的和：`sisyphus-core` 是在外层 bash 被超时
# 杀掉后、作为孤儿进程跑完的（32 个 ok 块 / 0 失败，已核验），我随后手动
# 把它记进了 .testall-progress，因此它没有对应的计时行，累加时被漏掉。
# 由进程启动时刻与日志最后写入时间反推，core 约 247–274s。
# 2405s 与「23/23 全过」并不矛盾，但两者不可同时相加使用。
#
# 最慢的几个：sisyphus-cli 364s、sisyphus-knowledge 229s、
# sisyphus-intel 219s、sisyphus-mem 208s。这解释了为什么单次
# `make test-all` 必然超时：总耗时是 600s 上限的四倍多。
#
# 「记录」为什么交给子进程：父 shell 被外部超时杀掉时，正在跑的 crate
# 作为孤儿进程跑完并通过，但父 shell 一死就没人写耗时——2405s 漏算 core
# 就是这么来的。现在 scripts/run_one_chunk.sh 用 setsid 脱离父进程组执行，
# 并用 O_APPEND 单行追加落盘，父 shell 只轮询结果行。
# 自检（含真实进程组 SIGKILL 与去掉 setsid 的变异对照）：
#   make test-chunk-selfcheck
#
# 用法：
#   make test-all-chunk        # 跑全部，已完成的自动跳过
#   make test-all-chunk-reset  # 清空进度，下次从头跑
#
# 逐个跑还能给每个 crate 单独计时，从而定位“哪个 crate 是慢的那个”。
test-all-chunk:
	@bash scripts/run_test_chunks.sh

test-all-chunk-reset:
	@rm -f .testall-progress .testall-state .testall-state.log.* .testall-chunk.log .testall-chunk.log.* .testall-chunk-summary.log
	@echo "已清空进度，下次 make test-all-chunk 将从头开始"

# 自检：证明 run_one_chunk.sh 真的能在父进程组被 SIGKILL 后仍然记录结果。
# 必须有这一步，否则「父进程死了也能记」只是一句没人验证过的说法。
# 内含阳性对照与变异对照（强制禁用 setsid 后必须不再记录）。
test-chunk-selfcheck:
	@bash scripts/selfcheck_run_one_chunk.sh

# 概率性失败（flaky test）扫描：把每个 crate 的 lib 测试二进制重复跑多轮，
# 统计失败率。单次 `cargo test` 全绿无法证明不存在竞态——本项目多处缺陷
# 失败率都在 1/16 以下，只在高频复跑下才暴露。
#
# 用法：make scan-flaky ROUNDS=32
#
# 排除项与 test-light 一致：bridge / sandboxd 在本仓库会 OOM（19.5 GiB 下
# -j 2 都不安全）。脚本的 SLOW_CRATES 只排除「慢」crate，不含这两个，
# 所以排除必须写在这里——否则预编译阶段就会被 OOM 杀掉，扫不成。
scan-flaky:
	CARGO_BUILD_JOBS=1 cargo test --workspace --lib --no-run \
		--exclude sisyphus-bridge --exclude sisyphus-sandboxd --exclude sisyphus-sandbox
	python3 scripts/scan_flaky.py --rounds $(or $(ROUNDS),16)

# bridge 集成测试单独扫描：`--no-default-features` 的 19 个测试文件与 ci.yml
# 的 "Bridge Integration Tests (no sandbox)" 保持同一清单；构建（含产物定位）
# 由脚本内部完成，无需先手动 cargo test --no-run。
#
# 用法：make scan-flaky-bridge ROUNDS=16
scan-flaky-bridge:
	python3 scripts/scan_flaky.py --suite bridge-integration \
		--rounds $(or $(ROUNDS),16) \
		--jobs $(or $(JOBS),2) \
		--threads $(or $(THREADS),4)

# sisyphus-tests 重型跨 crate 集成测试定向复跑（11 个文件）。
# 默认 lib 扫描排除 sisyphus-tests，这里提供独立套件供串行复跑。
#
# 用法：make scan-flaky-tests ROUNDS=4
scan-flaky-tests:
	CARGO_BUILD_JOBS=$(or $(BUILD_JOBS),1) \
	python3 scripts/scan_flaky.py --suite sisyphus-tests \
		--rounds $(or $(ROUNDS),4) \
		--jobs $(or $(JOBS),1) \
		--threads $(or $(THREADS),1)

# 仅重跑上次扫描抓到的失败现场（现场已落盘，不必重新扫描）。
flaky-replay:
	@test -d "$(or $(REPORT_DIR),$$JCODE_SCRATCH_DIR/flaky-reports)" || \
		{ echo "没有现场目录；先跑 make scan-flaky"; exit 2; }
	@ls -1 "$(or $(REPORT_DIR),$$JCODE_SCRATCH_DIR/flaky-reports)"/*.log 2>/dev/null || true

# — rustc / 链接器 SIGABRT 取证 —
#
# 背景：实测出现过
#   error: linking with `cc` failed
#     = note: what(): Resource temporarily unavailable        ← EAGAIN
#   collect2: fatal error: ld terminated with signal 6 [Aborted]
# 崩溃发生在 **rust-lld（链接期）**，而非 rustc codegen 阶段。
# 根因（本机 vm.overcommit_memory=2 严格模式 + ratio=80）：
# Committed_AS 撞上 CommitLimit（实测峰值 18.4/21.1 GiB = 87%），
# 即使 free available 还有 10 GiB 也会分配失败。
#
# ⚠ 排查时**务必看 Committed_AS 而非 free available**，后者会误导：
#    真实 RAM 空闲 != 提交额度空闲，两者差一个数量级。
#
# 用法：make rustc-abort-forensics            # 默认 5 轮
#       make rustc-abort-forensics ROUNDS=20  # 加轮次
#       JOBS=4 make rustc-abort-forensics     # 改变构建并发（默认 1）
#
# 原理：每轮 touch 一个 crate 内源文件强制 rustc **真正重编 sisyphus-core**
#       （不加 touch 则 cargo 命中缓存直接返回，循环毫无意义）。
#       每轮打印提交内存占限比；一旦复现，现场由 systemd-coredump 接管。
rustc-abort-forensics:
	@echo "=== 前置检查 ==="
	@echo "  overcommit_memory = $$(cat /proc/sys/vm/overcommit_memory 2>/dev/null || echo '?') (0=启发 1=始终 2=严格)"
	@echo "  overcommit_ratio  = $$(cat /proc/sys/vm/overcommit_ratio 2>/dev/null || echo '?')"
	@c=$$(awk '/Committed_AS/{print $$2}' /proc/meminfo); \
	 l=$$(awk '/CommitLimit/{print $$2}' /proc/meminfo); \
	 echo "  提交内存 Committed_AS = $$((c/1024)) MiB / CommitLimit $$((l/1024)) MiB = $$(( c*100/l ))%"; \
	 echo "  ⚠ 这是实际的墙；free available 高**不代表**提交额度充裕"
	@echo "  ulimit -c = $$(ulimit -c) (0 = 崩溃不留现场，本目标已覆盖)"
	@command -v coredumpctl >/dev/null 2>&1 \
		&& echo "  ✓ coredumpctl 可用（复现后 coredumpctl info <PID> 看栈）" \
		|| echo "  ⚠ coredumpctl 不可用；请人工检查 /var/lib/systemd/coredump/"
	@mkdir -p "$(or $(FORENSIC_DIR),$$JCODE_SCRATCH_DIR/forensics)"
	@echo "=== 循环重编 $(or $(ROUNDS),5) 轮（JOBS=$${JOBS:-1}，每轮强制 touch 重编）==="
	@fail=0; i=0; \
	while [ $$i -lt $(or $(ROUNDS),5) ]; do \
		i=$$((i+1)); \
		touch crates/sisyphus-core/src/lib.rs; \
		log="$(or $(FORENSIC_DIR),$$JCODE_SCRATCH_DIR/forensics)/round-$$i.log"; \
		( ulimit -c unlimited; CARGO_BUILD_JOBS=$${JOBS:-1} \
			cargo build -p sisyphus-core --tests ) >"$$log" 2>&1 & \
		bpid=$$!; \
		while kill -0 $$bpid 2>/dev/null; do \
			c=$$(awk '/Committed_AS/{print $$2}' /proc/meminfo); \
			l=$$(awk '/CommitLimit/{print $$2}' /proc/meminfo); \
			printf "  [%2d/%s] commit=$$((c/1024))/$$((l/1024))MiB($$(( c*100/l ))%%) \r" \
				"$$i" "$(or $(ROUNDS),5)"; \
			sleep 5; \
		done; \
		wait $$bpid; rc=$$?; \
		if [ $$rc -eq 0 ]; then echo " ok  (第 $$i 轮)"; \
		else \
			echo " ✗ 崩溃复现（第 $$i 轮，exit=$$rc）"; fail=1; \
			echo "--- 立即取证 ---"; \
			echo "    日志: $$log"; \
			grep -m2 -E "what\(\)|signal 6|linking with" "$$log" | sed "s/^/    /"; \
			coredumpctl list --no-pager 2>/dev/null | tail -3 \
				|| echo "    (coredumpctl 不可用)"; \
			echo "    栈:   coredumpctl info <PID>"; \
			break; \
		fi; \
	done; \
	if [ $$fail -eq 0 ]; then \
		echo "=== $(or $(ROUNDS),5) 轮均未复现 —— 阴性结果，不证明成因 ==="; \
	fi
	@touch crates/sisyphus-core/src/lib.rs 2>/dev/null || true


# — 结构审计（不需要编译，纯静态扫描）—
#
# 本地目标 vs CI：这些审计在 CI 里**有**强制——ci.yml 的 `audit-sources`
# job 直接调用对应的审计脚本或 `sisyphus-audit` 二进制；需要编译的已迁移
# 审计须先构建该二进制，因此不再是零工具链的纯脚本扫描，但本地提交时
# 仍不在 .githooks/pre-commit 里，只有手动执行 make 目标才会生效。
#
# 本地实测单次耗时：orphans 3.8s、ignored 2.5s、test-state 9.2s、
# todo 1.3s（均为热缓存；首次扫描更慢）。合计约 17s，接进 pre-commit 成本很低。
#
# 已迁移审计（test-paths / todo / todo-semantic / orphans / ignored /
# bump-version / llm-spawns）统一由
# sisyphus-tools-audit 的 `sisyphus-audit` 二进制执行；
# AUDIT_BIN 可覆盖路径（持续集成构建到临时目录时使用）。
AUDIT_BIN ?= cargo run -q -p sisyphus-tools-audit --bin sisyphus-audit --

# 孤儿源文件：src/ 下从未被 mod 引入的文件，不参与编译。
# 曾出现 crates/sisyphus-mem/src/tests.rs（227 行 7 个用例）从未被引用，
# 看似有覆盖实则从未运行过。
audit-orphans:
	@$(AUDIT_BIN) orphans
	@$(AUDIT_BIN) orphans --self-check

# 忽略测试的理由审计：#[ignore] 必须指向外部前置条件（网络/凭据/工具链/
# 运行中服务/已声明缺口），不能是「测试当前失败」。CI 不跑 --include-ignored，
# 被忽略即等于没有覆盖。
audit-ignored:
	@$(AUDIT_BIN) ignored
	@$(AUDIT_BIN) ignored --self-check

# 测试隔离审计：检测依赖进程级全局状态（set_current_dir、
# set_global_default、set_var 无 panic 安全清理、改写生产变量名）。
# 本项目已因此付出两次实价：eval bench 的 cwd 竞争（42e0c1e）与
# write_workflow 写入源码树（ab42b75）。这类缺陷比孤儿文件隐蔽——
# 只在并行下偶发，失败现场常被后续测试覆盖，看起来像网络抖动。
audit-test-state:
	@$(AUDIT_BIN) test-global-state

# 测试固定可写路径审计：写调用（fs::write/create_dir/remove_dir_all/...）
# 的路径必须唯一化（tempdir/pid/时间戳）。相对路径写入会落在 crate 根，
# 并发实例互踩；断言 panic 时 cleanup 被跳过，文件残留在源码树。
# 本项目已因此付出三次实价：router_test 的相对路径、handle_metrics 的
# 固定 temp 目录、cluster_integration 的 per-node meta 目录污染（1f14374e）。
audit-test-paths:
	@$(AUDIT_BIN) test-paths
	@$(AUDIT_BIN) test-paths --self-check

# workflow 引用审计：检测引用了未声明 id 的 step。
# GitHub 只为显式声明 id 的 step 暴露 outputs，无来源的引用会**静默**
# 展开成空字符串——不会让 CI 变红，只在渲染结果里表现为空链接或缺值。
# ci.yml 曾真实存在这种缺陷（PR 评论渲染成 `([详情]())`），靠读 PR 才能发现。
audit-workflows:
	@$(AUDIT_BIN) workflows
	@$(AUDIT_BIN) workflows --self-check

# Dockerfile 的依赖缓存层必须覆盖 workspace 的全部成员，且 .dockerignore
# 不能排除任何成员——这两类缺陷只在镜像里复现，本地 cargo 全绿。
audit-dockerfile:
	@$(AUDIT_BIN) dockerfile
	@$(AUDIT_BIN) dockerfile --self-check

# Docker 发布契约：镜像名（workflow / compose / 文档三处必须一致）与 tag 集合
# （文档承诺的 :vX.Y.Z / :X.Y.Z / :X.Y / :X / :latest 必须真的会被产出）。
# 这两类缺陷不会让任何 Rust 测试失败，只在 `docker pull` 那一刻变成 404；
# `latest=false` + `IMAGE_NAME: ${{ github.repository }}` 就曾同时存在。
audit-docker-release:
	@$(AUDIT_BIN) docker-release
	@$(AUDIT_BIN) docker-release --self-check

# TODO 勾选门禁：`- [x]` 声明「已验证」，必须附能被解析的证据——引用的
# `path.rs::test_fn` 要真实存在、带测试属性、且没被 `#[ignore]` 挂着；
# `make <目标>` 与 `scripts/x.py` 要真实存在。本项目栽过的那一跤（9.1 被
# 勾选完成，生产链路却从未跑通）靠人记是拦不住的。
# 无基线：勾选必须附证据，无证据直接失败。
todo-audit:
	@$(AUDIT_BIN) todo
	@$(AUDIT_BIN) todo --self-check

# 语义退化检查（ADR-021 决策 1 的可自动化切片）：静态门禁只证明「测试存在」，
# 不证明「测试在验这件事」。这里查三类客观可判的退化——证据测试函数体里没有
# 任何断言/失败期望信号（空壳证据）、含 todo!()/unimplemented!() 的桩、以及
# 同一测试被**不同章节**的勾选项复用（至少一节的证据是借来的）。其余语义相关性
# 仍是人工抽样，脚本不假装覆盖。
audit-todo-semantic:
	@$(AUDIT_BIN) todo-semantic
	@$(AUDIT_BIN) todo-semantic --self-check

# 执行级 token 作用域的 spawn 边界审计（ADR-021：失败必须可见）。LLM 相关 crate
# 的非测试源码里，每个 spawn 边界必须走 `spawn_in_scope`/`attach_scope`，或带
# 带 reason 的 `// usage-scope: entry:<reason>` / `// usage-scope: no-llm:<reason>`
# marker（reason 必填；空 reason 视为未声明）。这把「未来新增 LLM spawn 静默失去
# token 归因」变成可拦截的红灯。
audit-llm-spawns:
	@$(AUDIT_BIN) llm-spawns
	@$(AUDIT_BIN) llm-spawns --self-check

# 重复实现扫描（AST 指纹，ratchet 基线）：函数体规范化后跨文件同指纹判为
# 重复实现（如历史 resolve_backend 多副本形态）。既存重复登记在
# scripts/dup_baseline.txt（只减不增）：基线外新重复组、或已登记组混入
# 新成员（漂移前兆）直接失败；基线过期成员提示收缩。收敛重复后运行
# `make audit-dup-scan-update` 重生成基线。advisory 起步：登记存量后
# 退出码只对增量变红，不对既存技术债变红。
audit-dup-scan:
	@$(AUDIT_BIN) dup-scan
	@$(AUDIT_BIN) dup-scan --self-check

# 收缩重复基线：仅在确已收敛重复（或经评审接受的正当重复登记）时运行。
audit-dup-scan-update:
	@$(AUDIT_BIN) dup-scan --update-baseline

# 全部结构审计（不需编译）
audit: audit-orphans audit-ignored audit-test-state audit-test-paths audit-workflows audit-dockerfile audit-docker-release audit-dup-scan todo-audit audit-todo-semantic audit-llm-spawns version-tool

# 版本 bump 脚本的判别用例。版本号在仓库里出现上百处（28 个 [package]
# version + 内部 path 依赖约束；精确计数以脚本输出为准），手改必漏；而脚本
# 本身最危险的失败模式是**把第三方依赖的版本当成自己的改掉**——那种错误
# 编译期发现不了。先跑 --check 对账当前 workspace 版本，再跑判别用例自检。
version-tool:
	@$(AUDIT_BIN) bump-version --check
	@$(AUDIT_BIN) bump-version --self-check

.PHONY: audit-orphans audit-ignored audit-test-state audit-test-paths audit-workflows audit-dockerfile audit-docker-release audit-dup-scan audit-dup-scan-update todo-audit audit-todo-semantic audit-llm-spawns version-tool audit

# 统一 bump workspace 版本号（[package] version + 内部 path 依赖约束）。
# 先 --dry-run 看改动，再实际写入，最后 `make release-check` 复核。
# 用法：make bump-version VERSION=0.3.0 [DRY=1]
bump-version:
	@$(AUDIT_BIN) bump-version $(VERSION) $(if $(DRY),--dry-run,)
	@[ -n "$(DRY)" ] || $(AUDIT_BIN) bump-version $(VERSION) --check

# — 发布前置检查 —
#
# 打 tag 之前跑：校验全部 crate 版本一致、发布 metadata 齐全、
# CHANGELOG 有对应版本段、该版本尚未打 tag、工作区干净。
# 只做本地可验证的检查；`git tag` / `git push` 仍需人工执行
# （会触发 .github/workflows/release.yml 的跨平台构建）。
release-check:
	@scripts/release-check.sh $(RELEASE_CHECK_ARGS)

# 指定版本校验（用于确认打 tag 前的目标版本）
release-check-version:
	@scripts/release-check.sh --version $(VERSION)

.PHONY: release-check release-check-version

# — bridge crate (nightly+, no workaround needed) —

check-bridge: $(BRIDGE_DEPS)
	cargo check -p sisyphus-bridge

build-bridge: $(BRIDGE_DEPS)
	cargo build -p sisyphus-bridge

test-bridge: $(BRIDGE_DEPS)
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-bridge

check-bridge-nosandbox: $(BRIDGE_DEPS)
	cargo check -p sisyphus-bridge --no-default-features

test-bridge-nosandbox: $(BRIDGE_DEPS)
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-bridge --no-default-features --lib

test-bridge-full: $(BRIDGE_DEPS)
	cargo clippy -p sisyphus-bridge -- -D warnings
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-bridge --test bridge_integration_test

# Bridge TaskRecord 落盘冒烟（无外部依赖：不可达 LLM + 降级链 → 确定性 pass）。
# 串行拉起单个 bridge 进程，断言记录落盘、字段契约与聚合（含 scenario_breakdown）。
# 与仓库 CI 策略一致：不进 `cargo test --workspace`（bridge 重型 crate 默认排除）。
smoke-bridge-record:
	CARGO_BUILD_JOBS=1 scripts/bridge-record-smoke.sh

# 认知 smoke 回归守护（mock LLM，检查调用数/回退信号；不宣称生产性能）
smoke-cognitive-regression:
	CARGO_BUILD_JOBS=1 cargo build -p sisyphus-bridge
	OUT=/tmp/opencode/cognitive-smoke-regression scripts/cognitive-smoke-regression.sh target/debug/sisyphus-bridge

# — bridge dedicated-runner tests（#[ignore = "requires dedicated runner"] 用例）—
#
#   仅在专用运行环境手动执行，不进默认 CI/dev 流水线：
#   - CARGO_BUILD_JOBS=1  限制单编译任务，避免内存受限环境 OOM
#   - --no-default-features  不编译可选 sandbox 依赖
#   - -- --include-ignored --test-threads=1  跑全部用例且串行，避免共享状态互扰
#
#   用法：
#     make test-bridge-dedicated          # 全部 lib 用例（含 ignore）
#     make test-bridge-dedicated FILTER=test_execute_tool_strategic_next_goal_missing_project  # 单用例
#
#   注意：`--include-ignored` 对 `--test bridge_integration_test` 是空操作——
#   该文件已无 `#[ignore]`（335/378 行只是注释在讲历史）。真正需要专用运行器
#   的是 lib 里的 sandboxd_client 的 3 条（要拉起本地 sandboxd 进程）。
#   所以这里跑 `--lib`。

test-bridge-dedicated: $(BRIDGE_DEPS)
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-bridge --no-default-features --lib -- --include-ignored --test-threads=1 $(if $(FILTER),$(FILTER) --exact,)

test-cli-handlers:
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-cli --lib

check-stress-test:
	cargo check -p sisyphus-bridge --bin stress_test

# — core benchmarks (isolated, sandbox feature required) —

bench-core:
	cargo bench -p sisyphus-core --features sandbox

# — performance analysis (run benchmarks + critcmp comparison) —
#
#   Runs core benchmarks with --save-baseline current, then compares
#   against the previously saved main-baseline using critcmp.
#   If no baseline exists, saves current results as the baseline.
#
#   Prerequisites:
#     cargo install critcmp --locked   (first time)
#
#   Usage:
#     make perf-analyze                # compare with existing baseline
#     make perf-analyze BASELINE=myref # compare against a custom baseline name

perf-analyze:
	@echo "━━━ Running benchmarks (save as current) ━━━"
	cargo bench -p sisyphus-core --bench core_benches --features sandbox -- --save-baseline current --warm-up-time 1 --measurement-time 2 --sample-size 10
	@BASELINE_NAME="${BASELINE:-main-baseline}"; \
	if ls target/criterion/*/"$$BASELINE_NAME"/ 2>/dev/null >/dev/null; then \
		echo "━━━ Comparing current vs $$BASELINE_NAME ━━━"; \
		if command -v critcmp >/dev/null 2>&1; then \
			critcmp current "$$BASELINE_NAME" 2>&1; \
			echo ""; \
			echo "━━━ Regression check (>5% = warning) ━━━"; \
			critcmp current "$$BASELINE_NAME" -t 5 > /tmp/critcmp_out.txt 2>&1; \
			if [ -s /tmp/critcmp_out.txt ]; then \
				echo "Regressions >5% detected (see critcmp output above)."; \
			else \
				echo "No regressions >5%"; \
			fi; \
		else \
			echo "critcmp not installed. Install with: cargo install critcmp --locked"; \
		fi; \
	else \
		echo "━━━ No $$BASELINE_NAME found. Saving current as $$BASELINE_NAME ━━━"; \
		for dir in target/criterion/*/; do \
			if [ -d "$${dir}current" ]; then \
				cp -r "$${dir}current" "$${dir}$$BASELINE_NAME"; \
			fi; \
		done; \
		echo "Benchmark baseline saved as '$$BASELINE_NAME'"; \
	fi

# — Single-node performance regression gate (T4.2) —
#
#   Compares the latest bench sample (scripts/single-node-bench-sample.sh) against the
#   P2-B baseline thresholds (docs/benchmarks/perf-regression-baseline-2026-11-10.json).
#   Exits non-zero when any measured p50 exceeds the threshold (or p95 exceeds p50*2).
#
#   Usage:
#     make perf-regression            # check cli
#     make perf-regression mode=bridge

perf-regression:
	@echo "━━━ Running performance regression check (cli) ━━━"
	@./scripts/perf-regression-check.sh cli

perf-regression-bridge:
	@echo "━━━ Running performance regression check (bridge) ━━━"
	@./scripts/perf-regression-check.sh bridge

# ADR-022 P1 阶段成本观测基线采集（不改默认策略）
cognitive-stage-baseline:
	@./scripts/cognitive-stage-baseline.sh

# 从运行中的 bridge 采集真实阶段/摘要/历史快照（不执行负载）
cognitive-stage-snapshot:
	@./scripts/cognitive-stage-snapshot.sh

# 将快照 JSON 渲染为可贴入 benchmark 文档的 markdown 摘要
cognitive-stage-snapshot-summary:
	@python3 scripts/cognitive-stage-snapshot-summary.py $(SNAPSHOT)


# — TUI first-frame measurement (T3.3) —
#
#   Measures TUI time-to-first-frame in a pseudo-terminal (headless).
#   Writes docs/benchmarks/tui-first-frame/<date>-<commit>.json
#
#   Usage:
#     make perf-tui
#     make perf-tui bin=./target/release/sisyphus samples=5

perf-tui:
	@echo "━━━ Measuring TUI first frame (PTY) ━━━"
	@./scripts/measure-tui-first-frame.sh $(or $(bin),./target/debug/sisyphus) $(or $(samples),3)


# — Long-window stability monitor (T4.5) —
#
#   Runs the bridge for a fixed window, sampling RSS / file descriptors / threads
#   while polling read-only endpoints. Writes
#   docs/benchmarks/long-run/<date>-<commit>/{samples.tsv,summary.json,summary.md}
#
#   Usage:
#     make long-run-stability                 # 10 minutes
#     make long-run-stability minutes=30

long-run-stability:
	@echo "━━━ Long-window stability monitor (bridge) ━━━"
	@./scripts/long-run-stability.sh $(or $(minutes),10)


# — Single-node demo/readiness convenience (P1-C/P2-C) —

demo-single-node:
	@echo "━━━ Single-node demo flow (需 bridge HTTP+gRPC 可达) ━━━"
	@./scripts/single-node-demo-flow.sh

readiness-check:
	@echo "━━━ Single-node readiness check ━━━"
	@./scripts/single-node-readiness-check.sh

.PHONY: demo-single-node readiness-check



validate-sop-templates:
	@./scripts/validate-sop-templates.sh

.PHONY: validate-sop-templates

# — Single-node contract/readiness smoke (P1-F/P2-C) —

smoke-single-node:
	@echo "━━━ Single-node contract smoke (P1-F, full) ━━━"
	@./scripts/single-node-contract-smoke.sh --full

smoke-single-node-quick:
	@echo "━━━ Single-node contract smoke (P1-F, quick) ━━━"
	@./scripts/single-node-contract-smoke.sh --quick

.PHONY: smoke-single-node smoke-single-node-quick

# — E2E smoke test (bridge daemon + stress_test) —

e2e-smoke:
	@echo "━━━ Starting bridge in background ━━━"
	cargo build -p sisyphus-bridge
	cargo build -p sisyphus-bridge --bin stress_test
	@./scripts/e2e-smoke.sh

# — E2E /health/deep smoke test (启动 bridge → curl → 验证 JSON 结构) —

e2e-health: $(BRIDGE_DEPS)
	cargo build -p sisyphus-bridge
	cargo build -p sisyphus-bridge --bin stress_test
	@./scripts/e2e-health.sh

# — bridge crate, 1.96.0 fallback (RUSTFLAGS bypasses rustc 1.96.0 ICE) —

check-bridge-160: $(BRIDGE_DEPS)
	RUSTFLAGS="-C lto=off" cargo check -p sisyphus-bridge

# — sisyphus-tools-* sub-crates (11 independent, no heavy deps) —

test-tools:
	for pkg in $(TOOLS_PACKAGES); do \
		echo "━━━ testing $$pkg (lib)"; \
		CARGO_BUILD_JOBS=1 cargo test -p "$$pkg" --lib; \
	done

check-tools:
	for pkg in $(TOOLS_PACKAGES); do \
		echo "━━━ checking $$pkg"; \
		cargo check -p "$$pkg"; \
	done

# — sisyphus-core (wasmtime transitive dep needs CARGO_BUILD_JOBS=1) —

test-core:
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-core

test-core-quick:
	cargo test -p sisyphus-core --lib

test-core-min:
	cargo test -p sisyphus-core --lib --no-default-features

# — CI simulation —

test-ci-core:
	cargo fmt --all --check
	cargo clippy -p sisyphus-core
	cargo test -p sisyphus-core --lib
	cargo test -p sisyphus-core

# — dev workflow for TUI (fast edit → compile → test) —
#
#   Terminal 1: make dev-tui    # auto-builds on file change
#   Terminal 2: make run-tui    # (re)launch after build finishes
#
#   Or in one terminal with tmux:
#     tmux split-window -h 'make dev-tui'
#     make run-tui

SISYPHUS_CLI_SRC = crates/sisyphus-cli/src

dev-tui: $(SISYPHUS_CLI_SRC)
	@echo " Watching $(SISYPHUS_CLI_SRC)/ for changes — Ctrl+C to stop"
	@while inotifywait -q -r -e modify,create,delete,move $(SISYPHUS_CLI_SRC)/; do \
		echo "━━━ changed → cargo build -p sisyphus-cli"; \
		cargo build -p sisyphus-cli 2>&1 | tail -5; \
		echo ""; \
	done

run-tui:
	cargo run -p sisyphus-cli

# — sisyphus-sandbox (wasmtime, heavy, isolated) —

check-sandbox:
	cargo check -p sisyphus-sandbox

test-sandbox:
	# lib + tests/wasm_test.rs（真实 wasmtime 执行/燃料/故障分类契约）。
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-sandbox

# — sisyphus-sandboxd (wasmtime via sandbox, heavy, isolated daemon) —

check-sandboxd:
	cargo check -p sisyphus-sandboxd

build-sandboxd:
	cargo build --release -p sisyphus-sandboxd

# cranelift-codegen 即使单任务也会把 rustc 撑爆（实测 rustc-LLVM OOM），
# 关掉调试信息才编得过。代价是该配置下需要全量重编。
test-sandboxd:
	CARGO_BUILD_JOBS=1 CARGO_PROFILE_DEV_DEBUG=0 cargo test -p sisyphus-sandboxd

# — sisyphus-tests (wasmtime via sandbox, heavy, isolated) —

check-tests:
	cargo check -p sisyphus-tests

test-tests:
	CARGO_BUILD_JOBS=1 cargo test -p sisyphus-tests --lib

# — 重型分层测试（cargo-nextest 分区 + 串行执行）—
#
# 重型 crate（sisyphus-tests / sisyphus-bridge / sisyphus-sandbox）在资源受限
# 机器上并发跑测试会 OOM。这两个目标用 cargo-nextest 把测试集合分区并压到单
# 测试进程；CI 不依赖 nextest（仍用 cargo test），这是本地可选入口，需本机
# 已安装 cargo-nextest：
#   - CARGO_BUILD_JOBS=1      限制编译并发（与其它重型目标一致）
#   - --partition hash:1/2    分区执行，失败可分段重跑，不必全量重来
#   - --test-threads 1        测试串行，避免多个重测试同时驻留
test-heavy:
	@echo "━━━ 分层测试：sisyphus-tests（hash 分区 2 段，串行） ━━━"
	CARGO_BUILD_JOBS=1 cargo nextest run -p sisyphus-tests --partition hash:1/2 --test-threads 1
	CARGO_BUILD_JOBS=1 cargo nextest run -p sisyphus-tests --partition hash:2/2 --test-threads 1

test-bridge-heavy:
	@echo "━━━ 分层测试：bridge（no-default-features）与 sandbox（串行） ━━━"
	CARGO_BUILD_JOBS=1 cargo nextest run -p sisyphus-bridge --no-default-features --test-threads 1
	CARGO_BUILD_JOBS=1 cargo nextest run -p sisyphus-sandbox --lib --test-threads 1

# — CI simulation (mirrors .github/workflows/ci.yml) —

test-ci:
	@echo "━━━ 1/14 Format ━━━"
	cargo fmt --all --check
	@echo "━━━ 2/14 Lint Light ━━━"
	cargo clippy --workspace --exclude sisyphus-bridge --exclude sisyphus-sandbox --exclude sisyphus-sandboxd --exclude sisyphus-tests -- -D warnings
	@echo "━━━ 3/14 Lint Sandbox ━━━"
	cargo clippy -p sisyphus-sandbox -- -D warnings
	@echo "━━━ 4/14 Lint Sandboxd ━━━"
	cargo clippy -p sisyphus-sandboxd -- -D warnings
	@echo "━━━ 5/14 Lint Tests ━━━"
	cargo clippy -p sisyphus-tests -- -D warnings
	@echo "━━━ 6/14 Test Light ━━━"
	cargo test --workspace --exclude sisyphus-bridge --exclude sisyphus-sandbox --exclude sisyphus-sandboxd --exclude sisyphus-tests
	@echo "━━━ 7/14 Test Core ━━━"
	cargo test -p sisyphus-core
	@echo "━━━ 8/14 Test Sandbox ━━━"
	cargo test -p sisyphus-sandbox --lib
	@echo "━━━ 9/14 Test Sandboxd ━━━"
	cargo test -p sisyphus-sandboxd
	@echo "━━━ 10/14 Bridge Full Test ━━━"
	cargo clippy -p sisyphus-bridge -- -D warnings
	cargo test -p sisyphus-bridge --test bridge_integration_test
	@echo "━━━ 11/14 Test CLI Handlers ━━━"
	cargo test -p sisyphus-cli
	@echo "━━━ 12/14 Test Integration ━━━"
	cargo test -p sisyphus-tests --lib
	@echo "━━━ 13/14 Bench Core ━━━"
	cargo bench -p sisyphus-core --features sandbox
	@echo "━━━ 14/14 CLI Build ━━━"
	cargo build --release -p sisyphus-cli
	@echo "━━━ CI simulation complete ━━━"

# — convenience —

# — agent evals (57 cases across metis/momus/librarian/scribe/security) —

eval:
	cargo run -p eval-runner

eval-check:
	cargo check -p eval-runner

eval-ci:
	./scripts/evals-ci-run.sh

# — M2.4 并行编码场景确定性评测（S1-S5/M1.3/M2.1，聚合指标）—
# 输出每个场景的实跑结果与聚合 JSON；不伪造模型指标。
.PHONY: parallel-coding-evals parallel-coding-evals-ci
PARALLEL_CODING_EVAL_OUT ?= docs/benchmarks/parallel-coding/evals-ci
parallel-coding-evals:
	./evals/parallel_coding_scenarios_eval.sh all

parallel-coding-evals-ci:
	@mkdir -p "$(PARALLEL_CODING_EVAL_OUT)"
	PARALLEL_CODING_EVAL_JSON_OUT="$(PARALLEL_CODING_EVAL_OUT)/$$(date -u +%Y-%m-%d)-$$(git rev-parse --short HEAD).json" \
		./evals/parallel_coding_scenarios_eval.sh all

# — ADR-022 SOP 嵌入实验（原型评测，hit@5/mAP@5） —
# 编码器：none / name_hash / name_hash_dense16；默认 name_hash。
SOP_CODEC ?= name_hash

sop-embed-eval:
	python3 evals/sop_embed_eval.py --truth evals/ground_truth_42.json --codec $(SOP_CODEC) --k 5

sop-embed-eval-heldout:
	python3 evals/sop_embed_eval.py --truth evals/ground_truth_synonym_heldout.json --codec $(SOP_CODEC) --k 5

# ADR-022 P3 任务描述检索 A/B（heldout）
sop-embed-eval-task-heldout:
	python3 evals/sop_embed_eval.py --truth evals/task_skill_retrieval_manual.json --codec $(SOP_CODEC) --k 5 --split heldout

# ADR-022 P3 retrieval→selection→execution 代理 harness 的纯函数 smoke
# （不依赖外部向量或 /tmp 向量文件；代理指标不是任务成功率）
sop-embed-pipeline-smoke:
	cargo test -p eval-runner --bin sop_embed_pipeline_bench

# ADR-022 P3 影子采集 schema（Draft 2020-12）编译 / 协议示例 / 反例 / 只读审计汇总 smoke
# （只读校验器；不实现采集、不改变生产路径）
p3-shadow-schema-smoke:
	cargo test -p eval-runner --bin p3-shadow-check

# ADR-022 P3 真实 held-out DAG truth schema（Draft 2020-12）/ 元数据示例 / 结构门禁 smoke
# （只读校验器；不生成或采集数据、不改变生产路径）
p3-truth-schema-smoke:
	cargo test -p eval-runner --bin p3-truth-check

# ADR-022 P3 预注册冻结模板 schema（Draft 2020-12）/ 协议示例 smoke
# （只读校验器；不批准 D1-D4、不启动采集或 A/B）
p3-freeze-schema-smoke:
	cargo test -p eval-runner --bin p3-freeze-check

# ADR-022 P3 只读审计汇总命令（统一 JSON：schema/structure/sha256/audit/strict）
# （不采集、不写入、不批准任何阶段）
p3-audit-bundle-schema-smoke:
	cargo test -p eval-runner --bin p3-audit-bundle

# ADR-022 P3 全部 schema/协议契约 smoke（只读）
p3-schema-smoke: p3-shadow-schema-smoke p3-truth-schema-smoke p3-freeze-schema-smoke p3-audit-bundle-schema-smoke
	./scripts/p3-schema-cli-smoke.sh

.PHONY: sop-embed-eval sop-embed-eval-heldout sop-embed-eval-task-heldout sop-embed-pipeline-smoke p3-shadow-schema-smoke p3-truth-schema-smoke p3-freeze-schema-smoke p3-audit-bundle-schema-smoke p3-schema-smoke cognitive-stage-snapshot

# — T3.2 provider 引导端到端验收（真实 provider + mock 失败路径） —
# 默认打本机 ollama；用 SISYPHUS_LLM_ENDPOINT/SISYPHUS_LLM_MODEL（兼容
# LLM_ENDPOINT/LLM_MODEL）指向其它 OpenAI 兼容服务。
provider-acceptance:
	cargo build -p sisyphus-cli
	./scripts/t3-2-provider-onboarding.sh

clean:
	cargo clean

# — 磁盘回收（2026-10-08 新增） —
# 为什么要单独做：多套构建变体（--no-default-features、--features sandbox）共存时，
# target/ 会累积大量陈旧产物。实测涨到 130 GB，deps 下有 11003 个 rlib，
# libtower 一个包就积累了 184 个不同 hash 的副本，最旧的可回溯到 2.5 个月前。
# `cargo clean` 太粗（连当前要用的产物一起删），`cargo gc` 仍是 nightly-only，
# 所以这个脚本按「年龄 + 保护名单」回收。
#
# 默认只预览不删除：删除不可逆，且误删会让下次构建全量重编。

target-size:
	@du -sh target 2>/dev/null || echo "target/ 不存在"
	@echo "--- 分层 ---"
	@du -sh target/debug target/release 2>/dev/null || true
	@echo "--- deps 内产物数 ---"
	@ls -1 target/debug/deps 2>/dev/null | wc -l | xargs echo "文件数:"

# 内存探针：包裹一条命令并采样期间的内存。
#
# 默认用 sisyphus-types 只是为了让命令短。它是轻量 crate，**不能代表**
# 重型冷编译的内存峰值——之前就是拿它得出「峰值 326 MB、内存合理」
# 的错误结论。测真实峰值请用 sandbox / bridge 这类带 wasmtime、
# tonic 的 crate，并且必须用独立 CARGO_TARGET_DIR 保证是冷编译。
#
#   make mem-probe                          # 默认（轻量，仅冒烟）
#   make mem-probe PKG=sisyphus-sandbox JOBS=2 COLD=1   # 真冷编译 -j 2
#
# 本机（i7-8750H 6C12T / 19 GiB）冷编译 `cargo check -p sisyphus-sandbox`，
# 独立 CARGO_TARGET_DIR + 全冷依赖树，2026-10-09：
#
#   并行度   rustc RSS 峰值   进程数   耗时
#   -j 12       2.40 GB        12      224s
#   -j  2       1.43 GB         2      542s
#
# 两行可比：同工具、同命令、同冷启动条件，且均为**修正 --jobs 之后**测的
# （即 CARGO_BUILD_JOBS 真正生效）。-j 2 省 0.97 GB（-40%），代价 318s（+142%）。
#
# ⚠ 不要再引用更早的 -j 12 = 2.22 GB / 412s 与 -j 1 = 633 MB：
#   前者测于 mem_probe 修正 --jobs 之前（--jobs 只打印不生效，实际跑的是
#   裸 cargo 默认并行度），已用上表 2.40 GB / 224s 取代；
#   后者是 `cargo build` 的**单进程** RSS（/usr/bin/time -v 口径），
#   与本表「并发驻留总和」不是同一指标，不可并列。
#
# 结论：`-j 2` 是本机的平衡点。注意耗时代价不小（+142%），
# 只在内存吃紧时才用；日常热缓存增量编译两者差别很小。
#
# ⚠ 刻意**不**写进 `.cargo/config.toml` 的 `[build] jobs`：那是仓库级配置，
# 会让 CI 与高性能机器也无条件变慢。真正受限的只有这台机器的重型命令，
# 而 `make check-all` / `test-all` 等已自带 `CARGO_BUILD_JOBS=1`，
# 裸跑 cargo 才会落到 12 并行——那正是需要手动传 `JOBS=2` 的场景。
MEM_PROBE_PKG ?= sisyphus-types
MEM_PROBE_JOBS ?= 1
mem-probe:
	@if [ "$(COLD)" = "1" ]; then \
	    echo "冷编译模式：独立 target 目录（不影响主缓存）"; \
	    d=$$(mktemp -d /home/zeron/.cache/sisyphus-memprobe.XXXXXX); \
	    CARGO_TARGET_DIR="$$d" python3 scripts/mem_probe.py --jobs $(MEM_PROBE_JOBS) -- cargo check -p $(MEM_PROBE_PKG); \
	    rc=$$?; \
	    du -sh "$$d" 2>/dev/null | sed 's/^/本次冷编译占用: /'; \
	    rm -rf "$$d"; \
	    exit $$rc; \
	else \
	    python3 scripts/mem_probe.py --jobs $(MEM_PROBE_JOBS) -- cargo check -p $(MEM_PROBE_PKG); \
	fi

target-gc:
	@python3 scripts/target_gc.py --self-check
	@echo ""
	@python3 scripts/target_gc.py

target-gc-apply:
	@python3 scripts/target_gc.py --self-check
	@echo ""
	@python3 scripts/target_gc.py -y

.PHONY: target-gc target-gc-apply target-size mem-probe
