# 并行编码场景证据（模板生成）

- scenario: `M1.2`
- timestamp_utc: `2026-12-24T01:53:36Z`
- git_head: `426222617457c684fa78bcd06d3aff0eb5b451ea`
- git_dirty_files: `44`
- output_dir: `docs/benchmarks/parallel-coding/2026-12-24-m12-patch-shell-events`
- note: M1.2 patch/shell write-path event sources: mutation_paths helpers, conflict inference for shell/diff, scoped executor and BuiltinToolExecutor mutation sink.

## 环境

```text
timestamp_utc=2026-12-24T01:53:36Z
scenario=M1.2
host=zeron
kernel=Linux zeron 6.18.58.1-microsoft-standard-WSL2 #1 SMP PREEMPT_DYNAMIC Tue Oct 27 00:24:11 UTC 2026 x86_64 GNU/Linux
git_head=426222617457c684fa78bcd06d3aff0eb5b451ea
git_dirty_files=44
pwd=/home/zeron/dev/opencodepro
rustc=rustc 1.100.1 (20ddd0171 2026-11-25)
cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)
```

## 执行

### Command

```bash
bash -lc justrust\ test\ -j\ 1\ -p\ sisyphus-tools-core\ --lib\ mutation_paths\ \&\&\ justrust\ test\ -j\ 1\ -p\ sisyphus-tools-agent\ --lib\ conflict\ \&\&\ justrust\ test\ -j\ 1\ -p\ sisyphus-tools-agent\ --lib\ scoped_executor\ \&\&\ justrust\ test\ -j\ 1\ -p\ sisyphus-tools-executor\ --lib\ file_mutation_sink 
```

### Result

- exit_code: `0`
- elapsed_ms: `7773`
- log: `run.log`
- summary_json: `summary.json`

### 结论

- 请基于 run.log 与实际验收命令填写 PASS/FAIL/BLOCKED（不得伪造）。
