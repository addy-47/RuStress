use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// Point-in-time snapshot of stats, sent to the TUI over a channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatsSnapshot {
    pub requests: u64,
    pub success: u64,
    pub fail: u64,
    pub bytes: u64,
    pub inflight: i64,

    /// Request tasks that panicked while executing.
    ///
    /// A panicked task's result is never recorded, so a non-zero count means
    /// this snapshot undercounts what actually happened.
    #[serde(default)]
    pub task_panics: u64,

    /// Requests still in flight when the drain-grace backstop expired.
    ///
    /// Non-zero means the run was finalized with work abandoned rather than
    /// drained, so the totals are frozen at that point.
    #[serde(default)]
    pub abandoned_at_drain: u64,

    /// Requests the scheduler could not dispatch because the concurrency
    /// ceiling was saturated. Non-zero means the generator was the bottleneck.
    pub dropped_scheduled: u64,

    /// Per-request results evicted from the retention ring buffer.
    pub dropped_results: u64,

    /// Whether the run's latency figures describe the target.
    ///
    /// Set once by the single snapshot owner from
    /// `dropped_scheduled == 0 && rss_breach_mb.is_none()`.
    pub measurement_valid: bool,

    /// Observed RSS in MiB when the in-process RSS watchdog cancelled the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_breach_mb: Option<u64>,

    /// Pre-calculated service-time percentiles, in milliseconds.
    #[serde(default)]
    pub min_service_ms: f64,
    pub p50_service_ms: f64,
    pub p90_service_ms: f64,
    pub p95_service_ms: f64,
    pub p99_service_ms: f64,
    #[serde(default)]
    pub p999_service_ms: f64,
    pub max_service_ms: f64,
    pub mean_service_ms: f64,

    /// Pre-calculated end-to-end latency (`queue_wait + service_time`)
    /// percentiles, in milliseconds.
    #[serde(default)]
    pub min_latency_ms: f64,
    #[serde(default)]
    pub p50_latency_ms: f64,
    #[serde(default)]
    pub p90_latency_ms: f64,
    #[serde(default)]
    pub p95_latency_ms: f64,
    #[serde(default)]
    pub p99_latency_ms: f64,
    #[serde(default)]
    pub p999_latency_ms: f64,
    #[serde(default)]
    pub max_latency_ms: f64,
    #[serde(default)]
    pub mean_latency_ms: f64,

    /// Average queue wait (milliseconds).
    pub avg_queue_wait_ms: f64,

    /// Status code distribution.
    pub status_codes: IndexMap<u16, u64>,

    /// Error message counts.
    pub error_counts: IndexMap<String, u64>,

    /// Sample response bodies by status code.
    pub response_samples: IndexMap<u16, String>,
}

impl Default for StatsSnapshot {
    fn default() -> Self {
        Self {
            requests: 0,
            success: 0,
            fail: 0,
            bytes: 0,
            inflight: 0,
            task_panics: 0,
            abandoned_at_drain: 0,
            dropped_scheduled: 0,
            dropped_results: 0,
            measurement_valid: true,
            rss_breach_mb: None,
            min_service_ms: 0.0,
            p50_service_ms: 0.0,
            p90_service_ms: 0.0,
            p95_service_ms: 0.0,
            p99_service_ms: 0.0,
            p999_service_ms: 0.0,
            max_service_ms: 0.0,
            mean_service_ms: 0.0,
            min_latency_ms: 0.0,
            p50_latency_ms: 0.0,
            p90_latency_ms: 0.0,
            p95_latency_ms: 0.0,
            p99_latency_ms: 0.0,
            p999_latency_ms: 0.0,
            max_latency_ms: 0.0,
            mean_latency_ms: 0.0,
            avg_queue_wait_ms: 0.0,
            status_codes: IndexMap::new(),
            error_counts: IndexMap::new(),
            response_samples: IndexMap::new(),
        }
    }
}
