use clap::{Parser, Subcommand};
use sisyphus_tools_audit::{
    audit_doc_counts, audit_links, audit_llm_spawns, audit_test_paths, audit_todo, audit_version,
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
            run_audit!("LLM Spawns", |sc, j| audit_llm_spawns(sc, j));
            run_audit!("Test Paths", |sc, j| audit_test_paths(sc, j));
            run_audit!("Version", |sc, j| audit_version(sc, j));
            run_audit!("Doc Counts", |sc, j| audit_doc_counts(sc, j));
            run_audit!("Links", |sc, j| audit_links(sc, j, false));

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
