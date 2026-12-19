# Cognitive Stage Candidate-Cap Baseline (ADR-022 P1)

- captured_at_utc: 2026-12-19
- commit: 0db2a967 (code state; test rerun on later working tree with same logic)
- command: `justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_candidate_caps -- --nocapture`
- matrix: same 5-sample structure as `test_cognitive_loop_baseline_multi_sample_report` (accept/reject/converge/pivot-recovery/non-converged), mock predictor/reflector.

## Result

```json
{"comparisons":[{"cap":4096,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":4096,"token_exhausted":false,"token_usage":4070},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":4096,"token_exhausted":false,"token_usage":4069}],"success_rate":0.8,"token_exhausted_count":0},{"cap":8192,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":8192,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":8192,"token_exhausted":false,"token_usage":4106}],"success_rate":0.8,"token_exhausted_count":0},{"cap":16384,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":16384,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":16384,"token_exhausted":false,"token_usage":4107}],"success_rate":0.8,"token_exhausted_count":0}]}
```

## Conclusion

- 4096/8192/16384（reserve=0.1）在该 5 样本 mock 矩阵上未出现 `token_exhausted`，`success_rate` 保持 0.8（与 uncapped 基线一致）。
- 该结果仅说明这些 cap 对当前固定 mock 矩阵无回退；不构成真实 workload 收益证据，也不启用自适应 token 配额。
- 默认策略保持 `token_budget.cap=None`。
