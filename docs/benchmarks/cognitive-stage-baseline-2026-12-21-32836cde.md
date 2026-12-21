# Cognitive Stage Baseline

- captured_at_utc: 2026-12-21T00:06:05Z
- commit: 32836cde
- branch: master
- command: justrust test -p sisyphus-metrics --lib test_record_cognitive_stage_emits_stage_label_and_values
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_records_stage_cost_metrics
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_static_cap -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_candidate_caps -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_graph_size_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_failure_mode_report -- --nocapture

## Metrics smoke (sisyphus-metrics)
```text
justrust: test process started: sisyphus_metrics-466d66380247ff30 (pid 1956975)

justrust: ok: 1 test passed in 1.2s
  time    startup 1.13s | compile 0.00s | tests 0.01s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 109 fresh
  tests   1 passed, 0 failed, 0 ignored, 48 filtered out, 1 binary in 0.01s
  cpu     1.2s total, avg 1.1/peak 1.2 of 12 cores; others used 5.8 cores
  memory  peak 86 MB build, 0 MB largest rustc, 15.1 GB free; stalls cpu 0.10s mem 0.00s io 0.00s
  waste   none detected
  more    `justrust log 20261221-080605512-1956896` full output, `justrust show 20261221-080605512-1956896` full profile
```

## Cognitive loop stage guard baseline (sisyphus-core)
```text

warning: unused variable: `initial_version`
   --> crates/sisyphus-core/src/internalization_manager.rs:121:13
    |
121 |         let initial_version = knowledge_manager.version();
    |             ^^^^^^^^^^^^^^^ help: if this is intentional, prefix it with an underscore: `_initial_version`
    |
    = note: `#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default


justrust: ok: 1 test passed in 1.5s
  time    startup 1.30s | compile 0.00s | tests 0.05s | after 0.15s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.05s
  cpu     1.4s total, avg 1.0/peak 1.1 of 12 cores; others used 3.4 cores
  memory  peak 105 MB build, 0 MB largest rustc, 15.0 GB free; stalls cpu 0.00s mem 0.12s io 0.28s
  output  3 warnings shown, 0 hidden; 318 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-080606841-1956986` full output, `justrust show 20261221-080606841-1956986` full profile
```

## Fixed-sample baseline report (sisyphus-core)
```text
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
  time    startup 1.59s | compile 0.00s | tests 0.03s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, binary timing unavailable
  cpu     1.7s total, avg 1.0/peak 1.2 of 12 cores; others used 4.3 cores
  memory  peak 105 MB build, 0 MB largest rustc, 14.9 GB free; stalls cpu 0.01s mem 0.00s io 0.18s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   1 issue (estimated cost each; they can overlap):
          ~  1.1s  cargo took 1.6s before compiling anything (resolving, fingerprinting, lock file, registry)
  more    `justrust log 20261221-080608503-1957076` full output, `justrust show 20261221-080608503-1957076` full profile
```

## Fixed-sample multi-baseline report (sisyphus-core)
```text
COGNITIVE_STAGE_BASELINE_MULTI_CAP {"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_cap_sample_a_accept","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_cap_sample_b_reject","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_cap_sample_c_converge","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery_cap","token_cap":100,"token_exhausted":true,"token_usage":4105},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged_cap","token_cap":100,"token_exhausted":true,"token_usage":4105}],"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8,"token_exhausted_count":5}
COGNITIVE_STAGE_BASELINE_MULTI {"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_sample_a_accept","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_sample_b_reject","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_sample_c_converge","token_cap":null,"token_exhausted":false,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery","token_cap":null,"token_exhausted":false,"token_usage":4104},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged","token_cap":null,"token_exhausted":false,"token_usage":4104}],"stage_counter_series_total":20,"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8}
COGNITIVE_STAGE_BASELINE_CANDIDATE_CAPS {"comparisons":[{"cap":4096,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":4096,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":4096,"token_exhausted":false,"token_usage":4070},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":4096,"token_exhausted":false,"token_usage":4069}],"success_rate":0.8,"token_exhausted_count":0},{"cap":8192,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":8192,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":8192,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":8192,"token_exhausted":false,"token_usage":4106}],"success_rate":0.8,"token_exhausted_count":0},{"cap":16384,"converged_count":4,"reserve_ratio":0.1,"sample_count":5,"samples":[{"converged":true,"iterations":1,"sample":"sample_a_accept","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_b_reject","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":1,"sample":"sample_c_converge","token_cap":16384,"token_exhausted":false,"token_usage":2037},{"converged":true,"iterations":2,"sample":"sample_d_pivot_recovery","token_cap":16384,"token_exhausted":false,"token_usage":4107},{"converged":false,"iterations":2,"sample":"sample_e_non_converged","token_cap":16384,"token_exhausted":false,"token_usage":4107}],"success_rate":0.8,"token_exhausted_count":0}]}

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


justrust: ok: 3 tests passed in 5.0s
  time    startup 3.62s | compile 0.00s | after 1.37s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   3 passed, 0 failed, 0 ignored, 126 filtered out, binary timing unavailable
  cpu     2.7s total, avg 0.5/peak 1.2 of 12 cores; others used 4.2 cores
  memory  peak 104 MB build, 0 MB largest rustc, 14.9 GB free; stalls cpu 0.06s mem 1.09s io 2.93s
  output  3 warnings shown, 0 hidden; 317 progress and 3 passing-test lines hidden
  waste   2 issues (estimated cost each; they can overlap):
          ~  3.1s  cargo took 3.6s before compiling anything (resolving, fingerprinting, lock file, registry)
          ~  1.1s  tasks stalled 1.1s on memory (lowest available 14.9 GB, build peak 0.1 GB)
  more    `justrust log 20261221-080610313-1957248` full output, `justrust show 20261221-080610313-1957248` full profile
```

## Fixed-sample static-cap control group (sisyphus-core, experimental cap)
```text
COGNITIVE_STAGE_BASELINE_MULTI_CAP {"converged_count":4,"sample_count":5,"samples":[{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_a_accept","sop_id":"test_stage_baseline_cap_sample_a_accept","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_b_reject","sop_id":"test_stage_baseline_cap_sample_b_reject","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":1,"sample":"sample_c_converge","sop_id":"test_stage_baseline_cap_sample_c_converge","token_cap":100,"token_exhausted":true,"token_usage":2037},{"converged":true,"final_deviation":0.0,"iterations":2,"sample":"sample_d_pivot_recovery","sop_id":"test_stage_baseline_pivot_recovery_cap","token_cap":100,"token_exhausted":true,"token_usage":4105},{"converged":false,"final_deviation":0.9,"iterations":2,"sample":"sample_e_non_converged","sop_id":"test_stage_baseline_non_converged_cap","token_cap":100,"token_exhausted":true,"token_usage":4105}],"stage_token_counter_series_by_stage":{"critique":5,"predict":5,"reflect":5},"stage_token_counter_series_total":15,"success_rate":0.8,"token_exhausted_count":5}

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


justrust: ok: 1 test passed in 3.5s
  time    startup 3.36s | compile 0.00s | after 0.12s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, binary timing unavailable
  cpu     1.5s total, avg 0.4/peak 1.0 of 12 cores; others used 1.8 cores
  memory  peak 111 MB build, 0 MB largest rustc, 14.9 GB free; stalls cpu 0.11s mem 1.29s io 2.32s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   2 issues (estimated cost each; they can overlap):
          ~  2.9s  cargo took 3.4s before compiling anything (resolving, fingerprinting, lock file, registry)
          ~  1.3s  tasks stalled 1.3s on memory (lowest available 14.9 GB, build peak 0.1 GB)
  more    `justrust log 20261221-080615934-1957447` full output, `justrust show 20261221-080615934-1957447` full profile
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


justrust: ok: 1 test passed in 1.7s
  time    startup 1.28s | compile 0.00s | tests 0.37s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, binary timing unavailable
  cpu     1.8s total, avg 1.1/peak 1.1 of 12 cores; others used 2.2 cores
  memory  peak 119 MB build, 0 MB largest rustc, 14.9 GB free; stalls cpu 0.01s mem 0.62s io 0.90s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   1 issue (estimated cost each; they can overlap):
          ~  0.6s  tasks stalled 0.6s on memory (lowest available 14.9 GB, build peak 0.1 GB)
  more    `justrust log 20261221-080620109-1957643` full output, `justrust show 20261221-080620109-1957643` full profile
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


justrust: ok: 1 test passed in 1.2s
  time    startup 1.07s | compile 0.00s | tests 0.15s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.15s
  cpu     1.3s total, avg 1.0/peak 1.0 of 12 cores; others used 2.9 cores
  memory  peak 105 MB build, 0 MB largest rustc, 14.9 GB free; stalls cpu 0.01s mem 0.41s io 0.65s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   1 issue (estimated cost each; they can overlap):
          ~  0.4s  tasks stalled 0.4s on memory (lowest available 14.9 GB, build peak 0.1 GB)
  more    `justrust log 20261221-080621929-1957780` full output, `justrust show 20261221-080621929-1957780` full profile
```

## Fixed-sample failure-mode baseline (sisyphus-core)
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

COGNITIVE_STAGE_BASELINE_FAILURE_MODES {"sample_count":2,"samples":[{"error":"All 1 cognitive iterations ended in StrategicPivot without any real execution result; last pivot: Strategic Pivot: Node n0 produced output with deviation score 0.90 (effective threshold 0.01, base 0.01)","outcome":"error","sample":"critical_flaw_signal","sop_id":"test_stage_baseline_failure_critical_flaw","token_cap":null,"token_exhausted":false,"token_usage":2067},{"converged":false,"final_deviation":0.9,"iterations":2,"outcome":"ok","sample":"max_iterations_non_converged","sop_id":"test_stage_baseline_failure_non_converged","token_cap":null,"token_exhausted":false,"token_usage":4106}]}


justrust: ok: 1 test passed in 1.5s
  time    startup 1.41s | compile 0.00s | tests 0.10s | after 0.03s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.10s
  cpu     1.6s total, avg 1.0/peak 1.1 of 12 cores; others used 4.0 cores
  memory  peak 113 MB build, 0 MB largest rustc, 14.9 GB free; stalls cpu 0.06s mem 0.03s io 0.03s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-080623306-1957873` full output, `justrust show 20261221-080623306-1957873` full profile
```

## Notes
- 本基线验证阶段耗时观测链路可用，并记录固定样本的迭代/收敛/偏差/token 预算快照与多样本汇总。
- 候选 cap（4096/8192/16384, reserve=0.1）对照用于评估是否值得暴露实验开关；本样本不触发耗尽，默认仍为 off，不启用自适应配额。
