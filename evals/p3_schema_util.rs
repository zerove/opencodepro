//! Shared read-only JSON Schema and SHA-256 helpers for ADR-022 P3 validators.
//!
//! Each eval binary compiles this module independently via `mod p3_schema_util`.
//! Nothing here writes, collects or enables a production path.

use std::fs;

use anyhow::{bail, Context, Result};
use jsonschema::{Draft, JSONSchema};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const EXPECTED_SCHEMA_URI: &str = "https://json-schema.org/draft/2020-12/schema";

pub fn load_schema(path: &str) -> Result<Value> {
    let text = fs::read_to_string(path).with_context(|| format!("read schema {path}"))?;
    let value: Value =
        serde_json::from_str(&text).with_context(|| format!("parse schema {path}"))?;
    let schema_uri = value.get("$schema").and_then(Value::as_str).unwrap_or("");
    if schema_uri != EXPECTED_SCHEMA_URI {
        bail!("{path}: unexpected $schema {schema_uri:?}; expected {EXPECTED_SCHEMA_URI:?}");
    }
    Ok(value)
}

pub fn compile_schema(schema: &Value) -> Result<JSONSchema> {
    JSONSchema::options()
        .with_draft(Draft::Draft202012)
        .should_validate_formats(true)
        .compile(schema)
        .map_err(|err| anyhow::anyhow!("compile schema: {err}"))
}

pub fn validation_errors(schema: &JSONSchema, value: &Value) -> Vec<String> {
    match schema.validate(value) {
        Ok(()) => Vec::new(),
        Err(errors) => errors.map(|err| format!("{} at {}", err, err.instance_path)).collect(),
    }
}

// Shared by sibling eval bins via `mod p3_schema_util`; not every bin uses
// every helper, so unused-in-one-bin is expected rather than dead code.
#[allow(dead_code)]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

#[allow(dead_code)]
pub fn normalize_sha256(value: &str) -> Result<String> {
    let normalized = value.trim().to_ascii_lowercase();
    let valid = normalized.len() == 64 && normalized.bytes().all(|b| b.is_ascii_hexdigit());
    if !valid {
        bail!("--expect-sha256 must be a 64-char lowercase/uppercase hex SHA-256");
    }
    Ok(normalized)
}
