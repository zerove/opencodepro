# Cognitive Stage Baseline
\n> ADR-022 P1 可复现基线记录（固定样本/Mock）。本文件为实跑输出归档；口径以命令与原始 JSON 行为准。\n
- captured_at_utc: 2026-12-20T22:46:02Z
- commit: 78edaed0
- branch: master
- command: justrust test -p sisyphus-metrics --lib test_record_cognitive_stage_emits_stage_label_and_values
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_records_stage_cost_metrics
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_static_cap -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_candidate_caps -- --nocapture

## Metrics smoke (sisyphus-metrics)
```text
justrust: test process started: sisyphus_metrics-466d66380247ff30 (pid 1924282)

justrust: ok: 1 test passed in 20.8s
  time    startup 7.95s | compile 12.86s | after 0.03s
  idle    startup: cargo 7.9s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   1 compiled (1 local, 0 deps, 0 build scripts), 108 fresh. Rebuilt because: edited crates/sisyphus-metrics/src/lib.rs (sisyphus-metrics)
  phases  compiler timings for 0/1 compiled units; missing phase data is not zero compiler work. `justrust show 20261221-064602682-1924022` explains coverage
          sisyphus_metrics (test)           12.86s  cpu   3.0s    251 MB
  tests   1 passed, 0 failed, 0 ignored, 48 filtered out, 1 binary in 0.00s
  cpu     4.8s total (sampled process lower bound), avg 0.2/peak 4.5 of 12 cores; others used 1.4 cores
  memory  peak 507 MB build, 251 MB largest rustc, 15.6 GB free; stalls cpu 0.90s mem 2.01s io 10.10s
  waste   3 issues (estimated cost each; they can overlap):
          ~  7.4s  cargo took 7.9s before compiling anything (resolving, fingerprinting, lock file, registry)
          ~  3.9s  build averaged 0.2 of 12 cores: sisyphus_metrics (test) ran 12.9s mostly alone (single-threaded frontend)
          ~  2.0s  tasks stalled 2.0s on memory (lowest available 15.6 GB, build peak 0.5 GB)
  more    `justrust log 20261221-064602682-1924022` full output, `justrust show 20261221-064602682-1924022` full profile
```

## Cognitive loop stage guard baseline (sisyphus-core)
```text
justrust: ok: 1 test passed in 69.6s
  time    startup 11.05s | compile 58.34s | gaps 0.02s | tests 0.09s | after 0.06s
  idle    startup: cargo 11.1s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   10 compiled (10 local, 0 deps, 0 build scripts), 303 fresh. Rebuilt because: sisyphus-tools-llm changed (9 crates); edited crates/sisyphus-tools-llm/src/llm/openai.rs (sisyphus-tools-llm)
  phases  compiler timings for 0/10 compiled units; missing phase data is not zero compiler work. `justrust show 20261221-064624240-1924301` explains coverage
          sisyphus_core (test)              32.20s  cpu  33.1s    919 MB
          sisyphus_tools_llm                13.52s  cpu   8.4s    313 MB
          sisyphus_intel                     3.30s  cpu   9.0s    454 MB
          sisyphus_mem                       3.28s  cpu   9.5s    425 MB
  tests   1 passed, 0 failed, 0 ignored, 126 filtered out, 1 binary in 0.09s
  cpu     84.2s total (sampled process lower bound), avg 1.2/peak 9.6 of 12 cores; others used 1.2 cores
  memory  peak 1286 MB build, 919 MB largest rustc, 15.1 GB free; stalls cpu 2.77s mem 11.04s io 23.20s
  output  3 warnings shown, 0 hidden; 338 progress and 1 passing-test lines hidden
  waste   3 issues (estimated cost each; they can overlap):
          ~ 44.8s  sisyphus-tools-build, sisyphus-mem, sisyphus-knowledge, sisyphus_visual, sisyphus-tools-llm-tools, sisyphus-tools-executor, sisyphus-intel, sisyphus-roadmap, sisyphus-core rebuilt only because sisyphus-tools-llm changed (edited crates/sisyphus-tools-llm/src/llm/openai.rs) (44.8s). Specifically, edits to sisyphus-tools-llm::llm::openai cost ~0.9s each here (17 recorded runs). Moving sisyphus-tools-llm::llm::openai (478 of 5333 lines) into its own crate that depends on sisyphus-tools-llm would stop them rebuilding sisyphus-tools-llm and 13 dependents, saving ~3.3s per edit. Ready to move: `justrust split --apply sisyphus-tools-llm::llm::openai --dry-run`, then without --dry-run (clean git tree; verifies and commits) (`justrust split` for all candidates)
          ~ 11.0s  tasks stalled 11.0s on memory (lowest available 15.1 GB, build peak 1.3 GB)
          ~ 10.6s  cargo took 11.1s before compiling anything (resolving, fingerprinting, lock file, registry)
  more    `justrust log 20261221-064624240-1924301` full output, `justrust show 20261221-064624240-1924301` full profile
  habit   `sisyphus_core (test)` test harness build has cost 288s over 7 runs this week (~41s each). Every edit recompiles the whole crate: `justrust split` shows where to cut it so edits rebuild a smaller piece; prefer `check` until tests are needed
```

## Fixed-sample baseline report (sisyphus-core)
```text
   |
   = note: `#[warn(unused_imports)]` (part of `#[warn(unused)]`) on by default

warning: unused import: `sisyphus_types::asset::AssetKind`
  --> crates/sisyphus-core/src/internalization_manager.rs:99:9
   |
99 |     use sisyphus_types::asset::AssetKind;
   |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

warning: unused variable: `initial_version`
   --> crates/sisyphus-core/src/internalization_manager.rs:121:13
    |
121 |         let initial_version = knowledge_manager.version();
    |             ^^^^^^^^^^^^^^^ help: if this is intentional, prefix it with an underscore: `_initial_version`
    |
    = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default

COGNITIVE_STAGE_BASELINE {"converged":true,"final_deviation":0.0,"iterations":1,"sop_id":"test_stage_baseline_sample","stage_counter_series":4,"token_budget_cap_configured":false}


justrust: ok: 1 test passed in 0.7s
  time    startup 0.60s | compile 0.00s | tests 0.04s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 126 filtered out, 1 binary in 0.04s
  cpu     0.7s total, avg 1.0/peak 1.1 of 12 cores; others used 1.8 cores
  memory  peak 116 MB build, 0 MB largest rustc, 15.7 GB free; stalls cpu 0.00s mem 0.00s io 0.00s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-064733899-1925025` full output, `justrust show 20261221-064733899-1925025` full profile
```

## Fixed-sample multi-baseline report (sisyphus-core)
```text
warning: unused import: `super::*`
  --> crates/sisyphus-core/src/internalization_manager.rs:97:9
   |
97 |     use super::*;
   |         ^^^^^^^^
   |
   = note: `#[warn(unused_imports)]` (part of `#[warn(unused)]`) on by default

warning: unused import: `sisyphus_types::asset::AssetKind`
  --> crates/sisyphus-core/src/internalization_manager.rs:99:9
   |
99 |     use sisyphus_types::asset::AssetKind;
   |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

warning: unused variable: `initial_version`
   --> crates/sisyphus-core/src/internalization_manager.rs:121:13
    |
121 |         let initial_version = knowledge_manager.version();
    |             ^^^^^^^^^^^^^^^ help: if this is intentional, prefix it with an underscore: `_initial_version`
    |
    = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default

COGNITIVE_STAGE_BASELINE_MULTI_CAP {"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_cap_sample_a_accept","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_cap_sample_b_reject","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_cap_sample_c_converge","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery_cap","token_cap":100,"token_exhausted":true,"token_usage":4105},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged_cap","token_cap":100,"token_exhausted":true,"token_usage":4105}],"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8,"token_exhausted_count":5}
COGNITIVE_STAGE_BASELINE_MULTI {"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_sample_a_accept","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_sample_b_reject","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_sample_c_converge","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery","token_cap":null,"token_exhausted":false,"token_usage":4104},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged","token_cap":null,"token_exhausted":false,"token_usage":4104}],"stage_counter_series_total":20,"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8}
COGNITIVE_STAGE_BASELINE_CANDIDATE_CAPS {"comparisons":[{"cap":4096,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":4096,"token_exhausted":false,"token_usage":4070},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":4096,"token_exhausted":false,"token_usage":4069}],"success_rate":0.8,"token_exhausted_count":0},{"cap":8192,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":8192,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":8192,"token_exhausted":false,"token_usage":4106}],"success_rate":0.8,"token_exhausted_count":0},{"cap":16384,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":16384,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":16384,"token_exhausted":false,"token_usage":4107}],"success_rate":0.8,"token_exhausted_count":0}]}


justrust: ok: 3 tests passed in 1.0s
  time    startup 0.64s | compile 0.00s | tests 0.37s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   3 passed, 0 failed, 0 ignored, 124 filtered out, 1 binary in 0.37s
  cpu     1.4s total, avg 1.4/peak 2.4 of 12 cores; others used 1.5 cores
  memory  peak 122 MB build, 0 MB largest rustc, 15.7 GB free; stalls cpu 0.01s mem 0.00s io 0.01s
  output  3 warnings shown, 0 hidden; 317 progress and 3 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-064734644-1925101` full output, `justrust show 20261221-064734644-1925101` full profile
```

## Fixed-sample static-cap control group (sisyphus-core, experimental cap)
```text
warning: unused import: `super::*`
  --> crates/sisyphus-core/src/internalization_manager.rs:97:9
   |
97 |     use super::*;
   |         ^^^^^^^^
   |
   = note: `#[warn(unused_imports)]` (part of `#[warn(unused)]`) on by default

warning: unused import: `sisyphus_types::asset::AssetKind`
  --> crates/sisyphus-core/src/internalization_manager.rs:99:9
   |
99 |     use sisyphus_types::asset::AssetKind;
   |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

warning: unused variable: `initial_version`
   --> crates/sisyphus-core/src/internalization_manager.rs:121:13
    |
121 |         let initial_version = knowledge_manager.version();
    |             ^^^^^^^^^^^^^^^ help: if this is intentional, prefix it with an underscore: `_initial_version`
    |
    = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default

COGNITIVE_STAGE_BASELINE_MULTI_CAP {"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_cap_sample_a_accept","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_cap_sample_b_reject","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_cap_sample_c_converge","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery_cap","token_cap":100,"token_exhausted":true,"token_usage":4105},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged_cap","token_cap":100,"token_exhausted":true,"token_usage":4105}],"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8,"token_exhausted_count":5}


justrust: ok: 1 test passed in 0.7s
  time    startup 0.58s | compile 0.00s | tests 0.11s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 126 filtered out, 1 binary in 0.11s
  cpu     0.7s total, avg 1.1/peak 1.1 of 12 cores; others used 1.2 cores
  memory  peak 114 MB build, 0 MB largest rustc, 15.7 GB free; stalls cpu 0.00s mem 0.00s io 0.04s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-064735766-1925278` full output, `justrust show 20261221-064735766-1925278` full profile
```

## Fixed-sample candidate-cap comparison (sisyphus-core, experimental caps)
```text
warning: unused import: `super::*`
  --> crates/sisyphus-core/src/internalization_manager.rs:97:9
   |
97 |     use super::*;
   |         ^^^^^^^^
   |
   = note: `#[warn(unused_imports)]` (part of `#[warn(unused)]`) on by default

warning: unused import: `sisyphus_types::asset::AssetKind`
  --> crates/sisyphus-core/src/internalization_manager.rs:99:9
   |
99 |     use sisyphus_types::asset::AssetKind;
   |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^

warning: unused variable: `initial_version`
   --> crates/sisyphus-core/src/internalization_manager.rs:121:13
    |
121 |         let initial_version = knowledge_manager.version();
    |             ^^^^^^^^^^^^^^^ help: if this is intentional, prefix it with an underscore: `_initial_version`
    |
    = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default

COGNITIVE_STAGE_BASELINE_CANDIDATE_CAPS {"comparisons":[{"cap":4096,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":4096,"token_exhausted":false,"token_usage":4070},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":4096,"token_exhausted":false,"token_usage":4069}],"success_rate":0.8,"token_exhausted_count":0},{"cap":8192,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":8192,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":8192,"token_exhausted":false,"token_usage":4106}],"success_rate":0.8,"token_exhausted_count":0},{"cap":16384,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":16384,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":16384,"token_exhausted":false,"token_usage":4107}],"success_rate":0.8,"token_exhausted_count":0}]}


justrust: ok: 1 test passed in 1.3s
  time    startup 0.92s | compile 0.00s | after 0.41s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 126 filtered out, binary timing unavailable
  cpu     1.0s total, avg 0.8/peak 1.1 of 12 cores; others used 1.3 cores
  memory  peak 125 MB build, 0 MB largest rustc, 15.7 GB free; stalls cpu 0.06s mem 0.00s io 0.54s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-064736561-1925368` full output, `justrust show 20261221-064736561-1925368` full profile
```

## Notes
- 本基线验证阶段耗时观测链路可用，并记录固定样本的迭代/收敛/偏差/token 预算快照与多样本汇总。
- 候选 cap（4096/8192/16384, reserve=0.1）对照用于评估是否值得暴露实验开关；本样本不触发耗尽，默认仍为 off，不启用自适应配额。
