//! 单机共识实现（控制面删除后）。
//!
//! 本模块仅保留 `Consensus` trait 的单机实现 `LocalConsensus`，供生产装配注入
//! `Arc<dyn Consensus>`（kernel 注入面不变）。单机无共识层：本节点恒为 leader，
//! `propose` 仅表示本地单机接受，不承载任何多数派、peer 广播或强一致语义。

use async_trait::async_trait;
use serde_json::Value;
use sisyphus_core::Consensus;
use sisyphus_types::TypesError;

/// 单机共识实现：单机无共识层，本节点恒为 leader。
pub struct LocalConsensus;

#[async_trait]
impl Consensus for LocalConsensus {
    async fn is_leader(&self) -> bool {
        true
    }

    async fn get_leader(&self) -> String {
        "self".into()
    }

    async fn propose(&self, _key: &str, _value: Value) -> Result<(), TypesError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn test_local_consensus_is_leader_self() {
        let consensus = LocalConsensus;
        assert!(consensus.is_leader().await);
        assert_eq!(consensus.get_leader().await, "self");
    }

    #[tokio::test]
    async fn test_local_consensus_propose_ok() {
        let consensus = LocalConsensus;
        consensus.propose("k", json!("v")).await.expect("single-node propose must succeed");
    }
}
