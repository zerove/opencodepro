use sisyphus_types::TypesError;

use super::StrategicExecutor;

pub(super) async fn bottlenecks(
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
    let optimizer = sisyphus_roadmap::resource_optimizer::ResourceOptimizer::new();
    let outcomes = match manager.get_outcomes(&project_id).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(
                project_id = %project_id,
                error = %e,
                "Failed to read outcomes for bottleneck analysis; falling back to empty"
            );
            vec![]
        },
    };
    let bottlenecks = optimizer.find_bottlenecks(&outcomes);

    let output =
        serde_json::to_string_pretty(&bottlenecks).map_err(|e| TypesError::ToolExecutionError {
            tool_id: tool_id.to_string(),
            details: format!("Failed to serialize bottlenecks: {e}"),
        })?;
    Ok(output.into_bytes())
}
