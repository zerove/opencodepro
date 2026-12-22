//! ADR-022 P3 real held-out DAG truth validator (design draft).
//!
//! Read-only validator for `docs/plans/adr022-p3-heldout-truth-schema.json`
//! and a candidate frozen real held-out truth file. It does **not** collect,
//! generate, or synthesize truth data, and it does not enable any production
//! path; D1-D4 data/privacy gates and D2 real held-out data are still
//! required before Phase 0 can run.
//!
//! Usage:
//! ```bash
//! cargo run -q -p eval-runner --bin p3-truth-check -- \
//!   --schema docs/plans/adr022-p3-heldout-truth-schema.json \
//!   --truth /path/to/heldout_truth.json
//! ```
//!
//! Without `--truth` it only verifies that the schema parses and compiles as
//! JSON Schema Draft 2020-12. With `--truth`, the file must match the schema
//! and pass the same provenance/structure gate used by the Phase 0 harness
//! `--require-real-heldout` flag (non-empty frozen metadata, unique ids,
//! catalog/DAG membership, edge bounds and acyclicity). `--print-sha256` prints
//! the file's SHA-256 for freeze records; `--expect-sha256 <hex>` fails closed
//! on mismatch. Both are read-only and do not generate or modify truth data.

mod p3_truth_gate;

use std::fs;

use anyhow::{bail, Context, Result};
use jsonschema::{Draft, JSONSchema};
use p3_truth_gate::require_real_heldout_truth;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

const DEFAULT_SCHEMA_PATH: &str = "docs/plans/adr022-p3-heldout-truth-schema.json";
const EXPECTED_SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";

fn load_schema(path: &str) -> Result<Value> {
    let text = fs::read_to_string(path).with_context(|| format!("read schema {path}"))?;
    let value: Value =
        serde_json::from_str(&text).with_context(|| format!("parse schema {path}"))?;
    let schema_uri = value.get("$schema").and_then(Value::as_str).unwrap_or("");
    if schema_uri != EXPECTED_SCHEMA_URI {
        bail!("{path}: unexpected $schema {schema_uri:?}; expected {EXPECTED_SCHEMA_URI:?}");
    }
    Ok(value)
}

fn compile_schema(schema: &Value) -> Result<JSONSchema> {
    JSONSchema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .compile(schema)
        .map_err(|err| anyhow::anyhow!("compile schema: {err}"))
}

fn validation_errors(schema: &JSONSchema, value: &Value) -> Vec<String> {
    match schema.validate(value) {
        Ok(()) => Vec::new(),
        Err(errors) => errors.map(|err| format!("{} at {}", err, err.instance_path)).collect(),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn normalize_sha256(value: &str) -> Result<String> {
    let normalized = value.trim().to_ascii_lowercase();
    let valid = normalized.len() == 64 && normalized.bytes().all(|b| b.is_ascii_hexdigit());
    if !valid {
        bail!("--expect-sha256 must be a 64-char lowercase/uppercase hex SHA-256");
    }
    Ok(normalized)
}

struct TruthCounts {
    catalog: usize,
    dags: usize,
    queries: usize,
}

fn truth_counts(truth: &Value) -> TruthCounts {
    let count = |key: &str| truth.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    TruthCounts {
        catalog: count("catalog"),
        dags: count("dags"),
        queries: count("queries"),
    }
}

fn main() -> Result<()> {
    let mut schema_path = DEFAULT_SCHEMA_PATH.to_string();
    let mut truth_path: Option<String> = None;
    let mut max_errors: usize = 20;
    let mut print_sha256 = false;
    let mut expect_sha256: Option<String> = None;
    let mut json_mode = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--schema" => {
                schema_path = args.next().context("--schema needs a path")?;
            },
            "--truth" => {
                truth_path = Some(args.next().context("--truth needs a path")?);
            },
            "--max-errors" => {
                max_errors = args
                    .next()
                    .context("--max-errors needs a value")?
                    .parse()
                    .context("--max-errors must be an integer")?;
            },
            "--print-sha256" => print_sha256 = true,
            "--expect-sha256" => {
                expect_sha256 = Some(normalize_sha256(
                    &args.next().context("--expect-sha256 needs a hex value")?,
                )?);
            },
            "--json" => json_mode = true,
            "--help" | "-h" => {
                println!(
                    "usage: p3-truth-check [--schema <schema.json>] [--truth <truth.json>] [--print-sha256] [--expect-sha256 <hex>] [--json] [--max-errors 20]"
                );
                return Ok(());
            },
            other => bail!("unknown argument: {other}"),
        }
    }
    if (print_sha256 || expect_sha256.is_some()) && truth_path.is_none() {
        bail!("--print-sha256/--expect-sha256 require --truth");
    }

    let schema_value = load_schema(&schema_path)?;
    let compiled = compile_schema(&schema_value)?;
    let Some(truth_path) = truth_path else {
        if json_mode {
            println!(
                "{}",
                json!({"ok": true, "mode": "schema", "schema_draft": "2020-12", "schema": "ok"})
            );
        } else {
            println!("p3-truth-check: schema_draft=2020-12 schema=ok (no --truth; validator only)");
        }
        return Ok(());
    };

    let bytes = fs::read(&truth_path).with_context(|| format!("read truth {truth_path}"))?;
    let actual_sha256 = sha256_hex(&bytes);
    if print_sha256 && !json_mode {
        println!("p3-truth-check: sha256={actual_sha256}");
    }
    if let Some(expected) = expect_sha256.as_deref() {
        if actual_sha256 != expected {
            if json_mode {
                println!(
                    "{}",
                    json!({"ok": false, "schema": "ok", "input": truth_path, "sha256": actual_sha256, "expected_sha256": expected, "error": "sha256_mismatch"})
                );
            }
            bail!(
                "truth sha256 mismatch for {truth_path}: expected {expected}, got {actual_sha256}"
            );
        }
        if !json_mode {
            println!("p3-truth-check: sha256_match=ok");
        }
    }

    let truth: Value =
        serde_json::from_slice(&bytes).with_context(|| format!("parse truth {truth_path}"))?;
    let errors = validation_errors(&compiled, &truth);
    if !errors.is_empty() {
        if json_mode {
            println!(
                "{}",
                json!({"ok": false, "schema": "fail", "input": truth_path, "sha256": actual_sha256, "errors": errors.iter().take(max_errors).collect::<Vec<_>>(), "error_count": errors.len()})
            );
        } else {
            println!(
                "p3-truth-check: truth_schema=fail errors={} ({truth_path})",
                errors.len()
            );
            for err in errors.iter().take(max_errors) {
                println!("  {err}");
            }
            if errors.len() > max_errors {
                println!("  ... {} more error(s)", errors.len() - max_errors);
            }
        }
        bail!(
            "truth schema validation failed: {} error(s) in {truth_path}",
            errors.len()
        );
    }
    require_real_heldout_truth(&truth)
        .with_context(|| format!("{truth_path}: real held-out truth gate failed"))?;
    let counts = truth_counts(&truth);
    if json_mode {
        println!(
            "{}",
            json!({"ok": true, "schema": "ok", "structure": "ok", "provenance": "real_production_heldout", "input": truth_path, "sha256": actual_sha256, "sha256_match": expect_sha256.as_ref().map(|_| true), "catalog": counts.catalog, "dags": counts.dags, "queries": counts.queries})
        );
    } else {
        println!(
            "p3-truth-check: schema=ok structure=ok provenance=real_production_heldout catalog={} dags={} queries={}",
            counts.catalog, counts.dags, counts.queries
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn embedded_schema_value() -> Value {
        serde_json::from_str(include_str!(
            "../docs/plans/adr022-p3-heldout-truth-schema.json"
        ))
        .expect("embedded schema must be valid JSON")
    }

    fn embedded_schema() -> JSONSchema {
        compile_schema(&embedded_schema_value()).expect("embedded schema must compile")
    }

    fn protocol_metadata() -> Value {
        let doc = include_str!("../docs/plans/adr022-p3-evaluation-protocol.md");
        let mut rest = doc;
        while let Some(start) = rest.find("```json") {
            let after = &rest[start + "```json".len()..];
            let end = after.find("```").expect("unterminated json block");
            let block = after[..end].trim();
            if block.contains("\"split_rule\"") {
                return serde_json::from_str(block).expect("protocol metadata block must parse");
            }
            rest = &after[end + "```".len()..];
        }
        panic!("no ```json block with split_rule in protocol");
    }

    fn valid_truth() -> Value {
        let mut truth = serde_json::json!({
            "description": "Unit test fixture only; not collected data.",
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
        });
        for (key, value) in protocol_metadata().as_object().expect("metadata object") {
            truth[key] = value.clone();
        }
        truth
    }

    fn assert_invalid(schema: &JSONSchema, value: &Value, label: &str) {
        let errors = validation_errors(schema, value);
        assert!(!errors.is_empty(), "expected schema rejection: {label}");
    }

    #[test]
    fn embedded_schema_compiles_as_draft_2020_12() {
        let schema_value = embedded_schema_value();
        assert_eq!(
            schema_value.get("$schema").and_then(Value::as_str),
            Some(EXPECTED_SCHEMA_URI)
        );
        let compiled = embedded_schema();
        assert!(validation_errors(&compiled, &valid_truth()).is_empty());
    }

    #[test]
    fn protocol_metadata_and_unit_truth_pass_schema_and_gate() {
        let schema = embedded_schema();
        let truth = valid_truth();
        assert!(validation_errors(&schema, &truth).is_empty());
        assert!(require_real_heldout_truth(&truth).is_ok());
        let counts = truth_counts(&truth);
        assert_eq!((counts.catalog, counts.dags, counts.queries), (2, 1, 1));
    }

    #[test]
    fn schema_rejects_missing_extra_and_malformed_fields() {
        let schema = embedded_schema();

        for field in [
            "schema_version",
            "provenance",
            "freeze_id",
            "frozen_at",
            "freeze_commit",
            "split_rule",
            "catalog",
            "dags",
            "queries",
        ] {
            let mut truth = valid_truth();
            truth.as_object_mut().expect("truth object").remove(field);
            assert_invalid(&schema, &truth, &format!("missing {field}"));
        }

        let mut extra = valid_truth();
        extra["raw_user_email"] = Value::from("user@example.com");
        assert_invalid(&schema, &extra, "extra top-level field");

        let mut synthetic = valid_truth();
        synthetic["provenance"] = Value::from("synthetic_fixture");
        assert_invalid(&schema, &synthetic, "synthetic provenance");

        let mut old_version = valid_truth();
        old_version["schema_version"] = Value::from(0);
        assert_invalid(&schema, &old_version, "old schema_version");

        let mut duplicate_catalog = valid_truth();
        duplicate_catalog["catalog"] = serde_json::json!(["node_a", "node_a"]);
        assert_invalid(&schema, &duplicate_catalog, "duplicate catalog item");

        let mut duplicate_nodes = valid_truth();
        duplicate_nodes["dags"][0]["node_names"] = serde_json::json!(["node_a", "node_a"]);
        assert_invalid(&schema, &duplicate_nodes, "duplicate node_names item");

        let mut negative_edge = valid_truth();
        negative_edge["dags"][0]["edges"][0]["u"] = Value::from(-1);
        assert_invalid(&schema, &negative_edge, "negative edge index");

        let mut extra_dag = valid_truth();
        extra_dag["dags"][0]["raw_source"] = Value::from("internal");
        assert_invalid(&schema, &extra_dag, "extra dag property");

        let mut query_without_dag_id = valid_truth();
        query_without_dag_id["queries"][0].as_object_mut().expect("query object").remove("dag_id");
        assert_invalid(&schema, &query_without_dag_id, "query missing dag_id");

        let mut extra_query = valid_truth();
        extra_query["queries"][0]["raw_prompt"] = Value::from("unredacted");
        assert_invalid(&schema, &extra_query, "extra query property");

        let mut bad_frozen_at = valid_truth();
        bad_frozen_at["frozen_at"] = Value::from("2026-12-22");
        assert_invalid(&schema, &bad_frozen_at, "frozen_at must be date-time");

        let mut blank_freeze = valid_truth();
        blank_freeze["freeze_id"] = Value::from("   ");
        assert!(
            validation_errors(&schema, &blank_freeze).is_empty(),
            "schema minLength does not trim whitespace"
        );
        assert!(
            require_real_heldout_truth(&blank_freeze).is_err(),
            "structure gate must reject blank freeze_id"
        );
    }

    #[test]
    fn protocol_metadata_example_has_all_required_fields() {
        let metadata = protocol_metadata();
        for field in [
            "schema_version",
            "provenance",
            "freeze_id",
            "frozen_at",
            "freeze_commit",
            "split_rule",
        ] {
            assert!(
                metadata.get(field).is_some(),
                "protocol example missing {field}"
            );
        }
    }

    #[test]
    fn sha256_helpers_are_stable_and_validate_format() {
        let digest = sha256_hex(b"p3-truth");
        assert_eq!(digest.len(), 64);
        assert_eq!(digest, sha256_hex(b"p3-truth"));
        assert_ne!(digest, sha256_hex(b"p3-truth-2"));
        assert_eq!(
            normalize_sha256(&digest.to_uppercase()).expect("upper"),
            digest
        );
        assert!(normalize_sha256("not-hex").is_err());
        assert!(normalize_sha256("abc").is_err());
    }
}
