# 并行编码场景证据（模板生成）

- scenario: `M2.1`
- timestamp_utc: `2026-12-23T21:37:58Z`
- git_head: `09cb99dbd7bda2c41c314b7dd3a1c479a5023525`
- git_dirty_files: `25`
- output_dir: `docs/benchmarks/parallel-coding/2026-12-24-m21-recovery-retry-cross-path`
- note: A3 cross-path root-cause recovery retry: TeamEvent::RecoveryRetry + scheduler execute_plan_with_recovery_retry (select_retry_task_ids/without_retryable_failures), Bridge /api/team/execute impact_policy+recovery_retry_rounds (invalid->400, default fail_affected_pending when impact_retry_rounds>0), bridge planner_llm wired for gRPC DecomposeGoal. Deterministic evidence only (ScriptedExecutor/mock LlmClient/builtin tempdir), not real task-level A/B.

## 环境

```text
timestamp_utc=2026-12-23T21:37:58Z
scenario=M2.1
host=zeron
kernel=Linux zeron 6.18.58.1-microsoft-standard-WSL2 #1 SMP PREEMPT_DYNAMIC Tue Oct 27 00:24:11 UTC 2026 x86_64 GNU/Linux
git_head=09cb99dbd7bda2c41c314b7dd3a1c479a5023525
git_dirty_files=25
pwd=/home/zeron/dev/opencodepro
rustc=rustc 1.100.1 (20ddd0171 2026-11-25)
cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)
```

## 执行

### Command

```bash
bash -lc justrust\ test\ -p\ sisyphus-tools-agent\ --lib\ recovery_retry\ \&\&\ justrust\ test\ -p\ sisyphus-bridge\ --lib\ --\ team_execute_recovery_retry_rounds_retry_only_retryable\ team_execute_impact_retry_rounds_default_to_fail_affected_pending\ bridge_team_planner_decomposes_goal 
```

### Result

- exit_code: `0`
- elapsed_ms: `11200`
- log: `run.log`
- summary_json: `summary.json`

### 结论

- 请基于 run.log 与实际验收命令填写 PASS/FAIL/BLOCKED（不得伪造）。
