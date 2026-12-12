use clap::{Parser, Subcommand};
use sisyphus_tools_audit::{
    audit_doc_counts, audit_docker_release, audit_dockerfile, audit_dup_scan, audit_ignored,
    audit_links, audit_llm_spawns, audit_orphans, audit_test_global_state, audit_test_paths,
    audit_todo, audit_todo_semantic, audit_version, audit_workflows, bump_version,
};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "sisyphus-audit",
    version,
    about = "Sisyphus governance audit tools — native Rust reimplementation of Python audit scripts",
    long_about = None
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Audit TODO.md checked items for verifiable evidence
    Todo {
        /// Path to TODO.md (default: repo root / TODO.md)
        #[arg(long)]
        todo_path: Option<PathBuf>,

        /// Path to baseline file (default: scripts/todo_baseline.txt)
        #[arg(long)]
        baseline: Option<PathBuf>,

        /// Strict mode: fail on stale baseline entries (used in CI)
        #[arg(long)]
        strict_stale: bool,

        /// Update baseline by shrinking (never grows)
        #[arg(long)]
        update_baseline: bool,

        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit TODO evidence tests for semantic decay (empty bodies, stubs, cross-section reuse)
    TodoSemantic {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit source files never reached by any mod declaration
    Orphans {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit #[ignore] reasons point to external prerequisites
    Ignored {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit LLM-related crates for spawn scope propagation
    LlmSpawns {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit test code for fixed writable paths
    TestPaths {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit version consistency across CHANGELOG, manifests, and docs
    Version {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit living documents for hardcoded test counts
    DocCounts {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit links in living documents (relative files exist, external not 404)
    Links {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,

        /// Treat soft warnings (connection failures) as hard errors
        #[arg(long)]
        strict: bool,
    },

    /// Bump workspace versions ([package] version + internal path dep constraints)
    BumpVersion {
        /// Target version, e.g. 0.3.0 (optional with --check)
        version: Option<String>,

        /// Print only, do not write
        #[arg(long)]
        dry_run: bool,

        /// Only verify versions are consistent
        #[arg(long)]
        check: bool,

        /// Run discriminating self-check cases
        #[arg(long)]
        self_check: bool,
    },

    /// Audit Dockerfile deps layer vs workspace members
    Dockerfile {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Rewrite the generated deps-layer block in Dockerfile
        #[arg(long)]
        fix: bool,
    },

    /// Audit Docker release image/tag contract
    DockerRelease {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,
    },

    /// Audit process-global state usage in tests (set_var cleanup safety)
    TestGlobalState {
        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },

    /// Audit GitHub Actions workflow reference integrity
    Workflows {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,
    },

    /// Audit duplicated function bodies via AST fingerprint (baseline-ratcheted)
    DupScan {
        /// Run self-check on known samples
        #[arg(long)]
        self_check: bool,

        /// Output results as JSON
        #[arg(long)]
        json: bool,

        /// Regenerate scripts/dup_baseline.txt from current scan (shrink-only discipline)
        #[arg(long)]
        update_baseline: bool,
    },

    /// Run all audits (used by `make audit`)
    All {
        /// Output results as JSON
        #[arg(long)]
        json: bool,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Todo {
            todo_path,
            baseline,
            strict_stale,
            update_baseline,
            self_check,
            json,
        } => {
            let result = audit_todo(
                todo_path.as_deref(),
                baseline.as_deref(),
                strict_stale,
                update_baseline,
                self_check,
                json,
            )?;
            std::process::exit(result);
        },
        Commands::TodoSemantic { self_check, json } => {
            let result = audit_todo_semantic(self_check, json)?;
            std::process::exit(result);
        },
        Commands::Orphans { self_check, json } => {
            let result = audit_orphans(self_check, json)?;
            std::process::exit(result);
        },
        Commands::Ignored { self_check, json } => {
            let result = audit_ignored(self_check, json)?;
            std::process::exit(result);
        },
        Commands::LlmSpawns { self_check, json } => {
            let result = audit_llm_spawns(self_check, json)?;
            std::process::exit(result);
        },
        Commands::TestPaths { self_check, json } => {
            let result = audit_test_paths(self_check, json)?;
            std::process::exit(result);
        },
        Commands::Version { self_check, json } => {
            let result = audit_version(self_check, json)?;
            std::process::exit(result);
        },
        Commands::DocCounts { self_check, json } => {
            let result = audit_doc_counts(self_check, json)?;
            std::process::exit(result);
        },
        Commands::Links {
            self_check,
            json,
            strict,
        } => {
            let result = audit_links(self_check, json, strict)?;
            std::process::exit(result);
        },
        Commands::BumpVersion {
            version,
            dry_run,
            check,
            self_check,
        } => {
            let result = bump_version(version.as_deref(), dry_run, check, self_check)?;
            std::process::exit(result);
        },
        Commands::Dockerfile { self_check, fix } => {
            let result = audit_dockerfile(self_check, fix)?;
            std::process::exit(result);
        },
        Commands::DockerRelease { self_check } => {
            let result = audit_docker_release(self_check)?;
            std::process::exit(result);
        },
        Commands::TestGlobalState { json } => {
            let result = audit_test_global_state(json)?;
            std::process::exit(result);
        },
        Commands::Workflows { self_check } => {
            let result = audit_workflows(self_check)?;
            std::process::exit(result);
        },
        Commands::DupScan {
            self_check,
            json,
            update_baseline,
        } => {
            let result = audit_dup_scan(self_check, json, update_baseline)?;
            std::process::exit(result);
        },
        Commands::All { json } => {
            let mut all_passed = true;

            macro_rules! run_audit {
                ($name:expr, $func:expr) => {{
                    println!("=== {} ===", $name);
                    match $func(false, json) {
                        Ok(0) => println!("PASS"),
                        Ok(code) => {
                            println!("FAIL (exit {})", code);
                            all_passed = false;
                        },
                        Err(e) => {
                            println!("ERROR: {}", e);
                            all_passed = false;
                        },
                    }
                }};
            }

            run_audit!("TODO", |sc, j| audit_todo(None, None, false, false, sc, j));
            run_audit!("TODO Semantic", audit_todo_semantic);
            run_audit!("Orphans", audit_orphans);
            run_audit!("Ignored", audit_ignored);
            run_audit!("LLM Spawns", audit_llm_spawns);
            run_audit!("Test Paths", audit_test_paths);
            run_audit!("Version", audit_version);
            run_audit!("Doc Counts", audit_doc_counts);
            run_audit!("Links", |sc, j| audit_links(sc, j, false));
            run_audit!("Dup Scan", |sc, j| audit_dup_scan(sc, j, false));

            if all_passed {
                println!("\n=== ALL AUDITS PASSED ===");
                std::process::exit(0);
            } else {
                println!("\n=== SOME AUDITS FAILED ===");
                std::process::exit(1);
            }
        },
    }
}
