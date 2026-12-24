# 并行编码场景证据（模板生成）

- scenario: `M2.4`
- timestamp_utc: `2026-12-24T01:54:24Z`
- git_head: `426222617457c684fa78bcd06d3aff0eb5b451ea`
- git_dirty_files: `46`
- output_dir: `docs/benchmarks/parallel-coding/2026-12-24-m24-evals-aggregate`
- note: M2.4 parallel-coding deterministic scenario eval aggregate metrics: evals/parallel_coding_scenarios_eval.sh --json-out all (S1-S5/M1.3/M2.1), Makefile targets + CI job.

## 环境

```text
timestamp_utc=2026-12-24T01:54:24Z
scenario=M2.4
host=zeron
kernel=Linux zeron 6.18.58.1-microsoft-standard-WSL2 #1 SMP PREEMPT_DYNAMIC Tue Oct 27 00:24:11 UTC 2026 x86_64 GNU/Linux
git_head=426222617457c684fa78bcd06d3aff0eb5b451ea
git_dirty_files=46
pwd=/home/zeron/dev/opencodepro
rustc=rustc 1.100.1 (20ddd0171 2026-11-25)
cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)
```

## 执行

### Command

```bash
bash -lc CARGO_TARGET_DIR=/home/zeron/dev/opencodepro/target/justrust-slots/0\ ./evals/parallel_coding_scenarios_eval.sh\ --json-out\ docs/benchmarks/parallel-coding/2026-12-24-m24-evals-aggregate/aggregate.json\ all 
```

### Result

- exit_code: `0`
- elapsed_ms: `20192`
- log: `run.log`
- summary_json: `summary.json`

### 结论

- 请基于 run.log 与实际验收命令填写 PASS/FAIL/BLOCKED（不得伪造）。
