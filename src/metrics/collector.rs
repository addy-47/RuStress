use crate::core::constants::{
    ERROR_KEY_OVERFLOW_LABEL, HTTP_STATUS_COUNT, HTTP_STATUS_MIN, MAX_SAMPLE_CHARS,
    MAX_TRACKED_ERROR_KEYS, TRUNCATION_MARKER,
};
use indexmap::IndexMap;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};

use crate::core::result::ExperimentResult;
use crate::core::snapshot::StatsSnapshot;
use crate::metrics::histogram::LatencyHistogram;

/// Thread-safe stats accumulator for load test metrics.
///
/// Uses atomic counters for the hot path (including a lock-free array for
/// HTTP status codes) and mutex-protected maps for error tracking and
/// samples. Every map has a bounded key space so that memory is a function
/// of configuration, not of request count.
pub(crate) struct StatsCollector {
    // Atomic counters — lock-free hot path.
    requests: AtomicU64,
    success: AtomicU64,
    fail: AtomicU64,
    bytes: AtomicU64,
    total_queue_wait_micros: AtomicU64,

    // Run counters — owned here so snapshot() is complete and never zeroed.
    inflight: AtomicI64,
    task_panics: AtomicU64,
    abandoned_at_drain: AtomicU64,
    /// Set once the drain-grace backstop expired. Measurement counters are
    /// frozen afterwards so every consumer of the final snapshot agrees.
    finalized: AtomicBool,
    dropped_scheduled: AtomicU64,
    dropped_results: AtomicU64,
    rss_breach_mb: AtomicU64,

    // Histograms — sharded with reused merge scratch buffers.
    service_time: LatencyHistogram,
    latency: LatencyHistogram,

    // HTTP status counts — lock-free array for 100..=599 (index = code - 100),
    // so the common case takes no lock at all. Codes outside that range
    // (script exit codes, boundary probes) fall back to a cold mutex map.
    http_status_counts: [AtomicU64; HTTP_STATUS_COUNT],
    other_status_codes: Mutex<IndexMap<u16, u64>>,

    // Maps — mutex-protected. Caps: error_counts holds at most
    // MAX_TRACKED_ERROR_KEYS named keys plus the (other) overflow bucket;
    // response_samples is keyed by u16 status (plus key 0 for error samples),
    // so distinct keys are bounded by the key type.
    error_counts: Mutex<IndexMap<String, u64>>,
    response_samples: Mutex<IndexMap<u16, String>>,

    // Sample-once gates for `response_samples`. Only the first captured
    // body per key is retained, so after that capture the hot path must
    // not pay the samples lock on every error result. The swap winner
    // inserts; later results for the same key skip the lock entirely.
    // The array covers real HTTP codes (index = code - 100), matching
    // `http_status_counts`. The single flag covers the error key (0).
    // Status codes at 400 or above but outside 100..=599 keep the cold
    // lock-and-`entry` path, so distinct codes each keep a first sample.
    sampled_status_codes: [AtomicBool; HTTP_STATUS_COUNT],
    sampled_error_response: AtomicBool,
}

impl StatsCollector {
    /// Create a new stats collector with zeroed counters.
    pub(crate) fn new() -> Self {
        Self {
            requests: AtomicU64::new(0),
            success: AtomicU64::new(0),
            fail: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            total_queue_wait_micros: AtomicU64::new(0),
            inflight: AtomicI64::new(0),
            task_panics: AtomicU64::new(0),
            abandoned_at_drain: AtomicU64::new(0),
            finalized: AtomicBool::new(false),
            dropped_scheduled: AtomicU64::new(0),
            dropped_results: AtomicU64::new(0),
            rss_breach_mb: AtomicU64::new(0),
            service_time: LatencyHistogram::new(),
            latency: LatencyHistogram::new(),
            http_status_counts: std::array::from_fn(|_| AtomicU64::new(0)),
            other_status_codes: Mutex::new(IndexMap::new()),
            error_counts: Mutex::new(IndexMap::new()),
            response_samples: Mutex::new(IndexMap::new()),
            sampled_status_codes: std::array::from_fn(|_| AtomicBool::new(false)),
            sampled_error_response: AtomicBool::new(false),
        }
    }

    /// Record a single completed request.
    ///
    /// This is the hot-path method called after every request completes. It
    /// takes the result struct rather than nine positional arguments so that
    /// adding a measurement cannot silently reorder call sites.
    ///
    /// Returns `false` when the run was already finalized: a late result from
    /// an abandoned task must not move totals after the final snapshot was
    /// frozen, or the dashboard, history entry, and `--out` export disagree.
    #[must_use]
    pub(crate) fn add(&self, result: &ExperimentResult) -> bool {
        if self.finalized.load(Ordering::Acquire) {
            return false;
        }
        let status_code = result.status;
        let error = result.error.as_deref();
        let response_body = result.response_body.as_deref();

        // Atomic counters — no lock needed. Success derives defensively: a
        // result carrying both the success flag and an error is a failure.
        self.requests.fetch_add(1, Ordering::Relaxed);
        if result.success && error.is_none() {
            self.success.fetch_add(1, Ordering::Relaxed);
        } else {
            self.fail.fetch_add(1, Ordering::Relaxed);
        }
        self.bytes
            .fetch_add(result.bytes.max(0) as u64, Ordering::Relaxed);
        self.total_queue_wait_micros
            .fetch_add(result.queue_wait.as_micros() as u64, Ordering::Relaxed);

        // Histograms — sharded, one shard lock each.
        self.service_time
            .record(result.service_time.as_micros() as u64);
        self.latency.record(result.latency.as_micros() as u64);

        // Maps.
        //
        // Status and error are recorded independently, not either/or. A
        // transport failure has no status (0) but does have an error; a
        // response that failed mid-body has BOTH a real observed status and an
        // error. Branching on one suppressed the other. Each guard drops
        // before the samples lock is taken, so locks never nest.
        if status_code != 0 {
            // Lock-free for real HTTP codes; the mutex map is the cold path
            // for script exit codes and any other out-of-range value.
            if (HTTP_STATUS_MIN..HTTP_STATUS_MIN + HTTP_STATUS_COUNT as u16).contains(&status_code)
            {
                let index = (status_code - HTTP_STATUS_MIN) as usize;
                self.http_status_counts[index].fetch_add(1, Ordering::Relaxed);
            } else {
                let mut codes = self.other_status_codes.lock();
                *codes.entry(status_code).or_insert(0) += 1;
            }

            if status_code >= 400
                && let Some(body) = response_body
            {
                // Swap the gate before locking. Only the first result for
                // a code pays the lock; later ones skip it entirely.
                if (HTTP_STATUS_MIN..HTTP_STATUS_MIN + HTTP_STATUS_COUNT as u16)
                    .contains(&status_code)
                {
                    let index = (status_code - HTTP_STATUS_MIN) as usize;
                    if !self.sampled_status_codes[index].swap(true, Ordering::Relaxed) {
                        let mut samples = self.response_samples.lock();
                        samples
                            .entry(status_code)
                            .or_insert_with(|| sample_of(body));
                    }
                } else {
                    let mut samples = self.response_samples.lock();
                    samples
                        .entry(status_code)
                        .or_insert_with(|| sample_of(body));
                }
            }
        }

        if let Some(err) = error {
            {
                let mut errors = self.error_counts.lock();
                record_bounded_error(&mut errors, err);
            }

            if let Some(body) = response_body
                && !self.sampled_error_response.swap(true, Ordering::Relaxed)
            {
                let mut samples = self.response_samples.lock();
                samples.entry(0).or_insert_with(|| sample_of(body));
            }
        }
        true
    }

    /// Count a request task that panicked.
    ///
    /// The task's result is never recorded, so this counter is the snapshot's
    /// admission that the totals under-report what happened.
    pub(crate) fn record_task_panic(&self) {
        self.task_panics.fetch_add(1, Ordering::Relaxed);
    }

    /// Freeze the measurement counters at drain-grace expiry.
    ///
    /// Records how many requests were still in flight and makes every later
    /// [`Self::add`] a no-op, so the live dashboard, the history entry, and the
    /// `--out` export all read one consistent final total. Idempotent: the
    /// first call wins and a later one cannot overwrite the recorded count.
    /// Returns the stored `abandoned_at_drain` value in every case, so the
    /// caller logs exactly what the snapshot will report.
    pub(crate) fn finalize(&self) -> u64 {
        if self.finalized.swap(true, Ordering::AcqRel) {
            return self.abandoned_at_drain.load(Ordering::Acquire);
        }
        let abandoned = self.inflight.load(Ordering::SeqCst).max(0) as u64;
        self.abandoned_at_drain.store(abandoned, Ordering::Release);
        abandoned
    }

    /// Whether the run's totals were frozen by the drain-grace backstop.
    pub(crate) fn is_finalized(&self) -> bool {
        self.finalized.load(Ordering::Acquire)
    }

    /// Count a request the scheduler admitted to the runtime.
    pub(crate) fn inc_inflight(&self) {
        self.inflight.fetch_add(1, Ordering::SeqCst);
    }

    /// Release one admitted request and return the remaining in-flight count.
    pub(crate) fn dec_inflight(&self) -> i64 {
        self.inflight.fetch_sub(1, Ordering::SeqCst) - 1
    }

    /// Current in-flight count.
    pub(crate) fn inflight_count(&self) -> i64 {
        self.inflight.load(Ordering::SeqCst)
    }

    /// Count shed requests in one atomic operation.
    pub(crate) fn record_scheduled_drops(&self, count: u64) {
        if count > 0 {
            self.dropped_scheduled.fetch_add(count, Ordering::Relaxed);
        }
    }

    /// Total scheduler-side drops for this run.
    pub(crate) fn dropped_scheduled_count(&self) -> u64 {
        self.dropped_scheduled.load(Ordering::Relaxed)
    }

    /// Count one result evicted from the retention ring.
    pub(crate) fn record_result_eviction(&self) {
        self.dropped_results.fetch_add(1, Ordering::Relaxed);
    }

    /// Record that the in-process RSS watchdog tripped at `observed_mb` MiB.
    pub(crate) fn record_rss_breach(&self, observed_mb: u64) {
        self.rss_breach_mb
            .store(observed_mb.max(1), Ordering::Release);
    }

    /// Observed RSS in MiB if the watchdog tripped (`None` otherwise).
    pub(crate) fn rss_breach_mb(&self) -> Option<u64> {
        let mb = self.rss_breach_mb.load(Ordering::Acquire);
        (mb > 0).then_some(mb)
    }

    /// Get a snapshot of current stats for the TUI.
    pub(crate) fn snapshot(&self) -> StatsSnapshot {
        let svc = self.service_time.snapshot_stats_ms();
        let lat = self.latency.snapshot_stats_ms();
        let dropped_scheduled = self.dropped_scheduled.load(Ordering::Relaxed);
        let rss_breach_mb = self.rss_breach_mb();
        StatsSnapshot {
            requests: self.requests.load(Ordering::Relaxed),
            success: self.success.load(Ordering::Relaxed),
            fail: self.fail.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            inflight: self.inflight.load(Ordering::SeqCst),
            task_panics: self.task_panics.load(Ordering::Relaxed),
            abandoned_at_drain: self.abandoned_at_drain.load(Ordering::Acquire),
            min_service_ms: svc.min_ms,
            p50_service_ms: svc.p50_ms,
            p90_service_ms: svc.p90_ms,
            p95_service_ms: svc.p95_ms,
            p99_service_ms: svc.p99_ms,
            p999_service_ms: svc.p999_ms,
            max_service_ms: svc.max_ms,
            mean_service_ms: svc.mean_ms,
            min_latency_ms: lat.min_ms,
            p50_latency_ms: lat.p50_ms,
            p90_latency_ms: lat.p90_ms,
            p95_latency_ms: lat.p95_ms,
            p99_latency_ms: lat.p99_ms,
            p999_latency_ms: lat.p999_ms,
            max_latency_ms: lat.max_ms,
            mean_latency_ms: lat.mean_ms,
            avg_queue_wait_ms: self.avg_queue_wait_ms(),
            dropped_scheduled,
            dropped_results: self.dropped_results.load(Ordering::Relaxed),
            measurement_valid: dropped_scheduled == 0 && rss_breach_mb.is_none(),
            rss_breach_mb,
            status_codes: self.status_codes_snapshot(),
            error_counts: self.error_counts.lock().clone(),
            response_samples: self.response_samples.lock().clone(),
        }
    }

    /// Materialise the status distribution from the lock-free counters,
    /// followed by the cold-fallback codes in their first_seen order.
    fn status_codes_snapshot(&self) -> IndexMap<u16, u64> {
        let mut codes = IndexMap::new();
        for (index, count) in self.http_status_counts.iter().enumerate() {
            let count = count.load(Ordering::Relaxed);
            if count > 0 {
                codes.insert(HTTP_STATUS_MIN + index as u16, count);
            }
        }
        for (code, count) in self.other_status_codes.lock().iter() {
            codes.insert(*code, *count);
        }
        codes
    }

    /// Average queue wait time in milliseconds.
    pub(crate) fn avg_queue_wait_ms(&self) -> f64 {
        let total_micros = self.total_queue_wait_micros.load(Ordering::Relaxed);
        let count = self.requests.load(Ordering::Relaxed);
        if count == 0 {
            return 0.0;
        }
        (total_micros as f64 / count as f64) / 1000.0
    }
}

impl Default for StatsCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// Truncate a captured body to a diagnostic-sized sample, marking truncation.
fn sample_of(body: &str) -> String {
    if body.chars().count() <= MAX_SAMPLE_CHARS {
        return body.to_string();
    }
    let mut sample: String = body.chars().take(MAX_SAMPLE_CHARS).collect();
    sample.push_str(TRUNCATION_MARKER);
    sample
}

/// Map an error message onto a bounded key space.
///
/// Error text originates from remote servers and network stacks, so its
/// cardinality is target-controlled. A target returning a unique error string
/// per request would otherwise grow `error_counts` without limit. Once the
/// tracked key budget is spent, unseen errors fold into a single overflow
/// bucket; already-tracked errors keep incrementing their own key.
fn record_bounded_error(errors: &mut IndexMap<String, u64>, err: &str) {
    // A tracked key is found by borrow, so the steady state allocates
    // nothing; the error string is cloned only when a new key is inserted.
    if let Some(count) = errors.get_mut(err) {
        *count += 1;
    } else if errors.len() < MAX_TRACKED_ERROR_KEYS {
        errors.insert(err.to_string(), 1);
    } else if let Some(count) = errors.get_mut(ERROR_KEY_OVERFLOW_LABEL) {
        *count += 1;
    } else {
        errors.insert(ERROR_KEY_OVERFLOW_LABEL.to_string(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::constants::{MAX_CAPTURED_BODY_BYTES, RESULT_RING_CAPACITY};
    use chrono::Utc;
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    /// Build a result for collector assertions.
    fn result(status: u16, success: bool) -> ExperimentResult {
        ExperimentResult {
            timestamp: Utc::now(),
            latency: Duration::from_millis(11),
            service_time: Duration::from_millis(10),
            queue_wait: Duration::from_millis(1),
            status,
            success,
            bytes: 1024,
            user_id: "u".into(),
            query: "custom".into(),
            error: None,
            response_body: None,
        }
    }

    /// Build a transport-failure result carrying `message`.
    fn error_result(message: &str) -> ExperimentResult {
        let mut r = result(0, false);
        r.error = Some(message.to_string());
        r
    }

    #[test]
    fn new_collector_reports_zeroed_counters() {
        let snap = StatsCollector::new().snapshot();
        assert_eq!(snap.requests, 0);
        assert_eq!(snap.success, 0);
        assert_eq!(snap.fail, 0);
        assert_eq!(snap.bytes, 0);
    }

    #[test]
    fn success_increments_success_counter_and_status_map() {
        let collector = StatsCollector::new();
        let _ = collector.add(&result(200, true));

        let snap = collector.snapshot();
        assert_eq!(snap.requests, 1);
        assert_eq!(snap.success, 1);
        assert_eq!(snap.fail, 0);
        assert_eq!(snap.bytes, 1024);
        assert_eq!(snap.status_codes.get(&200), Some(&1));
    }

    #[test]
    fn failure_increments_fail_counter_and_error_map() {
        let collector = StatsCollector::new();
        let mut r = result(500, false);
        r.error = Some("connection refused".into());

        let _ = collector.add(&r);

        let snap = collector.snapshot();
        assert_eq!(snap.fail, 1);
        assert_eq!(snap.success, 0);
        assert_eq!(snap.error_counts.get("connection refused"), Some(&1));
    }

    #[test]
    fn transport_errors_do_not_pollute_status_code_map() {
        let collector = StatsCollector::new();
        // A transport failure never reached the wire, so it has no status.
        let mut r = result(0, false);
        r.error = Some("connection refused".into());

        let _ = collector.add(&r);

        assert!(
            collector.snapshot().status_codes.is_empty(),
            "a transport error has no status code and must not be recorded as one"
        );
    }

    #[test]
    fn a_mid_body_error_keeps_its_observed_status() {
        let collector = StatsCollector::new();
        // 200 headers, then the body stream failed: the status is real and
        // observed, so it belongs in the distribution.
        let mut r = result(200, false);
        r.error = Some("body stream closed".into());

        let _ = collector.add(&r);

        let snap = collector.snapshot();
        assert_eq!(snap.status_codes.get(&200), Some(&1));
        assert_eq!(snap.error_counts.get("body stream closed"), Some(&1));
        assert_eq!(snap.fail, 1);
    }

    #[test]
    fn status_codes_accumulate_per_code() {
        let collector = StatsCollector::new();
        let _ = collector.add(&result(200, true));
        let _ = collector.add(&result(200, true));
        let _ = collector.add(&result(404, true));

        let snap = collector.snapshot();
        assert_eq!(snap.status_codes.get(&200), Some(&2));
        assert_eq!(snap.status_codes.get(&404), Some(&1));
    }

    #[test]
    fn error_body_sample_is_length_capped() {
        let collector = StatsCollector::new();
        let mut r = result(500, false);
        r.error = Some("internal".into());
        r.response_body = Some("x".repeat(5_000));

        let _ = collector.add(&r);

        let snap = collector.snapshot();
        let sample = snap.response_samples.get(&0).unwrap();
        assert!(
            sample.ends_with(TRUNCATION_MARKER),
            "a truncated sample must carry the marker"
        );
        assert_eq!(
            sample.chars().count(),
            MAX_SAMPLE_CHARS + TRUNCATION_MARKER.chars().count()
        );
    }

    #[test]
    fn a_success_flag_with_an_error_counts_as_failure() {
        let collector = StatsCollector::new();
        let mut r = result(200, true);
        r.error = Some("body stream closed".into());

        let _ = collector.add(&r);

        let snap = collector.snapshot();
        assert_eq!(snap.success, 0);
        assert_eq!(snap.fail, 1);
        assert_eq!(snap.error_counts.get("body stream closed"), Some(&1));
    }

    #[test]
    fn snapshot_reports_run_counters_and_validity() {
        let collector = StatsCollector::new();
        assert!(collector.snapshot().measurement_valid);

        collector.inc_inflight();
        collector.record_scheduled_drops(3);
        collector.record_result_eviction();

        let snap = collector.snapshot();
        assert_eq!(snap.inflight, 1);
        assert_eq!(snap.dropped_scheduled, 3);
        assert_eq!(snap.dropped_results, 1);
        assert!(!snap.measurement_valid);
    }

    #[test]
    fn avg_queue_wait_divides_by_request_count() {
        let collector = StatsCollector::new();
        for _ in 0..10 {
            let mut r = result(200, true);
            r.queue_wait = Duration::from_millis(1);
            let _ = collector.add(&r);
        }

        assert!((collector.avg_queue_wait_ms() - 1.0).abs() < 0.01);
    }

    #[test]
    fn avg_queue_wait_is_zero_with_no_requests() {
        assert_eq!(StatsCollector::new().avg_queue_wait_ms(), 0.0);
    }

    #[test]
    fn error_key_space_is_bounded_under_unique_errors() {
        let collector = StatsCollector::new();
        let total = MAX_TRACKED_ERROR_KEYS * 50;
        for i in 0..total {
            let mut r = result(0, false);
            r.error = Some(format!("unique-error-{i}"));
            let _ = collector.add(&r);
        }

        let errors = collector.snapshot().error_counts;
        assert_eq!(
            errors.len(),
            MAX_TRACKED_ERROR_KEYS + 1,
            "error map must cap at the budget plus the overflow bucket"
        );
        let overflow = (total - MAX_TRACKED_ERROR_KEYS) as u64;
        assert_eq!(errors.get(ERROR_KEY_OVERFLOW_LABEL), Some(&overflow));
    }

    #[test]
    fn tracked_error_keeps_incrementing_after_budget_spent() {
        let collector = StatsCollector::new();
        for i in 0..(MAX_TRACKED_ERROR_KEYS + 10) {
            let mut r = result(0, false);
            r.error = Some(format!("unique-{i}"));
            let _ = collector.add(&r);
        }

        let mut repeat = result(0, false);
        repeat.error = Some("unique-0".into());
        let _ = collector.add(&repeat);
        let _ = collector.add(&repeat);

        assert_eq!(collector.snapshot().error_counts.get("unique-0"), Some(&3));
    }

    #[test]
    fn concurrent_recording_is_lossless() {
        let collector = Arc::new(StatsCollector::new());
        let threads = 16;
        let per_thread = 2_000;

        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let c = Arc::clone(&collector);
                thread::spawn(move || {
                    for _ in 0..per_thread {
                        let _ = c.add(&result(200, true));
                    }
                })
            })
            .collect();

        for h in handles {
            h.join().unwrap();
        }

        let snap = collector.snapshot();
        assert_eq!(snap.requests, (threads * per_thread) as u64);
        let expected = (threads * per_thread) as u64;
        assert_eq!(snap.success, (threads * per_thread) as u64);
        assert_eq!(snap.fail, 0);
        assert_eq!(snap.status_codes.get(&200), Some(&expected));
    }

    #[test]
    fn histogram_records_into_service_time() {
        let collector = StatsCollector::new();
        for _ in 0..100 {
            let mut r = result(200, true);
            r.service_time = Duration::from_millis(10);
            let _ = collector.add(&r);
        }

        let snap = collector.snapshot();
        assert!(snap.p50_service_ms >= 9.0 && snap.p50_service_ms <= 11.0);
        assert!(snap.max_service_ms >= 9.0);
    }

    #[test]
    fn retention_capacity_constant_is_sane() {
        assert_ne!(
            RESULT_RING_CAPACITY, 0,
            "a zero-capacity ring would discard every result"
        );
    }

    #[test]
    fn exactly_the_key_budget_opens_no_overflow_bucket() {
        let collector = StatsCollector::new();
        for i in 0..MAX_TRACKED_ERROR_KEYS {
            let _ = collector.add(&error_result(&format!("err-{i}")));
        }

        let errors = collector.snapshot().error_counts;
        assert_eq!(
            errors.len(),
            MAX_TRACKED_ERROR_KEYS,
            "the budget is a ceiling, not a target: filling it exactly must not \
             spill into the overflow bucket"
        );
        assert!(
            !errors.contains_key(ERROR_KEY_OVERFLOW_LABEL),
            "an overflow bucket that exists while unused is a key an operator \
             could mistake for a real error class: {errors:?}"
        );
    }

    #[test]
    fn one_error_past_the_key_budget_lands_in_the_overflow_bucket() {
        let collector = StatsCollector::new();
        for i in 0..=MAX_TRACKED_ERROR_KEYS {
            let _ = collector.add(&error_result(&format!("err-{i}")));
        }

        let errors = collector.snapshot().error_counts;
        assert_eq!(errors.len(), MAX_TRACKED_ERROR_KEYS + 1);
        assert_eq!(
            errors.get(ERROR_KEY_OVERFLOW_LABEL),
            Some(&1),
            "exactly one error is past the budget, so the bucket must hold exactly one"
        );
        assert_eq!(
            errors.get("err-0"),
            Some(&1),
            "the in-budget key is unaffected"
        );
    }

    #[test]
    fn the_overflow_bucket_accumulates_rather_than_replacing() {
        let collector = StatsCollector::new();
        for i in 0..MAX_TRACKED_ERROR_KEYS {
            let _ = collector.add(&error_result(&format!("err-{i}")));
        }
        assert!(
            !collector
                .snapshot()
                .error_counts
                .contains_key(ERROR_KEY_OVERFLOW_LABEL),
            "the bucket must start empty once the budget is exactly full"
        );

        for i in 0..100 {
            let _ = collector.add(&error_result(&format!("later-{i}")));
        }

        assert_eq!(
            collector
                .snapshot()
                .error_counts
                .get(ERROR_KEY_OVERFLOW_LABEL),
            Some(&100),
            "each folded error must add to the same bucket, not reset it"
        );
    }

    #[test]
    fn a_captured_body_does_not_change_the_error_key() {
        let collector = StatsCollector::new();
        let mut with_body = error_result("connection refused");
        with_body.response_body = Some("x".repeat(MAX_CAPTURED_BODY_BYTES));

        let _ = collector.add(&error_result("connection refused"));
        let _ = collector.add(&with_body);

        let errors = collector.snapshot().error_counts;
        assert_eq!(errors.len(), 1, "the same error must not become two keys");
        assert_eq!(errors.get("connection refused"), Some(&2));
    }

    #[test]
    fn bytes_counter_clamps_a_negative_result() {
        let collector = StatsCollector::new();
        let mut r = result(200, true);
        r.bytes = -5_000;
        let _ = collector.add(&r);

        assert_eq!(
            collector.snapshot().bytes,
            0,
            "a negative byte count must not be added, or the throughput figure \
             under-reports in a way nobody can explain"
        );
    }

    #[test]
    fn finalize_freezes_totals_and_captures_abandoned_inflight() {
        let collector = StatsCollector::new();
        let _ = collector.add(&result(200, true));
        collector.inc_inflight();
        collector.inc_inflight();

        let abandoned = collector.finalize();
        assert_eq!(
            abandoned, 2,
            "finalize must return the value it stored for the log and the snapshot"
        );

        assert!(
            !collector.add(&result(500, false)),
            "a late result after finalize must be refused"
        );
        let snap = collector.snapshot();
        assert_eq!(snap.requests, 1, "late adds must not move totals");
        assert_eq!(snap.success, 1);
        assert_eq!(snap.fail, 0);
        assert_eq!(snap.bytes, 1024);
        assert_eq!(
            snap.abandoned_at_drain, 2,
            "the remaining in-flight work at finalize is the abandoned count"
        );

        collector.dec_inflight();
        assert_eq!(
            collector.finalize(),
            2,
            "a second finalize returns the first recorded count, never a new sample"
        );
        assert_eq!(
            collector.snapshot().abandoned_at_drain,
            2,
            "a second finalize must not overwrite the first recorded count"
        );
    }

    #[test]
    fn task_panics_are_counted_in_the_snapshot() {
        let collector = StatsCollector::new();
        collector.record_task_panic();
        collector.record_task_panic();
        assert_eq!(collector.snapshot().task_panics, 2);
    }
}
