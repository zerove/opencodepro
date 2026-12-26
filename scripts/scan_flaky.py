#!/usr/bin/env python3
"""重复运行测试二进制，筛查概率性失败（flaky test）。

背景：概率性失败无法靠"单次全量通过"证明不存在。本项目在一次单次全绿之后，
仍连续发现三处真实缺陷：

- `meta_learner::tests::test_learn_empty` 读开发者本机的 `.omo/meta`（被 gitignore），
  本机有历史样本就必失败，而 CI 永远绿；
- `feedback.rs` 的临时目录计数器跨进程从 0 重置，上次残留被本次复用；
- `config_store` / `http_client` 的进程级 env 竞争。

这三处的失败率都在 1/16 ~ 15/15 之间，单次运行几乎不可能撞见。
本脚本重复采样，把"偶尔红"变成可度量的数字。

用法：
    python3 scripts/scan_flaky.py                    # 默认：lib 测试 16 轮
    python3 scripts/scan_flaky.py --rounds 40        # 提高采样
    python3 scripts/scan_flaky.py --keep-going       # 失败后继续跑完其余二进制
    python3 scripts/scan_flaky.py --suite bridge-integration   # bridge 集成测试
    python3 scripts/scan_flaky.py --suite sandboxd-integration # sandboxd 集成测试

为什么单独有 bridge 集成套件：`SLOW_CRATES` 排除了 sisyphus-bridge 的 **lib**
测试（依赖 sandboxd 二进制），但 `--no-default-features` 的 19 个集成测试
文件是 CI 的正式覆盖项。2026-12 的一次真实失败（cluster_integration 的
meta 目录跨用例污染）正是单次 CI 才暴露、旧扫描从未覆盖的盲区。

为什么单独有 sandboxd 集成套件：默认扫描的预编译（Makefile）显式排除
sandboxd——本机 19.5 GiB，构建 -j 2 就可能 OOM。但它有 12 个真实 spawn
daemon + wasmtime 的集成用例，其中 wall-clock 兜底与 fuel 限额属于时间敏感
逻辑，恰恰是低频失败的高发区。该套件用 threads=1/jobs=1 串行复跑：并行
负载会让计时断言测到机器负载而不是代码缺陷，制造假 flaky。

CI：.github/workflows/flaky-scan.yml 每天定时（UTC 06:00）并支持手动触发，
手动时可调 rounds/jobs。该 job 刻意**不**挂在 PR 上——受控 runner 负载稳定，
恰恰是低频缺陷最难复现的环境，当门禁只会制造"扫了但扫不出"的安全感。

退出码：
    0 = 全部通过
    1 = 发现概率性失败（失败现场已写入 $JCODE_SCRATCH_DIR/flaky-reports）
    2 = 一个测试二进制都没找到。这不是"通过"，而是"根本没跑"——
       若返回 0，CI 会把未执行误读成全绿，是最危险的假绿灯。
"""

import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys

# 这些 crate 的测试会真实执行 `cargo`（编译临时 crate）、开网络连接或监听文件，
# 单次可达数分钟，且失败高度依赖机器负载。放进高频循环既拖慢扫描，又只会
# 测出资源竞争而非代码缺陷。由 `make test-all` 覆盖。
SLOW_CRATES = {
    "sisyphus_core",
    "sisyphus_cli",
    "sisyphus_sandbox",
    "sisyphus_tests",
    "sisyphus_tools_build",
    "sisyphus_tools_llm_tools",
    "sisyphus_tools_session",
    "bridge_integration",
    "cluster_integration",
    # bridge 的 lib 测试含 sandboxd 守护进程用例：本机没有 `sisyphus-sandboxd`
    # 二进制时**确定性**失败（spawn: Permission denied），会被本脚本误报成
    # 「概率性失败」。仓库约定 bridge 测试不进常规 CI（OOM），故整体排除。
    "sisyphus_bridge",
}

# bridge 的 `--no-default-features` 集成测试（与 ci.yml 的
# "Bridge Integration Tests (no sandbox)" job 保持同一清单，共 19 个文件；
# skill_market_rest_test 需要默认 features，由 bridge-test-full job 覆盖）。
# 单独成 suite 而不是塞进 workspace_lib_binaries()：
#   - bridge 的 lib 测试依赖 sandboxd 守护进程，必须留在 SLOW_CRATES；
#   - 这些是 **test target**（tests/*.rs），不是 lib 测试二进制，
#     workspace_lib_binaries() 的 crate 名正则匹配不到它们。
BRIDGE_INTEGRATION_TESTS = [
    "bridge_integration_test",
    "anti_entropy_integration",
    "cluster_integration",
    "chaos_extended",
    "chaos_partition_convergence",
    "chaos_one_sided_reverse_pull",
    "webui_contract",
    "cognitive_trace_rest_test",
    "hook_overhead",
    "anomaly_report_rest_test",
    "anti_entropy_partition_convergence",
    "auth_validate_rest_test",
    "cluster_status_rest_test",
    "execution_event_sse_live",
    "fuzz_payloads",
    "openapi_live_contract",
    "sse_live_contract",
    "strategy_weights_rest_test",
    "topology_rest_test",
]

# sandboxd 的集成测试：真实 spawn daemon 二进制 + wasmtime 执行 guest。
# 单独成 suite 而不是并入默认 lib 扫描：
#   - 默认扫描的 Makefile 预编译显式排除 sandboxd（本机 19.5 GiB，
#     构建 -j 2 就可能 OOM）；
#   - 这里用 jobs=1/threads=1 串行复跑，内存与计时断言都不受并发干扰。
# `test_wall_clock_bound_*` 是时间敏感用例：并行跑别的测试会让它测到
# 机器负载而不是 epoch 兜底逻辑，制造假 flaky。
SANDBOXD_INTEGRATION_TESTS = [
    "sandboxd_integration_test",
]

# sisyphus-tests 的重型跨 crate 集成测试：
# 包含 chaos_testing、single_node_full_stack、cross_project_isolation 等。
# 默认 lib 扫描刻意排除 sisyphus-tests（重型 wasmtime 依赖与跨进程 I/O），
# 这里提供独立套件供定期/定向复跑。
SISYPHUS_TESTS_INTEGRATION = [
    "chaos_testing",
    "cognitive_loop_v2_integration",
    "cross_project_isolation",
    "cross_project_sharing",
    "e2e_new_features",
    "e2e_self_evolution",
    "isolation_test",
    "jcode_call_chain_test",
    "jcode_evolution_test",
    "self_prog_retry_test",
    "single_node_full_stack",
]

# 单个测试二进制的超时（秒）。留足余量：慢 crate 已被排除；
# bridge 最慢的集成文件单次实测约 28s。
PER_RUN_TIMEOUT = 180


def workspace_lib_binaries(target_dir: str):
    """列出工作区各 crate 的 lib 测试二进制及其 crate 根目录。

    通过 `cargo metadata` 取权威 crate 列表，而不是 glob `target/debug/deps/*`——
    后者会混入历史残留的旧二进制（本项目曾因此把修复前的旧产物当成修复版来测，
    得出完全相反的结论）。每个 crate 只取 mtime 最新的一个。

    返回 [(binary, crate_root)]：cargo 运行测试时 cwd 是 **crate 根**（包 Cargo.toml
    所在目录），不是工作区根。直接用 subprocess 跑二进制若不显式指定 cwd，
    依赖相对路径的用例会确定性失败（实测：sisyphus-tools-agent 的
    `gate_file_context_actually_appends_test_context` 读 `tests/` 相对路径，
    在工作区根跑 16/16 全败，被误报成「概率性失败」）。
    target 目录同样取自 metadata，不硬编码 `target/debug/deps`：CARGO_TARGET_DIR
    或 profile 变体都会改变该路径，硬编码会静默扫到空目录并报告"零失败"——
    那是最危险的假绿灯。
    """
    meta = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        capture_output=True,
        text=True,
        check=True,
    )
    parsed = json.loads(meta.stdout)
    packages = parsed["packages"]

    if not os.path.isdir(target_dir):
        target_dir = parsed["target_directory"]
    # 二进制路径将交给 run_once(cwd=crate_root) 使用；若保持相对路径，
    # 换 cwd 后 subprocess 找不到文件（FileNotFoundError → 误报「概率性失败」）。
    target_dir = os.path.abspath(target_dir)
    deps_dir = os.path.join(target_dir, "debug", "deps")
    # 新版 cargo 把测试二进制放到 `target/<profile>/build/<pkg>/<hash>/out/`，
    # 旧产物仍留在 `target/<profile>/deps/`。只搜 deps/ 会漏掉**新构建**的二进制：
    # 本机实测 types/metrics/tools-agent/bridge 的新产物都在 build/*/out 下，
    # deps/ 里只剩更早的旧产物 → 这些 crate 被判为「产物早于源码」而**静默跳过**，
    # 扫描却报告「全部通过」——正是本脚本注释里警告的最危险假绿灯。
    # 因此两处都要搜，并按 mtime 取最新。
    search_dirs = []
    if os.path.isdir(deps_dir):
        search_dirs.append(deps_dir)
    build_root = os.path.join(target_dir, "debug", "build")
    if os.path.isdir(build_root):
        # 层级是 build/<pkg>/<hash>/out/（两层），不是 build/<pkg>/out/
        for pkg_dir in sorted(os.listdir(build_root)):
            pkg_path = os.path.join(build_root, pkg_dir)
            if not os.path.isdir(pkg_path):
                continue
            for hash_dir in sorted(os.listdir(pkg_path)):
                out_dir = os.path.join(pkg_path, hash_dir, "out")
                if os.path.isdir(out_dir):
                    search_dirs.append(out_dir)
    if not search_dirs:
        print("找不到测试产物目录: %s" % deps_dir, file=sys.stderr)
        return []
    out = []
    stale = []
    for pkg in packages:
        crate = pkg["name"].replace("-", "_")
        if crate in SLOW_CRATES:
            continue
        # cargo 约定：测试进程的 cwd = crate 根（manifest 所在目录）。
        crate_root = os.path.dirname(pkg["manifest_path"])
        pattern = re.compile(re.escape(crate) + r"-[0-9a-f]{16}$")
        candidates = []
        for search_dir in search_dirs:
            try:
                found = [f for f in os.listdir(search_dir) if pattern.fullmatch(f)]
            except FileNotFoundError:
                continue
            for f in found:
                candidates.append((os.path.getmtime(os.path.join(search_dir, f)), search_dir, f))
        if not candidates:
            continue
        _, newest_dir, newest = max(candidates, key=lambda item: item[0])
        binary = os.path.join(newest_dir, newest)
        # 确认它真的是测试二进制（含 `#[test]` 用例）
        probe = subprocess.run(
            [binary, "--list"], capture_output=True, text=True, timeout=60
        )
        if probe.returncode == 0 and ": test" in probe.stdout:
            # 产物必须不早于该 crate 的源码，否则扫的是陈旧二进制。
            # 仅按 mtime 取"最新"并不够：pre-commit hook 重编译会让另一个哈希
            # 变体更新，而它对应的源码可能已被改过。本项目曾因此把修复前的旧
            # 产物当成修复版来测，得出完全相反的结论。
            src_root = os.path.join(crate_root, "src")
            if os.path.isdir(src_root):
                built_at = os.path.getmtime(binary)
                newest_src = max(
                    os.path.getmtime(os.path.join(dirpath, f))
                    for dirpath, _, files in os.walk(src_root)
                    for f in files
                    if f.endswith(".rs")
                )
                if built_at + 1 < newest_src:
                    stale.append(crate)
                    continue
            out.append((binary, crate_root))
    if stale:
        print("以下 crate 的测试产物早于源码，已跳过（请先重新编译）：%s"
              % ", ".join(stale), file=sys.stderr)
    return sorted(out)


def _integration_binaries(
    package: str, tests: list[str], extra_args: tuple[str, ...] = ()
) -> list[tuple[str, str]]:
    """构建并返回指定包的集成测试二进制：[(binary, crate_root)]。

    与 workspace_lib_binaries() 按文件名/mtime 猜测不同，这里解析
    `cargo test --no-run --message-format=json` 的 compiler-artifact 消息：
    executable 字段就是 cargo 即将运行的绝对路径，不会扫到历史残留产物，
    也不会因为 `-<hash>` 后缀匹配到 `.d` 依赖文件（实测按文件名 glob 会把
    `.d` 当成二进制，报 Permission denied / 不可执行）。

    任何一步失败都返回空列表（main 会以退出码 2 失败），绝不静默跳过。
    """
    cmd = ["cargo", "test", "-p", package, *extra_args]
    for name in tests:
        cmd += ["--test", name]
    cmd += ["--no-run", "--message-format=json"]
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=1800)
    except subprocess.TimeoutExpired:
        print("构建 %s 集成测试超时（1800s）" % package, file=sys.stderr)
        return []
    if proc.returncode != 0:
        print(
            "构建 %s 集成测试失败：\n%s" % (package, proc.stderr[-4000:]),
            file=sys.stderr,
        )
        return []

    executables = {}
    for line in proc.stdout.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") != "compiler-artifact":
            continue
        target = msg.get("target") or {}
        executable = msg.get("executable")
        name = target.get("name")
        if executable and name in tests:
            executables[name] = executable

    missing = [n for n in tests if n not in executables]
    if missing:
        print("cargo 未产出以下测试二进制：%s" % ", ".join(missing), file=sys.stderr)
        return []

    meta = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        capture_output=True,
        text=True,
        check=True,
    )
    crate_root = None
    for pkg in json.loads(meta.stdout)["packages"]:
        if pkg["name"] == package:
            crate_root = os.path.dirname(pkg["manifest_path"])
            break
    if crate_root is None:
        print("cargo metadata 里找不到 %s 包" % package, file=sys.stderr)
        return []
    # cargo test 的测试进程 cwd = 包根（见 workspace_lib_binaries 的说明）。
    return sorted((executables[n], crate_root) for n in tests)


def bridge_integration_binaries():
    """bridge 的 19 个 `--no-default-features` 集成测试二进制。"""
    return _integration_binaries(
        "sisyphus-bridge", BRIDGE_INTEGRATION_TESTS, ("--no-default-features",)
    )


def sandboxd_integration_binaries():
    """sandboxd 的集成测试二进制（真实 daemon 子进程 + wasmtime 执行）。"""
    return _integration_binaries("sisyphus-sandboxd", SANDBOXD_INTEGRATION_TESTS)


def sisyphus_tests_binaries():
    """sisyphus-tests 的重型跨 crate 集成测试二进制。"""
    return _integration_binaries("sisyphus-tests", SISYPHUS_TESTS_INTEGRATION)


def run_once(binary: str, threads: int, cwd: str):
    try:
        proc = subprocess.Popen(
            [binary, "--test-threads", str(threads)],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            cwd=cwd,
        )
    except OSError as exc:
        return 1, "harness error: %r" % (exc,)
    try:
        stdout, stderr = proc.communicate(timeout=PER_RUN_TIMEOUT)
        return proc.returncode, (stdout or "") + (stderr or "")
    except subprocess.TimeoutExpired:
        # 超时现场必须保留：libtest 会先打印 `test <name> ... ` 再等结果，
        # 丢掉输出就只剩「TIMEOUT」，无法判断卡在哪个用例。
        proc.kill()
        stdout, stderr = proc.communicate()
        return 124, "TIMEOUT after %ds\n%s%s" % (
            PER_RUN_TIMEOUT,
            stdout or "",
            stderr or "",
        )


def failed_tests(output: str):
    return [
        line.split()[1]
        for line in output.splitlines()
        if line.startswith("test ") and line.rstrip().endswith("FAILED")
    ]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument(
        "--suite",
        choices=["lib", "bridge-integration", "sandboxd-integration", "sisyphus-tests"],
        default="lib",
        help="lib=各 crate 的 lib 测试二进制（默认）；"
             "bridge-integration=bridge 的 19 个 --no-default-features 集成测试；"
             "sandboxd-integration=sandboxd 的 daemon 集成测试（串行复跑）；"
             "sisyphus-tests=sisyphus-tests 的重型跨 crate 集成测试",
    )
    ap.add_argument("--rounds", type=int, default=16, help="每个二进制重复次数")
    ap.add_argument(
        "--threads",
        type=int,
        default=None,
        help="每个二进制的测试线程数（默认 lib=16，bridge-integration=4，"
             "sandboxd-integration=1，sisyphus-tests=1）",
    )
    ap.add_argument(
        "--jobs",
        type=int,
        default=None,
        help="同时压测几个二进制（默认 lib=4，bridge-integration=2，"
             "sandboxd-integration=1，sisyphus-tests=1）",
    )
    ap.add_argument("--keep-going", action="store_true", help="失败后继续扫完其余二进制")
    args = ap.parse_args()
    if args.threads is None:
        args.threads = {
            "bridge-integration": 4,
            "sandboxd-integration": 1,
            "sisyphus-tests": 1,
        }.get(args.suite, 16)
    if args.jobs is None:
        args.jobs = {
            "bridge-integration": 2,
            "sandboxd-integration": 1,
            "sisyphus-tests": 1,
        }.get(args.suite, 4)

    if args.suite == "bridge-integration":
        binaries = bridge_integration_binaries()
        build_hint = "cargo test -p sisyphus-bridge --no-default-features --no-run"
    elif args.suite == "sandboxd-integration":
        binaries = sandboxd_integration_binaries()
        build_hint = "cargo test -p sisyphus-sandboxd --no-run"
    elif args.suite == "sisyphus-tests":
        binaries = sisyphus_tests_binaries()
        build_hint = "cargo test -p sisyphus-tests --no-run"
    else:
        binaries = workspace_lib_binaries(os.environ.get("CARGO_TARGET_DIR", "target"))
        build_hint = "cargo test --workspace --lib --no-run"
    if not binaries:
        # 扫描不到任何二进制时必须失败。若返回 0，CI 会把"根本没跑"
        # 误读成"全部通过"——这是最危险的假绿灯。
        print(
            "未找到测试二进制（suite=%s）；先运行 `%s`" % (args.suite, build_hint),
            file=sys.stderr,
        )
        return 2

    if args.suite == "bridge-integration":
        print(
            "参与扫描: %d 个 bridge 集成测试二进制 × %d 轮"
            % (len(binaries), args.rounds),
            flush=True,
        )
    elif args.suite == "sandboxd-integration":
        print(
            "参与扫描: %d 个 sandboxd 集成测试二进制 × %d 轮"
            "（threads=%d，串行复跑）"
            % (len(binaries), args.rounds, args.threads),
            flush=True,
        )
    elif args.suite == "sisyphus-tests":
        print(
            "参与扫描: %d 个 sisyphus-tests 集成测试二进制 × %d 轮"
            "（threads=%d，串行复跑）"
            % (len(binaries), args.rounds, args.threads),
            flush=True,
        )
    else:
        print(
            "参与扫描: %d 个 crate × %d 轮（已排除 %d 个慢 crate）"
            % (len(binaries), args.rounds, len(SLOW_CRATES)),
            flush=True,
        )

    failures = {}          # binary -> {round_index: output}
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.jobs) as pool:
        futures = {
            pool.submit(run_once, b, args.threads, crate_root): (b, r)
            for r in range(args.rounds)
            for b, crate_root in binaries
        }
        done = 0
        for future in concurrent.futures.as_completed(futures):
            binary, rnd = futures[future]
            done += 1
            try:
                rc, output = future.result()
            except Exception as exc:                      # noqa: BLE001
                rc, output = 1, "harness error: %r" % (exc,)
            if rc != 0:
                failures.setdefault(binary, {})[rnd] = output
                if not args.keep_going:
                    print("发现失败，提前中止（用 --keep-going 扫完全部）", flush=True)
                    break
            if done % 20 == 0 or done == len(futures):
                print("  进度 %d/%d" % (done, len(futures)), flush=True)

    if not failures:
        print("全部通过：未发现概率性失败")
        return 0

    # 失败输出必须落盘。低频缺陷在事后往往无法立刻复现（本项目实测：
    # 扫描时抓到 1 次，随后 60 次复跑全绿），现场丢失就等于线索永久灭失。
    out_dir = os.path.join(
        os.environ.get("JCODE_SCRATCH_DIR", "/tmp"), "flaky-reports"
    )
    os.makedirs(out_dir, exist_ok=True)

    print("\n===== 发现概率性失败 =====")
    for binary, hits in sorted(failures.items()):
        stem = os.path.basename(binary)
        print("%s  %d/%d" % (stem, len(hits), args.rounds))
        sample = hits[min(hits)]
        for rnd in sorted(hits):
            path = os.path.join(out_dir, "%s.round%d.log" % (stem, rnd))
            with open(path, "w") as fh:
                fh.write(hits[rnd])
        print("    现场已保存: %s" % out_dir)
        for name in failed_tests(sample)[:5]:
            print("    %s" % name)
        for line in sample.splitlines():
            if line.strip().startswith(("left:", "right:", "error", "TIMEOUT")):
                print("    %s" % line.strip()[:160])
    print("\n提示：低频缺陷在受控环境常无法复现，请核对扫描期间的系统负载。")
    return 1


if __name__ == "__main__":
    sys.exit(main())
