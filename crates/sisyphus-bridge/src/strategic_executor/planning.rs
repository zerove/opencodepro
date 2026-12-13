use sisyphus_types::TypesError;

use super::StrategicExecutor;

pub(super) async fn replan(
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
    let strategist = sisyphus_roadmap::strategic_reflection::StrategicReflector::new(
        executor.llm_client.clone(),
    );
    match strategist.reflect(&manager, &project_id).await {
        Ok(reflection) => {
            let output = serde_json::to_string_pretty(&reflection).map_err(|e| {
                TypesError::ToolExecutionError {
                    tool_id: tool_id.to_string(),
                    details: format!("Failed to serialize: {e}"),
                }
            })?;
            Ok(output.into_bytes())
        },
        Err(e) => Err(TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Replan reflection failed: {e}"),
        }),
    }
}

pub(super) async fn auto_plan(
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
    let description = v["description"].as_str().unwrap_or("").to_string();

    let manager = sisyphus_roadmap::RoadmapManager::new(
        executor.state_store.clone(),
        executor.sql_store.clone(),
        executor.proposal_manager.clone(),
    );
    let generator =
        sisyphus_roadmap::milestone_generator::MilestoneGenerator::new(executor.llm_client.clone());
    match generator.generate_milestones(&manager, &project_id, &description).await {
        Ok(milestones) => {
            let output = serde_json::to_string_pretty(&milestones).map_err(|e| {
                TypesError::ToolExecutionError {
                    tool_id: tool_id.to_string(),
                    details: format!("Failed to serialize: {e}"),
                }
            })?;
            Ok(output.into_bytes())
        },
        Err(e) => Err(TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Auto-plan failed: {e}"),
        }),
    }
}

pub(super) async fn reflect(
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

    let strategist = sisyphus_roadmap::strategic_reflection::StrategicReflector::new(
        executor.llm_client.clone(),
    );
    match strategist.reflect(&manager, &project_id).await {
        Ok(reflection) => {
            let output = serde_json::to_string_pretty(&reflection).map_err(|e| {
                TypesError::ToolExecutionError {
                    tool_id: tool_id.to_string(),
                    details: format!("Failed to serialize reflection: {e}"),
                }
            })?;
            Ok(output.into_bytes())
        },
        Err(e) => Err(TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Reflection failed: {e}"),
        }),
    }
}
