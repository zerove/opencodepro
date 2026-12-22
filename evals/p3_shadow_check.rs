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
//! unique `sample_id` within the file.

use std::collections::HashSet;
use std::fs;

use anyhow::{bail, Context, Result};
use jsonschema::{Draft, JSONSchema};
use serde_json::Value;

const DEFAULT_SCHEMA_PATH: &str = "docs/plans/adr022-p3-shadow-schema.json";
const EXPECTED_SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";

struct InputReport {
    records: usize,
    valid: usize,
    invalid: usize,
    duplicates: usize,
    errors: Vec<String>,
}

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
        .compile(schema)
        .map_err(|err| anyhow::anyhow!("compile schema: {err}"))
}

fn validation_errors(schema: &JSONSchema, value: &Value) -> Vec<String> {
    match schema.validate(value) {
        Ok(()) => Vec::new(),
        Err(errors) => errors.map(|err| format!("{} at {}", err, err.instance_path)).collect(),
    }
}

fn validate_jsonl(schema: &JSONSchema, text: &str) -> InputReport {
    let mut report = InputReport {
        records: 0,
        valid: 0,
        invalid: 0,
        duplicates: 0,
        errors: Vec::new(),
    };
    let mut seen_sample_ids: HashSet<String> = HashSet::new();

    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_no = idx + 1;
        report.records += 1;

        let value: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(err) => {
                report.invalid += 1;
                report.errors.push(format!("line {line_no}: invalid JSON: {err}"));
                continue;
            },
        };
        let errors = validation_errors(schema, &value);
        if !errors.is_empty() {
            report.invalid += 1;
            for err in errors {
                report.errors.push(format!("line {line_no}: schema: {err}"));
            }
            continue;
        }
        if let Some(sample_id) = value.get("sample_id").and_then(Value::as_str) {
            if !seen_sample_ids.insert(sample_id.to_string()) {
                report.invalid += 1;
                report.duplicates += 1;
                report.errors.push(format!("line {line_no}: duplicate sample_id"));
                continue;
            }
        }
        report.valid += 1;
    }

    report
}

fn main() -> Result<()> {
    let mut schema_path = DEFAULT_SCHEMA_PATH.to_string();
    let mut input_path: Option<String> = None;
    let mut max_errors: usize = 20;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--schema" => {
                schema_path = args.next().context("--schema needs a path")?;
            },
            "--input" => {
                input_path = Some(args.next().context("--input needs a path")?);
            },
            "--max-errors" => {
                max_errors = args
                    .next()
                    .context("--max-errors needs a value")?
                    .parse()
                    .context("--max-errors must be an integer")?;
            },
            "--help" | "-h" => {
                println!(
                    "usage: p3-shadow-check [--schema <schema.json>] [--input <shadow.jsonl>] [--max-errors 20]"
                );
                return Ok(());
            },
            other => bail!("unknown argument: {other}"),
        }
    }

    let schema_value = load_schema(&schema_path)?;
    let compiled = compile_schema(&schema_value)?;
    let Some(input_path) = input_path else {
        println!("p3-shadow-check: schema_draft=2020-12 schema=ok (no --input; validator only)");
        return Ok(());
    };

    let text =
        fs::read_to_string(&input_path).with_context(|| format!("read input {input_path}"))?;
    let report = validate_jsonl(&compiled, &text);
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
    if report.invalid > 0 {
        bail!(
            "shadow log validation failed: {} invalid record(s) in {input_path}",
            report.invalid
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
