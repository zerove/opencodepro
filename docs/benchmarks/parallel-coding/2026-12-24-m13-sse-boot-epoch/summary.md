# 并行编码场景证据（模板生成）

- scenario: `M1.3`
- timestamp_utc: `2026-12-24T01:53:29Z`
- git_head: `426222617457c684fa78bcd06d3aff0eb5b451ea`
- git_dirty_files: `42`
- output_dir: `docs/benchmarks/parallel-coding/2026-12-24-m13-sse-boot-epoch`
- note: M1.3 cross-process SSE sequence: (boot_epoch<<32)|sequence, replay across restart, future cursor fallback, /api/events/health boot_epoch.

## 环境

```text
timestamp_utc=2026-12-24T01:53:29Z
scenario=M1.3
host=zeron
kernel=Linux zeron 6.18.58.1-microsoft-standard-WSL2 #1 SMP PREEMPT_DYNAMIC Tue Oct 27 00:24:11 UTC 2026 x86_64 GNU/Linux
git_head=426222617457c684fa78bcd06d3aff0eb5b451ea
git_dirty_files=42
pwd=/home/zeron/dev/opencodepro
rustc=rustc 1.100.1 (20ddd0171 2026-11-25)
cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)
```

## 执行

### Command

```bash
bash -lc justrust\ test\ -j\ 1\ -p\ sisyphus-bridge\ --no-default-features\ --lib\ replay\ \&\&\ justrust\ test\ -j\ 1\ -p\ sisyphus-bridge\ --no-default-features\ --lib\ cursor 
```

### Result

- exit_code: `0`
- elapsed_ms: `1792`
- log: `run.log`
- summary_json: `summary.json`

### 结论

- 请基于 run.log 与实际验收命令填写 PASS/FAIL/BLOCKED（不得伪造）。
