use std::sync::Arc;

use tokio::sync::mpsc;

use crate::core::result::ExperimentResult;
use crate::core::snapshot::StatsSnapshot;
use crate::metrics::StatsCollector;
use crate::runner::result_log::ResultLog;

/// Shared, thread-safe metric state for a single load run.
///
/// Aggregate counters live in [`StatsCollector`]. Per-request results live in a
/// fixed-capacity [`ResultLog`], so total memory is bounded by the configured
/// retention capacity regardless of how many requests execute.
pub struct RunStats {
    pub(crate) collector: Arc<StatsCollector>,
    pub results: ResultLog,
    updates: mpsc::Sender<StatsSnapshot>,
}

impl RunStats {
    pub fn new(updates: mpsc::Sender<StatsSnapshot>) -> Self {
        Self {
            collector: Arc::new(StatsCollector::new()),
            results: ResultLog::default(),
            updates,
        }
    }

    /// Count a request the scheduler admitted to the runtime.
    ///
    /// This is incremented at *dispatch* time, not when the request task
    /// begins executing. Counting at task start would make queued tasks
    /// invisible to the drain barrier, and the run would abandon them.
    pub fn inc_inflight(&self) {
        self.collector.inc_inflight();
    }

    pub fn dec_inflight(&self) {
        self.collector.dec_inflight();
    }

    pub fn inflight_count(&self) -> i64 {
        self.collector.inflight_count()
    }

    /// Count a request the scheduler could not dispatch due to saturation.
    pub fn record_scheduled_drop(&self) {
        self.record_scheduled_drops(1);
    }

    /// Count `count` shed requests in a single atomic operation.
    ///
    /// A batched add matters when resynchronising the schedule: the number of
    /// skipped slots is `elapsed / period`, which reaches millions at high
    /// RPS, and one `fetch_add` per slot would spin on the scheduler task
    /// itself — manufacturing the very slip it is accounting for.
    pub fn record_scheduled_drops(&self, count: u64) {
        self.collector.record_scheduled_drops(count);
    }

    /// Total scheduler-side drops for this run.
    pub fn dropped_scheduled_count(&self) -> u64 {
        self.collector.dropped_scheduled_count()
    }

    /// Fold a completed request into both aggregate counters and the result log.
    pub fn record(&self, result: ExperimentResult) {
        self.collector.add(&result);
        if self.results.push(result) {
            self.collector.record_result_eviction();
        }
    }

    /// Build a snapshot for the TUI from the single snapshot owner.
    pub fn snapshot(&self) -> StatsSnapshot {
        self.collector.snapshot()
    }

    /// Retained per-request results, oldest first.
    pub fn get_results(&self) -> Vec<ExperimentResult> {
        self.results.to_vec()
    }

    /// Emit a snapshot to the UI channel.
    /// Publish a progress frame, dropping it if the consumer is behind.
    ///
    /// `try_send` rather than `send`: awaiting here would apply backpressure to
    /// the engine's ticker for the sake of a display hint, and a full channel
    /// means the consumer has newer-or-equal information than this frame
    /// anyway. A dropped frame never loses a measurement, because the final
    /// summary reads the counters directly rather than trusting these frames.
    pub fn publish_snapshot(&self) {
        let _ = self.updates.try_send(self.snapshot());
    }
}

/// Decrements the in-flight count when dropped.
///
/// Inflight accounting must release on every exit path — completion, early
/// return, or panic — or the drain barrier waits forever. A `Drop` guard is the
/// only construct that guarantees all three.
pub struct InflightGuard {
    stats: Arc<RunStats>,
}

impl InflightGuard {
    /// Admit one unit of work and return the guard that releases it.
    pub fn admit(stats: &Arc<RunStats>) -> Self {
        stats.inc_inflight();
        Self {
            stats: Arc::clone(stats),
        }
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.stats.dec_inflight();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::constants::{RESULT_RING_CAPACITY, STATS_CHANNEL_CAPACITY};
    use std::panic;

    fn stats() -> Arc<RunStats> {
        let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
        Arc::new(RunStats::new(tx))
    }

    #[test]
    fn inflight_returns_to_zero_when_guards_drop() {
        let s = stats();
        {
            let _a = InflightGuard::admit(&s);
            let _b = InflightGuard::admit(&s);
            assert_eq!(s.inflight_count(), 2);
        }
        assert_eq!(s.inflight_count(), 0);
    }

    #[test]
    fn guard_releases_on_panic() {
        let s = stats();
        let result = std::panic::catch_unwind(panic::AssertUnwindSafe(|| {
            let _guard = InflightGuard::admit(&s);
            panic!("request task blew up");
        }));
        assert!(result.is_err());
        assert_eq!(
            s.inflight_count(),
            0,
            "a panicking request must not wedge the drain barrier forever"
        );
    }

    #[test]
    fn snapshot_reports_drops_and_evictions() {
        let s = stats();
        s.record_scheduled_drop();
        s.record_scheduled_drop();

        for i in 0..(RESULT_RING_CAPACITY + 5) {
            s.record(sample(i as u16));
        }

        let snap = s.snapshot();
        assert_eq!(snap.dropped_scheduled, 2);
        assert_eq!(snap.dropped_results, 5);
        assert_eq!(snap.requests, (RESULT_RING_CAPACITY + 5) as u64);
    }

    fn sample(status: u16) -> ExperimentResult {
        ExperimentResult {
            timestamp: chrono::Utc::now(),
            latency: std::time::Duration::from_millis(1),
            service_time: std::time::Duration::from_millis(1),
            queue_wait: std::time::Duration::ZERO,
            status,
            success: status < 400,
            bytes: 0,
            user_id: "u".into(),
            query: "custom".into(),
            error: None,
            response_body: None,
        }
    }
}
