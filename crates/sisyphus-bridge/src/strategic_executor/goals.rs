use sisyphus_core::SisyphusKernel;
use sisyphus_roadmap::{ProgressReport, RoadmapManager};
use sisyphus_types::TypesError;
use tracing::info;

use super::StrategicExecutor;

/// 共享参数解析:四个入口的 `project_id` 提取逐字一致
/// (`Invalid JSON args: {e}` / `Missing 'project_id' in arguments`)。
fn parse_project_id(tool_id: &str, args: &[u8]) -> Result<String, TypesError> {
    let args_str = String::from_utf8_lossy(args);
    let v: serde_json::Value =
        serde_json::from_str(&args_str).map_err(|e| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Invalid JSON args: {e}"),
        })?;
    let project_id = v["project_id"]
        .as_str()
        .ok_or_else(|| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: "Missing 'project_id' in arguments".to_string(),
        })?
        .to_string();
    Ok(project_id)
}

struct PreparedGoal {
    manager: RoadmapManager,
    project_id: String,
    goal: sisyphus_types::GoalRef,
    enriched_goal: String,
    synth_id: String,
    ms_id: String,
    ph_id: String,
}

enum PrepareOutcome {
    NoPending,
    Ready(Box<PreparedGoal>),
}

/// `next_goal` 与 `progress` 的共享准备段:解析参数、构造管理器、
/// 取下一个目标、富化描述、提取里程碑/阶段标识。
/// 无待处理目标时回 `NoPending`,由调用方回固定字节。
async fn prepare_next_goal(
    executor: &StrategicExecutor,
    tool_id: &str,
    args: &[u8],
) -> Result<PrepareOutcome, TypesError> {
    let project_id = parse_project_id(tool_id, args)?;

    info!("Strategic loop triggered for project: {}", project_id);

    let manager = RoadmapManager::new(
        executor.state_store.clone(),
        executor.sql_store.clone(),
        executor.proposal_manager.clone(),
    );

    let goal_ref =
        manager.get_next_goal(&project_id).await.map_err(|e| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Failed to get next goal: {e}"),
        })?;

    let goal = match goal_ref {
        Some(g) => g,
        None => return Ok(PrepareOutcome::NoPending),
    };

    info!(
        "Strategic Loop: Executing next goal [{}] - {}",
        goal.goal_id, goal.description
    );

    let roadmap_context = manager
        .get_goal_context(&project_id, &goal.goal_id)
        .await
        .unwrap_or_else(|_| "Failed to load roadmap context.".to_string());
    let enriched_goal = format!(
        "{}\n\n--- Roadmap Context ---\n{}",
        goal.description, roadmap_context,
    );

    let synth_id = format!("strategic_{}", goal.goal_id);

    // Extract milestone and phase IDs
    let (ms_id, ph_id) = if let Ok(Some(project)) = manager.get_project(&project_id).await {
        project
            .roadmap
            .milestones
            .iter()
            .flat_map(|ms| {
                ms.phases.iter().map(move |ph| (ms.id.as_str(), ph.id.as_str(), &ph.goals))
            })
            .filter(|(_, _, goals)| goals.iter().any(|g| g.goal_id == goal.goal_id))
            .map(|(ms_id, ph_id, _)| (ms_id.to_string(), ph_id.to_string()))
            .next()
            .unwrap_or_default()
    } else {
        (String::new(), String::new())
    };

    Ok(PrepareOutcome::Ready(Box::new(PreparedGoal {
        manager,
        project_id,
        goal,
        enriched_goal,
        synth_id,
        ms_id,
        ph_id,
    })))
}

pub(super) async fn next_goal(
    executor: &StrategicExecutor,
    kernel: &SisyphusKernel,
    tool_id: &str,
    args: &[u8],
) -> Result<Vec<u8>, TypesError> {
    let prepared = match prepare_next_goal(executor, tool_id, args).await? {
        PrepareOutcome::NoPending => return Ok(b"No pending goals in the roadmap.".to_vec()),
        PrepareOutcome::Ready(prepared) => *prepared,
    };
    let PreparedGoal {
        manager,
        project_id,
        goal,
        enriched_goal,
        synth_id,
        ms_id,
        ph_id,
    } = prepared;

    match kernel
        .execute_and_record(
            &enriched_goal,
            &synth_id,
            project_id.as_str(),
            &ms_id,
            &ph_id,
            &goal.goal_id,
            None,
        )
        .await
    {
        Ok((result, report, _health)) => {
            let reflection =
                manager.generate_progress_report(&project_id).await.unwrap_or_else(|_| {
                    ProgressReport {
                        project_id: project_id.clone(),
                        project_name: String::new(),
                        overall_progress: 0.0,
                        milestone_count: 0,
                        total_goals: 0,
                        completed_goals: 0,
                        milestones: vec![],
                    }
                });

            let output = format!(
                "Strategic Goal [{}] Completed.\nResult: {}\nCognition: {}\n\n--- Reflection ---\nProgress: {:.0}% | On track: {}\nRecommendations:\n{}",
                goal.goal_id,
                result,
                report,
                reflection.overall_progress * 100.0,
                "yes",
                "  None.",
            );
            Ok(output.into_bytes())
        },
        Err(e) => Err(TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Strategic Goal [{}] execution failed: {e}", goal.goal_id),
        }),
    }
}

pub(super) async fn progress(
    executor: &StrategicExecutor,
    kernel: &SisyphusKernel,
    tool_id: &str,
    args: &[u8],
) -> Result<Vec<u8>, TypesError> {
    let prepared = match prepare_next_goal(executor, tool_id, args).await? {
        PrepareOutcome::NoPending => return Ok(b"No pending goals in the roadmap.".to_vec()),
        PrepareOutcome::Ready(prepared) => *prepared,
    };
    let PreparedGoal {
        project_id,
        goal,
        enriched_goal,
        synth_id,
        ms_id,
        ph_id,
        ..
    } = prepared;

    match kernel
        .execute_and_record(
            &enriched_goal,
            &synth_id,
            project_id.as_str(),
            &ms_id,
            &ph_id,
            &goal.goal_id,
            None,
        )
        .await
    {
        Ok((result, report, _health)) => {
            let duration = 0.0;
            sisyphus_metrics::record_sop_execution(&synth_id, true, duration);
            let output = serde_json::json!({
                "result": result,
                "cognition": report,
            });
            Ok(serde_json::to_vec(&output).unwrap_or_default())
        },
        Err(e) => {
            let duration = 0.0;
            sisyphus_metrics::record_sop_execution(&synth_id, false, duration);
            Err(TypesError::ToolExecutionError {
                tool_id: tool_id.to_string(),
                details: format!("Goal execution failed: {e}"),
            })
        },
    }
}

pub(super) async fn show_roadmap(
    executor: &StrategicExecutor,
    tool_id: &str,
    args: &[u8],
) -> Result<Vec<u8>, TypesError> {
    let project_id = parse_project_id(tool_id, args)?;

    let manager = RoadmapManager::new(
        executor.state_store.clone(),
        executor.sql_store.clone(),
        executor.proposal_manager.clone(),
    );
    match manager.generate_progress_report(&project_id).await {
        Ok(report) => {
            let output = serde_json::to_string_pretty(&report).map_err(|e| {
                TypesError::ToolExecutionError {
                    tool_id: tool_id.to_string(),
                    details: format!("Failed to serialize report: {e}"),
                }
            })?;
            Ok(output.into_bytes())
        },
        Err(e) => Err(TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Failed to generate report: {e}"),
        }),
    }
}

pub(super) async fn goal_context(
    executor: &StrategicExecutor,
    tool_id: &str,
    args: &[u8],
) -> Result<Vec<u8>, TypesError> {
    // 注:`goal_context` 尚需 `goal_id`,其参数解析若改用 parse_project_id,
    // 须另行解析 JSON 取 goal_id;为不改其余逻辑,此处保留原解析。
    // parse_project_id 已覆盖另三处一致的 Invalid JSON args / Missing 'project_id' 文案。
    let args_str = String::from_utf8_lossy(args);
    let v: serde_json::Value =
        serde_json::from_str(&args_str).map_err(|e| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Invalid JSON args: {e}"),
        })?;

    let project_id = v["project_id"]
        .as_str()
        .ok_or_else(|| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: "Missing 'project_id' in arguments".to_string(),
        })?
        .to_string();
    let goal_id = v["goal_id"]
        .as_str()
        .ok_or_else(|| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: "Missing 'goal_id' in arguments".to_string(),
        })?
        .to_string();

    let manager = RoadmapManager::new(
        executor.state_store.clone(),
        executor.sql_store.clone(),
        executor.proposal_manager.clone(),
    );
    let context = manager
        .get_goal_context(&project_id, &goal_id)
        .await
        .unwrap_or_else(|_| "Failed to load roadmap context.".to_string());
    Ok(context.into_bytes())
}
