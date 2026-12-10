# gs-file-001: Read the main configuration file and extract database connection settings
node read_config: wasm(fs/read)
node extract_settings: wasm(text/extract_json)
edge read_config -> extract_settings

# gs-file-002: Create a backup of all markdown documentation files before refactoring
node list_docs: wasm(fs/glob)
node copy_files: retry(3, wasm(fs/copy))
node verify_backup: wasm(fs/list)
edge list_docs -> copy_files
edge copy_files -> verify_backup

# gs-file-003: Find and replace all occurrences of the deprecated API name across source files
node search_old_api: wasm(grep/search)
node replace_all: wasm(sed/replace)
node run_tests: test("cargo test --quiet")
edge search_old_api -> replace_all
edge replace_all -> run_tests

# gs-code-004: Fix the failing unit test in the authentication module and verify the fix
node run_failing_test: wasm(exec/test)
node locate_bug: wasm(lsp/diagnostics)
node apply_fix: wasm(edit/write)
node verify_fix: test("cargo test auth")
edge run_failing_test -> locate_bug
edge locate_bug -> apply_fix
edge apply_fix -> verify_fix

# gs-code-005: Refactor the duplicated logging code into a shared utility module
node find_duplicates: wasm(grep/multimatch)
node create_module: wasm(fs/write)
node update_call_sites: wasm(edit/multi)
node full_test_suite: test("cargo test")
node cleanup: wasm(fmt/all)
edge find_duplicates -> create_module
edge find_duplicates -> update_call_sites
edge create_module -> full_test_suite
edge update_call_sites -> full_test_suite
edge full_test_suite -> cleanup

# gs-dep-006: Upgrade the serde dependency to the latest version and resolve any breaking changes
node check_current: wasm(cargo/tree)
node bump_version: wasm(toml/edit)
node build_check: wasm(cargo/check)
node has_errors: branch(errors -> has_errors, _ -> build_check)
node test_after_upgrade: test("cargo test")
edge check_current -> bump_version
edge bump_version -> build_check
edge build_check -> has_errors
edge has_errors -> test_after_upgrade

# gs-lint-007: Fix all clippy warnings in the memory storage module
node collect_warnings: wasm(clippy/run)
node fix_each: wasm(edit/iterative)
node clippy_clean: test("cargo clippy -- -D warnings")
edge collect_warnings -> fix_each
edge fix_each -> clippy_clean

# gs-fmt-008: Format all Rust files and commit only formatting changes separately
node run_fmt: wasm(cargo/fmt)
node stage_changes: wasm(git/add)
node commit_fmt: wasm(git/commit)
edge run_fmt -> stage_changes
edge stage_changes -> commit_fmt

# gs-git-009: Revert the last commit but keep its changes staged for rework
node soft_reset: wasm(git/reset_soft)
node confirm_status: wasm(git/status)
edge soft_reset -> confirm_status

# gs-doc-010: Generate API documentation for all public functions in the executor module
node list_pub_fns: wasm(rustdoc/scan)
node write_docstrings: wasm(edit/docs)
node doc_build: test("cargo doc --no-deps")
edge list_pub_fns -> write_docstrings
edge write_docstrings -> doc_build

# gs-build-011: Diagnose why the release build fails while debug build succeeds
node repro_debug: wasm(cargo/build_debug)
node repro_release: wasm(cargo/build_release)
node diff_flags: wasm(config/compare)
node isolate_opt_issue: wasm(cargo/build_release_lto_off)
edge repro_debug -> diff_flags
edge repro_release -> diff_flags
edge diff_flags -> isolate_opt_issue

# gs-perf-012: Profile and reduce the startup latency of the TUI by at least 30 percent
node measure_baseline: wasm(bench/startup)
node profile_hotspots: wasm(prof/flamegraph)
node lazy_init_heavy_deps: wasm(edit/refactor)
node measure_after: test("bench/startup_compare")
edge measure_baseline -> profile_hotspots
edge profile_hotspots -> lazy_init_heavy_deps
edge lazy_init_heavy_deps -> measure_after

# gs-test-013: Add unit tests covering error paths of the config loader
node identify_error_paths: wasm(analysis/scan_cfg)
node write_err_tests: wasm(edit/tests)
node run_new_tests: test("cargo test config::tests")
edge identify_error_paths -> write_err_tests
edge write_err_tests -> run_new_tests

# gs-test-014: Ensure the integration suite passes on a clean checkout without cached artifacts
node clean_target: wasm(cargo/clean)
node full_build: retry(3, wasm(cargo/build))
node integration_suite: test("cargo test --workspace")
edge clean_target -> full_build
edge full_build -> integration_suite

# gs-test-015: Set up a nightly benchmark job that fails when cognitive loop latency regresses over 10 percent
node define_bench_baseline: wasm(bench/baseline_capture)
node wire_cron_job: wasm(ci/add_workflow)
node regression_detected: branch(fail -> regression_detected, pass -> notify_slack, _ -> notify_slack)
node notify_slack: wasm(webhook/post)
node archive_trend: wasm(storage/save_report)
edge define_bench_baseline -> wire_cron_job
edge wire_cron_job -> regression_detected
edge regression_detected -> notify_slack
edge regression_detected -> archive_trend

# gs-test-016: Verify that the WASM sandbox correctly enforces the fuel limit under adversarial input
node craft_adversarial_input: wasm(fixture/gen_infinite_loop)
node execute_with_limit: wasm(sandboxd/execute)
node assert_fuel_trap: wasm(verify/fuel_consumed_equals_limit)
edge craft_adversarial_input -> execute_with_limit
edge execute_with_limit -> assert_fuel_trap

# gs-test-017: Run property-based tests on the DAG dependency resolver with 256 random graphs
node configure_proptest_cases: wasm(env/set_seed)
node run_proptest: test("cargo test resolver_proptest")
node report_minimal_failures: wasm(log/shrink_report)
edge configure_proptest_cases -> run_proptest
edge run_proptest -> report_minimal_failures

# gs-test-018: Validate OpenAPI schema drift between bridge proto definitions and REST handlers
node export_openapi: wasm(http/dump_openapi)
node export_proto_desc: wasm(grpc/descriptor)
node schema_diff: wasm(tools/json_diff)
node contract_gate: test("check/no_breaking_changes")
edge export_openapi -> schema_diff
edge export_proto_desc -> schema_diff
edge schema_diff -> contract_gate

# gs-test-019: Chaos test: kill the sandboxd daemon mid-execution and verify graceful degradation to in-process execution
node start_execution: wasm(kernel/execute_goal)
node kill_daemon_at_node2: wasm(chaos/inject_fault)
node daemon_alive: branch(no -> fallback_local_exec, yes -> assert_success_via_bridge, _ -> fallback_local_exec)
node assert_success_via_bridge: wasm(verify/event_stream)
node fallback_local_exec: retry(3, wasm(sandbox/local_execute))
edge start_execution -> kill_daemon_at_node2
edge kill_daemon_at_node2 -> daemon_alive
edge daemon_alive -> assert_success_via_bridge
edge daemon_alive -> fallback_local_exec

# gs-test-020: Confirm experience retrieval returns zero results from other projects (isolation)
node record_as_project_a: wasm(mem/record_exp)
node query_as_project_b: wasm(mem/query_exp)
node assert_empty_cross_project: wasm(verify/no_leak)
edge record_as_project_a -> query_as_project_b
edge query_as_project_b -> assert_empty_cross_project

# gs-test-021: Smoke test all five agent tools respond within their timeout budget
node metis_ping: retry(3, wasm(metis/analyse))
node momus_ping: retry(3, wasm(momus/review_plan))
node librarian_ping: retry(3, wasm(librarian/research))
node scribe_ping: retry(3, wasm(scribe/update_docs))
node security_ping: retry(3, wasm(security/threat_model))

# gs-test-022: Regression check: evolution must not trigger on critique text containing the word 'critical' alone
node seed_critique_text: wasm(fixture/critique_with_keyword)
node run_reflection: wasm(core/reflect)
node assert_no_evolution_signal: wasm(verify/signals_empty)
edge seed_critique_text -> run_reflection
edge run_reflection -> assert_no_evolution_signal

# gs-mem-023: Store this session's key decisions as experiences for future retrieval
node summarize_decisions: wasm(llm/summarize)
node record_experiences: wasm(mem/record_batch)
edge summarize_decisions -> record_experiences

# gs-mem-024: Retrieve prior solutions for database migration failures before planning a new migration
node query_similar_experiences: wasm(mem/query_migration_failures)
node prior_art_exists: branch(novel -> synthesize_novel_plan, reuse -> adapt_prior_solution, _ -> synthesize_novel_plan)
node adapt_prior_solution: wasm(plan/from_experience)
node synthesize_novel_plan: wasm(sop/synthesize)
edge query_similar_experiences -> prior_art_exists
edge prior_art_exists -> adapt_prior_solution
edge prior_art_exists -> synthesize_novel_plan

# gs-cog-025: Synthesize a multi-step SOP for deploying the web dashboard behind nginx with TLS
node gather_requirements: wasm(analysis/goal_decompose)
node generate_draft_sop: wasm(sop/draft)
node validate_dag_acyclic: test("graph/topo_check")
node enroll_golden_if_best: wasm(golden/enroll)
edge gather_requirements -> generate_draft_sop
edge generate_draft_sop -> validate_dag_acyclic
edge validate_dag_acyclic -> enroll_golden_if_best

# gs-cog-026: Evaluate whether the synthesized SOP meets quality threshold before execution
node load_candidate_config: wasm(sop/get_config)
node heuristic_evaluate: wasm(eval/heuristic_score)
node score_above_threshold: branch(accept -> proceed_to_execution, reject_and_refine -> back_to_synthesis, _ -> back_to_synthesis)
node proceed_to_execution: wasm(kernel/execute)
node back_to_synthesis: retry(3, wasm(sop/refine))
edge load_candidate_config -> heuristic_evaluate
edge heuristic_evaluate -> score_above_threshold
edge score_above_threshold -> proceed_to_execution
edge score_above_threshold -> back_to_synthesis

# gs-cog-027: Detect and pivot when node execution deviates from the predicted path by over 50 percent deviation score
node execute_with_prediction: wasm(core/execute_measured_path)
node compute_deviation: wasm(reflect/deviation_score)
node deviation_over_threshold: branch(continue -> log_continue, pivot -> trigger_pivot_reflection, _ -> log_continue)
node trigger_pivot_reflection: wasm(reflect/deep)
node log_continue: wasm(trace/append_ok)
edge execute_with_prediction -> compute_deviation
edge compute_deviation -> deviation_over_threshold
edge deviation_over_threshold -> trigger_pivot_reflection
edge deviation_over_threshold -> log_continue

# gs-cog-028: Enrich the anomaly detector baseline with real fuel consumption from the last hundred executions
node export_recent_measurements: wasm(ctx/export_trace_fuel)
node feed_detector_observe: wasm(anomaly/observe_batch)
node persist_ewma_state: wasm(store/save_baseline)
edge export_recent_measurements -> feed_detector_observe
edge feed_detector_observe -> persist_ewma_state

# gs-cog-029: Adapt iteration depth based on task complexity: simple tasks converge in two iterations
node analyze_complexity: wasm(complexity/classify)
node simple_task: branch(complex -> default_budget_from_analyzer, yes -> set_budget_two, _ -> default_budget_from_analyzer)
node set_budget_two: wasm(depth/set_budget_2)
node default_budget_from_analyzer: wasm(depth/initial_budget)
edge analyze_complexity -> simple_task
edge simple_task -> set_budget_two
edge simple_task -> default_budget_from_analyzer

# gs-cog-030: Consolidate duplicate experiences in the bank keeping highest-confidence records
node list_all_experiences: wasm(mem/list_recent)
node cluster_by_jaccard_over_08: wasm(mem/group_similar)
node keep_best_of_cluster: wasm(mem/prune_low_confidence)
edge list_all_experiences -> cluster_by_jaccard_over_08
edge cluster_by_jaccard_over_08 -> keep_best_of_cluster

# gs-ops-031: Restart the bridge service after a proto schema update without dropping active SSE connections
node drain_connections: wasm(bridge/drain_graceful)
node reload_binary: wasm(systemd/restart)
node health_poll_until_ready: wasm(http/wait_health)
node sse_reconnect_verified: test("sse/client_reconnect_probe")
edge drain_connections -> reload_binary
edge reload_binary -> health_poll_until_ready
edge health_poll_until_ready -> sse_reconnect_verified

# gs-ops-032: Rotate the LLM provider credentials and verify fallback chain integrity
node update_keyring: wasm(config/set_provider_keys)
node probe_primary: retry(3, wasm(llm/chat_ping))
node primary_ok: branch(check_fallback -> probe_secondary, yes -> done_log, _ -> probe_secondary)
node done_log: wasm(log/info_rotated)
node probe_secondary: wasm(llm/chat_fallback_ping)
edge update_keyring -> probe_primary
edge probe_primary -> primary_ok
edge primary_ok -> done_log
edge primary_ok -> probe_secondary

# gs-ops-033: Set up log aggregation so TUI, bridge, and sandboxd logs are searchable in one place
node enable_json_logging: wasm(tracing/config_json)
node install_collector_sidecar: wasm(deploy/vector_agent)
node search_across_sources: test("query/unified_search")
edge enable_json_logging -> install_collector_sidecar
edge install_collector_sidecar -> search_across_sources

# gs-int-034: Import an existing n8n workflow JSON as a Sisyphus SOP graph
node parse_workflow_json: wasm(json/load_n8n)
node map_nodes_to_kinds: wasm(sop/convert_nodes)
node map_connections_to_edges: wasm(sop/convert_edges)
node roundtrip_validate: test("sop/from_config_check")
edge parse_workflow_json -> map_nodes_to_kinds
edge map_nodes_to_kinds -> map_connections_to_edges
edge map_connections_to_edges -> roundtrip_validate

# gs-int-035: Publish a new versioned skill package to the internal skill market
node bump_manifest_version: wasm(skill/bump_semver)
node publish_with_backoff: retry(3, wasm(market/publish))
node verify_listing: wasm(market/search_self)
edge bump_manifest_version -> publish_with_backoff
edge publish_with_backoff -> verify_listing

# gs-int-036: Configure dual-write mode where every state change goes to both SQLite and the roadmap store
node enable_dual_write_flag: wasm(config/set_feature_flag)
node wrap_state_set_hook: wasm(edit/state_layer)
node consistency_probe: test("check/stores_match")
edge enable_dual_write_flag -> wrap_state_set_hook
edge wrap_state_set_hook -> consistency_probe

# gs-sec-037: Scan all crate dependencies for known CVEs and upgrade any critical findings
node cargo_deny_check: wasm(deny/audit)
node vulnerabilities_found: branch(clean -> report_clean, yes -> upgrade_critical_crates, _ -> report_clean)
node upgrade_critical_crates: retry(3, wasm(cargo/update_pkgs))
node report_clean: wasm(report/no_action)
edge cargo_deny_check -> vulnerabilities_found
edge vulnerabilities_found -> upgrade_critical_crates
edge vulnerabilities_found -> report_clean

# gs-sec-038: Remove all unwrap calls from production paths in the mem crate
node inventory_unwraps: wasm(grep/count_unwrap_non_test)
node propagate_with_thiserror: wasm(edit/to_typeserror)
node unwrap_free_check: test("grep/verify_zero_unwrap")
edge inventory_unwraps -> propagate_with_thiserror
edge propagate_with_thiserror -> unwrap_free_check

# gs-webui-039: Add a live fuel-consumption chart per node to the web dashboard using existing SSE events
node subscribe_execution_events: wasm(sse/connect_events)
node render_fuel_chart_htmx: wasm(html/partial_update)
node e2e_chart_populates: test("browser/probe_dom")
edge subscribe_execution_events -> render_fuel_chart_htmx
edge render_fuel_chart_htmx -> e2e_chart_populates

# gs-release-040: Cut a patch release: bump versions, generate changelog from commits, tag, and publish artifacts
node aggregate_changelog: wasm(git/log_since_last_tag)
node bump_workspace_versions: wasm(cargo/set_version)
node build_release_binaries: retry(3, wasm(cargo/build_release_all))
node tag_and_push: wasm(git/tag_push)
node upload_artifacts: wasm(gh/release_upload)
edge aggregate_changelog -> bump_workspace_versions
edge bump_workspace_versions -> build_release_binaries
edge build_release_binaries -> tag_and_push
edge tag_and_push -> upload_artifacts

# gs-an-041: Analyze why the embedding recall rate is low despite having hundreds of stored experiences
node dump_recent_queries: wasm(log/extract_query_stats)
node inspect_embedding_provider: wasm(config/get_embedding)
node using_dummy_embeddings: branch(no -> investigate_other_factors, yes -> conclude_hash_vectors_no_semantics, _ -> conclude_hash_vectors_no_semantics)
node conclude_hash_vectors_no_semantics: wasm(analysis/report)
node investigate_other_factors: wasm(analysis/deeper_profile)
edge dump_recent_queries -> inspect_embedding_provider
edge inspect_embedding_provider -> using_dummy_embeddings
edge using_dummy_embeddings -> conclude_hash_vectors_no_semantics
edge using_dummy_embeddings -> investigate_other_factors

# gs-an-042: Compare Jaccard lexical retrieval against pseudo-vector retrieval on a fixed query set
node prepare_query_ground_truth_pairs: wasm(fixture/recall_dataset)
node recall_jaccard_path: wasm(mem/query_forced_lexical)
node recall_dummy_vector_path: wasm(mem/query_forced_vector)
node emit_precision_recall_table: wasm(report/comparison_csv)
edge prepare_query_ground_truth_pairs -> recall_jaccard_path
edge prepare_query_ground_truth_pairs -> recall_dummy_vector_path
edge recall_jaccard_path -> emit_precision_recall_table
edge recall_dummy_vector_path -> emit_precision_recall_table

# gs-an-043: Identify the top ten most executed nodes and their average real fuel consumption
node export_all_traces: wasm(trace/export_range)
node group_by_node_count_fuel_avg: wasm(analysis/aggregate)
node render_top_ten_table: wasm(report/markdown_table)
edge export_all_traces -> group_by_node_count_fuel_avg
edge group_by_node_count_fuel_avg -> render_top_ten_table

# gs-an-044: Trace a single goal end-to-end through predict execute reflect evolve stages and annotate timings
node enable_span_export: wasm(tracing/console_export)
node run_single_goal: wasm(kernel/execute_goal)
node annotate_stage_boundaries: wasm(analysis/span_tree)
edge enable_span_export -> run_single_goal
edge run_single_goal -> annotate_stage_boundaries

# gs-syn-045: Draft an ADR documenting the decision to archive the standalone REST API crate
node collect_evidence_overlap_stats: wasm(analysis/api_endpoint_counts)
node write_adr_markdown: wasm(docs/new_adr)
node adr_template_conformance: test("lint/markdown_headings")
edge collect_evidence_overlap_stats -> write_adr_markdown
edge write_adr_markdown -> adr_template_conformance

# gs-syn-046: Summarize weekly cognitive-loop health: iterations per goal, pivot rate, anomaly counts
node pull_week_traces: wasm(trace/export_week)
node compute_health_metrics: wasm(analysis/loop_stats)
node post_summary_to_channel: wasm(webhook/weekly_digest)
edge pull_week_traces -> compute_health_metrics
edge compute_health_metrics -> post_summary_to_channel

# gs-plan-047: Plan the migration from single-binary deployment to separate bridge and sandboxd services
node inventory_coupling_points: wasm(analysis/find_shared_memory_paths)
node design_ipc_boundary: wasm(arch/grpc_contract_draft)
node breaking_change_needed: branch(compatible -> note_compat_shim, major_bump -> write_migration_guide, _ -> note_compat_shim)
node write_migration_guide: wasm(docs/migration_md)
node note_compat_shim: wasm(docs/version_matrix)
edge inventory_coupling_points -> design_ipc_boundary
edge design_ipc_boundary -> breaking_change_needed
edge breaking_change_needed -> write_migration_guide
edge breaking_change_needed -> note_compat_shim

# gs-plan-048: Estimate token cost savings from caching micro-reflector predictions across repeated nodes
node sample_repeat_node_frequency: wasm(trace/node_repeat_histogram)
node model_cache_hit_rate: wasm(analysis/cache_simulation)
node project_token_savings: wasm(calc/tokens_times_rate)
edge sample_repeat_node_frequency -> model_cache_hit_rate
edge model_cache_hit_rate -> project_token_savings

# gs-auto-049: Auto-triage incoming GitHub issues: label by component and detect duplicates against closed issues
node fetch_open_issues: wasm(github/list_issues)
node classify_component_by_keywords: wasm(llm/route_label)
node embed_issue_bodies: wasm(embed/text)
node nearest_neighbor_vs_closed: wasm(vector/search_similar_filtered)
node duplicate_found: branch(comment_dup -> post_duplicate_comment, label_only -> apply_labels, _ -> apply_labels)
node post_duplicate_comment: retry(3, wasm(github/comment))
node apply_labels: wasm(github/label_add)
edge fetch_open_issues -> classify_component_by_keywords
edge fetch_open_issues -> embed_issue_bodies
edge embed_issue_bodies -> nearest_neighbor_vs_closed
edge nearest_neighbor_vs_closed -> duplicate_found
edge duplicate_found -> post_duplicate_comment
edge duplicate_found -> apply_labels

# gs-auto-050: Nightly self-heal: detect flaky tests by rerunning failures three times and quarantine persistent flakes
node parse_ci_failures: wasm(ci/failed_jobs)
node rerun_failed_three_times: retry(3, wasm(cargo/test_specific))
node still_failing: branch(quarantine -> move_to_quarantine_list, transient_flake -> log_transient_note, _ -> log_transient_note)
node move_to_quarantine_list: wasm(cfg/mark_ignored)
node log_transient_note: wasm(report/flake_note)
edge parse_ci_failures -> rerun_failed_three_times
edge rerun_failed_three_times -> still_failing
edge still_failing -> move_to_quarantine_list
edge still_failing -> log_transient_note
