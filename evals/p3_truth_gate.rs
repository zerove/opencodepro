//! ADR-022 P3 real held-out DAG provenance gate (design draft).
//!
//! Protocol §2.2 requires a real production held-out truth file to carry
//! freeze/provenance metadata. The Phase 0 harnesses enforce this only when
//! explicitly requested with `--require-real-heldout`, so existing
//! golden/synthetic probes remain runnable and clearly separated from
//! protocol evidence. This module does not collect or synthesize data.

use anyhow::{bail, Context, Result};
use serde_json::Value;

pub const REAL_PRODUCTION_HELDOUT: &str = "real_production_heldout";
const REQUIRED_FIELDS: [&str; 4] = ["freeze_id", "frozen_at", "freeze_commit", "split_rule"];

/// Fail closed unless `truth` carries the frozen real held-out provenance
/// metadata required by protocol §2.2.
pub fn require_real_heldout_truth(truth: &Value) -> Result<()> {
    let obj = truth.as_object().context("truth must be a JSON object")?;
    if obj.get("schema_version").and_then(Value::as_u64) != Some(1) {
        bail!("real held-out truth requires integer schema_version=1");
    }
    let provenance = obj
        .get("provenance")
        .and_then(Value::as_str)
        .context("real held-out truth missing string provenance")?;
    if provenance != REAL_PRODUCTION_HELDOUT {
        bail!("truth provenance must be {REAL_PRODUCTION_HELDOUT}, got {provenance:?}");
    }
    for field in REQUIRED_FIELDS {
        let value = obj
            .get(field)
            .and_then(Value::as_str)
            .with_context(|| format!("real held-out truth missing string `{field}`"))?;
        if value.trim().is_empty() {
            bail!("real held-out truth has empty `{field}`");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid_truth() -> Value {
        json!({
            "schema_version": 1,
            "provenance": "real_production_heldout",
            "freeze_id": "freeze-001",
            "frozen_at": "2026-12-22T00:00:00Z",
            "freeze_commit": "0123456789abcdef",
            "split_rule": "time window before 2026-12-01",
            "dags": [],
            "queries": []
        })
    }

    #[test]
    fn accepts_complete_real_heldout_provenance() {
        assert!(require_real_heldout_truth(&valid_truth()).is_ok());
    }

    #[test]
    fn rejects_synthetic_and_incomplete_metadata() {
        let mut synthetic = valid_truth();
        synthetic["provenance"] = Value::from("synthetic_fixture");
        assert!(require_real_heldout_truth(&synthetic).is_err());

        let mut old_schema = valid_truth();
        old_schema["schema_version"] = Value::from(0);
        assert!(require_real_heldout_truth(&old_schema).is_err());

        let mut missing_version = valid_truth();
        missing_version.as_object_mut().expect("truth object").remove("schema_version");
        assert!(require_real_heldout_truth(&missing_version).is_err());

        for field in REQUIRED_FIELDS {
            let mut missing = valid_truth();
            missing.as_object_mut().expect("truth object").remove(field);
            assert!(
                require_real_heldout_truth(&missing).is_err(),
                "missing {field} must be rejected"
            );

            let mut empty = valid_truth();
            empty[field] = Value::from("   ");
            assert!(
                require_real_heldout_truth(&empty).is_err(),
                "blank {field} must be rejected"
            );
        }
    }
}
