use sisyphus_types::TypesError;

use super::StrategicExecutor;

pub(super) async fn predict(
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
    let outcomes = match manager.get_outcomes(&project_id).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                project_id = %project_id,
                error = %e,
                "Failed to read outcomes; falling back to empty"
            );
            vec![]
        },
    };

    let project = match manager.get_project(&project_id).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                project_id = %project_id,
                error = %e,
                "Failed to read project; falling back to None"
            );
            None
        },
    };
    let total_goals = project
        .map(|p| {
            p.roadmap
                .milestones
                .iter()
                .flat_map(|ms| ms.phases.iter().flat_map(|ph| &ph.goals))
                .count()
        })
        .unwrap_or(0);
    let completed_goals = outcomes.iter().filter(|o| o.success).count();

    let optimizer = sisyphus_roadmap::resource_optimizer::ResourceOptimizer::new();
    let projection = optimizer.project_costs(&outcomes, total_goals, completed_goals);

    let output =
        serde_json::to_string_pretty(&projection).map_err(|e| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Failed to serialize projection: {e}"),
        })?;
    Ok(output.into_bytes())
}

pub(super) async fn project_costs(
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
    let outcomes = match manager.get_outcomes(&project_id).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                project_id = %project_id,
                error = %e,
                "Failed to read outcomes; falling back to empty"
            );
            vec![]
        },
    };

    let project = match manager.get_project(&project_id).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                project_id = %project_id,
                error = %e,
                "Failed to read project; falling back to None"
            );
            None
        },
    };
    let total_goals = project
        .map(|p| {
            p.roadmap
                .milestones
                .iter()
                .flat_map(|ms| ms.phases.iter().flat_map(|ph| &ph.goals))
                .count()
        })
        .unwrap_or(0);
    let completed_goals = outcomes.iter().filter(|o| o.success).count();

    let optimizer = sisyphus_roadmap::resource_optimizer::ResourceOptimizer::new();
    let projection = optimizer.project_costs(&outcomes, total_goals, completed_goals);

    let output =
        serde_json::to_string_pretty(&projection).map_err(|e| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Failed to serialize projection: {e}"),
        })?;
    Ok(output.into_bytes())
}
