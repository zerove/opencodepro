//! Shared read-only shadow JSONL validation and Phase 1 audit summary.
//!
//! Used by `p3-shadow-check` and `p3-audit-bundle`; never writes or collects
//! records and does not enable any production path.

use std::collections::HashSet;

use jsonschema::JSONSchema;
use serde_json::{json, Value};

use crate::p3_schema_util::validation_errors;

pub struct InputReport {
    pub records: usize,
    pub valid: usize,
    pub invalid: usize,
    pub duplicates: usize,
    pub errors: Vec<String>,
    pub valid_records: Vec<Value>,
}

pub fn validate_jsonl(schema: &JSONSchema, text: &str) -> InputReport {
    let mut report = InputReport {
        records: 0,
        valid: 0,
        invalid: 0,
        duplicates: 0,
        errors: Vec::new(),
        valid_records: Vec::new(),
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
        report.valid_records.push(value);
    }

    report
}

#[derive(Default)]
pub struct AuditReport {
    pub records: usize,
    pub embedding_off: usize,
    pub shadow_on: usize,
    pub flag_violations: usize,
    pub selected_null: usize,
    pub selected_present_when_control_empty: usize,
    pub top1_comparable: usize,
    pub top1_agreement: usize,
    pub status_success: usize,
    pub status_failure: usize,
    pub status_aborted: usize,
    pub accepted: usize,
    pub rollback: usize,
    pub iterations_total: u64,
    pub tokens_total: u64,
    pub latency_total: u64,
    pub latency_max: u64,
    pub latency_values: Vec<u64>,
    pub query_text: usize,
    pub token_count_only: usize,
}

pub fn audit_records(records: &[Value]) -> AuditReport {
    let mut audit = AuditReport {
        records: records.len(),
        ..AuditReport::default()
    };
    for record in records {
        let embedding = record.pointer("/provenance/flags/embedding").and_then(Value::as_str);
        let shadow = record.pointer("/provenance/flags/shadow").and_then(Value::as_str);
        let embedding_ok = embedding == Some("off");
        let shadow_ok = shadow == Some("on");
        if embedding_ok {
            audit.embedding_off += 1;
        }
        if shadow_ok {
            audit.shadow_on += 1;
        }
        if !embedding_ok || !shadow_ok {
            audit.flag_violations += 1;
        }

        let control_candidates_empty = record
            .pointer("/retrieval/control/candidates")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty);
        let selected_is_null = record.pointer("/retrieval/selected").is_some_and(Value::is_null);
        if selected_is_null {
            audit.selected_null += 1;
        }
        if control_candidates_empty && !selected_is_null {
            audit.selected_present_when_control_empty += 1;
        }
        let control_top1 =
            record.pointer("/retrieval/control/candidates/0").and_then(Value::as_str);
        let shadow_top1 = record.pointer("/retrieval/shadow/candidates/0").and_then(Value::as_str);
        if let (Some(control), Some(shadow)) = (control_top1, shadow_top1) {
            audit.top1_comparable += 1;
            if control == shadow {
                audit.top1_agreement += 1;
            }
        }

        match record.pointer("/execution/status").and_then(Value::as_str) {
            Some("success") => audit.status_success += 1,
            Some("failure") => audit.status_failure += 1,
            Some("aborted") => audit.status_aborted += 1,
            _ => {},
        }
        if record.pointer("/execution/accepted").and_then(Value::as_bool) == Some(true) {
            audit.accepted += 1;
        }
        if record.pointer("/execution/rollback").and_then(Value::as_bool) == Some(true) {
            audit.rollback += 1;
        }
        if let Some(iterations) = record.pointer("/execution/iterations").and_then(Value::as_u64) {
            audit.iterations_total += iterations;
        }
        if let Some(tokens) = record.pointer("/execution/tokens_est").and_then(Value::as_u64) {
            audit.tokens_total += tokens;
        }
        if let Some(latency) = record.pointer("/execution/latency_ms").and_then(Value::as_u64) {
            audit.latency_total += latency;
            audit.latency_max = audit.latency_max.max(latency);
            audit.latency_values.push(latency);
        }

        if record.pointer("/query/text").is_some() {
            audit.query_text += 1;
        } else if record.pointer("/query/token_count").is_some() {
            audit.token_count_only += 1;
        }
    }
    audit
}

pub fn nearest_rank_p95(values: &mut [u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let len = values.len();
    let rank = (95 * len).div_ceil(100);
    values.get(rank.saturating_sub(1).min(len - 1)).copied()
}

pub fn audit_json(audit: &AuditReport) -> Value {
    let agreement_ratio = if audit.top1_comparable == 0 {
        0.0
    } else {
        audit.top1_agreement as f64 / audit.top1_comparable as f64
    };
    let mut latencies = audit.latency_values.clone();
    let p95 = nearest_rank_p95(&mut latencies);
    json!({
        "records": audit.records,
        "embedding_off": audit.embedding_off,
        "shadow_on": audit.shadow_on,
        "flag_violations": audit.flag_violations,
        "selected_null": audit.selected_null,
        "selected_present_when_control_empty": audit.selected_present_when_control_empty,
        "top1_agreement": audit.top1_agreement,
        "top1_comparable": audit.top1_comparable,
        "top1_agreement_ratio": agreement_ratio,
        "status_success": audit.status_success,
        "status_failure": audit.status_failure,
        "status_aborted": audit.status_aborted,
        "accepted": audit.accepted,
        "rollback": audit.rollback,
        "avg_iterations": if audit.records == 0 { None } else { Some(audit.iterations_total as f64 / audit.records as f64) },
        "avg_tokens_est": if audit.records == 0 { None } else { Some(audit.tokens_total as f64 / audit.records as f64) },
        "avg_latency_ms": if audit.records == 0 { None } else { Some(audit.latency_total as f64 / audit.records as f64) },
        "p95_latency_ms": p95,
        "max_latency_ms": audit.latency_max,
        "query_text": audit.query_text,
        "token_count_only": audit.token_count_only,
    })
}

#[derive(Default)]
pub struct StrictOptions {
    pub max_invalid_ratio: Option<f64>,
    pub require_clean_flags: bool,
    pub require_selected_null_when_empty: bool,
    pub require_token_count_only: bool,
}

pub fn invalid_ratio(report: &InputReport) -> f64 {
    if report.records == 0 {
        0.0
    } else {
        report.invalid as f64 / report.records as f64
    }
}

pub fn strict_errors(
    report: &InputReport,
    audit: Option<&AuditReport>,
    options: &StrictOptions,
) -> Vec<String> {
    let ratio = invalid_ratio(report);
    let mut errors: Vec<String> = Vec::new();
    if let Some(max_invalid_ratio) = options.max_invalid_ratio {
        if ratio > max_invalid_ratio {
            errors.push(format!(
                "invalid_ratio={ratio:.4} exceeds max_invalid_ratio={max_invalid_ratio:.4} (invalid={}/{})",
                report.invalid, report.records
            ));
        }
    }
    if let Some(audit_report) = audit {
        if options.require_clean_flags && audit_report.flag_violations > 0 {
            errors.push(format!(
                "flag_violations={} (expected embedding=off shadow=on)",
                audit_report.flag_violations
            ));
        }
        if options.require_selected_null_when_empty
            && audit_report.selected_present_when_control_empty > 0
        {
            errors.push(format!(
                "selected_present_when_control_empty={} (control-empty records must have selected=null)",
                audit_report.selected_present_when_control_empty
            ));
        }
        if options.require_token_count_only && audit_report.query_text > 0 {
            errors.push(format!(
                "query_text={} (D4 token-count-only audit requires no query.text)",
                audit_report.query_text
            ));
        }
    }
    errors
}
