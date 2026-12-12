pub mod diagnose;
pub mod expert_reviewer;
pub mod librarian;
pub mod meta_learner {
    pub use sisyphus_types::meta_learner::*;
}
pub use sisyphus_types::{MetaLearner, StrategyInsight, StrategyStats};
pub mod momus;
pub mod oracle;
pub mod pr;
pub mod scribe;
pub mod security;

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn test_meta_learner_starts_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = dir.path().join("meta").to_string_lossy().into_owned();
        let learner = MetaLearner::new(&storage);
        assert!(learner.all_samples().is_empty());
        assert!(learner.list_strategies().is_empty());
        let stats = learner.strategy_stats("never-used");
        assert_eq!(stats.total_uses, 0);
        assert_eq!(stats.successes, 0);
        assert_eq!(stats.failures, 0);
        assert_eq!(stats.success_rate, 0.0);
    }
}
