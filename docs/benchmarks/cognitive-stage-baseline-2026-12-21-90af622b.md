# Cognitive Stage Baseline

- captured_at_utc: 2026-12-21T00:37:30Z
- commit: 90af622b
- branch: master
- command: justrust test -p sisyphus-metrics --lib test_record_cognitive_stage_emits_stage_label_and_values
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_records_stage_cost_metrics
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_static_cap -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_multi_sample_report_with_candidate_caps -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_graph_size_report -- --nocapture
- command: justrust test -p sisyphus-core --lib tests::test_cognitive_loop_baseline_failure_mode_report -- --nocapture
- command: justrust test -p sisyphus-tools-llm --lib http_client::tests::test_http_client_retry_timeout_baseline_report -- --ignored --nocapture

## Metrics smoke (sisyphus-metrics)
```text
justrust: test process started: sisyphus_metrics-466d66380247ff30 (pid 1978733)

justrust: ok: 1 test passed in 0.6s
  time    startup 0.57s | compile 0.00s | after 0.01s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 109 fresh
  tests   1 passed, 0 failed, 0 ignored, 48 filtered out, 1 binary in 0.01s
  cpu     0.4s total, avg 0.7/peak 1.1 of 12 cores; others used 2.5 cores
  memory  peak 102 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.01s mem 0.05s io 0.08s
  waste   none detected
  more    `justrust log 20261221-083730430-1978643` full output, `justrust show 20261221-083730430-1978643` full profile
```

## Cognitive loop stage guard baseline (sisyphus-core)
```text
justrust: ok: 1 test passed in 45.9s
  time    startup 2.19s | compile 43.63s | gaps 0.02s | tests 0.03s | after 0.05s
  idle    startup: cargo 2.2s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   10 compiled (10 local, 0 deps, 0 build scripts), 303 fresh. Rebuilt because: sisyphus-tools-llm changed (9 crates); edited crates/sisyphus-tools-llm/src/http_client.rs (sisyphus-tools-llm)
  phases  compiler timings for 0/10 compiled units; missing phase data is not zero compiler work. `justrust show 20261221-083731103-1978742` explains coverage
          sisyphus_core (test)              22.26s  cpu  23.6s    936 MB
          sisyphus_tools_llm                 8.82s  cpu   3.8s    315 MB
          sisyphus_mem                       3.48s  cpu   7.9s    430 MB
          sisyphus_intel                     3.11s  cpu   9.2s    453 MB
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.03s
  cpu     66.0s total (sampled process lower bound), avg 1.4/peak 8.6 of 12 cores; others used 0.9 cores
  memory  peak 1207 MB build, 936 MB largest rustc, 14.8 GB free; stalls cpu 1.30s mem 7.01s io 12.29s
  output  3 warnings shown, 0 hidden; 338 progress and 1 passing-test lines hidden
  waste   3 issues (estimated cost each; they can overlap):
          ~ 34.8s  sisyphus-tools-build, sisyphus-mem, sisyphus_visual, sisyphus-knowledge, sisyphus-tools-llm-tools, sisyphus-tools-executor, sisyphus-intel, sisyphus-roadmap, sisyphus-core rebuilt only because sisyphus-tools-llm changed (edited crates/sisyphus-tools-llm/src/http_client.rs) (34.8s). Edits to shared upstream crates force downstream recompiles; `justrust split` shows which code to move out to stop this
          ~  7.0s  tasks stalled 7.0s on memory (lowest available 14.8 GB, build peak 1.2 GB)
          ~  1.7s  cargo took 2.2s before compiling anything (resolving, fingerprinting, lock file, registry)
  more    `justrust log 20261221-083731103-1978742` full output, `justrust show 20261221-083731103-1978742` full profile
  habit   `sisyphus_core (test)` test harness build has cost 235s over 7 runs this week (~34s each). Every edit recompiles the whole crate: `justrust split` shows where to cut it so edits rebuild a smaller piece; prefer `check` until tests are needed
```

## Fixed-sample baseline report (sisyphus-core)
```text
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


justrust: ok: 1 test passed in 0.6s
  time    startup 0.57s | compile 0.00s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, binary timing unavailable
  cpu     0.6s total, avg 1.0/peak 1.1 of 12 cores; others used 1.6 cores
  memory  peak 105 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.00s mem 0.00s io 0.12s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-083817116-1979347` full output, `justrust show 20261221-083817116-1979347` full profile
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


justrust: ok: 3 tests passed in 0.8s
  time    startup 0.47s | compile 0.00s | tests 0.33s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   3 passed, 0 failed, 0 ignored, 126 filtered out, 1 binary in 0.33s
  cpu     1.1s total, avg 1.4/peak 2.1 of 12 cores; others used 1.6 cores
  memory  peak 122 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.01s mem 0.00s io 0.07s
  output  3 warnings shown, 0 hidden; 317 progress and 3 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-083817766-1979424` full output, `justrust show 20261221-083817766-1979424` full profile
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


justrust: ok: 1 test passed in 0.6s
  time    startup 0.47s | compile 0.00s | tests 0.09s | after 0.01s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.09s
  cpu     0.6s total, avg 1.0/peak 1.3 of 12 cores; others used 1.1 cores
  memory  peak 105 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.00s mem 0.00s io 0.00s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-083818643-1979599` full output, `justrust show 20261221-083818643-1979599` full profile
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


justrust: ok: 1 test passed in 0.7s
  time    startup 0.44s | compile 0.00s | tests 0.27s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.27s
  cpu     0.8s total, avg 1.1/peak 1.1 of 12 cores; others used 1.3 cores
  memory  peak 119 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.04s mem 0.00s io 0.00s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-083819280-1979687` full output, `justrust show 20261221-083819280-1979687` full profile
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


justrust: ok: 1 test passed in 0.8s
  time    startup 0.71s | compile 0.00s | tests 0.08s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.08s
  cpu     0.8s total, avg 1.0/peak 1.3 of 12 cores; others used 1.7 cores
  memory  peak 105 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.15s mem 0.00s io 0.00s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-083820076-1979826` full output, `justrust show 20261221-083820076-1979826` full profile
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


justrust: ok: 1 test passed in 0.7s
  time    startup 0.62s | compile 0.00s | tests 0.06s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 313 fresh
  tests   1 passed, 0 failed, 0 ignored, 128 filtered out, 1 binary in 0.06s
  cpu     0.7s total, avg 1.0/peak 1.1 of 12 cores; others used 1.1 cores
  memory  peak 112 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.00s mem 0.00s io 0.00s
  output  3 warnings shown, 0 hidden; 317 progress and 1 passing-test lines hidden
  waste   none detected
  more    `justrust log 20261221-083820962-1979907` full output, `justrust show 20261221-083820962-1979907` full profile
```

## HTTP retry/timeout failure-path baseline (sisyphus-tools-llm, mock)
```text
COGNITIVE_STAGE_BASELINE_RETRY_PATHS {"sample_count":3,"samples":[{"attempts_observed":2,"client_errors_total":0,"client_requests_total":2,"elapsed_ms":3,"outcome":"ok","sample":"get_500_then_200_oneshot_retry","status":200},{"attempts_observed":2,"client_errors_total":1,"client_requests_total":2,"elapsed_ms":204,"error":null,"outcome":"ok","sample":"get_timeout_then_200_oneshot_retry","status":200},{"attempts_observed":1,"client_errors_total":0,"client_requests_total":1,"outcome":"ok","sample":"post_500_no_retry_non_idempotent","status":500}]}


justrust: ok: 1 test passed in 0.8s
  time    startup 0.38s | compile 0.00s | tests 0.41s | after 0.02s
  target  slot 0 (sticky) /home/zeron/dev/opencodepro/target/justrust-slots/0
  units   0 compiled (0 local, 0 deps, 0 build scripts), 137 fresh
  tests   1 passed, 0 failed, 0 ignored, 119 filtered out, 1 binary in 0.41s
  cpu     0.4s total, avg 0.5/peak 1.1 of 12 cores; others used 1.2 cores
  memory  peak 107 MB build, 0 MB largest rustc, 15.4 GB free; stalls cpu 0.00s mem 0.00s io 0.00s
  waste   none detected
  more    `justrust log 20261221-083821734-1979988` full output, `justrust show 20261221-083821734-1979988` full profile
```

## Notes
- 本基线验证阶段耗时观测链路可用，并记录固定样本的迭代/收敛/偏差/token 预算快照与多样本汇总。
- 候选 cap（4096/8192/16384, reserve=0.1）对照用于评估是否值得暴露实验开关；本样本不触发耗尽，默认仍为 off，不启用自适应配额。
