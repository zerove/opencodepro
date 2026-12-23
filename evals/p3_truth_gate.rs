//! ADR-022 P3 real held-out DAG provenance and structure gate (design draft).
//!
//! Protocol §2.2 requires a real production held-out truth file to carry
//! freeze/provenance metadata and a coherent DAG/query structure. The Phase 0
//! harnesses enforce this only when explicitly requested with
//! `--require-real-heldout`, so existing golden/synthetic probes remain
//! runnable and clearly separated from protocol evidence. This module does
//! not collect or synthesize data.

use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::{bail, Context, Result};
use serde_json::{Map, Value};

pub const REAL_PRODUCTION_HELDOUT: &str = "real_production_heldout";
const REQUIRED_FIELDS: [&str; 4] = ["freeze_id", "frozen_at", "freeze_commit", "split_rule"];

fn non_empty_str<'a>(obj: &'a Map<String, Value>, field: &str, context: &str) -> Result<&'a str> {
    let value = obj
        .get(field)
        .and_then(Value::as_str)
        .with_context(|| format!("{context} missing string `{field}`"))?;
    if value.trim().is_empty() {
        bail!("{context} has empty `{field}`");
    }
    Ok(value)
}

fn is_acyclic(n: usize, edges: &[(usize, usize)]) -> bool {
    let mut indegree = vec![0usize; n];
    let mut adjacency = vec![Vec::new(); n];
    for &(u, v) in edges {
        adjacency[u].push(v);
        indegree[v] += 1;
    }
    let mut ready: VecDeque<usize> = (0..n).filter(|&i| indegree[i] == 0).collect();
    let mut visited = 0usize;
    while let Some(u) = ready.pop_front() {
        visited += 1;
        for &v in &adjacency[u] {
            indegree[v] -= 1;
            if indegree[v] == 0 {
                ready.push_back(v);
            }
        }
    }
    visited == n
}

fn validate_structure(truth: &Value) -> Result<()> {
    let obj = truth.as_object().context("truth must be a JSON object")?;

    let catalog_values =
        obj.get("catalog").and_then(Value::as_array).context("truth missing `catalog` array")?;
    if catalog_values.is_empty() {
        bail!("truth `catalog` must not be empty");
    }
    let mut catalog: HashSet<&str> = HashSet::new();
    for (i, value) in catalog_values.iter().enumerate() {
        let name = value.as_str().with_context(|| format!("catalog[{i}] must be a string"))?;
        if name.trim().is_empty() {
            bail!("catalog[{i}] must not be empty");
        }
        if !catalog.insert(name) {
            bail!("duplicate catalog name: {name}");
        }
    }

    let dag_values =
        obj.get("dags").and_then(Value::as_array).context("truth missing `dags` array")?;
    if dag_values.is_empty() {
        bail!("truth `dags` must not be empty");
    }
    let mut dags: HashMap<&str, Vec<&str>> = HashMap::new();
    for (i, dag) in dag_values.iter().enumerate() {
        let dag_obj = dag.as_object().with_context(|| format!("dags[{i}] must be an object"))?;
        let dag_context = format!("dags[{i}]");
        let dag_id = non_empty_str(dag_obj, "id", &dag_context)?;
        if dags.contains_key(dag_id) {
            bail!("duplicate dag id: {dag_id}");
        }

        let node_values = dag_obj
            .get("node_names")
            .and_then(Value::as_array)
            .with_context(|| format!("dag {dag_id}: missing `node_names` array"))?;
        if node_values.is_empty() {
            bail!("dag {dag_id}: `node_names` must not be empty");
        }
        let mut seen_nodes = HashSet::new();
        let mut node_names = Vec::with_capacity(node_values.len());
        for (j, value) in node_values.iter().enumerate() {
            let name = value
                .as_str()
                .with_context(|| format!("dag {dag_id}: node_names[{j}] must be a string"))?;
            if name.trim().is_empty() {
                bail!("dag {dag_id}: node_names[{j}] must not be empty");
            }
            if !seen_nodes.insert(name) {
                bail!("dag {dag_id}: duplicate node name {name}");
            }
            if !catalog.contains(name) {
                bail!("dag {dag_id}: node name {name} is not in catalog");
            }
            node_names.push(name);
        }

        let edge_values = dag_obj
            .get("edges")
            .and_then(Value::as_array)
            .with_context(|| format!("dag {dag_id}: missing `edges` array"))?;
        let mut edges = Vec::with_capacity(edge_values.len());
        let mut seen_edges = HashSet::new();
        for (j, edge) in edge_values.iter().enumerate() {
            let edge_obj = edge
                .as_object()
                .with_context(|| format!("dag {dag_id}: edges[{j}] must be an object"))?;
            let u_value = edge_obj.get("u").and_then(Value::as_u64).with_context(|| {
                format!("dag {dag_id}: edges[{j}].u must be a non-negative integer")
            })?;
            let v_value = edge_obj.get("v").and_then(Value::as_u64).with_context(|| {
                format!("dag {dag_id}: edges[{j}].v must be a non-negative integer")
            })?;
            let u = usize::try_from(u_value)
                .with_context(|| format!("dag {dag_id}: edges[{j}].u out of range"))?;
            let v = usize::try_from(v_value)
                .with_context(|| format!("dag {dag_id}: edges[{j}].v out of range"))?;
            if u >= node_names.len() || v >= node_names.len() {
                bail!(
                    "dag {dag_id}: edges[{j}] ({u}->{v}) out of range for {} node(s)",
                    node_names.len()
                );
            }
            if !seen_edges.insert((u, v)) {
                bail!("dag {dag_id}: duplicate edge {u}->{v}");
            }
            edges.push((u, v));
        }
        if !is_acyclic(node_names.len(), &edges) {
            bail!("dag {dag_id}: edges contain a cycle");
        }

        dags.insert(dag_id, node_names);
    }

    let query_values =
        obj.get("queries").and_then(Value::as_array).context("truth missing `queries` array")?;
    if query_values.is_empty() {
        bail!("truth `queries` must not be empty");
    }
    let mut seen_query_ids = HashSet::new();
    for (i, query) in query_values.iter().enumerate() {
        let query_obj =
            query.as_object().with_context(|| format!("queries[{i}] must be an object"))?;
        let query_context = format!("queries[{i}]");
        let id = non_empty_str(query_obj, "id", &query_context)?;
        if !seen_query_ids.insert(id) {
            bail!("duplicate query id: {id}");
        }
        non_empty_str(query_obj, "query", &format!("query {id}"))?;
        let target = non_empty_str(query_obj, "target", &format!("query {id}"))?;
        let dag_id = non_empty_str(query_obj, "dag_id", &format!("query {id}"))?;
        let Some(node_names) = dags.get(dag_id) else {
            bail!("query {id}: unknown dag_id {dag_id}");
        };
        if !catalog.contains(target) {
            bail!("query {id}: target {target} is not in catalog");
        }
        if !node_names.contains(&target) {
            bail!("query {id}: target {target} is not in dag {dag_id}");
        }
    }

    Ok(())
}

/// Read-only structure gate (catalog/DAG/query coherence) without provenance
/// checks. Used by `p3-audit-bundle` to report structure separately; the full
/// `require_real_heldout_truth` gate still includes provenance.
// Shared by sibling eval bins via `mod p3_truth_gate`; only the audit bundle
// calls this split-out gate, so it is unused in the other bins by design.
#[allow(dead_code)]
pub fn validate_truth_structure(truth: &Value) -> Result<()> {
    validate_structure(truth)
}

/// Fail closed unless `truth` carries the frozen real held-out provenance
/// metadata and a coherent DAG/query structure required by protocol §2.2.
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
        non_empty_str(obj, field, "real held-out truth")?;
    }
    validate_structure(truth)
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
            "catalog": ["node_a", "node_b"],
            "dags": [{
                "id": "dag-1",
                "node_names": ["node_a", "node_b"],
                "edges": [{"u": 0, "v": 1}]
            }],
            "queries": [{
                "id": "q-1",
                "query": "perform node a",
                "target": "node_a",
                "dag_id": "dag-1"
            }]
        })
    }

    fn assert_rejected(mutate: impl FnOnce(&mut Value), label: &str) {
        let mut truth = valid_truth();
        mutate(&mut truth);
        assert!(
            require_real_heldout_truth(&truth).is_err(),
            "expected rejection: {label}"
        );
    }

    #[test]
    fn accepts_complete_real_heldout_truth() {
        assert!(require_real_heldout_truth(&valid_truth()).is_ok());
    }

    #[test]
    fn rejects_synthetic_and_incomplete_metadata() {
        assert_rejected(
            |truth| truth["provenance"] = Value::from("synthetic_fixture"),
            "synthetic",
        );
        assert_rejected(
            |truth| truth["schema_version"] = Value::from(0),
            "old version",
        );

        let mut missing_version = valid_truth();
        missing_version.as_object_mut().expect("truth object").remove("schema_version");
        assert!(require_real_heldout_truth(&missing_version).is_err());

        for field in REQUIRED_FIELDS {
            assert_rejected(
                |truth| {
                    truth.as_object_mut().expect("truth object").remove(field);
                },
                &format!("missing {field}"),
            );
            assert_rejected(
                |truth| truth[field] = Value::from("   "),
                &format!("blank {field}"),
            );
        }
    }

    #[test]
    fn rejects_incoherent_catalog_dags_and_edges() {
        assert_rejected(|truth| truth["catalog"] = json!([]), "empty catalog");
        assert_rejected(
            |truth| truth["catalog"] = json!(["node_a", "node_a", "node_b"]),
            "duplicate catalog name",
        );
        assert_rejected(
            |truth| truth["dags"][0]["node_names"] = json!(["node_a", "node_missing"]),
            "dag node not in catalog",
        );
        assert_rejected(
            |truth| truth["dags"][0]["node_names"] = json!(["node_a", "node_a"]),
            "duplicate dag node",
        );
        assert_rejected(
            |truth| truth["dags"][0]["edges"] = json!([{"u": 0, "v": 2}]),
            "edge endpoint out of range",
        );
        assert_rejected(
            |truth| truth["dags"][0]["edges"] = json!([{"u": 0, "v": 1}, {"u": 0, "v": 1}]),
            "duplicate edge",
        );
        assert_rejected(
            |truth| truth["dags"][0]["edges"] = json!([{"u": 0, "v": 1}, {"u": 1, "v": 0}]),
            "cyclic dag",
        );
        assert_rejected(
            |truth| {
                let dag = truth["dags"][0].clone();
                truth["dags"] = json!([dag.clone(), dag]);
            },
            "duplicate dag id",
        );
    }

    #[test]
    fn rejects_incoherent_queries() {
        assert_rejected(|truth| truth["queries"] = json!([]), "empty queries");
        assert_rejected(
            |truth| truth["queries"][0]["id"] = Value::from(" "),
            "blank query id",
        );
        assert_rejected(
            |truth| {
                truth["catalog"] = json!(["node_a", "node_b", "node_c"]);
                truth["queries"][0]["target"] = Value::from("node_c");
            },
            "target not in referenced dag",
        );
        assert_rejected(
            |truth| truth["queries"][0]["target"] = Value::from("ghost"),
            "target not in catalog",
        );
        assert_rejected(
            |truth| truth["queries"][0]["dag_id"] = Value::from("missing-dag"),
            "unknown dag_id",
        );
        assert_rejected(
            |truth| truth["queries"][0]["query"] = Value::from("  "),
            "blank query text",
        );
        assert_rejected(
            |truth| {
                let mut duplicate = truth["queries"][0].clone();
                duplicate["query"] = Value::from("second query with same id");
                truth["queries"].as_array_mut().expect("queries array").push(duplicate);
            },
            "duplicate query id",
        );
    }

    #[test]
    fn existing_heldout_fixture_passes_structure_but_fails_real_gate() {
        let truth: Value = serde_json::from_str(include_str!("heldout_dag_retrieval_truth.json"))
            .expect("held-out fixture must be valid JSON");
        validate_structure(&truth).expect("synthetic held-out fixture structure must stay valid");
        assert!(
            require_real_heldout_truth(&truth).is_err(),
            "synthetic fixture must not pass the real held-out gate"
        );
    }
}
