//! ADR-022 P3 shadow collection record validator (design draft).
//!
//! Read-only validator for `docs/plans/adr022-p3-shadow-schema.json` and
//! JSON Lines records matching it. It does **not** implement collection or
//! enable any production write path; D1-D4 data/privacy gates and schema
//! review are still required before a shadow writer may exist.
//!
//! Usage:
//! ```bash
//! cargo run -q -p eval-runner --bin p3-shadow-check -- \
//!   --schema docs/plans/adr022-p3-shadow-schema.json \
//!   --input /path/to/shadow.jsonl
//! ```
//!
//! Without `--input` it only verifies that the schema parses and compiles as
//! JSON Schema Draft 2020-12. With `--input`, blank lines are ignored; every
//! other line must be one JSON object matching the schema and must have a
//! unique `sample_id` within the file. `--audit` additionally prints a
//! read-only Phase 1 summary (flag violations, selected-null rate, control vs
//! shadow top-1 agreement, execution/status/cost/latency aggregates, and
//! whether free text or only token counts were retained). Opt-in strict checks
//! (`--require-clean-flags`, `--require-selected-null-when-empty`) fail closed
//! on protocol-incoherent audit counters; default behavior is unchanged. It
//! never writes or collects records.

mod p3_schema_util;
mod p3_shadow_audit;

use std::fs;

use anyhow::{bail, Context, Result};
use p3_schema_util::{compile_schema, load_schema};
use p3_shadow_audit::{
    audit_json, audit_records, invalid_ratio as compute_invalid_ratio, nearest_rank_p95,
    strict_errors as compute_strict_errors, validate_jsonl, AuditReport, StrictOptions,
};
use serde_json::json;

#[cfg(test)]
use jsonschema::JSONSchema;
#[cfg(test)]
use p3_schema_util::{validation_errors, EXPECTED_SCHEMA_URI};

const DEFAULT_SCHEMA_PATH: &str = "docs/plans/adr022-p3-shadow-schema.json";

fn print_audit(audit: &AuditReport) {
    println!(
        "audit: records={} embedding_off={} shadow_on={} flag_violations={}",
        audit.records, audit.embedding_off, audit.shadow_on, audit.flag_violations
    );
    let agreement_ratio = if audit.top1_comparable == 0 {
        0.0
    } else {
        audit.top1_agreement as f64 / audit.top1_comparable as f64
    };
    println!(
        "audit: selected_null={} selected_present_when_control_empty={} top1_agreement={}/{} ({:.4})",
        audit.selected_null,
        audit.selected_present_when_control_empty,
        audit.top1_agreement,
        audit.top1_comparable,
        agreement_ratio
    );
    println!(
        "audit: execution success={} failure={} aborted={} accepted={} rollback={}",
        audit.status_success,
        audit.status_failure,
        audit.status_aborted,
        audit.accepted,
        audit.rollback
    );
    if audit.records == 0 {
        println!("audit: no valid records; averages/p95 unavailable");
        return;
    }
    let count = audit.records as f64;
    let mut latencies = audit.latency_values.clone();
    let p95 = nearest_rank_p95(&mut latencies).unwrap_or(0);
    println!(
        "audit: avg_iterations={:.4} avg_tokens_est={:.4} avg_latency_ms={:.4} p95_latency_ms={} max_latency_ms={}",
        audit.iterations_total as f64 / count,
        audit.tokens_total as f64 / count,
        audit.latency_total as f64 / count,
        p95,
        audit.latency_max
    );
    println!(
        "audit: query_text={} token_count_only={}",
        audit.query_text, audit.token_count_only
    );
}

fn main() -> Result<()> {
    let mut schema_path = DEFAULT_SCHEMA_PATH.to_string();
    let mut input_path: Option<String> = None;
    let mut max_errors: usize = 20;
    let mut audit = false;
    let mut require_clean_flags = false;
    let mut require_selected_null_when_empty = false;
    let mut require_token_count_only = false;
    let mut max_invalid_ratio: Option<f64> = None;
    let mut json_mode = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--schema" => {
                schema_path = args.next().context("--schema needs a path")?;
            },
            "--input" => {
                input_path = Some(args.next().context("--input needs a path")?);
            },
            "--audit" => audit = true,
            "--require-clean-flags" => require_clean_flags = true,
            "--require-selected-null-when-empty" => require_selected_null_when_empty = true,
            "--require-token-count-only" => require_token_count_only = true,
            "--max-invalid-ratio" => {
                let raw = args.next().context("--max-invalid-ratio needs a value")?;
                let value: f64 = raw.parse().context("--max-invalid-ratio must be a number")?;
                if !(0.0..=1.0).contains(&value) {
                    bail!("--max-invalid-ratio must be between 0.0 and 1.0");
                }
                max_invalid_ratio = Some(value);
            },
            "--json" => json_mode = true,
            "--max-errors" => {
                max_errors = args
                    .next()
                    .context("--max-errors needs a value")?
                    .parse()
                    .context("--max-errors must be an integer")?;
            },
            "--help" | "-h" => {
                println!(
                    "usage: p3-shadow-check [--schema <schema.json>] [--input <shadow.jsonl>] [--audit] [--require-clean-flags] [--require-selected-null-when-empty] [--require-token-count-only] [--max-invalid-ratio <0..1>] [--json] [--max-errors 20]"
                );
                return Ok(());
            },
            other => bail!("unknown argument: {other}"),
        }
    }
    if audit && input_path.is_none() {
        bail!("--audit requires --input");
    }
    if (require_clean_flags || require_selected_null_when_empty || require_token_count_only)
        && !audit
    {
        bail!("--require-* strict checks require --audit");
    }

    let schema_value = load_schema(&schema_path)?;
    let compiled = compile_schema(&schema_value)?;
    let Some(input_path) = input_path else {
        if json_mode {
            println!(
                "{}",
                json!({"ok": true, "mode": "schema", "schema_draft": "2020-12", "schema": "ok"})
            );
        } else {
            println!(
                "p3-shadow-check: schema_draft=2020-12 schema=ok (no --input; validator only)"
            );
        }
        return Ok(());
    };

    let text =
        fs::read_to_string(&input_path).with_context(|| format!("read input {input_path}"))?;
    let report = validate_jsonl(&compiled, &text);
    let audit_report = if audit {
        Some(audit_records(&report.valid_records))
    } else {
        None
    };
    let invalid_ratio = compute_invalid_ratio(&report);
    let strict_options = StrictOptions {
        max_invalid_ratio,
        require_clean_flags,
        require_selected_null_when_empty,
        require_token_count_only,
    };
    let strict_errors = compute_strict_errors(&report, audit_report.as_ref(), &strict_options);

    if json_mode {
        let out = json!({
            "ok": report.invalid == 0 && strict_errors.is_empty(),
            "schema": "ok",
            "input": input_path,
            "records": report.records,
            "valid": report.valid,
            "invalid": report.invalid,
            "duplicates": report.duplicates,
            "invalid_ratio": invalid_ratio,
            "max_invalid_ratio": max_invalid_ratio,
            "errors": report.errors.iter().take(max_errors).collect::<Vec<_>>(),
            "audit": audit_report.as_ref().map(audit_json),
            "strict_errors": strict_errors,
        });
        println!("{}", serde_json::to_string(&out)?);
    } else {
        println!(
            "p3-shadow-check: schema=ok records={} valid={} invalid={} duplicates={}",
            report.records, report.valid, report.invalid, report.duplicates
        );
        for err in report.errors.iter().take(max_errors) {
            println!("  {err}");
        }
        if report.errors.len() > max_errors {
            println!("  ... {} more error(s)", report.errors.len() - max_errors);
        }
        if let Some(audit_report) = audit_report.as_ref() {
            print_audit(audit_report);
        }
        if let Some(max_invalid_ratio) = max_invalid_ratio {
            println!(
                "audit: invalid_ratio={invalid_ratio:.4} max_invalid_ratio={max_invalid_ratio:.4}"
            );
        }
    }

    if report.invalid > 0 {
        bail!(
            "shadow log validation failed: {} invalid record(s) in {input_path}",
            report.invalid
        );
    }
    if !strict_errors.is_empty() {
        bail!(
            "shadow audit strict check failed: {}",
            strict_errors.join("; ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn embedded_schema_value() -> Value {
        serde_json::from_str(include_str!("../docs/plans/adr022-p3-shadow-schema.json"))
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
        let block = json_block_containing(doc, "\"retrieval\"");
        serde_json::from_str(block).expect("protocol example must be valid JSON")
    }

    fn assert_valid(schema: &JSONSchema, value: &Value) {
        let errors = validation_errors(schema, value);
        assert!(errors.is_empty(), "expected valid, got: {errors:?}");
    }

    fn assert_invalid(schema: &JSONSchema, value: &Value, label: &str) {
        let errors = validation_errors(schema, value);
        assert!(!errors.is_empty(), "expected invalid: {label}");
    }

    #[test]
    fn embedded_schema_compiles_as_draft_2020_12() {
        let schema_value = embedded_schema_value();
        assert_eq!(
            schema_value.get("$schema").and_then(Value::as_str),
            Some(EXPECTED_SCHEMA_URI)
        );
        let compiled = compile_schema(&schema_value).expect("embedded schema must compile");
        assert_valid(&compiled, &protocol_example());
    }

    #[test]
    fn protocol_example_validates_against_schema() {
        let schema = embedded_schema();
        assert_valid(&schema, &protocol_example());
    }

    #[test]
    fn token_count_only_and_null_selected_are_valid() {
        let schema = embedded_schema();
        let mut record = protocol_example();
        let query = record.get_mut("query").and_then(Value::as_object_mut).expect("query object");
        query.remove("text");
        query.insert("token_count".to_string(), Value::from(12));
        record["retrieval"]["selected"] = Value::Null;
        assert_valid(&schema, &record);
    }

    #[test]
    fn rejects_extra_fields_and_missing_privacy_fields() {
        let schema = embedded_schema();
        let mut extra_top = protocol_example();
        extra_top["user_id"] = Value::from("U-123");
        assert_invalid(&schema, &extra_top, "extra top-level user_id");

        let mut extra_query = protocol_example();
        extra_query["query"]["raw_text"] = Value::from("unredacted prompt");
        assert_invalid(&schema, &extra_query, "extra query.raw_text");

        let mut extra_provenance = protocol_example();
        extra_provenance["provenance"]["email"] = Value::from("user@example.com");
        assert_invalid(&schema, &extra_provenance, "extra provenance.email");

        for field in ["redaction_policy", "retention_class"] {
            let mut record = protocol_example();
            record["provenance"].as_object_mut().expect("provenance object").remove(field);
            assert_invalid(&schema, &record, &format!("missing provenance.{field}"));
        }

        let mut missing_source = protocol_example();
        missing_source["provenance"]["source"] = Value::from("local_fixture");
        assert_invalid(
            &schema,
            &missing_source,
            "provenance.source must be production_shadow",
        );
    }

    #[test]
    fn rejects_invalid_routing_query_and_execution_values() {
        let schema = embedded_schema();

        let mut control_vector = protocol_example();
        control_vector["retrieval"]["control"]["path"] = Value::from("vector");
        assert_invalid(&schema, &control_vector, "control path");

        let mut shadow_lexical = protocol_example();
        shadow_lexical["retrieval"]["shadow"]["path"] = Value::from("lexical_fallback");
        assert_invalid(&schema, &shadow_lexical, "shadow path");

        let mut shadow_without_model = protocol_example();
        shadow_without_model["retrieval"]["shadow"]
            .as_object_mut()
            .expect("shadow object")
            .remove("model");
        assert_invalid(&schema, &shadow_without_model, "shadow model");

        let mut bad_bucket = protocol_example();
        bad_bucket["assignment_bucket"] = Value::from(2);
        assert_invalid(&schema, &bad_bucket, "assignment_bucket");

        let mut empty_query = protocol_example();
        empty_query["query"] = serde_json::json!({ "lang": "en" });
        assert_invalid(&schema, &empty_query, "query without text/token_count");

        let mut empty_text = protocol_example();
        empty_text["query"]["text"] = Value::from("");
        assert_invalid(&schema, &empty_text, "empty query.text");

        let mut negative_tokens = protocol_example();
        negative_tokens["execution"]["tokens_est"] = Value::from(-1);
        assert_invalid(&schema, &negative_tokens, "negative tokens_est");

        let mut bad_status = protocol_example();
        bad_status["execution"]["status"] = Value::from("partial");
        assert_invalid(&schema, &bad_status, "execution.status");

        let mut bad_flag = protocol_example();
        bad_flag["provenance"]["flags"]["embedding"] = Value::from("enabled");
        assert_invalid(&schema, &bad_flag, "flag value");

        let mut bad_captured_at = protocol_example();
        bad_captured_at["captured_at"] = Value::from("not-a-date-time");
        assert_invalid(&schema, &bad_captured_at, "captured_at date-time format");
    }

    #[test]
    fn jsonl_validator_reports_invalid_lines_and_duplicates() {
        let schema = embedded_schema();
        let record = protocol_example();
        let valid_line = serde_json::to_string(&record).expect("serialize record");
        let other = {
            let mut value = record.clone();
            value["sample_id"] = Value::from("sample-2");
            serde_json::to_string(&value).expect("serialize other")
        };
        let text =
            format!("\n{valid_line}\n{other}\n{valid_line}\nnot-json\n{{\"schema_version\":1}}\n");
        let report = validate_jsonl(&schema, &text);
        assert_eq!(report.records, 5);
        assert_eq!(report.valid, 2);
        assert_eq!(report.invalid, 3);
        assert_eq!(report.duplicates, 1);
        assert!(report.errors.iter().any(|err| err.contains("line 6: schema")));
        assert!(report.errors.iter().any(|err| err.contains("line 4: duplicate sample_id")));
        assert!(report.errors.iter().any(|err| err.contains("line 5: invalid JSON")));
        assert_eq!(report.valid_records.len(), report.valid);
    }

    #[test]
    fn audit_summarizes_flags_agreement_and_costs() {
        let control = protocol_example();

        let mut shadow_differs = protocol_example();
        shadow_differs["sample_id"] = Value::from("sample-2");
        shadow_differs["retrieval"]["shadow"]["candidates"][0] = Value::from("<other-id>");
        shadow_differs["retrieval"]["selected"] = Value::Null;
        shadow_differs["execution"] = serde_json::json!({
            "status": "failure",
            "accepted": false,
            "iterations": 5,
            "tokens_est": 2000,
            "latency_ms": 900,
            "rollback": true
        });
        shadow_differs["provenance"]["flags"]["embedding"] = Value::from("on");
        shadow_differs["query"] = serde_json::json!({ "token_count": 12, "lang": "en" });

        let audit = audit_records(&[control, shadow_differs]);
        assert_eq!(audit.records, 2);
        assert_eq!(audit.embedding_off, 1);
        assert_eq!(audit.shadow_on, 2);
        assert_eq!(audit.flag_violations, 1);
        assert_eq!(audit.selected_null, 1);
        assert_eq!(audit.selected_present_when_control_empty, 0);
        assert_eq!(audit.top1_comparable, 2);
        assert_eq!(audit.top1_agreement, 1);
        assert_eq!(audit.status_success, 1);
        assert_eq!(audit.status_failure, 1);
        assert_eq!(audit.status_aborted, 0);
        assert_eq!(audit.accepted, 1);
        assert_eq!(audit.rollback, 1);
        assert_eq!(audit.iterations_total, 2 + 5);
        assert_eq!(audit.tokens_total, 1234 + 2000);
        assert_eq!(audit.latency_total, 456 + 900);
        assert_eq!(audit.latency_max, 900);
        assert_eq!(audit.query_text, 1);
        assert_eq!(audit.token_count_only, 1);
    }

    #[test]
    fn audit_flags_selected_present_when_control_has_no_candidates() {
        let mut record = protocol_example();
        record["retrieval"]["control"]["candidates"] = serde_json::json!([]);
        record["retrieval"]["shadow"]["candidates"] = serde_json::json!(["<opaque-id>"]);
        // selected remains non-null object; this is schema-valid but protocol-incoherent.
        let audit = audit_records(&[record]);
        assert_eq!(audit.selected_null, 0);
        assert_eq!(audit.selected_present_when_control_empty, 1);
        assert_eq!(audit.top1_comparable, 0);
    }

    #[test]
    fn audit_handles_empty_records() {
        let audit = audit_records(&[]);
        assert_eq!(audit.records, 0);
        assert_eq!(audit.top1_agreement, 0);
        assert_eq!(audit.latency_values.len(), 0);
    }

    #[test]
    fn nearest_rank_p95_uses_ceiling_rank() {
        assert_eq!(nearest_rank_p95(&mut []), None);
        assert_eq!(nearest_rank_p95(&mut [10]), Some(10));
        assert_eq!(nearest_rank_p95(&mut [1, 2, 3, 4]), Some(4));
        let mut hundred: Vec<u64> = (1..=100).collect();
        assert_eq!(nearest_rank_p95(&mut hundred), Some(95));
        let mut shuffled = vec![900u64, 100, 500, 200];
        assert_eq!(nearest_rank_p95(&mut shuffled), Some(900));
    }
}
