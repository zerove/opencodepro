//! ADR-022 P3 pre-registration freeze-file validator (design draft).
//!
//! Read-only validator for `docs/plans/adr022-p3-freeze-schema.json` and a
//! candidate freeze file required by protocol section 5. It does **not**
//! approve D1-D4, start shadow collection, or enable any A/B/production path.
//!
//! Usage:
//! ```bash
//! cargo run -q -p eval-runner --bin p3-freeze-check -- \
//!   --schema docs/plans/adr022-p3-freeze-schema.json \
//!   --freeze /path/to/freeze.json
//! ```
//!
//! Without `--freeze` it only verifies that the schema parses and compiles as
//! JSON Schema Draft 2020-12. With `--freeze`, the file must match the schema.
//! `--require-approved` additionally fails unless `status` is `approved`
//! (a field check only; it does not prove D1-D4 approvals or launch readiness).

use std::fs;

use anyhow::{bail, Context, Result};
use jsonschema::{Draft, JSONSchema};
use serde_json::{json, Value};

const DEFAULT_SCHEMA_PATH: &str = "docs/plans/adr022-p3-freeze-schema.json";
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

fn main() -> Result<()> {
    let mut schema_path = DEFAULT_SCHEMA_PATH.to_string();
    let mut freeze_path: Option<String> = None;
    let mut max_errors: usize = 20;
    let mut require_approved = false;
    let mut json_mode = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--schema" => {
                schema_path = args.next().context("--schema needs a path")?;
            },
            "--freeze" => {
                freeze_path = Some(args.next().context("--freeze needs a path")?);
            },
            "--max-errors" => {
                max_errors = args
                    .next()
                    .context("--max-errors needs a value")?
                    .parse()
                    .context("--max-errors must be an integer")?;
            },
            "--require-approved" => require_approved = true,
            "--json" => json_mode = true,
            "--help" | "-h" => {
                println!(
                    "usage: p3-freeze-check [--schema <schema.json>] [--freeze <freeze.json>] [--require-approved] [--json] [--max-errors 20]"
                );
                return Ok(());
            },
            other => bail!("unknown argument: {other}"),
        }
    }

    let schema_value = load_schema(&schema_path)?;
    let compiled = compile_schema(&schema_value)?;
    let Some(freeze_path) = freeze_path else {
        if require_approved {
            bail!("--require-approved requires --freeze");
        }
        if json_mode {
            println!(
                "{}",
                json!({"ok": true, "mode": "schema", "schema_draft": "2020-12", "schema": "ok"})
            );
        } else {
            println!(
                "p3-freeze-check: schema_draft=2020-12 schema=ok (no --freeze; validator only)"
            );
        }
        return Ok(());
    };

    let text =
        fs::read_to_string(&freeze_path).with_context(|| format!("read freeze {freeze_path}"))?;
    let freeze: Value =
        serde_json::from_str(&text).with_context(|| format!("parse freeze {freeze_path}"))?;
    let errors = validation_errors(&compiled, &freeze);
    if !errors.is_empty() {
        if json_mode {
            println!(
                "{}",
                json!({"ok": false, "schema": "fail", "input": freeze_path, "errors": errors.iter().take(max_errors).collect::<Vec<_>>(), "error_count": errors.len()})
            );
        } else {
            println!(
                "p3-freeze-check: freeze_schema=fail errors={} ({freeze_path})",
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
            "freeze schema validation failed: {} error(s) in {freeze_path}",
            errors.len()
        );
    }

    let status = freeze.get("status").and_then(Value::as_str).unwrap_or("unknown");
    let freeze_id = freeze.get("freeze_id").and_then(Value::as_str).unwrap_or("unknown");
    let approved_ok = !require_approved || status == "approved";
    if json_mode {
        println!(
            "{}",
            json!({"ok": approved_ok, "schema": "ok", "input": freeze_path, "status": status, "freeze_id": freeze_id, "require_approved": require_approved})
        );
    } else {
        println!("p3-freeze-check: schema=ok status={status} freeze_id={freeze_id}");
    }
    if !approved_ok {
        bail!(
            "freeze status is {status:?}; --require-approved needs status=\"approved\" (field check only, not D1-D4 approval)"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn embedded_schema_value() -> Value {
        serde_json::from_str(include_str!("../docs/plans/adr022-p3-freeze-schema.json"))
            .expect("embedded schema must be valid JSON")
    }

    fn embedded_schema() -> JSONSchema {
        compile_schema(&embedded_schema_value()).expect("embedded schema must compile")
    }

    fn json_block_containing<'a>(markdown: &'a str, marker: &str) -> &'a str {
        let mut rest = markdown;
        while let Some(start) = rest.find("```json") {
            let after_start = &rest[start + "```json".len()..];
            let end = after_start.find("```").expect("unterminated json block");
            let block = after_start[..end].trim();
            if block.contains(marker) {
                return block;
            }
            rest = &after_start[end + "```".len()..];
        }
        panic!("no ```json block containing {marker:?}");
    }

    fn protocol_example() -> Value {
        let doc = include_str!("../docs/plans/adr022-p3-evaluation-protocol.md");
        let block = json_block_containing(doc, "\"primary_metric_formula\"");
        serde_json::from_str(block).expect("protocol freeze example must be valid JSON")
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
        let compiled = compile_schema(&schema_value).expect("embedded schema must compile");
        let errors = validation_errors(&compiled, &protocol_example());
        assert!(
            errors.is_empty(),
            "protocol example must validate: {errors:?}"
        );
    }

    #[test]
    fn protocol_example_validates_and_can_be_marked_approved() {
        let schema = embedded_schema();
        let mut freeze = protocol_example();
        assert!(validation_errors(&schema, &freeze).is_empty());
        freeze["status"] = Value::from("approved");
        assert!(validation_errors(&schema, &freeze).is_empty());
    }

    #[test]
    fn schema_rejects_missing_extra_and_invalid_values() {
        let schema = embedded_schema();

        for field in [
            "schema_version",
            "status",
            "freeze_id",
            "frozen_at_utc",
            "freeze_commit",
            "primary_metric_formula",
            "baseline_success_rate",
            "mde_delta",
            "alpha",
            "power",
            "required_n_per_arm",
            "assignment_unit",
            "sampling_rate",
            "exclusion_rules",
            "frozen_slices",
            "offline_gate_threshold",
            "shadow_duration_and_sample",
            "guardrails",
            "kill_switch_path",
            "rollback_owner",
            "provider",
        ] {
            let mut freeze = protocol_example();
            freeze.as_object_mut().expect("freeze object").remove(field);
            assert_invalid(&schema, &freeze, &format!("missing {field}"));
        }

        let mut extra = protocol_example();
        extra["unexpected"] = Value::from("nope");
        assert_invalid(&schema, &extra, "extra top-level field");

        let mut bad_status = protocol_example();
        bad_status["status"] = Value::from("launched");
        assert_invalid(&schema, &bad_status, "invalid status");

        let mut bad_date = protocol_example();
        bad_date["frozen_at_utc"] = Value::from("2026-12-22");
        assert_invalid(&schema, &bad_date, "frozen_at_utc must be date-time");

        let mut bad_rate = protocol_example();
        bad_rate["baseline_success_rate"] = Value::from(1.5);
        assert_invalid(&schema, &bad_rate, "baseline_success_rate range");

        let mut bad_mde = protocol_example();
        bad_mde["mde_delta"] = Value::from(0.0);
        assert_invalid(&schema, &bad_mde, "mde_delta must be > 0");

        let mut bad_alpha = protocol_example();
        bad_alpha["alpha"] = Value::from(1.0);
        assert_invalid(&schema, &bad_alpha, "alpha must be < 1");

        let mut bad_n = protocol_example();
        bad_n["required_n_per_arm"] = Value::from(0);
        assert_invalid(&schema, &bad_n, "required_n_per_arm minimum");

        let mut bad_slices = protocol_example();
        bad_slices["frozen_slices"] = serde_json::json!([]);
        assert_invalid(&schema, &bad_slices, "frozen_slices minItems");

        let mut bad_guardrail = protocol_example();
        bad_guardrail["guardrails"]["p95_latency_max"] = Value::from("");
        assert_invalid(&schema, &bad_guardrail, "empty guardrail");

        let mut missing_guardrail = protocol_example();
        missing_guardrail["guardrails"]
            .as_object_mut()
            .expect("guardrails object")
            .remove("rollback_rate_max");
        assert_invalid(&schema, &missing_guardrail, "missing guardrail");

        let mut bad_provider = protocol_example();
        bad_provider["provider"]["embedding_dim"] = Value::from(0);
        assert_invalid(&schema, &bad_provider, "embedding_dim minimum");

        let mut extra_provider = protocol_example();
        extra_provider["provider"]["api_key"] = Value::from("secret");
        assert_invalid(&schema, &extra_provider, "extra provider field");

        let mut bad_hash = protocol_example();
        bad_hash["heldout_truth_sha256"] = Value::from("not-hex");
        assert_invalid(
            &schema,
            &bad_hash,
            "heldout_truth_sha256 must be hex sha256",
        );

        let mut good_links = protocol_example();
        good_links["heldout_truth_sha256"] =
            Value::from("33f676e51a3f62db25d671e7506caacbe4e2e76a68e1159c1750deae42c06ea9");
        good_links["truth_schema_uri"] = Value::from("urn:sisyphus:adr022-p3-heldout-truth:v1");
        good_links["shadow_schema_uri"] = Value::from("urn:sisyphus:adr022-p3-shadow:v1");
        good_links["protocol_commit"] = Value::from("abc1234");
        good_links["assignment_sampling_rule_ref"] =
            Value::from("docs/plans/adr022-p3-evaluation-protocol.md#24-采样与分配规则启动前冻结");
        good_links["bucket_salt_ref"] = Value::from("secret-store://p3/ab-bucket-salt");
        good_links["shadow_log_artifact_ref"] = Value::from("artifact://p3/shadow/<freeze-id>");
        good_links["truth_artifact_ref"] = Value::from("artifact://p3/heldout-truth/<freeze-id>");
        assert!(
            validation_errors(&schema, &good_links).is_empty(),
            "optional linkage fields should validate"
        );

        for (field, bad) in [
            ("bucket_salt_ref", Value::from("")),
            ("assignment_sampling_rule_ref", Value::from("")),
            ("shadow_log_artifact_ref", Value::from("")),
            ("truth_artifact_ref", Value::from("")),
            ("bucket_salt_ref", Value::from(123)),
        ] {
            let mut bad_ref = protocol_example();
            bad_ref[field] = bad;
            assert_invalid(&schema, &bad_ref, &format!("{field} invalid value"));
        }
    }
}
