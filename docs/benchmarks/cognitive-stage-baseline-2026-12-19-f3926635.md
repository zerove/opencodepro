# Cognitive Stage Baseline (2026-12-19, f3926635)

## Scope
- ADR-022 P1 可观测先行基线（默认策略不变，不启用自适应配额）。
- 采集口径：`make cognitive-stage-baseline`（`scripts/cognitive-stage-baseline.sh`）。
- 固定样本矩阵（5）：accept / reject / converge / pivot-recovery / non-converged。

## Fixed-sample summary (uncapped, default)
Command:
- `justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report -- --nocapture`

Result:
```json
{"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_sample_a_accept","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_sample_b_reject","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_sample_c_converge","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery","token_cap":null,"token_exhausted":false,"token_usage":4104},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged","token_cap":null,"token_exhausted":false,"token_usage":4104}],"stage_counter_series_total":20,"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8}
```

## Static-cap control group (experimental, default off)
Command:
- `justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_static_cap -- --nocapture`

Config (test-only): `token_budget.cap=100`, `reserve_ratio=0.0`

Result:
```json
{"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_cap_sample_a_accept","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_cap_sample_b_reject","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_cap_sample_c_converge","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery_cap","token_cap":100,"token_exhausted":true,"token_usage":4105},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged_cap","token_cap":100,"token_exhausted":true,"token_usage":4105}],"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8,"token_exhausted_count":5}
```

## Notes
- 本记录为 mock/固定样本基线，不代表真实 LLM workload 成本分布。
- 结论：静态 cap 开关可作为受控实验入口（默认 off）；该矩阵下 cap 生效但成功率未变化。是否开启需按 workload 设定 cap 并复测成功率/收敛/成本。
