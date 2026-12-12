use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result};

use crate::commands::*;
use crate::Cli;

// ── 处理器模块 ────────────────────────────────────────

#[path = "handle_build.rs"]
mod handle_build;
#[path = "handle_custom_command.rs"]
mod handle_custom_command;
#[path = "handle_daemon.rs"]
mod handle_daemon;
#[path = "handle_delegate.rs"]
mod handle_delegate;
#[path = "handle_dev.rs"]
mod handle_dev;
#[path = "handle_diagnose.rs"]
mod handle_diagnose;
#[path = "handle_exec.rs"]
mod handle_exec;
#[path = "handle_explore.rs"]
mod handle_explore;
#[path = "handle_file.rs"]
mod handle_file;
#[path = "handle_fix.rs"]
mod handle_fix;
#[path = "handle_git.rs"]
mod handle_git;
#[path = "handle_github.rs"]
mod handle_github;
#[path = "handle_hashline.rs"]
mod handle_hashline;
#[path = "handle_init.rs"]
mod handle_init;
#[path = "handle_librarian.rs"]
mod handle_librarian;
#[path = "handle_lsp.rs"]
mod handle_lsp;
#[path = "handle_mcp.rs"]
mod handle_mcp;
#[path = "handle_metis.rs"]
mod handle_metis;
#[path = "handle_metrics.rs"]
mod handle_metrics;
#[path = "handle_momus.rs"]
mod handle_momus;
#[path = "handle_oracle.rs"]
mod handle_oracle;
#[path = "handle_permission.rs"]
mod handle_permission;
#[path = "handle_plan.rs"]
mod handle_plan;
#[path = "handle_plugin.rs"]
mod handle_plugin;
#[path = "handle_pr.rs"]
mod handle_pr;
#[path = "handle_precommit.rs"]
mod handle_precommit;
#[path = "handle_provider.rs"]
mod handle_provider;
#[path = "handle_remote.rs"]
mod handle_remote;
#[path = "handle_rules.rs"]
mod handle_rules;
#[path = "handle_run.rs"]
mod handle_run;
#[path = "handle_session.rs"]
mod handle_session;
#[path = "handle_skill.rs"]
mod handle_skill;
#[path = "handle_sop.rs"]
mod handle_sop;
#[path = "handle_team.rs"]
mod handle_team;
#[path = "handle_todo.rs"]
mod handle_todo;
#[path = "handle_tool.rs"]
mod handle_tool;
#[path = "handle_verify.rs"]
mod handle_verify;
#[path = "handle_wisdom.rs"]
mod handle_wisdom;

#[path = "handle_doctor.rs"]
mod handle_doctor;
#[path = "handle_quickstart.rs"]
mod handle_quickstart;
#[path = "handle_workspace.rs"]
mod handle_workspace;

#[cfg(test)]
#[path = "test_helpers.rs"]
mod test_helpers;

// ── 公开分发 ──────────────────────────────────────────

/// Dispatch.
pub async fn dispatch(
    cli: &Cli,
    sisyphus_cfg: &sisyphus_types::Config,
    todo_db: &Path,
    session_db: &Path,
    cli_perms: &sisyphus_cli::permission::CliPermission,
    llm_client: Arc<dyn sisyphus_cli::tools::metis::LlmClient>,
    bridge_addr: &str,
    http_addr: &str,
) -> Result<()> {
    match cli.command.as_ref().context("No command specified")? {
        // ── 文件工具 ──────────────────────────────────
        Commands::Read { path } => handle_file::handle_read(path)?,
        Commands::ReadLines {
            path,
            offset,
            limit,
        } => handle_file::handle_read_lines(path, *offset, *limit)?,
        Commands::Write { path, content } => handle_file::handle_write(path, content)?,
        Commands::Edit {
            path,
            old_string,
            new_string,
            all,
        } => handle_file::handle_edit(path, old_string, new_string, *all)?,
        Commands::Glob {
            pattern,
            root,
            limit,
        } => handle_file::handle_glob(pattern, root, *limit)?,
        Commands::Grep {
            pattern,
            path,
            include,
        } => handle_file::handle_grep(pattern, path, include.as_deref())?,
        Commands::Exec { command, dir, yes } => {
            handle_exec::handle_exec(command, dir, *yes, cli_perms).await?
        },
        Commands::Search { query, num } => handle_exec::handle_search(query, *num).await?,
        Commands::ApplyPatch { file, input } => handle_exec::handle_apply_patch(file, input)?,

        // ── 待办 ────────────────────────────────────────
        Commands::Todo(sub) => handle_todo::handle_todo(sub, todo_db)?,

        // ── 会话 ─────────────────────────────────────
        Commands::Session(sub) => handle_session::handle_session(sub, session_db).await?,

        // ── 计划 ────────────────────────────────────────
        Commands::Plan(sub) => handle_plan::handle_plan(sub)?,

        // ── oracle ──────────────────────────────────────
        Commands::Oracle(sub) => handle_oracle::handle_oracle(sub)?,

        // ── explore ─────────────────────────────────────
        Commands::Explore(sub) => handle_explore::handle_explore(sub)?,

        // ── librarian ───────────────────────────────────
        Commands::Librarian(sub) => {
            handle_librarian::handle_librarian(sub, llm_client.clone()).await?
        },

        // ── momus ────────────────────────────────────────
        Commands::Momus(sub) => handle_momus::handle_momus(sub, &llm_client).await?,

        // ── metis ────────────────────────────────────────
        Commands::Metis(sub) => handle_metis::handle_metis(sub, llm_client.clone()).await?,

        // ── team ────────────────────────────────────────
        Commands::Team(sub) => handle_team::handle_team(sub, sisyphus_cfg).await?,

        // ── 技能 ───────────────────────────────────────
        Commands::Skill(sub) => handle_skill::handle_skill(sub)?,

        // ── 规则 ────────────────────────────────────────
        Commands::Rules(sub) => handle_rules::handle_rules(sub)?,

        // ── LSP ─────────────────────────────────────────
        Commands::Lsp(sub) => handle_lsp::handle_lsp(sub).await?,

        // ── 委托 ────────────────────────────────────
        Commands::Delegate(sub) => {
            handle_delegate::handle_delegate(sub, cli_perms, sisyphus_cfg).await?
        },

        // ── MCP ─────────────────────────────────────────
        Commands::Mcp(sub) => handle_mcp::handle_mcp(sub, llm_client.clone()).await?,

        // ── 引擎 ──────────────────────────────────────
        Commands::Sop(sub) => handle_sop::handle_sop(sub, bridge_addr).await?,

        // ── Git ─────────────────────────────────────────
        Commands::Git(sub) => handle_git::handle_git(sub)?,

        // ── 构建 ────────────────────────────────────────
        Commands::Build(sub) => handle_build::handle_build(sub)?,

        // ── 运行 ────────────────────────────────────────────
        Commands::Run(sub) => handle_run::handle_run(sub)?,

        // ── 初始化 ───────────────────────────────────────────
        Commands::Init(sub) => handle_init::handle_init(sub)?,

        // ── 预提交 ──────────────────────────────────────
        Commands::Precommit(sub) => handle_precommit::handle_precommit(sub)?,

        // ── pr ─────────────────────────────────────────────
        Commands::Pr(sub) => handle_pr::handle_pr(sub, &llm_client).await?,

        // ── 智慧笔记 ─────────────────────────────────────────
        Commands::Wisdom(sub) => handle_wisdom::handle_wisdom(sub).await?,

        // ── 行哈希编辑 ───────────────────────────────────────
        Commands::Hashline(sub) => handle_hashline::handle_hashline(sub)?,

        // ── 诊断 ──────────────────────────────────────
        Commands::Diagnose(sub) => handle_diagnose::handle_diagnose(sub)?,

        // ── 修复 ────────────────────────────────────────────
        Commands::Fix(sub) => handle_fix::handle_fix(sub)?,

        // ── 权限 ────────────────────────────────────────────
        Commands::Permission(sub) => handle_permission::handle_permission(sub, cli_perms)?,

        // ── 自定义命令 ───────────────────────────────────────
        Commands::Command(sub) => handle_custom_command::handle_command(sub, cli_perms).await?,

        // ── 验证-修复循环 ────────────────────────────────────
        Commands::Verify {
            lang,
            package,
            all,
            no_lint,
            fix,
            lint_fixes,
            attempts,
            max_warnings,
            json,
            record,
            cwd,
        } => handle_verify::handle_verify(
            lang.clone(),
            package.clone(),
            *all,
            *no_lint,
            *fix,
            *lint_fixes,
            *attempts,
            *max_warnings,
            *json,
            record.clone(),
            cwd.clone(),
        )?,

        // ── 质量指标聚合（T4.1）────────────────────────────
        Commands::Metrics(sub) => handle_metrics::handle_metrics(sub)?,

        // ── GitHub ─────────────────────────────────────────
        Commands::Github(sub) => handle_github::handle_github(sub)?,

        // ── 提供商 ───────────────────────────────────────
        Commands::Provider(sub) => {
            handle_provider::handle_provider(sub, sisyphus_cfg, cli.config.as_deref()).await?
        },

        // ── 工具 ───────────────────────────────────────────
        Commands::Tool(sub) => handle_tool::handle_tool(sub, cli, sisyphus_cfg)?,

        // ── 插件 / 远程 / 健康 / 状态 ──────────────
        Commands::Plugin(sub) => handle_plugin::handle_plugin(sub, bridge_addr).await?,
        Commands::LearningInsights { strategy } => {
            handle_remote::handle_learning_insights(bridge_addr, strategy).await?
        },
        Commands::Doctor {
            http,
            skip_llm,
            llm_timeout_secs,
        } => {
            let data_dir = todo_db.parent().unwrap_or_else(|| Path::new("."));
            let cfg_path = cli.config.as_ref().map(|p| p.to_string_lossy().to_string());
            handle_doctor::handle_doctor(
                bridge_addr,
                http.as_deref(),
                data_dir,
                cfg_path.as_deref(),
                sisyphus_cfg,
                *skip_llm,
                *llm_timeout_secs,
            )
            .await?
        },
        Commands::Quickstart => handle_quickstart::handle_quickstart(bridge_addr, http_addr)?,
        Commands::Health => handle_remote::handle_health(bridge_addr).await?,
        Commands::Status => handle_remote::handle_status(bridge_addr).await?,
        Commands::Remote(sub) => handle_remote::handle_remote(sub, bridge_addr).await?,

        // ── 守护进程 ─────────────────────────────────────────
        Commands::Daemon => handle_daemon::handle_daemon()?,
        // ── 工作区 ───────────────────────────────────────
        Commands::Workspace(sub) => handle_workspace::handle_workspace(sub, bridge_addr).await?,

        // ── 开发 ────────────────────────────────────────────
        Commands::Dev {
            goal,
            context,
            parallel,
            resume,
            timeout_secs,
            verify_cmd,
            verify_fix_attempts,
            record,
            scenario,
            yes,
        } => {
            handle_dev::handle_dev(
                goal,
                context,
                *parallel,
                *resume,
                *timeout_secs,
                verify_cmd,
                *verify_fix_attempts,
                record,
                scenario,
                *yes,
                cli_perms,
                sisyphus_cfg,
            )
            .await?
        },
    }

    Ok(())
}
