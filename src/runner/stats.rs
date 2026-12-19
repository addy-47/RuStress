use std::sync::Arc;

use tokio::sync::{Notify, mpsc};

use crate::core::result::ExperimentResult;
use crate::core::snapshot::StatsSnapshot;
use crate::metrics::StatsCollector;
use crate::runner::result_log::ResultLog;

/// Shared, thread-safe metric state for a single load run.
///
/// Aggregate counters live in `StatsCollector`. Per-request results are
/// retained in a fixed-capacity [`ResultLog`] only when retention was
/// requested at construction (exporting runs); otherwise `record` pays no
/// ring lock and no clone per request. The log is a private field: letting
/// callers push or clear it directly would desync the collector-owned
/// eviction count in snapshots.
pub struct RunStats {
    pub(crate) collector: Arc<StatsCollector>,
    results: Option<ResultLog>,
    updates: mpsc::Sender<StatsSnapshot>,
    drain_notify: Notify,
}

impl RunStats {
    /// Stats with no per-request retention: the headless/TUI default, where
    /// nothing exports samples and the ring would be pure hot-path cost.
    pub fn new(updates: mpsc::Sender<StatsSnapshot>) -> Self {
        Self::with_retention(updates, false)
    }

    /// Stats retaining per-request results for export when `retain` is true.
    ///
    /// This is the explicit seam for library embedders that need the sample
    /// ring without going through a `Config` export prefix.
    pub fn with_retention(updates: mpsc::Sender<StatsSnapshot>, retain: bool) -> Self {
        Self {
            collector: Arc::new(StatsCollector::new()),
            results: retain.then(ResultLog::default),
            updates,
            drain_notify: Notify::new(),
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
        if self.collector.dec_inflight() == 0 {
            self.drain_notify.notify_waiters();
        }
    }

    /// Wait until all in-flight requests have completed (lost-wakeup-free).
    pub(crate) async fn wait_drained(&self) {
        loop {
            let notified = self.drain_notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.collector.inflight_count() == 0 {
                return;
            }
            notified.await;
        }
    }

    /// Record that a request task panicked (its result was never counted).
    pub fn record_task_panic(&self) {
        self.collector.record_task_panic();
    }

    /// Freeze the run's totals after the drain-grace backstop expired.
    ///
    /// Later results are ignored by the collector and by [`Self::record`], so
    /// every consumer of the final snapshot reads the same totals. Returns the
    /// stored `abandoned_at_drain` count.
    pub fn finalize_drain(&self) -> u64 {
        self.collector.finalize()
    }

    /// Whether the run's totals were frozen by the drain-grace backstop.
    pub fn is_finalized(&self) -> bool {
        self.collector.is_finalized()
    }

    /// Whether per-request result retention is enabled for this run.
    pub fn retains_results(&self) -> bool {
        self.results.is_some()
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

    /// Record that the in-process RSS watchdog tripped at `observed_mb` MiB.
    /// Once recorded, `snapshot().measurement_valid` becomes `false`.
    pub fn record_rss_breach(&self, observed_mb: u64) {
        self.collector.record_rss_breach(observed_mb);
    }

    /// Observed RSS in MiB if the watchdog tripped (`None` otherwise).
    pub fn rss_breach_mb(&self) -> Option<u64> {
        self.collector.rss_breach_mb()
    }

    /// Fold a completed request into the aggregate counters, and into the
    /// retention ring when one was requested. With retention off this takes
    /// no ring lock and clones nothing.
    ///
    /// A result arriving after the drain-grace backstop finalized the run is
    /// dropped whole: counting it in the ring but not the totals (or the
    /// reverse) would make the export disagree with the summary.
    pub fn record(&self, result: ExperimentResult) {
        if !self.collector.add(&result) {
            return;
        }
        if let Some(results) = &self.results
            && results.push(result)
        {
            self.collector.record_result_eviction();
        }
    }

    /// Build a snapshot for the TUI from the single snapshot owner.
    pub fn snapshot(&self) -> StatsSnapshot {
        self.collector.snapshot()
    }

    /// Retained per-request results, oldest first. Empty when retention was
    /// not requested at construction.
    pub fn get_results(&self) -> Vec<ExperimentResult> {
        match &self.results {
            Some(results) => results.to_vec(),
            None => Vec::new(),
        }
    }

    /// Drain and return retained per-request results without cloning them.
    pub fn take_results(&self) -> Vec<ExperimentResult> {
        match &self.results {
            Some(results) => results.drain_vec(),
            None => Vec::new(),
        }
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

/// Counts a request task that unwound, so a detached task's panic is visible.
///
/// A detached task's `JoinHandle` is dropped, so nothing observes its panic
/// and its result is silently lost. This guard runs on every exit path and,
/// during an unwind, increments `task_panics` before the paired
/// [`InflightGuard`] releases the drain barrier. It holds only an `Arc`, so it
/// allocates nothing on the hot path.
pub struct TaskPanicGuard {
    stats: Arc<RunStats>,
}

impl TaskPanicGuard {
    pub fn new(stats: &Arc<RunStats>) -> Self {
        Self {
            stats: Arc::clone(stats),
        }
    }
}

impl Drop for TaskPanicGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            tracing::error!("request task panicked; its result was not recorded");
            self.stats.record_task_panic();
        }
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

    fn retaining_stats() -> Arc<RunStats> {
        let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
        Arc::new(RunStats::with_retention(tx, true))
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
    fn panic_guard_counts_a_panicking_task_and_releases_inflight() {
        let s = stats();
        let result = std::panic::catch_unwind(panic::AssertUnwindSafe(|| {
            let _admitted = InflightGuard::admit(&s);
            let _panic = TaskPanicGuard::new(&s);
            panic!("request task blew up");
        }));
        assert!(result.is_err());
        assert_eq!(
            s.inflight_count(),
            0,
            "the panic guard must not disturb the drain-barrier release"
        );
        assert_eq!(
            s.snapshot().task_panics,
            1,
            "a detached task's panic must be counted, not silently lost"
        );
    }

    #[test]
    fn panic_guard_stays_silent_on_a_clean_task() {
        let s = stats();
        {
            let _panic = TaskPanicGuard::new(&s);
        }
        assert_eq!(s.snapshot().task_panics, 0);
    }

    #[test]
    fn snapshot_reports_drops_and_evictions() {
        let s = retaining_stats();
        s.record_scheduled_drop();
        s.record_scheduled_drop();

        for i in 0..(RESULT_RING_CAPACITY + 5) {
            s.record(sample(i as u16));
        }

        let snap = s.snapshot();
        assert_eq!(snap.dropped_scheduled, 2);
        assert_eq!(snap.dropped_results, 5);
        assert_eq!(snap.requests, (RESULT_RING_CAPACITY + 5) as u64);
        assert_eq!(s.get_results().len(), RESULT_RING_CAPACITY);
    }

    #[test]
    fn without_retention_nothing_is_stored_and_nothing_evicts() {
        let s = stats();
        for i in 0..(RESULT_RING_CAPACITY + 5) {
            s.record(sample(i as u16));
        }

        let snap = s.snapshot();
        assert_eq!(snap.requests, (RESULT_RING_CAPACITY + 5) as u64);
        assert_eq!(snap.dropped_results, 0);
        assert!(s.get_results().is_empty());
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
