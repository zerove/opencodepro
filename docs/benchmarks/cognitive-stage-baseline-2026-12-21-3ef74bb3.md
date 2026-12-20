# Cognitive Stage Baseline

> ADR-022 P1 可复现基线记录（固定样本/Mock，含图规模样本）。本文件为实跑输出归档；口径以命令与原始 JSON 行为准。

- captured_at_utc: 2026-12-20T23:06:27Z
- commit: 3ef74bb3
- branch: master
- command: justrust test -p sisyphus-metrics --lib test_record_cognitive_stage_emits_stage_label_and_values
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_records_stage_cost_metrics
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_static_cap -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_candidate_caps -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_graph_size_report -- --nocapture

## Metrics smoke (sisyphus-metrics)
```text
justrust: test process started: sisyphus_metrics-466d66380247ff30 (pid 1935726)

justrust: ok: 1 test passed in 0.8s
  time    startup 0.77s | compile 0.00s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 109 fresh
  tests   1 passed, 0 failed, 0 ignored, 48 filtered out, 1 binary in 0.01s
  cpu     0.8s total, avg 1.1/peak 1.1 of 12 cores; others used 1.9 cores
  memory  peak 77 MB build, 0 MB largest rustc, 15.8 GB free; stalls cpu 0.00s mem 0.00s io 0.11s
  waste   none detected
  more    `justrust log 20261221-070627619-1935660` full output, `justrust show 20261221-070627619-1935660` full profile
```

## Cognitive loop stage guard baseline (sisyphus-core)
```text
    |             ^^^^^^^^^^^^^^^ help: if this is intentional, prefix it with an underscore: `_initial_version`
    |
    = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default

justrust: test process started: sisyphus_core-87949cabd5f1ca4f (pid 1935965)

justrust: ok: 1 test passed in 32.6s
  time    startup 1.15s | compile 31.32s | gaps 0.01s | tests 0.06s | after 0.11s
  idle    startup: cargo 1.1s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   1 compiled (1 local, 0 deps, 0 build scripts), 312 fresh. Rebuilt because: edited crates/sisyphus-core/src/tests.rs (sisyphus-core)
  phases  compiler timings for 0/1 compiled units; missing phase data is not zero compiler work. `justrust show 20261221-070628546-1935735` explains coverage
          sisyphus_core (test)              31.32s  cpu  54.5s    925 MB
  tests   1 passed, 0 failed, 0 ignored, 127 filtered out, 1 binary in 0.06s
  cpu     59.9s total (sampled process lower bound), avg 1.8/peak 9.5 of 12 cores; others used 1.4 cores
  memory  peak 1107 MB build, 925 MB largest rustc, 15.1 GB free; stalls cpu 1.80s mem 0.00s io 0.69s
  output  3 warnings shown, 0 hidden; 320 progress and 1 passing-test lines hidden
  waste   1 issue (estimated cost each; they can overlap):
          ~  9.4s  build averaged 1.8 of 12 cores: sisyphus_core (test) ran 31.3s mostly alone (single-threaded frontend)
  more    `justrust log 20261221-070628546-1935735` full output, `justrust show 20261221-070628546-1935735` full profile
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


justrust: ok: 1 test passed in 1.6s
  time    startup 1.49s | compile 0.00s | tests 0.06s | after 0.04s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 127 filtered out, 1 binary in 0.06s
  cpu     1.7s total, avg 1.1/peak 1.4 of 12 cores; others used 3.5 cores
  memory  peak 105 MB build, 0 MB largest rustc, 15.7 GB free; stalls cpu 0.14s mem 0.00s io 0.03s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-070701358-1935987` full output, `justrust show 20261221-070701358-1935987` full profile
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


justrust: ok: 3 tests passed in 2.1s
  time    startup 1.36s | compile 0.00s | tests 0.67s | after 0.04s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   3 passed, 0 failed, 0 ignored, 125 filtered out, 1 binary in 0.67s
  cpu     2.8s total, avg 1.4/peak 2.9 of 12 cores; others used 3.4 cores
  memory  peak 131 MB build, 0 MB largest rustc, 15.7 GB free; stalls cpu 0.35s mem 0.00s io 0.01s
  output  3 warnings shown, 0 hidden; 317 progress and 3 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-070703122-1936083` full output, `justrust show 20261221-070703122-1936083` full profile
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


justrust: ok: 1 test passed in 1.5s
  time    startup 1.23s | compile 0.00s | tests 0.20s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 127 filtered out, 1 binary in 0.20s
  cpu     1.6s total, avg 1.1/peak 1.1 of 12 cores; others used 1.5 cores
  memory  peak 105 MB build, 0 MB largest rustc, 15.8 GB free; stalls cpu 0.01s mem 0.00s io 0.02s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-070705367-1936279` full output, `justrust show 20261221-070705367-1936279` full profile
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


justrust: ok: 1 test passed in 1.8s
  time    startup 1.20s | compile 0.00s | tests 0.56s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 127 filtered out, 1 binary in 0.56s
  cpu     2.0s total, avg 1.1/peak 1.2 of 12 cores; others used 1.4 cores
  memory  peak 119 MB build, 0 MB largest rustc, 15.8 GB free; stalls cpu 0.01s mem 0.00s io 0.01s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-070706976-1936374` full output, `justrust show 20261221-070706976-1936374` full profile
```

## Fixed-sample graph-size baseline (sisyphus-core)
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

COGNITIVE_STAGE_BASELINE_GRAPH_SIZES {"sample_count":3,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"node_count":1,"sample":"small_1n","sop_id":"test_stage_baseline_graph_small_1n","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"node_count":5,"sample":"medium_5n","sop_id":"test_stage_baseline_graph_medium_5n","token_cap":null,"token_exhausted":false,"token_usage":2047},{"converged":true,"final_deviation":0.0,"iterations":1,"node_count":20,"sample":"large_20n","sop_id":"test_stage_baseline_graph_large_20n","token_cap":null,"token_exhausted":false,"token_usage":2087}],"success_rate":1.0}


justrust: ok: 1 test passed in 1.4s
  time    startup 1.27s | compile 0.00s | tests 0.14s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 127 filtered out, 1 binary in 0.14s
  cpu     1.5s total, avg 1.1/peak 1.1 of 12 cores; others used 1.5 cores
  memory  peak 105 MB build, 0 MB largest rustc, 15.8 GB free; stalls cpu 0.00s mem 0.00s io 0.01s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-070708928-1936506` full output, `justrust show 20261221-070708928-1936506` full profile
```

## Notes
- 本基线验证阶段耗时观测链路可用，并记录固定样本的迭代/收敛/偏差/token 预算快照与多样本汇总。
- 候选 cap（4096/8192/16384, reserve=0.1）对照用于评估是否值得暴露实验开关；本样本不触发耗尽，默认仍为 off，不启用自适应配额。
