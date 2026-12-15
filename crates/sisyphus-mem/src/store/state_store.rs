// StateStore trait 实现（L1/L2 两级读写）。
use async_trait::async_trait;
use sisyphus_metrics::record_mem_operation;
use std::time::Instant;

use crate::types::WriteOp;

use super::MfsStore;

#[async_trait]
impl sisyphus_types::StateStore for MfsStore {
    async fn get_state_json(
        &self,
        project_id: &str,
        key: &str,
    ) -> std::result::Result<Option<serde_json::Value>, sisyphus_types::TypesError> {
        let span = tracing::info_span!("mem.get", project_id = %project_id, key = %key);
        let _enter = span.enter();

        let full_key = format!("{}:{}", project_id, key);
        let start = Instant::now();
        // 1. Try L1
        {
            let mut cache = self.l1.lock();
            if let Some(val) = cache.get(&full_key) {
                let duration = start.elapsed();
                tracing::debug!(
                    layer = "L1",
                    hit = true,
                    duration_ms = duration.as_millis(),
                    "Cache hit"
                );
                record_mem_operation("get", "L1", true, duration.as_secs_f64());
                return Ok(Some(val.clone()));
            }
        }

        // 2. Try L2
        let l2_start = Instant::now();
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT key, value FROM state WHERE key = ?")
                .bind(&full_key)
                .fetch_optional(&self.l2)
                .await
                .map_err(|e| sisyphus_types::TypesError::StateStoreError(e.to_string()))?;

        if let Some((_, value_str)) = row {
            let json_val: serde_json::Value = serde_json::from_str(&value_str)
                .map_err(|e| sisyphus_types::TypesError::StateStoreError(e.to_string()))?;
            // Update L1
            {
                let mut cache = self.l1.lock();
                cache.put(full_key.clone(), json_val.clone());
            }
            let duration = l2_start.elapsed();
            tracing::debug!(
                layer = "L2",
                hit = true,
                duration_ms = duration.as_millis(),
                "Cache hit"
            );
            record_mem_operation("get", "L2", true, duration.as_secs_f64());
            return Ok(Some(json_val));
        }

        let duration = start.elapsed();
        tracing::debug!(
            layer = "L2",
            hit = false,
            duration_ms = duration.as_millis(),
            "Cache miss"
        );
        record_mem_operation("get", "L2", false, duration.as_secs_f64());
        Ok(None)
    }

    async fn set_state_json(
        &self,
        project_id: &str,
        key: &str,
        value: serde_json::Value,
    ) -> std::result::Result<(), sisyphus_types::TypesError> {
        let span = tracing::info_span!("mem.set", project_id = %project_id, key = %key);
        let _enter = span.enter();

        let full_key = format!("{}:{}", project_id, key);
        let start = Instant::now();

        // Update L1 (immediate)
        {
            let mut cache = self.l1.lock();
            cache.put(full_key.clone(), value.clone());
        }

        // Queue for L2 persistence (async)
        self.write_tx
            .send(WriteOp::Set {
                key: full_key,
                value,
            })
            .map_err(|e| sisyphus_types::TypesError::StateStoreError(e.to_string()))?;

        let duration = start.elapsed();
        tracing::debug!(duration_ms = duration.as_millis(), "Set queued completed");
        record_mem_operation("set", "L1", true, duration.as_secs_f64());

        Ok(())
    }

    async fn get(
        &self,
        project_id: &str,
        key: &str,
    ) -> std::result::Result<Option<Vec<u8>>, sisyphus_types::TypesError> {
        let val = self.get_state_json(project_id, key).await?;
        match val {
            Some(v) => {
                // Return raw bytes for strings, JSON-encoded for other types
                if let Some(s) = v.as_str() {
                    Ok(Some(s.as_bytes().to_vec()))
                } else {
                    Ok(Some(serde_json::to_vec(&v).map_err(|e| {
                        sisyphus_types::TypesError::InternalError(e.to_string())
                    })?))
                }
            },
            None => Ok(None),
        }
    }

    async fn set(
        &self,
        project_id: &str,
        key: &str,
        value: &[u8],
    ) -> std::result::Result<(), sisyphus_types::TypesError> {
        let json_val: serde_json::Value = serde_json::from_slice(value)
            .map_err(|e| sisyphus_types::TypesError::InternalError(e.to_string()))?;
        self.set_state_json(project_id, key, json_val).await
    }

    async fn get_traces_for_sop(
        &self,
        project_id: &str,
        sop_id: &str,
    ) -> std::result::Result<Vec<(String, String, String, i64, i64)>, sisyphus_types::TypesError>
    {
        let rows = sqlx::query_as::<_, (String, String, String, i64, i64)>(
            "SELECT node_id, status, output, fuel_consumed, duration_ms 
             FROM execution_traces 
             WHERE sop_id = ? AND project_id = ?
             ORDER BY timestamp ASC",
        )
        .bind(sop_id)
        .bind(project_id)
        .fetch_all(&self.l2)
        .await
        .map_err(|e| sisyphus_types::TypesError::StateStoreError(e.to_string()))?;

        Ok(rows)
    }
}
