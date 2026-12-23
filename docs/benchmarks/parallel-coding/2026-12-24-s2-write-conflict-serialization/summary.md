# 并行编码场景证据（模板生成）

- scenario: `S2`
- timestamp_utc: `2026-12-23T22:09:30Z`
- git_head: `09cb99dbd7bda2c41c314b7dd3a1c479a5023525`
- git_dirty_files: `28`
- output_dir: `docs/benchmarks/parallel-coding/2026-12-24-s2-write-conflict-serialization`
- note: A4 deterministic recheck (conflict detection/serialization). Counts from actual output.

## 环境

```text
timestamp_utc=2026-12-23T22:09:30Z
scenario=S2
host=zeron
kernel=Linux zeron 6.18.58.1-microsoft-standard-WSL2 #1 SMP PREEMPT_DYNAMIC Tue Oct 27 00:24:11 UTC 2026 x86_64 GNU/Linux
git_head=09cb99dbd7bda2c41c314b7dd3a1c479a5023525
git_dirty_files=28
pwd=/home/zeron/dev/opencodepro
rustc=rustc 1.100.1 (20ddd0171 2026-11-25)
cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)
```

## 执行

### Command

```bash
bash -lc justrust\ test\ -p\ sisyphus-tools-agent\ --lib\ test_parallel_write_conflict_is_detected_and_serialized 
```

### Result

- exit_code: `0`
- elapsed_ms: `259453`
- log: `run.log`
- summary_json: `summary.json`

### 结论

- 请基于 run.log 与实际验收命令填写 PASS/FAIL/BLOCKED（不得伪造）。
