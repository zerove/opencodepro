use sisyphus_core::SisyphusKernel;
use sisyphus_roadmap::{ProgressReport, RoadmapManager};
use sisyphus_types::TypesError;
use tracing::info;

use super::StrategicExecutor;

pub(super) async fn next_goal(
    executor: &StrategicExecutor,
    kernel: &SisyphusKernel,
    tool_id: &str,
    args: &[u8],
) -> Result<Vec<u8>, TypesError> {
    let args_str = String::from_utf8_lossy(&args);
    let v: serde_json::Value = serde_json::from_str(&args_str).map_err(|e| {
        sisyphus_types::TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Invalid JSON args: {e}"),
        }
    })?;

    let project_id = v["project_id"]
        .as_str()
        .ok_or_else(|| sisyphus_types::TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: "Missing 'project_id' in arguments".to_string(),
        })?
        .to_string();

    info!("Strategic loop triggered for project: {}", project_id);

    let manager = RoadmapManager::new(
        executor.state_store.clone(),
        executor.sql_store.clone(),
        executor.proposal_manager.clone(),
    );

    let goal_ref = manager.get_next_goal(&project_id).await.map_err(|e| {
        sisyphus_types::TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Failed to get next goal: {e}"),
        }
    })?;

    let goal = match goal_ref {
        Some(g) => g,
        None => return Ok(b"No pending goals in the roadmap.".to_vec()),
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
        Err(e) => Err(sisyphus_types::TypesError::ToolExecutionError {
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
    let args_str = String::from_utf8_lossy(&args);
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

    info!("Strategic loop triggered for project: {}", project_id);

    let manager = sisyphus_roadmap::RoadmapManager::new(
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
        None => return Ok(b"No pending goals in the roadmap.".to_vec()),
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
    let args_str = String::from_utf8_lossy(&args);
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

    let manager = sisyphus_roadmap::RoadmapManager::new(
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
    let args_str = String::from_utf8_lossy(&args);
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

    let manager = sisyphus_roadmap::RoadmapManager::new(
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
