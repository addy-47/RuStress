use crate::core::error::ExportError;
use crate::core::snapshot::StatsSnapshot;
use crate::core::threshold::ThresholdResult;
use serde_json::{Value, json};

/// Build the summary JSON object from authoritative `StatsSnapshot` counters.
///
/// Percentiles come from the HDR histogram over **every** request, never from
/// the bounded retention ring. Optional `thresholds` evaluation results are
/// included when provided.
pub fn build_summary_value(
    results_len: usize,
    snap: &StatsSnapshot,
    thresholds: &[ThresholdResult],
) -> Value {
    let mut summary = json!({
        "schema_version": 1,
        "total_requests": snap.requests,
        "total_success": snap.success,
        "total_fail": snap.fail,
        "bytes": snap.bytes,
        "mean_service_ms": snap.mean_service_ms,
        "mean_latency_ms": snap.mean_latency_ms,
        "avg_queue_wait_ms": snap.avg_queue_wait_ms,
        "status_codes": snap.status_codes,
        "error_counts": snap.error_counts,
        "dropped_scheduled": snap.dropped_scheduled,
        "results_retained": results_len,
        "results_evicted_from_ring": snap.dropped_results,
        "measurement_valid": snap.measurement_valid,
        "min_us": (snap.min_service_ms * 1000.0) as u64,
        "p50_us": (snap.p50_service_ms * 1000.0) as u64,
        "p90_us": (snap.p90_service_ms * 1000.0) as u64,
        "p95_us": (snap.p95_service_ms * 1000.0) as u64,
        "p99_us": (snap.p99_service_ms * 1000.0) as u64,
        "p999_us": (snap.p999_service_ms * 1000.0) as u64,
        "max_us": (snap.max_service_ms * 1000.0) as u64,
        "min_latency_us": (snap.min_latency_ms * 1000.0) as u64,
        "p50_latency_us": (snap.p50_latency_ms * 1000.0) as u64,
        "p90_latency_us": (snap.p90_latency_ms * 1000.0) as u64,
        "p95_latency_us": (snap.p95_latency_ms * 1000.0) as u64,
        "p99_latency_us": (snap.p99_latency_ms * 1000.0) as u64,
        "p999_latency_us": (snap.p999_latency_ms * 1000.0) as u64,
        "max_latency_us": (snap.max_latency_ms * 1000.0) as u64,
    });
    if let Some(obj) = summary.as_object_mut() {
        if let Some(mb) = snap.rss_breach_mb {
            obj.insert("rss_breach_mb".to_string(), json!(mb));
        }
        if !snap.measurement_valid {
            let reason = match (snap.dropped_scheduled > 0, snap.rss_breach_mb.is_some()) {
                (true, true) => "dropped_scheduled+rss_ceiling",
                (true, false) => "dropped_scheduled",
                (false, true) => "rss_ceiling",
                (false, false) => "invalid",
            };
            obj.insert("invalid_reason".to_string(), json!(reason));
        }
        if !thresholds.is_empty() {
            obj.insert(
                "thresholds".to_string(),
                serde_json::to_value(thresholds).unwrap_or(Value::Array(Vec::new())),
            );
        }
    }
    summary
}

/// Write aggregate totals and latency percentiles to a summary JSON file.
///
/// Percentiles come from the run's `StatsSnapshot`, which is computed from the
/// HDR histogram over **every** request. Recomputing them from the retention
/// ring instead would emit a second, different set of numbers for any run
/// longer than the ring, with nothing marking the file as partial. The
/// retention counts are included so the artifact states what it is.
pub fn export_summary(
    results_len: usize,
    snap: &StatsSnapshot,
    path: &str,
) -> Result<(), ExportError> {
    export_summary_with_thresholds(results_len, snap, &[], path)
}

/// Write aggregate totals, latency percentiles, and threshold results to a
/// summary JSON file.
pub fn export_summary_with_thresholds(
    results_len: usize,
    snap: &StatsSnapshot,
    thresholds: &[ThresholdResult],
    path: &str,
) -> Result<(), ExportError> {
    let summary = build_summary_value(results_len, snap, thresholds);

    let text =
        serde_json::to_string_pretty(&summary).map_err(|e| ExportError::Json(e.to_string()))?;
    std::fs::write(path, text.as_bytes()).map_err(|source| ExportError::Io {
        path: path.to_string(),
        source,
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_reports_authoritative_counts_not_ring_length() {
        let dir = std::env::temp_dir().join("rustress-export-summary");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("summary.json");

        let mut snap = StatsSnapshot {
            requests: 3_000_000,
            success: 2_900_000,
            fail: 100_000,
            p50_service_ms: 12.5,
            p99_service_ms: 480.0,
            ..Default::default()
        };
        snap.dropped_results = 2_950_000;

        export_summary(50_000, &snap, path.to_str().unwrap()).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["total_requests"], 3_000_000);
        assert_eq!(v["p50_us"], 12_500);
        assert_eq!(v["p99_us"], 480_000);
        assert_eq!(v["results_evicted_from_ring"], 2_950_000);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn summary_marks_a_shed_run_as_invalid() {
        let dir = std::env::temp_dir().join("rustress-export-summary-invalid");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("summary.json");

        let snap = StatsSnapshot {
            requests: 100,
            dropped_scheduled: 42,
            measurement_valid: false,
            ..Default::default()
        };
        export_summary(100, &snap, path.to_str().unwrap()).unwrap();

        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(v["measurement_valid"], false);
        assert_eq!(v["dropped_scheduled"], 42);
        assert_eq!(v["invalid_reason"], "dropped_scheduled");
        assert!(v.get("rss_breach_mb").is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn summary_reports_rss_breach_reason_when_watchdog_trips() {
        let snap = StatsSnapshot {
            requests: 12,
            measurement_valid: false,
            rss_breach_mb: Some(64),
            ..Default::default()
        };
        let v = build_summary_value(12, &snap, &[]);
        assert_eq!(v["measurement_valid"], false);
        assert_eq!(v["rss_breach_mb"], 64);
        assert_eq!(v["invalid_reason"], "rss_ceiling");
    }
}
