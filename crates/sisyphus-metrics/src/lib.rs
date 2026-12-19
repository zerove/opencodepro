#![allow(clippy::cast_precision_loss)]
use metrics_exporter_prometheus::PrometheusBuilder;
use std::net::SocketAddr;
use thiserror::Error;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

pub mod engine_revision;
pub mod observability;
pub mod quality;

/// Initialize metrics and tracing for the Sisyphus system.
///
/// `prometheus_port` controls the scrape endpoint listen port (default: 9100).
pub fn init_metrics(prometheus_port: u16) -> Result<(), MetricsError> {
    // Initialize Prometheus HTTP exporter on the configured port
    let addr: SocketAddr = ([0, 0, 0, 0], prometheus_port).into();
    PrometheusBuilder::new()
        .with_http_listener(addr)
        .install()
        .map_err(|_| MetricsError::PrometheusInstallFailed)?;

    // Initialize tracing with JSON formatting
    let fmt_layer =
        fmt::layer().json().with_target(true).with_thread_ids(true).with_thread_names(true);

    let env_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sisyphus=debug"));

    tracing_subscriber::registry()
        .with(env_filter)
        .with(fmt_layer)
        .try_init()
        .map_err(|_| MetricsError::TracingInitFailed)?;

    Ok(())
}

/// Record a cognitive iteration metric.
///
/// Emits:
/// - `cognitive_loop_iterations_total` (counter, sop_id)
/// - `cognitive_loop_iteration_duration_seconds` (histogram, sop_id)
/// - `cognitive_loop_deviation` (gauge, sop_id)
/// - `cognitive_loop_convergence_total` (counter, sop_id; only if converged)
pub fn record_cognitive_iteration(
    sop_id: &str,
    _iteration: usize,
    deviation: f64,
    converged: bool,
    duration_secs: f64,
) {
    metrics::counter!("cognitive_loop_iterations_total", "sop_id" => sop_id.to_string())
        .increment(1);
    metrics::histogram!(
        "cognitive_loop_iteration_duration_seconds",
        "sop_id" => sop_id.to_string()
    )
    .record(duration_secs);
    metrics::gauge!("cognitive_loop_deviation", "sop_id" => sop_id.to_string()).set(deviation);
    if converged {
        metrics::counter!("cognitive_loop_convergence_total", "sop_id" => sop_id.to_string())
            .increment(1);
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize, PartialEq)]
/// Per-stage cognitive loop cost snapshot (global aggregate, P1 observability).
pub struct CognitiveStageMetricSnapshot {
    pub stage: String,
    pub count: u64,
    pub duration_seconds_total: f64,
    pub tokens_total: u64,
}

#[derive(Default)]
struct StageCounters {
    count: std::sync::atomic::AtomicU64,
    duration_micros_total: std::sync::atomic::AtomicU64,
    tokens_total: std::sync::atomic::AtomicU64,
}

static STAGE_PREDICT: StageCounters = StageCounters {
    count: std::sync::atomic::AtomicU64::new(0),
    duration_micros_total: std::sync::atomic::AtomicU64::new(0),
    tokens_total: std::sync::atomic::AtomicU64::new(0),
};
static STAGE_EXECUTE: StageCounters = StageCounters {
    count: std::sync::atomic::AtomicU64::new(0),
    duration_micros_total: std::sync::atomic::AtomicU64::new(0),
    tokens_total: std::sync::atomic::AtomicU64::new(0),
};
static STAGE_REFLECT: StageCounters = StageCounters {
    count: std::sync::atomic::AtomicU64::new(0),
    duration_micros_total: std::sync::atomic::AtomicU64::new(0),
    tokens_total: std::sync::atomic::AtomicU64::new(0),
};
static STAGE_EVOLVE: StageCounters = StageCounters {
    count: std::sync::atomic::AtomicU64::new(0),
    duration_micros_total: std::sync::atomic::AtomicU64::new(0),
    tokens_total: std::sync::atomic::AtomicU64::new(0),
};

fn stage_counters(stage: &str) -> Option<&'static StageCounters> {
    match stage {
        "predict" => Some(&STAGE_PREDICT),
        "execute" => Some(&STAGE_EXECUTE),
        "reflect" => Some(&STAGE_REFLECT),
        "evolve" => Some(&STAGE_EVOLVE),
        _ => None,
    }
}

fn saturating_f64_to_micros(v: f64) -> u64 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    let micros = v * 1_000_000.0;
    if micros >= (u64::MAX as f64) {
        u64::MAX
    } else {
        micros as u64
    }
}

/// Snapshot global cognitive stage counters (predict/execute/reflect/evolve).
///
/// This is an in-process observability view for health/trace surfaces; the
/// Prometheus metrics remain the source for scrape/export.
pub fn cognitive_stage_snapshot() -> Vec<CognitiveStageMetricSnapshot> {
    ["predict", "execute", "reflect", "evolve"]
        .into_iter()
        .filter_map(|stage| {
            let c = stage_counters(stage)?;
            let micros = c.duration_micros_total.load(std::sync::atomic::Ordering::Relaxed);
            Some(CognitiveStageMetricSnapshot {
                stage: stage.to_string(),
                count: c.count.load(std::sync::atomic::Ordering::Relaxed),
                duration_seconds_total: (micros as f64) / 1_000_000.0,
                tokens_total: c.tokens_total.load(std::sync::atomic::Ordering::Relaxed),
            })
        })
        .collect()
}

/// Record a cognitive loop stage cost metric.
///
/// `stage` is one of `predict` / `execute` / `reflect` / `evolve`. Iteration is
/// not a label: it is unbounded and would explode Prometheus cardinality over
/// long sessions (same reason [`record_cognitive_iteration`] ignores it).
///
/// Emits:
/// - `cognitive_loop_stages_total` (counter, sop_id/stage)
/// - `cognitive_loop_stage_duration_seconds` (histogram, sop_id/stage)
pub fn record_cognitive_stage(sop_id: &str, stage: &str, duration_secs: f64) {
    metrics::counter!(
        "cognitive_loop_stages_total",
        "sop_id" => sop_id.to_string(),
        "stage" => stage.to_string()
    )
    .increment(1);
    metrics::histogram!(
        "cognitive_loop_stage_duration_seconds",
        "sop_id" => sop_id.to_string(),
        "stage" => stage.to_string()
    )
    .record(duration_secs);
    if let Some(c) = stage_counters(stage) {
        c.count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        c.duration_micros_total.fetch_add(
            saturating_f64_to_micros(duration_secs),
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

/// 记录认知循环某阶段的 LLM token 估算消耗（P1 基线观测，不参与策略）。
pub fn record_cognitive_stage_tokens(sop_id: &str, stage: &str, tokens: u64) {
    metrics::counter!(
        "cognitive_loop_stage_tokens_total",
        "sop_id" => sop_id.to_string(),
        "stage" => stage.to_string()
    )
    .increment(tokens);
    metrics::histogram!(
        "cognitive_loop_stage_tokens",
        "sop_id" => sop_id.to_string(),
        "stage" => stage.to_string()
    )
    .record(tokens as f64);
    if let Some(c) = stage_counters(stage) {
        c.tokens_total.fetch_add(tokens, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Record SOP execution metric.
///
/// Emits:
/// - `sop_executions_total` (counter, sop_id/success)
/// - `sop_execution_duration_seconds` (histogram, sop_id)
pub fn record_sop_execution(sop_id: &str, success: bool, duration_secs: f64) {
    metrics::counter!(
        "sop_executions_total",
        "sop_id" => sop_id.to_string(),
        "success" => success.to_string()
    )
    .increment(1);
    metrics::histogram!("sop_execution_duration_seconds", "sop_id" => sop_id.to_string())
        .record(duration_secs);
}

/// Record WASM execution metric.
///
/// Emits:
/// - `wasm_executions_total` (counter, tool_id/success)
/// - `wasm_execution_duration_seconds` (histogram, tool_id)
/// - `wasm_fuel_used` (gauge, tool_id)
pub fn record_wasm_execution(tool_id: &str, success: bool, duration_secs: f64, fuel_used: u64) {
    metrics::counter!(
        "wasm_executions_total",
        "tool_id" => tool_id.to_string(),
        "success" => success.to_string()
    )
    .increment(1);
    metrics::histogram!("wasm_execution_duration_seconds", "tool_id" => tool_id.to_string())
        .record(duration_secs);
    metrics::gauge!("wasm_fuel_used", "tool_id" => tool_id.to_string()).set(fuel_used as f64);
}

/// Record memory operation metric.
///
/// Emits:
/// - `mem_operations_total` (counter, op/layer/hit)
/// - `mem_operation_duration_seconds` (histogram, op/layer)
pub fn record_mem_operation(op: &str, layer: &str, hit: bool, duration_secs: f64) {
    metrics::counter!(
        "mem_operations_total",
        "op" => op.to_string(),
        "layer" => layer.to_string(),
        "hit" => hit.to_string()
    )
    .increment(1);
    metrics::histogram!(
        "mem_operation_duration_seconds",
        "op" => op.to_string(),
        "layer" => layer.to_string()
    )
    .record(duration_secs);
}

/// Record simulation metric.
///
/// Emits:
/// - `simulations_total` (counter, sop_id/success)
/// - `simulation_duration_seconds` (histogram, sop_id)
/// - `simulation_estimated_cost` (gauge, sop_id)
pub fn record_simulation(sop_id: &str, success: bool, duration_secs: f64, estimated_cost: u64) {
    metrics::counter!(
        "simulations_total",
        "sop_id" => sop_id.to_string(),
        "success" => success.to_string()
    )
    .increment(1);
    metrics::histogram!("simulation_duration_seconds", "sop_id" => sop_id.to_string())
        .record(duration_secs);
    metrics::gauge!("simulation_estimated_cost", "sop_id" => sop_id.to_string())
        .set(estimated_cost as f64);
}

/// Record reflection metric.
///
/// Emits:
/// - `reflections_total` (counter, sop_id)
/// - `reflection_duration_seconds` (histogram, sop_id)
/// - `reflection_deviation` (gauge, sop_id)
pub fn record_reflection(sop_id: &str, deviation: f64, duration_secs: f64) {
    metrics::counter!("reflections_total", "sop_id" => sop_id.to_string()).increment(1);
    metrics::histogram!("reflection_duration_seconds", "sop_id" => sop_id.to_string())
        .record(duration_secs);
    metrics::gauge!("reflection_deviation", "sop_id" => sop_id.to_string()).set(deviation);
}

/// Record evolution metric.
///
/// Emits:
/// - `evolutions_total` (counter, sop_id/evolved)
/// - `evolution_duration_seconds` (histogram, sop_id)
/// - `evolution_fuel_changes_total` (counter, sop_id; only if fuel_changed)
pub fn record_evolution(sop_id: &str, evolved: bool, duration_secs: f64, fuel_changed: bool) {
    metrics::counter!(
        "evolutions_total",
        "sop_id" => sop_id.to_string(),
        "evolved" => evolved.to_string()
    )
    .increment(1);
    metrics::histogram!("evolution_duration_seconds", "sop_id" => sop_id.to_string())
        .record(duration_secs);
    if fuel_changed {
        metrics::counter!("evolution_fuel_changes_total", "sop_id" => sop_id.to_string())
            .increment(1);
    }
}

/// Record bridge request metric.
///
/// Emits:
/// - `bridge_requests_total` (counter, success)
/// - `bridge_request_duration_seconds` (histogram, no labels)
pub fn record_bridge_request(success: bool, duration_secs: f64) {
    metrics::counter!("bridge_requests_total", "success" => success.to_string()).increment(1);
    metrics::histogram!("bridge_request_duration_seconds").record(duration_secs);
}

#[derive(Error, Debug)]
/// Metrics Error.
pub enum MetricsError {
    #[error("Prometheus exporter installation failed")]
    PrometheusInstallFailed,
    #[error("Tracing initialization failed")]
    TracingInitFailed,
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- Smoke tests: record_* functions must not panic without a recorder ---
    // These functions are no-ops when no global metrics recorder is installed,
    // so we verify they execute without error.

    #[test]
    fn test_record_cognitive_iteration_smoke() {
        record_cognitive_iteration("test_sop", 1, 0.5, false, 1.0);
        record_cognitive_iteration("test_sop", 2, 0.1, true, 0.5);
    }

    #[test]
    fn test_record_cognitive_iteration_converged_smoke() {
        record_cognitive_iteration("test_sop", 3, 0.05, true, 0.3);
    }

    #[test]
    fn test_record_cognitive_stage_smoke() {
        record_cognitive_stage("test_sop", "predict", 0.5);
        record_cognitive_stage("test_sop", "execute", 2.0);
        record_cognitive_stage("test_sop", "reflect", 1.2);
        record_cognitive_stage("test_sop", "evolve", 0.8);
    }

    #[test]
    fn test_cognitive_stage_snapshot_accumulates() {
        let before = cognitive_stage_snapshot();
        let before_predict =
            before.iter().find(|s| s.stage == "predict").cloned().unwrap_or_default();
        let before_reflect =
            before.iter().find(|s| s.stage == "reflect").cloned().unwrap_or_default();

        record_cognitive_stage("snap_sop", "predict", 1.5);
        record_cognitive_stage_tokens("snap_sop", "predict", 42);
        record_cognitive_stage_tokens("snap_sop", "reflect", 7);

        let after = cognitive_stage_snapshot();
        let predict = after.iter().find(|s| s.stage == "predict").unwrap();
        let reflect = after.iter().find(|s| s.stage == "reflect").unwrap();
        assert!(predict.count >= before_predict.count + 1);
        assert!(predict.tokens_total >= before_predict.tokens_total + 42);
        assert!(predict.duration_seconds_total >= before_predict.duration_seconds_total + 1.4);
        assert!(reflect.tokens_total >= before_reflect.tokens_total + 7);
    }

    #[test]
    fn test_record_cognitive_stage_emits_stage_label_and_values() {
        use metrics_util::debugging::{DebugValue, DebuggingRecorder};

        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        metrics::with_local_recorder(&recorder, || {
            record_cognitive_stage("sop-a", "predict", 0.25);
            record_cognitive_stage("sop-a", "predict", 0.75);
            record_cognitive_stage("sop-a", "reflect", 1.5);
        });

        let snapshot = snapshotter.snapshot().into_vec();
        let lookup = |name: &str, stage: &str| {
            snapshot
                .iter()
                .find(|(key, _, _, _)| {
                    key.key().name() == name
                        && key.key().labels().any(|l| l.key() == "stage" && l.value() == stage)
                })
                .map(|(_, _, _, value)| value)
        };

        match lookup("cognitive_loop_stage_duration_seconds", "predict") {
            Some(DebugValue::Histogram(values)) => {
                assert_eq!(values.len(), 2);
                assert_eq!(values[0].into_inner(), 0.25);
                assert_eq!(values[1].into_inner(), 0.75);
            },
            other => panic!("expected predict stage histogram, got {other:?}"),
        }
        match lookup("cognitive_loop_stages_total", "predict") {
            Some(DebugValue::Counter(value)) => assert_eq!(*value, 2),
            other => panic!("expected predict stage counter, got {other:?}"),
        }
        match lookup("cognitive_loop_stage_duration_seconds", "reflect") {
            Some(DebugValue::Histogram(values)) => {
                assert_eq!(values.len(), 1);
                assert_eq!(values[0].into_inner(), 1.5);
            },
            other => panic!("expected reflect stage histogram, got {other:?}"),
        }
        match lookup("cognitive_loop_stages_total", "reflect") {
            Some(DebugValue::Counter(value)) => assert_eq!(*value, 1),
            other => panic!("expected reflect stage counter, got {other:?}"),
        }
    }

    #[test]
    fn test_record_sop_execution_smoke() {
        record_sop_execution("test_sop", true, 2.0);
        record_sop_execution("test_sop", false, 5.0);
    }

    #[test]
    fn test_record_wasm_execution_smoke() {
        record_wasm_execution("tool_a", true, 1.0, 500);
        record_wasm_execution("tool_b", false, 3.0, 1000);
        record_wasm_execution("tool_c", true, 0.5, 0);
    }

    #[test]
    fn test_record_mem_operation_smoke() {
        record_mem_operation("get", "l1", true, 0.001);
        record_mem_operation("set", "l2", false, 0.002);
        record_mem_operation("scan", "disk", true, 0.1);
    }

    #[test]
    fn test_record_simulation_smoke() {
        record_simulation("sim_1", true, 10.0, 5000);
        record_simulation("sim_2", false, 20.0, 10_000);
    }

    #[test]
    fn test_record_reflection_smoke() {
        record_reflection("ref_1", 0.3, 5.0);
        record_reflection("ref_2", 0.0, 1.0);
    }

    #[test]
    fn test_record_evolution_smoke() {
        record_evolution("evo_1", true, 2.0, true);
        record_evolution("evo_2", false, 1.0, false);
        record_evolution("evo_3", true, 3.0, false);
    }

    #[test]
    fn test_record_bridge_request_smoke() {
        record_bridge_request(true, 0.5);
        record_bridge_request(false, 2.0);
    }

    #[test]
    fn test_metrics_error_display() {
        let err = MetricsError::PrometheusInstallFailed;
        assert_eq!(err.to_string(), "Prometheus exporter installation failed");

        let err = MetricsError::TracingInitFailed;
        assert_eq!(err.to_string(), "Tracing initialization failed");
    }

    #[test]
    fn test_metrics_error_debug() {
        let err = MetricsError::PrometheusInstallFailed;
        assert!(format!("{:?}", err).contains("PrometheusInstallFailed"));
    }
}
