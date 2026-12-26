use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::PathBuf;
use std::pin::pin;
use tokio::select;

#[derive(Deserialize)]
struct TaskDef {
    id: String,
    name: String,
    command: String,
    #[serde(default)]
    dir: Option<String>,
}

/// Run tasks.
/// 执行任务文件里的命令。
///
/// 每条命令都先过**统一权限体系**（与 `exec` 同一口径）：危险命令默认需要人工
/// 确认，非交互环境直接拒绝。此前这里完全绕过权限闸。
pub async fn run_tasks(
    file: PathBuf,
    max_concurrent: usize,
    perms: &crate::permission::CliPermission,
    auto_approve: bool,
) -> Result<()> {
    let content = std::fs::read_to_string(&file)
        .with_context(|| format!("read task file: {}", file.display()))?;
    let tasks: Vec<TaskDef> = serde_json::from_str(&content)
        .context("parse task JSON — expected array of {id, name, command}")?;

    if tasks.is_empty() {
        println!("No tasks defined.");
        return Ok(());
    }

    // 每条命令单独判定并写审计（deny → 直接拒绝，不执行任何命令）。
    for t in &tasks {
        crate::permission::require_command_with(perms, "exec", &t.command, auto_approve)
            .with_context(|| format!("任务 {} 的命令被权限策略拒绝", t.id))?;
    }

    let units: Vec<crate::tools::WorkUnit> = tasks
        .into_iter()
        .map(|t| {
            crate::tools::work_unit(&t.id, &t.name, move || {
                let cmd = t.command.clone();
                let dir = t.dir.clone();
                async move {
                    let dir_ref = dir.as_deref().map(std::path::Path::new);
                    let output = crate::tools::bash::execute(&cmd, dir_ref, 60000).await?;
                    Ok(serde_json::json!({
                        "stdout": output.stdout,
                        "stderr": output.stderr,
                        "exit_code": output.exit_code,
                        "duration_ms": output.duration.as_millis(),
                    }))
                }
            })
        })
        .collect();

    let orchestrator = crate::tools::WorkOrchestrator::new(max_concurrent);
    let (mut rx, handle) = orchestrator.run_all_with_events(units)?;

    use crate::tools::DelegateEvent;
    let mut completed = 0usize;
    let total;
    let mut handle = pin!(handle);

    // 与句柄并发排空事件，防止通道死锁
    loop {
        select! {
            result = &mut handle => {
                total = result.context("task execution failed")?.len();
                break;
            }
            event = rx.recv() => {
                match event {
                    Some(DelegateEvent::Started { id, name }) => {
                        println!("[{id}] {name} ... running");
                    }
                    Some(DelegateEvent::Completed(report)) => {
                        completed += 1;
                        let status = if report.status == crate::tools::WorkStatus::Completed {
                            format!("OK ({}ms)", report.duration_ms)
                        } else {
                            format!("FAIL ({})", report.error.as_deref().unwrap_or("unknown"))
                        };
                        println!("[{}] {} ... {}", report.id, report.name, status);
                    }
                    Some(DelegateEvent::Progress { id, message }) => {
                        println!("[{id}] {message}");
                    }
                    None => {
                        total = completed;
                        break;
                    }
                }
            }
        }
    }

    // 排空剩余事件（select! 选中前通道可能已关闭）
    while let Ok(event) = rx.try_recv() {
        if let DelegateEvent::Completed(report) = event {
            completed += 1;
            let status = if report.status == crate::tools::WorkStatus::Completed {
                format!("OK ({}ms)", report.duration_ms)
            } else {
                format!("FAIL ({})", report.error.as_deref().unwrap_or("unknown"))
            };
            println!("[{}] {} ... {}", report.id, report.name, status);
        }
    }

    println!("\nDone: {}/{} tasks completed", completed, total);
    Ok(())
}

/// 使用配置文件运行代理团队
/// 团队检查点命令选项（`team run --checkpoint/--resume`）。
///
/// `path` 未给定时回退到 `Config.team.checkpoint_out`（M3.2；该字段由
/// `apply_env_overrides()` 读取 `SISYPHUS_TEAM_CHECKPOINT_OUT`），再兜底直读
/// 同名环境变量以兼容未加载配置的既有脚本口径。
/// `resume` 为真时必须能定位到检查点文件，否则报错退出而不是静默从零重跑。
#[derive(Debug, Clone, Default)]
pub struct TeamCheckpointOptions {
    pub path: Option<PathBuf>,
    pub resume: bool,
}

impl TeamCheckpointOptions {
    /// 解析生效的检查点路径：显式参数优先，其次配置字段，最后环境变量兜底。
    fn resolved_path_with(&self, configured: &str) -> Option<PathBuf> {
        if let Some(p) = &self.path {
            return Some(p.clone());
        }
        let configured = configured.trim();
        if !configured.is_empty() {
            return Some(PathBuf::from(configured));
        }
        std::env::var("SISYPHUS_TEAM_CHECKPOINT_OUT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    }
}

/// 组装单机团队路径的工具轨权限检查器（与桥接路径同口径）：
/// 配置 `tool_allow_dangerous` 中的工具名作为显式 `Allow` 规则，排在
/// 默认危险工具 `Deny` 之前；`auto_approve`（CLI `--yes`）仅放行 `Ask`
/// 判定，不绕过 `Deny`（含默认危险工具 deny）。
pub fn build_team_permission_checker(
    config: &sisyphus_types::Config,
    auto_approve: bool,
) -> crate::tools::permissions::PermissionChecker {
    crate::tools::permissions::PermissionChecker::with_default_dangerous_deny(
        config
            .tool_allow_dangerous
            .iter()
            .map(|p| (p.clone(), sisyphus_tools_core::Permission::Allow))
            .collect(),
    )
    .with_auto_approve(auto_approve)
}

pub async fn run_team_with_config(
    goal: String,
    context: Option<String>,
    agents: Option<String>,
    max_concurrent: usize,
    team_config: sisyphus_tools_agent::team_config::TeamConfig,
    checkpoint_options: TeamCheckpointOptions,
    app_config: sisyphus_types::Config,
    auto_approve: bool,
) -> Result<()> {
    let _ = max_concurrent;
    use crate::tools::agent_registry::AgentRegistry;
    use crate::tools::executor::BuiltinToolExecutor;
    use crate::tools::llm::DynamicLlmClient;
    use crate::tools::metis::{DummyLlmClient, LlmClient};
    use crate::tools::team::{TeamGoal, TeamOrchestrator};
    use std::collections::HashSet;
    use std::sync::{Arc, RwLock};
    use uuid::Uuid;

    println!("🎯 团队目标: {goal}");
    if let Some(ref ctx) = context {
        println!("📝 上下文: {ctx}");
    }
    println!("⚙️  执行策略: {}", team_config.strategy);

    // 用选中的代理构建注册表
    // 调用方传入的全局配置（--config/env 已解析）：既供 LLM 客户端读取端点，
    // 也供下方 permission_checker 读 tool_allow_dangerous，不再用默认配置覆盖。
    let permission_checker = Arc::new(build_team_permission_checker(&app_config, auto_approve));
    // M3.2：团队运行开关统一取自 `Config.team`（env 经 apply_env_overrides 收敛）。
    let team_run = app_config.team.clone();
    let config = Arc::new(RwLock::new(app_config));
    let llm_client = Arc::new(DynamicLlmClient::new(config));
    let registry = Arc::new(AgentRegistry::new(llm_client.clone()));

    // 从配置文件注册代理
    if team_config.agents.is_empty() {
        // 如果配置文件没有指定代理，使用内置代理
        registry.register_builtin();
    } else {
        // 注册配置文件中启用的代理
        for agent_config in &team_config.agents {
            if agent_config.enabled {
                registry.register(&agent_config.id, agent_config.to_agent_info());
            }
        }
    }

    // 若指定则过滤代理 (CLI agents 参数优先)
    if let Some(agent_list) = agents {
        let selected: HashSet<String> =
            agent_list.split(',').map(|s| s.trim().to_string()).collect();

        // 仅保留选中的代理
        let all_agents = registry.list();
        for (id, _) in all_agents {
            if !selected.contains(&id) {
                registry.unregister(&id);
            }
        }
    }

    // 构建执行器（M1.2：将实际工具文件写入通过回调注入 TeamContext，作为外部/工具变更事件源）
    let team_context = Arc::new(crate::tools::team::TeamContext::new());
    // 可配置工作区影响策略：observe / record_affected / fail_affected_pending
    // 默认 record_affected：便于 CLI 路径审计与后续定向处理；不改变旧默认 Observe 的库级语义。
    let impact_policy = match team_run.impact_policy.trim().to_ascii_lowercase().as_str() {
        "observe" => crate::tools::team::WorkspaceImpactPolicy::Observe,
        "fail_affected_pending" | "fail-affected-pending" | "fail" => {
            crate::tools::team::WorkspaceImpactPolicy::FailAffectedPending
        },
        _ => crate::tools::team::WorkspaceImpactPolicy::RecordAffected,
    };
    team_context.set_workspace_impact_policy(impact_policy);

    let mutation_ctx = team_context.clone();
    let file_mutation_sink = Some(Arc::new(move |path: String| {
        mutation_ctx.record_workspace_change(
            crate::tools::team::WorkspaceChange::new(
                path,
                crate::tools::team::WorkspaceChangeKind::Modified,
            )
            .with_source("tool:file_mutation_sink"),
        );
    }) as Arc<dyn Fn(String) + Send + Sync>);

    let dummy_llm: Arc<dyn LlmClient> = Arc::new(DummyLlmClient);
    let feedback = Arc::new(crate::tools::FeedbackStore::default_dir());
    // 单机路径与桥接路径对齐：加载本地技能并把带 hook_phase 的 trigger
    // 注册为钩子（此前恒为空注册表，技能钩子在单机路径从不生效）。
    let skill_loader = crate::tools::SkillLoader::new()
        .with_user_dir()
        .with_project_dir(std::path::Path::new("."));
    let hook_registry = build_skill_hook_registry(&skill_loader);
    println!("🪝  已注册 {} 个技能钩子", hook_registry.len());
    let executor = Arc::new(BuiltinToolExecutor {
        registry: hook_registry,
        llm_client: dummy_llm,
        feedback_store: feedback,
        file_mutation_sink,
        // 工具轨权限检查（与桥接路径同口径）：配置显式放行危险工具优先，
        // --yes 仅放行 Ask 判定，Deny 仍拒绝。
        permission_checker: Some(permission_checker),
    });

    // 用规划 LLM 创建编排器（共享上下文，便于工具回调与调度层统一观测）
    let orchestrator =
        TeamOrchestrator::with_context(registry, executor, Some(llm_client), team_context.clone());

    // 运行团队目标（显式分解+执行，便于 S5 检查点与 M2.1 定向重试）
    let team_goal = TeamGoal {
        id: Uuid::new_v4().to_string(),
        objective: goal,
        context,
    };

    println!("🚀 启动团队执行...");
    // 恢复模式：计划与已完成结果直接取自检查点文件，不再重新分解目标
    // （重新分解会生成新计划，原检查点的已完成结果对不上号）。
    // 检查点文件缺失/损坏时报错退出——resume 的语义是「接着上次干」，
    // 静默从零重跑会让调用方误以为进度被续上了。
    let resume_checkpoint = if checkpoint_options.resume {
        let path = checkpoint_options.resolved_path_with(&team_run.checkpoint_out).ok_or_else(|| {
            anyhow::anyhow!(
                "--resume 需要检查点路径：请同时指定 --checkpoint <path> 或设置 SISYPHUS_TEAM_CHECKPOINT_OUT"
            )
        })?;
        let path_for_load = path.clone();
        // usage-scope: no-llm:checkpoint load is blocking file IO, no LLM usage
        let ckpt = tokio::task::spawn_blocking(move || {
            crate::tools::team::TeamCheckpoint::load_from_file(&path_for_load)
        })
        .await
        .map_err(|e| anyhow::anyhow!("加载团队检查点任务失败: {e}"))?
        .map_err(|e| anyhow::anyhow!("加载团队检查点失败 ({}): {}", path.display(), e))?;
        println!(
            "🔁 从检查点恢复: {}（已完成 {} 个任务，剩余 {} 个）",
            path.display(),
            ckpt.completed_results.len(),
            ckpt.remaining_task_ids().len()
        );
        Some((path, ckpt))
    } else {
        None
    };
    let plan = if let Some((_, ckpt)) = &resume_checkpoint {
        ckpt.plan.clone()
    } else {
        orchestrator
            .decompose_goal(&team_goal)
            .await
            .map_err(|e| anyhow::anyhow!("Team goal decomposition failed: {}", e))?
    };
    let checkpoint_out = checkpoint_options.resolved_path_with(&team_run.checkpoint_out);
    let checkpoint_path = checkpoint_out.as_deref();
    let resumed_context =
        resume_checkpoint.as_ref().map(|(_, ckpt)| Arc::new(ckpt.restore_context()));
    let interrupt_after_batches =
        (team_run.interrupt_after_batches > 0).then_some(team_run.interrupt_after_batches);
    if let Some(n) = interrupt_after_batches {
        println!("⏸️  确定性中断注入已启用: {} 批次后中断（S5）", n);
    }
    let impact_retry_rounds = team_run.impact_retry_rounds;
    if impact_retry_rounds > 0 {
        println!(
            "🔁 工作区影响自动定向重跑已启用: 最多 {} 轮（M1.2）",
            impact_retry_rounds
        );
    }
    let mut report = if let Some((_, ckpt)) = resume_checkpoint {
        // 恢复执行：已完成结果与上下文快照来自检查点，仍走同一周期保存路径
        // （恢复期间再次中断时，检查点继续前进而不是停留在恢复入口那一刻）。
        let resume_state = ckpt.to_resume_state();
        let resume_context = resumed_context.clone().unwrap_or_else(|| team_context.clone());
        orchestrator
            .execute_plan_with_resume_and_checkpoint(
                plan.clone(),
                None,
                resume_context,
                Some(resume_state),
                checkpoint_path,
                interrupt_after_batches,
            )
            .await
            .map_err(|e| anyhow::anyhow!("Team execution failed: {}", e))?
    } else if checkpoint_path.is_some() || interrupt_after_batches.is_some() {
        if let Some(path) = checkpoint_path {
            println!("💾 周期性检查点保存已启用: {}", path.display());
        }
        orchestrator
            .execute_plan_with_resume_and_checkpoint(
                plan.clone(),
                None,
                team_context.clone(),
                None,
                checkpoint_path,
                interrupt_after_batches,
            )
            .await
            .map_err(|e| anyhow::anyhow!("Team execution failed: {}", e))?
    } else if impact_retry_rounds > 0 {
        orchestrator
            .execute_plan_with_impact_retry(
                plan.clone(),
                None,
                team_context.clone(),
                impact_retry_rounds,
            )
            .await
            .map_err(|e| anyhow::anyhow!("Team execution failed: {}", e))?
    } else {
        orchestrator
            .execute_plan_with_context(plan.clone(), team_context.clone())
            .await
            .map_err(|e| anyhow::anyhow!("Team execution failed: {}", e))?
    };

    fn collect_verify_paths(
        team_context: &crate::tools::team::TeamContext,
        report: &crate::tools::team::TeamReport,
    ) -> Vec<std::path::PathBuf> {
        let mut verify_paths: Vec<std::path::PathBuf> = Vec::new();
        for change in team_context.workspace_changes() {
            let pb = std::path::PathBuf::from(&change.path);
            if (pb.is_absolute() || change.path.contains('/') || change.path.contains('\\'))
                && !verify_paths.iter().any(|x| x == &pb)
            {
                verify_paths.push(pb);
            }
        }
        for rec in &report.workspace_impact_records {
            for p in &rec.changed_paths {
                let pb = std::path::PathBuf::from(p);
                if (pb.is_absolute() || p.contains('/') || p.contains('\\'))
                    && !verify_paths.iter().any(|x| x == &pb)
                {
                    verify_paths.push(pb);
                }
            }
        }
        verify_paths
    }

    fn print_team_report(report: &crate::tools::team::TeamReport) {
        println!("\n=== 团队执行报告 ===");
        println!("目标 ID: {}", report.goal_id);
        println!(
            "整体状态: {}",
            if report.success {
                "✅ 成功"
            } else {
                "❌ 失败"
            }
        );
        println!("任务数: {}", report.task_results.len());
        println!(
            "成功: {}",
            report.task_results.iter().filter(|r| r.success).count()
        );
        println!(
            "失败: {}",
            report.task_results.iter().filter(|r| !r.success).count()
        );
        println!("总耗时: {}ms", report.total_duration_ms);
        if report.conflict_stats.detected > 0 || report.conflict_stats.conflict_batches > 0 {
            println!(
                "并行冲突: 检测 {} 次 (write-write {}, read-write {}), 冲突批次 {}, 串行化波次 {}",
                report.conflict_stats.detected,
                report.conflict_stats.write_write,
                report.conflict_stats.read_write,
                report.conflict_stats.conflict_batches,
                report.conflict_stats.serialized_waves
            );
        }
        if !report.workspace_impact_records.is_empty() {
            println!(
                "工作区影响记录: {} 条",
                report.workspace_impact_records.len()
            );
            for rec in &report.workspace_impact_records {
                println!(
                    "  - 批次 {}: 变更 {} 项 -> 受影响任务 {:?}",
                    rec.batch_index,
                    rec.changed_paths.len(),
                    rec.affected_task_ids
                );
            }
        }
    }

    print_team_report(&report);

    // S5：执行结束后再保存一次最终检查点快照（若启用周期性保存则覆盖为最终状态）
    if let Some(path) = checkpoint_out.as_deref() {
        // 恢复运行的执行上下文已切换为检查点还原的上下文，最终快照须从同一来源构建，
        // 否则会把恢复后的进度写回成一份空的初始上下文快照。
        let final_context: &crate::tools::team::TeamContext = match &resumed_context {
            Some(ctx) => ctx.as_ref(),
            None => team_context.as_ref(),
        };
        let ckpt =
            crate::tools::team::TeamCheckpoint::from_report(plan.clone(), final_context, &report);
        let path_for_save = path.to_path_buf();
        // usage-scope: no-llm:checkpoint save is blocking file IO, no LLM usage
        let save_res = tokio::task::spawn_blocking(move || ckpt.save_to_file(&path_for_save))
            .await
            .map_err(|e| anyhow::anyhow!("保存团队检查点任务失败: {e}"))
            .and_then(|r| r.map_err(|e| anyhow::anyhow!("{e}")));
        if let Err(e) = save_res {
            println!("⚠️  保存团队检查点失败 ({}): {}", path.display(), e);
        } else {
            println!("💾 团队检查点已保存(最终): {}", path.display());
        }
    }

    // M2.1：编排后验证 + 可选 verify-fix 钩子 + 可选定向重试（支持多轮）
    let fix_cmd = {
        let trimmed = team_run.verify_fix_cmd.trim().to_string();
        (!trimmed.is_empty()).then_some(trimmed)
    };
    let verify_retry = team_run.verify_retry;
    let fix_rounds = team_run.verify_fix_rounds.max(1);
    let llm_remediation_rounds = team_run.llm_remediation_rounds;
    if llm_remediation_rounds > 0 {
        println!(
            "🤖 LLM 驱动诊断/定向重规划已启用: 最多 {} 轮（M2.1）",
            llm_remediation_rounds
        );
    }

    fn format_verify_failure(outcome: &crate::post_edit::VerifyOutcome) -> String {
        format!(
            "{} (exit {:?})\n{}",
            outcome.summary_line(),
            outcome.exit_code,
            outcome.detail.trim()
        )
    }

    let mut verify_failed = false;
    let mut verify_failure_detail: Option<String> = None;
    let verify_paths = collect_verify_paths(&team_context, &report);
    if !verify_paths.is_empty() {
        if let Some(outcome) = crate::post_edit::verify_after_edit(&verify_paths)? {
            println!("\n--- 编排后验证 ---");
            println!("{}", outcome.summary_line());
            verify_failed = outcome.status.is_failure();
            if verify_failed {
                verify_failure_detail = Some(format_verify_failure(&outcome));
                println!("验证未通过：将结合受影响任务与变更路径进行定向排查/修复。");
            }
        }
    }

    for round in 1..=fix_rounds {
        if !verify_failed {
            break;
        }
        let mut did_action = false;

        if let Some(cmd) = &fix_cmd {
            println!("\n--- verify-fix 修复尝试 (第 {} 轮) ---", round);
            println!("执行修复命令: {}", cmd);
            let cmd_owned = cmd.clone();
            // usage-scope: no-llm:verify-fix shell command is blocking process exec, no LLM usage
            let fix_status = tokio::task::spawn_blocking(move || {
                std::process::Command::new("sh").arg("-lc").arg(&cmd_owned).status()
            })
            .await;
            match fix_status {
                Ok(Ok(st)) => println!("修复命令退出码: {:?}", st.code()),
                Ok(Err(e)) => println!("修复命令执行失败: {e}"),
                Err(e) => println!("修复命令任务失败: {e}"),
            }
            did_action = true;
            let verify_paths_fix = collect_verify_paths(&team_context, &report);
            if !verify_paths_fix.is_empty() {
                if let Some(outcome2) = crate::post_edit::verify_after_edit(&verify_paths_fix)? {
                    println!("\n--- 编排后验证（修复后，第 {} 轮）---", round);
                    println!("{}", outcome2.summary_line());
                    verify_failed = outcome2.status.is_failure();
                    if verify_failed {
                        verify_failure_detail = Some(format_verify_failure(&outcome2));
                    }
                }
            } else {
                verify_failed = false;
            }
        }

        if verify_failed && verify_retry {
            // M2.1 深化：按恢复策略（M1.4）选可重试任务——工作区影响/瞬时/超时类重跑，
            // 确定性失败（权限/非法参数）不盲目重试。
            let retry_ids = crate::tools::team::select_retry_task_ids(&report.task_results);
            if !retry_ids.is_empty() {
                println!(
                    "\n--- 定向重试（按根因分类，第 {} 轮）---\n目标任务: {:?}",
                    round, retry_ids
                );
                let resume = crate::tools::team::TeamResumeState {
                    completed_results: report.task_results.clone(),
                    conflict_stats: report.conflict_stats.clone(),
                    processed_change_count: report.processed_change_count,
                }
                .without_retryable_failures();
                report = orchestrator
                    .execute_plan_with_resume(
                        plan.clone(),
                        None,
                        team_context.clone(),
                        Some(resume),
                    )
                    .await
                    .map_err(|e| anyhow::anyhow!("Targeted retry execution failed: {}", e))?;
                print_team_report(&report);
                did_action = true;

                let verify_paths_retry = collect_verify_paths(&team_context, &report);
                if !verify_paths_retry.is_empty() {
                    if let Some(outcome) = crate::post_edit::verify_after_edit(&verify_paths_retry)?
                    {
                        println!("\n--- 编排后验证（重试后，第 {} 轮）---", round);
                        println!("{}", outcome.summary_line());
                        verify_failed = outcome.status.is_failure();
                        if verify_failed {
                            verify_failure_detail = Some(format_verify_failure(&outcome));
                        }
                    }
                } else {
                    verify_failed = false;
                }
            }
        }

        if !did_action {
            break;
        }
    }

    // M2.1：LLM 驱动诊断/定向重规划闭环（可选，SISYPHUS_TEAM_LLM_REMEDIATION_ROUNDS>0）。
    // 验证仍失败时把验证输出交给 planner LLM 诊断，执行其生成的补救任务，
    // 并对原计划中的可重试失败任务做定向重试；无 LLM/空补救时安全停止。
    if verify_failed && llm_remediation_rounds > 0 {
        println!(
            "\n--- LLM 驱动诊断与定向重规划（最多 {} 轮）---",
            llm_remediation_rounds
        );
        report = orchestrator
            .remediate_plan_failures(
                &plan,
                report.clone(),
                None,
                team_context.clone(),
                llm_remediation_rounds,
                verify_failure_detail.as_deref(),
            )
            .await
            .map_err(|e| anyhow::anyhow!("LLM remediation execution failed: {}", e))?;
        print_team_report(&report);

        let verify_paths_after = collect_verify_paths(&team_context, &report);
        if !verify_paths_after.is_empty() {
            if let Some(outcome) = crate::post_edit::verify_after_edit(&verify_paths_after)? {
                println!("\n--- 编排后验证（LLM 补救后）---");
                println!("{}", outcome.summary_line());
                verify_failed = outcome.status.is_failure();
            }
        } else {
            verify_failed = false;
        }
        if verify_failed {
            println!("⚠️  LLM 补救后验证仍未通过。");
        } else {
            println!("✅ LLM 补救后验证通过。");
        }
    }

    if let Some(synthesis) = &report.synthesis {
        println!("\n--- 综合总结 ---");
        println!("{synthesis}");
    }

    println!("\n--- 任务详情 ---");
    for task in &report.task_results {
        let status = if task.success { "✅" } else { "❌" };
        println!(
            "{status} [{}] {} ({}ms)",
            task.agent_id, task.task_id, task.duration_ms
        );
        if let Some(err) = &task.error {
            println!("    错误: {err}");
        }
        if let Some(output) = &task.output {
            let preview = output.to_string();
            let preview = if preview.len() > 200 {
                format!("{}...", &preview[..200])
            } else {
                preview
            };
            println!("    输出: {preview}");
        }
    }

    Ok(())
}

/// Run inline.
/// 内联执行命令列表。
///
/// 每条命令都先过**统一权限体系**（与 `exec` 同一口径）。
pub async fn run_inline(
    commands: &[String],
    max_concurrent: usize,
    perms: &crate::permission::CliPermission,
    auto_approve: bool,
) -> Result<()> {
    // 每条命令单独判定并写审计（deny → 直接拒绝，不执行任何命令）。
    for cmd in commands {
        crate::permission::require_command_with(perms, "exec", cmd, auto_approve)
            .with_context(|| format!("命令被权限策略拒绝: {cmd}"))?;
    }

    let units: Vec<crate::tools::WorkUnit> = commands
        .iter()
        .enumerate()
        .map(|(i, cmd)| {
            let id = format!("task-{i}");
            let cmd = cmd.clone();
            let cmd_display = cmd[..cmd.len().min(40)].to_string();
            crate::tools::work_unit(&id, &cmd_display, move || {
                let cmd = cmd.clone();
                async move {
                    let output = crate::tools::bash::execute(&cmd, None, 60000).await?;
                    Ok(serde_json::json!({
                        "stdout": output.stdout,
                        "stderr": output.stderr,
                        "exit_code": output.exit_code,
                        "duration_ms": output.duration.as_millis(),
                    }))
                }
            })
        })
        .collect();

    let orchestrator = crate::tools::WorkOrchestrator::new(max_concurrent);
    let reports = orchestrator.run_all(units).await?;

    for r in &reports {
        let tag = if r.status == crate::tools::WorkStatus::Completed {
            "OK"
        } else {
            "FAIL"
        };
        println!("[{}] {} {} ({}ms)", r.id, tag, r.name, r.duration_ms);
    }
    println!(
        "\nDone: {}/{}",
        reports.iter().filter(|r| r.status == crate::tools::WorkStatus::Completed).count(),
        reports.len()
    );
    Ok(())
}

/// 把已加载技能的钩子（带 hook_phase 的 trigger）注册进执行器注册表。
/// 单机路径与桥接路径共用此逻辑，避免空注册表成为生产默认值来源。
/// doctor 只读诊断亦复用此函数统计已注册钩子数（bin 侧为独立 crate，故为 pub）。
pub fn build_skill_hook_registry(loader: &crate::tools::SkillLoader) -> crate::tools::HookRegistry {
    let mut registry = crate::tools::HookRegistry::new();
    for skill in loader.load_all() {
        let hooks =
            crate::tools::hooks_from_skill(&skill.name, &skill.triggers, &skill.instructions);
        registry.register_all(hooks);
    }
    registry
}

/// 运行代理团队完成复杂目标
pub async fn run_team(
    goal: String,
    context: Option<String>,
    agents: Option<String>,
    max_concurrent: usize,
    app_config: sisyphus_types::Config,
    auto_approve: bool,
) -> Result<()> {
    let team_config = sisyphus_tools_agent::team_config::TeamConfig::default();
    run_team_with_config(
        goal,
        context,
        agents,
        max_concurrent,
        team_config,
        TeamCheckpointOptions::default(),
        app_config,
        auto_approve,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{build_skill_hook_registry, build_team_permission_checker};
    use crate::tools::{HookPhase, SkillLoader};
    use sisyphus_types::Config;

    #[test]
    fn team_checker_without_yes_or_config_still_denies_dangerous() {
        let checker = build_team_permission_checker(&Config::default(), false);
        assert!(
            checker.require("bash_exec").is_err(),
            "无放行时危险工具必须仍被拒绝"
        );
        assert!(checker.require("file_read").is_ok());
    }

    #[test]
    fn team_checker_config_allow_dangerous_overrides_default_deny() {
        let mut cfg = Config::default();
        cfg.tool_allow_dangerous = vec!["bash_exec".to_string()];
        let checker = build_team_permission_checker(&cfg, false);
        assert!(
            checker.require("bash_exec").is_ok(),
            "配置显式放行应优先于默认 deny"
        );
        assert!(
            checker.require("exec").is_err(),
            "未列入配置的危险工具仍应被拒绝"
        );
    }

    #[test]
    fn team_checker_auto_approve_does_not_bypass_deny() {
        // --yes 语义仅放行 Ask；默认危险工具为 Deny，开启后仍拒（与 PermissionChecker 约定一致）。
        let checker = build_team_permission_checker(&Config::default(), true);
        assert!(checker.require("bash_exec").is_err(), "--yes 不得绕过 Deny");
        assert!(checker.require("file_read").is_ok());
    }

    #[test]
    fn skill_hooks_registered_and_triggerable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let skill_path = dir.path().join("hook-skill.md");
        let skill_content = "---\nname: hook-skill\ndescription: hook skill\ntriggers:\n  - tools: [\"file_read\"]\n    description: block-read\n    hook_phase: \"before\"\n    hook_effect: \"deny\"\n    hook_message: \"blocked-by-skill-hook\"\n---\nbody\n";
        std::fs::write(&skill_path, skill_content).expect("write skill");
        let loader = SkillLoader::new().with_dir(dir.path().to_path_buf());
        let registry = build_skill_hook_registry(&loader);
        assert!(registry.len() > 0, "含 hook_phase 的技能应注册非空钩子表");
        let before = registry.run_before("file_read");
        assert!(!before.allowed, "deny 钩子应可被触发");
        assert_eq!(before.deny_reason.as_deref(), Some("blocked-by-skill-hook"));
        assert!(!registry.match_hooks("file_read", HookPhase::Before).is_empty());
    }

    #[test]
    fn skill_without_hook_phase_registers_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let skill_path = dir.path().join("plain-skill.md");
        std::fs::write(
            &skill_path,
            "---\nname: plain-skill\ndescription: plain\n---\nbody\n",
        )
        .expect("write skill");
        let loader = SkillLoader::new().with_dir(dir.path().to_path_buf());
        let registry = build_skill_hook_registry(&loader);
        assert_eq!(registry.len(), 0);
    }
}
