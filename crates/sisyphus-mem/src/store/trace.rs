// 认知决策记录：CognitiveTraceRecord 与其持久化/聚合方法。
use super::MfsStore;

pub struct CognitiveTraceRecord {
    /// 记录时刻（epoch 毫秒）。
    pub timestamp_ms: u128,
    /// 所属 SOP。
    pub sop_id: String,
    /// 决策事件本体。
    pub event: sisyphus_types::ExecutionEvent,
}

impl MfsStore {
    /// 将一条认知决策事件写入 `cognitive_traces` 表。
    pub async fn record_cognitive_trace(
        &self,
        project_id: &str,
        sop_id: &str,
        timestamp_ms: u128,
        event: &sisyphus_types::ExecutionEvent,
    ) -> std::result::Result<(), sisyphus_types::TypesError> {
        let event_json = serde_json::to_string(event)
            .map_err(|e| sisyphus_types::TypesError::InternalError(e.to_string()))?;
        let ts = i64::try_from(timestamp_ms).map_err(|_| {
            sisyphus_types::TypesError::InternalError(
                "cognitive trace timestamp exceeds i64 range".to_string(),
            )
        })?;
        sqlx::query(
            "INSERT INTO cognitive_traces (project_id, sop_id, timestamp_ms, event_json)
             VALUES (?, ?, ?, ?)",
        )
        .bind(project_id)
        .bind(sop_id)
        .bind(ts)
        .bind(event_json)
        .execute(&self.l2)
        .await
        .map_err(|e| sisyphus_types::TypesError::StateStoreError(e.to_string()))?;
        Ok(())
    }

    /// 查询最近的认知决策历史，新在前。
    ///
    /// `sop_id` 为 `None` 时返回该项目全部 SOP 的记录。
    pub async fn get_cognitive_traces(
        &self,
        project_id: &str,
        sop_id: Option<&str>,
        limit: usize,
    ) -> std::result::Result<Vec<CognitiveTraceRecord>, sisyphus_types::TypesError> {
        let limit = limit.clamp(1, 1000) as i64;
        let rows = sqlx::query_as::<_, (String, i64, String)>(
            "SELECT sop_id, timestamp_ms, event_json FROM cognitive_traces
             WHERE project_id = ? AND (? IS NULL OR sop_id = ?)
             ORDER BY id DESC
             LIMIT ?",
        )
        .bind(project_id)
        .bind(sop_id)
        .bind(sop_id)
        .bind(limit)
        .fetch_all(&self.l2)
        .await
        .map_err(|e| sisyphus_types::TypesError::StateStoreError(e.to_string()))?;

        rows.into_iter()
            .map(|(sop_id, ts, json)| {
                let event: sisyphus_types::ExecutionEvent = serde_json::from_str(&json)
                    .map_err(|e| sisyphus_types::TypesError::InternalError(e.to_string()))?;
                Ok(CognitiveTraceRecord {
                    timestamp_ms: ts as u128,
                    sop_id,
                    event,
                })
            })
            .collect()
    }

    /// 聚合最近的认知决策历史为健康摘要（跨会话）。
    ///
    /// 返回 `CognitiveTraceSummary`：决策分布、指标均值（偏差/置信度/
    /// 稳定性/信息增益）、累计 token 成本与时间范围。`limit` 限制
    /// 参与聚合的记录数（默认取最近 1000 条以内，由调用方决定）。
    pub async fn cognitive_trace_summary(
        &self,
        project_id: &str,
        sop_id: Option<&str>,
        limit: usize,
    ) -> std::result::Result<sisyphus_types::CognitiveTraceSummary, sisyphus_types::TypesError>
    {
        let records = self.get_cognitive_traces(project_id, sop_id, limit).await?;
        let mut summary = sisyphus_types::CognitiveTraceSummary::default();
        let mut deviation_sum = 0.0_f64;
        let mut confidence_sum = 0.0_f64;
        let mut stability_sum = 0.0_f64;
        let mut info_gain_sum = 0.0_f64;
        let mut metric_samples = 0_u64;

        summary.total_decisions = records.len() as u64;
        for (i, rec) in records.iter().enumerate() {
            // records 按 id DESC（新在前）：首条即最近，末条即最早。
            if i == 0 {
                summary.last_timestamp_ms = rec.timestamp_ms;
            }
            summary.first_timestamp_ms = rec.timestamp_ms;

            match &rec.event {
                sisyphus_types::ExecutionEvent::CognitiveStep { metrics, .. } => {
                    summary.step_count += 1;
                    if let Some(m) = metrics {
                        deviation_sum += m.deviation;
                        confidence_sum += m.confidence;
                        stability_sum += m.stability;
                        info_gain_sum += m.info_gain;
                        summary.total_token_cost += m.token_cost;
                        metric_samples += 1;
                    }
                },
                sisyphus_types::ExecutionEvent::MicroReflection { decision, .. } => {
                    summary.reflection_count += 1;
                    *summary.decision_counts.entry(decision.to_uppercase()).or_insert(0) += 1;
                },
                _ => {},
            }
        }

        if metric_samples > 0 {
            let n = metric_samples as f64;
            summary.avg_deviation = deviation_sum / n;
            summary.avg_confidence = confidence_sum / n;
            summary.avg_stability = stability_sum / n;
            summary.avg_info_gain = info_gain_sum / n;
        }
        Ok(summary)
    }
}
