# 并行编码场景证据（模板生成）

- scenario: `S5`
- timestamp_utc: `2026-12-23T22:14:04Z`
- git_head: `09cb99dbd7bda2c41c314b7dd3a1c479a5023525`
- git_dirty_files: `30`
- output_dir: `docs/benchmarks/parallel-coding/2026-12-24-s5-interrupt-recovery-checkpoint-slice`
- note: A4 deterministic recheck (checkpoint round-trip + resume/interrupt/periodic save). Counts from actual output.

## 环境

```text
timestamp_utc=2026-12-23T22:14:04Z
scenario=S5
host=zeron
kernel=Linux zeron 6.18.58.1-microsoft-standard-WSL2 #1 SMP PREEMPT_DYNAMIC Tue Oct 27 00:24:11 UTC 2026 x86_64 GNU/Linux
git_head=09cb99dbd7bda2c41c314b7dd3a1c479a5023525
git_dirty_files=30
pwd=/home/zeron/dev/opencodepro
rustc=rustc 1.100.1 (20ddd0171 2026-11-25)
cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)
```

## 执行

### Command

```bash
bash -lc justrust\ test\ -p\ sisyphus-tools-agent\ --lib\ team::checkpoint::tests::checkpoint_round_trip_preserves_state\ \&\&\ justrust\ test\ -p\ sisyphus-tools-agent\ --lib\ test_resume_plan_from_checkpoint_continues_remaining_tasks\ \&\&\ justrust\ test\ -p\ sisyphus-tools-agent\ --lib\ test_interrupt_recovery_via_persisted_checkpoint_file\ \&\&\ justrust\ test\ -p\ sisyphus-tools-agent\ --lib\ test_periodic_checkpoint_saved_during_execution\ \&\&\ justrust\ test\ -p\ sisyphus-tools-agent\ --lib\ test_interrupt_after_batches_returns_partial_report_and_resumable_checkpoint 
```

### Result

- exit_code: `0`
- elapsed_ms: `20611`
- log: `run.log`
- summary_json: `summary.json`

### 结论

- 请基于 run.log 与实际验收命令填写 PASS/FAIL/BLOCKED（不得伪造）。
