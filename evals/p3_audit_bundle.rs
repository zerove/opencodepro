//! ADR-022 P3 read-only audit bundle summary (design draft).
//!
//! Aggregates the existing read-only P3 validators into one JSON summary for a
//! future D4-approved Phase 1 audit archive: schema compilation for shadow,
//! held-out truth and freeze schemas; optional truth schema/structure/real-gate
//! and SHA-256 checks; optional freeze schema/status checks; optional shadow
//! JSONL validation, Phase 1 audit summary and opt-in strict checks; and
//! optional freeze-to-truth SHA-256 cross-check.
//!
//! It **never** collects records, writes artifacts, enables shadow collection
//! or changes any production default. A passing summary does not approve
//! D1-D4 or launch an experiment.
//!
//! Usage:
//! ```bash
//! cargo run -q -p eval-runner --bin p3-audit-bundle -- \
//!   --shadow /path/to/shadow.jsonl \
//!   --truth /path/to/heldout_truth.json \
//!   --freeze /path/to/freeze.json
//! ```

mod p3_schema_util;
mod p3_shadow_audit;
mod p3_truth_gate;

use std::fs;

use anyhow::{bail, Context, Result};
use jsonschema::JSONSchema;
use p3_schema_util::{
    compile_schema, load_schema, normalize_sha256, sha256_hex, validation_errors,
};
use p3_shadow_audit::{
    audit_json, audit_records, invalid_ratio as compute_invalid_ratio,
    strict_errors as compute_strict_errors, validate_jsonl, StrictOptions,
};
use p3_truth_gate::{require_real_heldout_truth, validate_truth_structure};
use serde_json::{json, Value};

const DEFAULT_SHADOW_SCHEMA_PATH: &str = "docs/plans/adr022-p3-shadow-schema.json";
const DEFAULT_TRUTH_SCHEMA_PATH: &str = "docs/plans/adr022-p3-heldout-truth-schema.json";
const DEFAULT_FREEZE_SCHEMA_PATH: &str = "docs/plans/adr022-p3-freeze-schema.json";

struct BundleOptions {
    shadow_schema_path: String,
    truth_schema_path: String,
    freeze_schema_path: String,
    shadow_path: Option<String>,
    truth_path: Option<String>,
    freeze_path: Option<String>,
    expect_truth_sha256: Option<String>,
    strict: StrictOptions,
    require_approved: bool,
    max_errors: usize,
}

fn schema_summary(path: &str) -> (Value, Option<JSONSchema>, Vec<String>) {
    match load_schema(path).and_then(|schema| compile_schema(&schema)) {
        Ok(compiled) => (
            json!({"ok": true, "path": path, "draft": "2020-12", "errors": []}),
            Some(compiled),
            Vec::new(),
        ),
        Err(err) => {
            let message = format!("{err:#}");
            (
                json!({"ok": false, "path": path, "draft": "2020-12", "errors": [message.clone()]}),
                None,
                vec![message],
            )
        },
    }
}

fn summarize_shadow(
    compiled: Option<&JSONSchema>,
    schema_errors: &[String],
    path: &str,
    text: &str,
    strict: &StrictOptions,
    max_errors: usize,
) -> Value {
    let Some(compiled) = compiled else {
        return json!({
            "present": true,
            "ok": false,
            "path": path,
            "schema": "fail",
            "errors": schema_errors.iter().take(max_errors).collect::<Vec<_>>(),
            "error_count": schema_errors.len(),
            "audit": null,
            "strict_errors": [],
        });
    };
    let report = validate_jsonl(compiled, text);
    let audit = audit_records(&report.valid_records);
    let ratio = compute_invalid_ratio(&report);
    let strict_errors = compute_strict_errors(&report, Some(&audit), strict);
    let ok = report.invalid == 0 && strict_errors.is_empty();
    json!({
        "present": true,
        "ok": ok,
        "path": path,
        "schema": "ok",
        "records": report.records,
        "valid": report.valid,
        "invalid": report.invalid,
        "duplicates": report.duplicates,
        "invalid_ratio": ratio,
        "max_invalid_ratio": strict.max_invalid_ratio,
        "errors": report.errors.iter().take(max_errors).collect::<Vec<_>>(),
        "error_count": report.errors.len(),
        "audit": audit_json(&audit),
        "strict_errors": strict_errors,
    })
}

fn summarize_truth(
    compiled: Option<&JSONSchema>,
    schema_errors: &[String],
    path: &str,
    bytes: &[u8],
    actual_sha256: &str,
    expect_sha256: Option<&str>,
    max_errors: usize,
) -> Value {
    let mut errors: Vec<String> = Vec::new();
    let sha256_match = expect_sha256.map(|expected| actual_sha256 == expected);
    if sha256_match == Some(false) {
        errors.push(format!(
            "sha256 mismatch: expected {}, got {actual_sha256}",
            expect_sha256.unwrap_or("")
        ));
    }
    let parsed: Option<Value> = match serde_json::from_slice(bytes) {
        Ok(value) => Some(value),
        Err(err) => {
            errors.push(format!("parse truth: {err}"));
            None
        },
    };
    let mut schema_ok = false;
    let mut structure_ok = false;
    let mut real_gate_ok = false;
    let mut provenance: Option<String> = None;
    if let Some(truth) = parsed.as_ref() {
        schema_ok = match compiled {
            Some(compiled) => {
                let schema_validation = validation_errors(compiled, truth);
                let ok = schema_validation.is_empty();
                errors.extend(schema_validation);
                ok
            },
            None => {
                errors.extend(schema_errors.iter().cloned());
                false
            },
        };
        structure_ok = match validate_truth_structure(truth) {
            Ok(()) => true,
            Err(err) => {
                errors.push(format!("structure: {err:#}"));
                false
            },
        };
        real_gate_ok = match require_real_heldout_truth(truth) {
            Ok(()) => true,
            Err(err) => {
                errors.push(format!("real_gate: {err:#}"));
                false
            },
        };
        provenance = truth.get("provenance").and_then(Value::as_str).map(str::to_string);
    } else if compiled.is_none() {
        errors.extend(schema_errors.iter().cloned());
    }
    let count = |key: &str| {
        parsed.as_ref().and_then(|truth| truth.get(key)).and_then(Value::as_array).map(Vec::len)
    };
    let ok = schema_ok && structure_ok && real_gate_ok && errors.is_empty();
    let value = json!({
        "present": true,
        "ok": ok,
        "path": path,
        "sha256": actual_sha256,
        "expected_sha256": expect_sha256,
        "sha256_match": sha256_match,
        "schema": if schema_ok { "ok" } else { "fail" },
        "structure": if structure_ok { "ok" } else { "fail" },
        "real_gate": if real_gate_ok { "ok" } else { "fail" },
        "provenance": provenance,
        "catalog": count("catalog"),
        "dags": count("dags"),
        "queries": count("queries"),
        "errors": errors.iter().take(max_errors).collect::<Vec<_>>(),
        "error_count": errors.len(),
    });
    value
}

fn summarize_freeze(
    compiled: Option<&JSONSchema>,
    schema_errors: &[String],
    path: &str,
    text: &str,
    require_approved: bool,
    max_errors: usize,
) -> (Value, Option<Value>) {
    let mut errors: Vec<String> = Vec::new();
    let parsed: Option<Value> = match serde_json::from_str(text) {
        Ok(value) => Some(value),
        Err(err) => {
            errors.push(format!("parse freeze: {err}"));
            None
        },
    };
    let mut schema_ok = false;
    if let Some(freeze) = parsed.as_ref() {
        schema_ok = match compiled {
            Some(compiled) => {
                let schema_validation = validation_errors(compiled, freeze);
                let ok = schema_validation.is_empty();
                errors.extend(schema_validation);
                ok
            },
            None => {
                errors.extend(schema_errors.iter().cloned());
                false
            },
        };
    } else if compiled.is_none() {
        errors.extend(schema_errors.iter().cloned());
    }
    let status = parsed.as_ref().and_then(|value| value.get("status")).and_then(Value::as_str);
    let freeze_id =
        parsed.as_ref().and_then(|value| value.get("freeze_id")).and_then(Value::as_str);
    let approved_ok = !require_approved || status == Some("approved");
    if !approved_ok {
        errors.push(format!(
            "freeze status is {:?}; --require-approved needs status=\"approved\" (field check only, not D1-D4 approval)",
            status.unwrap_or("unknown")
        ));
    }
    let ok = schema_ok && approved_ok && errors.is_empty();
    let value = json!({
        "present": true,
        "ok": ok,
        "path": path,
        "schema": if schema_ok { "ok" } else { "fail" },
        "status": status,
        "freeze_id": freeze_id,
        "require_approved": require_approved,
        "approved_ok": approved_ok,
        "heldout_truth_sha256": parsed
            .as_ref()
            .and_then(|value| value.get("heldout_truth_sha256"))
            .and_then(Value::as_str),
        "errors": errors.iter().take(max_errors).collect::<Vec<_>>(),
        "error_count": errors.len(),
    });
    (value, parsed)
}

fn cross_checks(truth_sha256: Option<&str>, freeze: Option<&Value>) -> Value {
    let declared =
        freeze.and_then(|value| value.get("heldout_truth_sha256")).and_then(Value::as_str);
    let matched = match (declared, truth_sha256) {
        (Some(declared), Some(actual)) => Some(declared.eq_ignore_ascii_case(actual)),
        _ => None,
    };
    let mut errors: Vec<String> = Vec::new();
    if matched == Some(false) {
        errors.push(format!(
            "freeze heldout_truth_sha256 ({}) does not match truth sha256 ({})",
            declared.unwrap_or(""),
            truth_sha256.unwrap_or("")
        ));
    }
    json!({
        "freeze_heldout_truth_sha256": declared,
        "truth_sha256": truth_sha256,
        "freeze_truth_sha256_match": matched,
        "errors": errors,
    })
}

fn artifact_ok(value: &Value) -> bool {
    value.get("present").and_then(Value::as_bool) != Some(true)
        || value.get("ok").and_then(Value::as_bool) == Some(true)
}

fn parse_options() -> Result<BundleOptions> {
    let mut shadow_schema_path = DEFAULT_SHADOW_SCHEMA_PATH.to_string();
    let mut truth_schema_path = DEFAULT_TRUTH_SCHEMA_PATH.to_string();
    let mut freeze_schema_path = DEFAULT_FREEZE_SCHEMA_PATH.to_string();
    let mut shadow_path: Option<String> = None;
    let mut truth_path: Option<String> = None;
    let mut freeze_path: Option<String> = None;
    let mut expect_truth_sha256: Option<String> = None;
    let mut max_invalid_ratio: Option<f64> = None;
    let mut require_clean_flags = false;
    let mut require_selected_null_when_empty = false;
    let mut require_token_count_only = false;
    let mut require_approved = false;
    let mut max_errors: usize = 20;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--shadow-schema" => {
                shadow_schema_path = args.next().context("--shadow-schema needs a path")?;
            },
            "--truth-schema" => {
                truth_schema_path = args.next().context("--truth-schema needs a path")?;
            },
            "--freeze-schema" => {
                freeze_schema_path = args.next().context("--freeze-schema needs a path")?;
            },
            "--shadow" => {
                shadow_path = Some(args.next().context("--shadow needs a path")?);
            },
            "--truth" => {
                truth_path = Some(args.next().context("--truth needs a path")?);
            },
            "--freeze" => {
                freeze_path = Some(args.next().context("--freeze needs a path")?);
            },
            "--expect-truth-sha256" => {
                expect_truth_sha256 = Some(normalize_sha256(
                    &args.next().context("--expect-truth-sha256 needs a hex value")?,
                )?);
            },
            "--max-invalid-ratio" => {
                let raw = args.next().context("--max-invalid-ratio needs a value")?;
                let value: f64 = raw.parse().context("--max-invalid-ratio must be a number")?;
                if !(0.0..=1.0).contains(&value) {
                    bail!("--max-invalid-ratio must be between 0.0 and 1.0");
                }
                max_invalid_ratio = Some(value);
            },
            "--require-clean-flags" => require_clean_flags = true,
            "--require-selected-null-when-empty" => require_selected_null_when_empty = true,
            "--require-token-count-only" => require_token_count_only = true,
            "--require-approved" => require_approved = true,
            "--max-errors" => {
                max_errors = args
                    .next()
                    .context("--max-errors needs a value")?
                    .parse()
                    .context("--max-errors must be an integer")?;
            },
            "--json" => {},
            "--help" | "-h" => {
                println!(
                    "usage: p3-audit-bundle [--shadow-schema <path>] [--truth-schema <path>] [--freeze-schema <path>] [--shadow <shadow.jsonl>] [--truth <truth.json>] [--freeze <freeze.json>] [--expect-truth-sha256 <hex>] [--max-invalid-ratio <0..1>] [--require-clean-flags] [--require-selected-null-when-empty] [--require-token-count-only] [--require-approved] [--max-errors 20] [--json]"
                );
                std::process::exit(0);
            },
            other => bail!("unknown argument: {other}"),
        }
    }
    if expect_truth_sha256.is_some() && truth_path.is_none() {
        bail!("--expect-truth-sha256 requires --truth");
    }
    if require_approved && freeze_path.is_none() {
        bail!("--require-approved requires --freeze");
    }
    if (require_clean_flags
        || require_selected_null_when_empty
        || require_token_count_only
        || max_invalid_ratio.is_some())
        && shadow_path.is_none()
    {
        bail!("shadow strict flags (--require-*/--max-invalid-ratio) require --shadow");
    }
    Ok(BundleOptions {
        shadow_schema_path,
        truth_schema_path,
        freeze_schema_path,
        shadow_path,
        truth_path,
        freeze_path,
        expect_truth_sha256,
        strict: StrictOptions {
            max_invalid_ratio,
            require_clean_flags,
            require_selected_null_when_empty,
            require_token_count_only,
        },
        require_approved,
        max_errors,
    })
}

fn run(options: &BundleOptions) -> Result<(Value, bool)> {
    let (shadow_schema_json, shadow_schema, shadow_schema_errors) =
        schema_summary(&options.shadow_schema_path);
    let (truth_schema_json, truth_schema, truth_schema_errors) =
        schema_summary(&options.truth_schema_path);
    let (freeze_schema_json, freeze_schema, freeze_schema_errors) =
        schema_summary(&options.freeze_schema_path);

    let shadow_json = match options.shadow_path.as_deref() {
        None => json!({"present": false}),
        Some(path) => match fs::read_to_string(path) {
            Ok(text) => summarize_shadow(
                shadow_schema.as_ref(),
                &shadow_schema_errors,
                path,
                &text,
                &options.strict,
                options.max_errors,
            ),
            Err(err) => json!({
                "present": true,
                "ok": false,
                "path": path,
                "errors": [format!("read shadow {path}: {err}")],
                "error_count": 1,
                "audit": null,
                "strict_errors": [],
            }),
        },
    };

    let mut truth_sha256: Option<String> = None;
    let truth_json = match options.truth_path.as_deref() {
        None => json!({"present": false}),
        Some(path) => match fs::read(path) {
            Ok(bytes) => {
                let sha256 = sha256_hex(&bytes);
                truth_sha256 = Some(sha256.clone());
                summarize_truth(
                    truth_schema.as_ref(),
                    &truth_schema_errors,
                    path,
                    &bytes,
                    &sha256,
                    options.expect_truth_sha256.as_deref(),
                    options.max_errors,
                )
            },
            Err(err) => json!({
                "present": true,
                "ok": false,
                "path": path,
                "errors": [format!("read truth {path}: {err}")],
                "error_count": 1,
            }),
        },
    };

    let (freeze_json, freeze_value) = match options.freeze_path.as_deref() {
        None => (json!({"present": false}), None),
        Some(path) => match fs::read_to_string(path) {
            Ok(text) => summarize_freeze(
                freeze_schema.as_ref(),
                &freeze_schema_errors,
                path,
                &text,
                options.require_approved,
                options.max_errors,
            ),
            Err(err) => (
                json!({
                    "present": true,
                    "ok": false,
                    "path": path,
                    "errors": [format!("read freeze {path}: {err}")],
                    "error_count": 1,
                }),
                None,
            ),
        },
    };

    let cross = cross_checks(truth_sha256.as_deref(), freeze_value.as_ref());
    let cross_ok = cross.get("errors").and_then(Value::as_array).is_none_or(Vec::is_empty);
    let schemas_ok = [&shadow_schema_json, &truth_schema_json, &freeze_schema_json]
        .iter()
        .all(|schema| schema.get("ok").and_then(Value::as_bool) == Some(true));
    let ok = schemas_ok
        && artifact_ok(&shadow_json)
        && artifact_ok(&truth_json)
        && artifact_ok(&freeze_json)
        && cross_ok;
    let output = json!({
        "ok": ok,
        "mode": "audit_bundle",
        "status": "draft",
        "approval_implied": false,
        "collection_writer": "not_implemented",
        "inputs": {
            "shadow": options.shadow_path.as_deref(),
            "truth": options.truth_path.as_deref(),
            "freeze": options.freeze_path.as_deref(),
        },
        "schemas": {
            "shadow": shadow_schema_json,
            "truth": truth_schema_json,
            "freeze": freeze_schema_json,
        },
        "shadow": shadow_json,
        "truth": truth_json,
        "freeze": freeze_json,
        "cross_checks": cross,
    });
    Ok((output, ok))
}

fn main() -> Result<()> {
    let options = parse_options()?;
    let (output, ok) = run(&options)?;
    println!("{}", serde_json::to_string(&output)?);
    if !ok {
        bail!("p3-audit-bundle: one or more schema/artifact/strict checks failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn protocol_shadow() -> Value {
        let doc = include_str!("../docs/plans/adr022-p3-evaluation-protocol.md");
        let block = json_block_containing(doc, "\"retrieval\"");
        serde_json::from_str(block).expect("protocol shadow example must be valid JSON")
    }

    fn protocol_freeze() -> Value {
        let doc = include_str!("../docs/plans/adr022-p3-evaluation-protocol.md");
        let block = json_block_containing(doc, "\"primary_metric_formula\"");
        serde_json::from_str(block).expect("protocol freeze example must be valid JSON")
    }

    fn protocol_truth() -> Value {
        let doc = include_str!("../docs/plans/adr022-p3-evaluation-protocol.md");
        let metadata: Value = serde_json::from_str(json_block_containing(doc, "\"split_rule\""))
            .expect("protocol truth metadata example must be valid JSON");
        let mut truth = json!({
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
        for (key, value) in metadata.as_object().expect("metadata object") {
            truth[key] = value.clone();
        }
        truth
    }

    fn embedded_schema(include: &str) -> JSONSchema {
        let value: Value =
            serde_json::from_str(include).expect("embedded schema must be valid JSON");
        compile_schema(&value).expect("embedded schema must compile")
    }

    #[test]
    fn summarizers_pass_protocol_examples() {
        let shadow_schema =
            embedded_schema(include_str!("../docs/plans/adr022-p3-shadow-schema.json"));
        let shadow_text = serde_json::to_string(&protocol_shadow()).expect("shadow serialize");
        let shadow = summarize_shadow(
            Some(&shadow_schema),
            &[],
            "shadow.jsonl",
            &shadow_text,
            &StrictOptions::default(),
            20,
        );
        assert_eq!(shadow["ok"], Value::Bool(true), "shadow summary: {shadow}");
        assert_eq!(shadow["audit"]["flag_violations"], Value::from(0));

        let truth_schema = embedded_schema(include_str!(
            "../docs/plans/adr022-p3-heldout-truth-schema.json"
        ));
        let truth_bytes = serde_json::to_vec(&protocol_truth()).expect("truth serialize");
        let truth_sha = sha256_hex(&truth_bytes);
        let truth = summarize_truth(
            Some(&truth_schema),
            &[],
            "truth.json",
            &truth_bytes,
            &truth_sha,
            Some(&truth_sha),
            20,
        );
        assert_eq!(truth["ok"], Value::Bool(true), "truth summary: {truth}");
        assert_eq!(truth["structure"], "ok");
        assert_eq!(truth["real_gate"], "ok");
        assert_eq!(truth["sha256_match"], Value::Bool(true));

        let freeze_schema =
            embedded_schema(include_str!("../docs/plans/adr022-p3-freeze-schema.json"));
        let freeze_text = serde_json::to_string(&protocol_freeze()).expect("freeze serialize");
        let (freeze, _) = summarize_freeze(
            Some(&freeze_schema),
            &[],
            "freeze.json",
            &freeze_text,
            false,
            20,
        );
        assert_eq!(freeze["ok"], Value::Bool(true), "freeze summary: {freeze}");
        assert_eq!(freeze["status"], "draft");

        let (approved, _) = summarize_freeze(
            Some(&freeze_schema),
            &[],
            "freeze.json",
            &freeze_text,
            true,
            20,
        );
        assert_eq!(approved["ok"], Value::Bool(false));
        assert_eq!(approved["approved_ok"], Value::Bool(false));
    }

    #[test]
    fn strict_and_cross_checks_fail_closed() {
        let shadow_schema =
            embedded_schema(include_str!("../docs/plans/adr022-p3-shadow-schema.json"));
        let mut shadow_value = protocol_shadow();
        shadow_value["provenance"]["flags"]["embedding"] = Value::from("on");
        let shadow_text = serde_json::to_string(&shadow_value).expect("shadow serialize");
        let strict = StrictOptions {
            require_clean_flags: true,
            ..StrictOptions::default()
        };
        let shadow = summarize_shadow(
            Some(&shadow_schema),
            &[],
            "shadow.jsonl",
            &shadow_text,
            &strict,
            20,
        );
        assert_eq!(shadow["ok"], Value::Bool(false));
        assert!(shadow["strict_errors"].as_array().is_some_and(|errs| errs
            .iter()
            .any(|e| e.as_str().is_some_and(|s| s.contains("flag_violations")))));

        let truth_schema = embedded_schema(include_str!(
            "../docs/plans/adr022-p3-heldout-truth-schema.json"
        ));
        let truth_bytes = serde_json::to_vec(&protocol_truth()).expect("truth serialize");
        let truth_sha = sha256_hex(&truth_bytes);
        let zero_sha = "0".repeat(64);
        let truth = summarize_truth(
            Some(&truth_schema),
            &[],
            "truth.json",
            &truth_bytes,
            &truth_sha,
            Some(&zero_sha),
            20,
        );
        assert_eq!(truth["ok"], Value::Bool(false));
        assert_eq!(truth["sha256_match"], Value::Bool(false));

        let mut freeze = protocol_freeze();
        freeze["heldout_truth_sha256"] = Value::from(zero_sha);
        let cross = cross_checks(Some(&truth_sha), Some(&freeze));
        assert_eq!(cross["freeze_truth_sha256_match"], Value::Bool(false));
        assert!(cross["errors"].as_array().is_some_and(|errs| !errs.is_empty()));

        freeze["heldout_truth_sha256"] = Value::from(truth_sha.clone());
        let cross = cross_checks(Some(&truth_sha), Some(&freeze));
        assert_eq!(cross["freeze_truth_sha256_match"], Value::Bool(true));
        assert!(cross["errors"].as_array().is_some_and(Vec::is_empty));
    }
}
