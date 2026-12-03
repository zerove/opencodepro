use crate::strategic_reflection::{ProposalStatus, StrategicProposal};
use crate::RoadmapError;
use sisyphus_mem::MfsStore;
use sisyphus_types::StateStore;
use std::sync::Arc;

/// 管理战略提案的生命周期。
/// 通过 MfsStore 处理持久化与状态转换。
pub struct ProposalManager {
    store: Arc<MfsStore>,
}

impl ProposalManager {
    /// New.
    pub fn new(store: Arc<MfsStore>) -> Self {
        Self { store }
    }

    /// 提交新提案供人工审查。
    pub async fn submit_proposal(
        &self,
        project_id: &str,
        proposal: StrategicProposal,
    ) -> Result<(), RoadmapError> {
        let key = format!("proposal:{}", proposal.proposal_id);
        let val = serde_json::to_value(&proposal)
            .map_err(|e| RoadmapError::Internal(format!("Serialization failed: {e}")))?;

        self.store
            .set_state_json(project_id, &key, val)
            .await
            .map_err(|e| RoadmapError::Internal(format!("Store save failed: {e}")))?;

        Ok(())
    }

    /// 按 ID 检索特定提案。
    pub async fn get_proposal(
        &self,
        project_id: &str,
        proposal_id: &str,
    ) -> Result<Option<StrategicProposal>, RoadmapError> {
        let key = format!("proposal:{}", proposal_id);
        let val = self
            .store
            .get_state_json(project_id, &key)
            .await
            .map_err(|e| RoadmapError::Internal(format!("Store load failed: {e}")))?;

        match val {
            Some(v) => Ok(Some(serde_json::from_value(v).map_err(|e| {
                RoadmapError::Internal(format!("Deserialization failed: {e}"))
            })?)),
            None => Ok(None),
        }
    }

    /// 批准提案，标记为审查人已批准。
    pub async fn approve_proposal(
        &self,
        project_id: &str,
        proposal_id: &str,
        reviewer: &str,
    ) -> Result<(), RoadmapError> {
        let mut proposal = self
            .get_proposal(project_id, proposal_id)
            .await?
            .ok_or_else(|| RoadmapError::Internal("Proposal not found".into()))?;

        proposal.status = ProposalStatus::Approved;
        proposal.reviewer = Some(reviewer.to_string());

        self.submit_proposal(project_id, proposal).await
    }

    /// 拒绝提案。
    pub async fn reject_proposal(
        &self,
        project_id: &str,
        proposal_id: &str,
        reviewer: &str,
    ) -> Result<(), RoadmapError> {
        let mut proposal = self
            .get_proposal(project_id, proposal_id)
            .await?
            .ok_or_else(|| RoadmapError::Internal("Proposal not found".into()))?;

        proposal.status = ProposalStatus::Rejected;
        proposal.reviewer = Some(reviewer.to_string());

        self.submit_proposal(project_id, proposal).await
    }

    /// 列出特定项目的全部提案。
    ///
    /// 提案以 `proposal:{id}` 为 key、按 `project_id` 命名空间存储。
    /// 先 `flush()` 确保 `submit_proposal` 的异步写已落库，再用
    /// `list_keys_with_prefix` 扫描 `proposal:` 前缀并逐条读取。
    /// 不再"返回空列表"。无提案返回 `Ok(vec![])`.
    pub async fn list_proposals(
        &self,
        project_id: &str,
    ) -> Result<Vec<StrategicProposal>, RoadmapError> {
        // 确保已缓冲的 `proposal:*` 写入已持久化到 L2，再按前缀扫描。
        self.store
            .flush()
            .await
            .map_err(|e| RoadmapError::Internal(format!("Store flush failed: {e}")))?;

        let keys = self
            .store
            .list_keys_with_prefix(Some(project_id), "proposal:")
            .await
            .map_err(|e| RoadmapError::Internal(format!("Store list failed: {e}")))?;

        let mut proposals = Vec::with_capacity(keys.len());
        for key in keys {
            let val = self
                .store
                .get_state_json(project_id, &key)
                .await
                .map_err(|e| RoadmapError::Internal(format!("Store load failed: {e}")))?;
            if let Some(v) = val {
                let proposal: StrategicProposal = serde_json::from_value(v)
                    .map_err(|e| RoadmapError::Internal(format!("Deserialization failed: {e}")))?;
                proposals.push(proposal);
            }
        }
        Ok(proposals)
    }
}

#[cfg(test)]
mod list_proposals_tests {
    use super::*;
    use crate::strategic_reflection::{ProposalAction, ProposalStatus, StrategicReflection};
    use sisyphus_types::CacheConfig;

    fn proposal(id: &str, project: &str) -> StrategicProposal {
        StrategicProposal {
            proposal_id: id.to_string(),
            project_id: project.to_string(),
            timestamp: 0,
            trigger_reflection: StrategicReflection {
                project_id: project.to_string(),
                project_name: project.to_string(),
                health_assessment: "ok".into(),
                trajectory: "stable".into(),
                risk_factors: vec![],
                recommendations: vec![],
                confidence: 0.9,
            },
            action: ProposalAction::PivotTrajectory {
                new_trajectory: "x".into(),
                rationale: "y".into(),
            },
            expected_impact: String::new(),
            status: ProposalStatus::Pending,
            reviewer: None,
        }
    }

    async fn store() -> Arc<MfsStore> {
        Arc::new(MfsStore::new("sqlite::memory:", &CacheConfig::default()).await.unwrap())
    }

    #[tokio::test]
    async fn list_proposals_empty_then_after_submit_and_per_project() {
        let mgr = ProposalManager::new(store().await);

        // 无提案 -> Ok(vec![]), 不是"恒空实现"
        assert!(mgr.list_proposals("p1").await.unwrap().is_empty());

        mgr.submit_proposal("p1", proposal("a", "p1")).await.unwrap();
        mgr.submit_proposal("p1", proposal("b", "p1")).await.unwrap();
        mgr.submit_proposal("p2", proposal("c", "p2")).await.unwrap();

        let p1 = mgr.list_proposals("p1").await.unwrap();
        assert_eq!(p1.len(), 2);
        assert!(p1.iter().all(|p| p.project_id == "p1"));
        let mut ids: Vec<_> = p1.iter().map(|p| p.proposal_id.clone()).collect();
        ids.sort();
        assert_eq!(ids, vec!["a".to_string(), "b".to_string()]);

        // per-project 隔离
        assert_eq!(mgr.list_proposals("p2").await.unwrap().len(), 1);
        assert!(mgr.list_proposals("none").await.unwrap().is_empty());

        // approve 后仍可列出
        mgr.approve_proposal("p1", "a", "reviewer").await.unwrap();
        assert_eq!(mgr.list_proposals("p1").await.unwrap().len(), 2);
    }
}
