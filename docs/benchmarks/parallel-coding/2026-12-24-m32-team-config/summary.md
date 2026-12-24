# 并行编码场景证据（模板生成）

- scenario: `M3.2`
- timestamp_utc: `2026-12-24T01:57:43Z`
- git_head: `426222617457c684fa78bcd06d3aff0eb5b451ea`
- git_dirty_files: `48`
- output_dir: `docs/benchmarks/parallel-coding/2026-12-24-m32-team-config`
- note: M3.2 SISYPHUS_TEAM_* convergence into Config.team (TeamRunConfig, apply_env_overrides, validate, CLI config file + env precedence).

## 环境

```text
timestamp_utc=2026-12-24T01:57:43Z
scenario=M3.2
host=zeron
kernel=Linux zeron 6.18.58.1-microsoft-standard-WSL2 #1 SMP PREEMPT_DYNAMIC Tue Oct 27 00:24:11 UTC 2026 x86_64 GNU/Linux
git_head=426222617457c684fa78bcd06d3aff0eb5b451ea
git_dirty_files=48
pwd=/home/zeron/dev/opencodepro
rustc=rustc 1.100.1 (20ddd0171 2026-11-25)
cargo=cargo 1.100.1 (3acc79c0c 2026-11-05)
```

## 执行

### Command

```bash
bash -lc justrust\ test\ -j\ 1\ -p\ sisyphus-types\ --lib\ team\ \&\&\ justrust\ test\ -j\ 1\ -p\ sisyphus-cli\ --bin\ sisyphus\ resolver_with_valid_file 
```

### Result

- exit_code: `0`
- elapsed_ms: `2535`
- log: `run.log`
- summary_json: `summary.json`

### 结论

- 请基于 run.log 与实际验收命令填写 PASS/FAIL/BLOCKED（不得伪造）。
