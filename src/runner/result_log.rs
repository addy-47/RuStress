use parking_lot::Mutex;
use std::collections::VecDeque;

use crate::core::constants::RESULT_RING_CAPACITY;
use crate::core::result::ExperimentResult;

/// Fixed-capacity, overwrite-oldest log of per-request results.
///
/// Retained results exist solely so that CSV/JSON report export has samples to
/// write. Aggregate accuracy is owned by `crate::metrics::StatsCollector`,
/// which is unbounded-count but O(1) in memory. This buffer deliberately trades
/// report completeness for a hard memory ceiling: resident memory is a function
/// of `capacity`, never of how many requests were executed.
///
/// A run that executes more requests than `capacity` reports
/// [`ResultLog::dropped_from_front`] so callers can state the truncation
/// rather than silently emitting a partial report. That count is derived
/// (`total_pushed - retained`), never stored: the authoritative eviction
/// count for a run lives in the stats collector, which counts the `true`
/// return of [`ResultLog::push`] at record time — one counting site, so a
/// `clear()` on the ring alone can never desync a snapshot.
pub struct ResultLog {
    inner: Mutex<Inner>,
    capacity: usize,
}

struct Inner {
    buf: VecDeque<ExperimentResult>,
    /// Total results ever pushed since construction or the last `clear()`.
    /// Evictions are derived from this minus what is still retained.
    total_pushed: u64,
}

impl ResultLog {
    /// Create a log retaining at most `capacity` results.
    pub fn new(capacity: usize) -> Self {
        Self {
            inner: Mutex::new(Inner {
                buf: VecDeque::with_capacity(capacity.min(1_024)),
                total_pushed: 0,
            }),
            capacity: capacity.max(1),
        }
    }

    /// Append a result, evicting the oldest entry when at capacity.
    ///
    /// Returns true when an entry was evicted, so the snapshot owner can
    /// count the eviction at the moment it happens.
    pub fn push(&self, result: ExperimentResult) -> bool {
        let mut inner = self.inner.lock();
        let evicted = inner.buf.len() == self.capacity;
        if evicted {
            inner.buf.pop_front();
        }
        inner.buf.push_back(result);
        inner.total_pushed += 1;
        evicted
    }

    /// Copy the retained results, oldest first.
    pub fn to_vec(&self) -> Vec<ExperimentResult> {
        self.inner.lock().buf.iter().cloned().collect()
    }

    /// Drain and return the retained results, oldest first, without cloning.
    pub fn drain_vec(&self) -> Vec<ExperimentResult> {
        let mut inner = self.inner.lock();
        inner.total_pushed = 0;
        // `From<VecDeque<T>> for Vec<T>` is guaranteed not to reallocate
        // (std 1.10+): it moves the buffer, instead of pinning the deque's
        // capacity and allocating a second buffer for the export.
        let buf = std::mem::take(&mut inner.buf);
        Vec::from(buf)
    }

    /// Number of results currently retained.
    pub fn len(&self) -> usize {
        self.inner.lock().buf.len()
    }

    /// Whether no results are retained.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Configured retention capacity.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Number of results evicted because the buffer was full, derived as
    /// pushed minus retained. This is a convenience for direct ring users;
    /// run snapshots count evictions at the collector via `push`'s return.
    pub fn dropped_from_front(&self) -> u64 {
        let inner = self.inner.lock();
        inner.total_pushed - inner.buf.len() as u64
    }

    /// Discard all retained results and reset the derived drop count.
    pub fn clear(&self) {
        let mut inner = self.inner.lock();
        inner.buf.clear();
        inner.total_pushed = 0;
    }
}

impl Default for ResultLog {
    fn default() -> Self {
        Self::new(RESULT_RING_CAPACITY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::result::ExperimentResult;
    use chrono::Utc;
    use std::time::Duration;

    fn result(status: u16) -> ExperimentResult {
        ExperimentResult {
            timestamp: Utc::now(),
            latency: Duration::from_millis(1),
            service_time: Duration::from_millis(1),
            queue_wait: Duration::ZERO,
            status,
            success: status < 400,
            bytes: 0,
            user_id: "u".into(),
            query: "custom".into(),
            error: None,
            response_body: None,
        }
    }

    #[test]
    fn empty_log_reports_empty() {
        let log = ResultLog::new(8);
        assert!(log.is_empty());
        assert_eq!(log.len(), 0);
        assert_eq!(log.dropped_from_front(), 0);
    }

    #[test]
    fn retains_up_to_capacity_without_dropping() {
        let log = ResultLog::new(4);
        for i in 0..4 {
            log.push(result(200 + i as u16));
        }
        assert_eq!(log.len(), 4);
        assert_eq!(log.dropped_from_front(), 0);
    }

    #[test]
    fn drain_reuses_the_ring_allocation() {
        let log = ResultLog::new(4);
        for i in 0..4 {
            log.push(result(200 + i as u16));
        }
        let ptr = log.inner.lock().buf.as_slices().0.as_ptr();
        let out = log.drain_vec();
        assert_eq!(out.len(), 4);
        assert_eq!(
            out.as_ptr(),
            ptr,
            "drain must move the deque buffer, not pin it and allocate a second"
        );
    }

    #[test]
    fn evicts_oldest_and_counts_drops_at_capacity() {
        let log = ResultLog::new(3);
        let evictions = (0..10)
            .map(|i| log.push(result(200 + i as u16)))
            .filter(|evicted| *evicted)
            .count();
        assert_eq!(log.len(), 3, "buffer must never exceed capacity");
        assert_eq!(evictions, 7, "push must report each eviction to its caller");
        assert_eq!(log.dropped_from_front(), 7);
    }

    #[test]
    fn retains_most_recent_results_after_eviction() {
        let log = ResultLog::new(3);
        for i in 0..10 {
            log.push(result(200 + i as u16));
        }
        let retained = log.to_vec();
        let statuses: Vec<u16> = retained.iter().map(|r| r.status).collect();
        assert_eq!(
            statuses,
            vec![207, 208, 209],
            "must keep newest, drop oldest"
        );
    }

    #[test]
    fn memory_is_bounded_under_sustained_load() {
        let log = ResultLog::new(16);
        let evictions = (0..100_000)
            .map(|i| log.push(result(200 + (i % 100) as u16)))
            .filter(|evicted| *evicted)
            .count();
        assert_eq!(log.len(), 16);
        assert_eq!(log.capacity(), 16);
        assert_eq!(evictions, 99_984);
        assert_eq!(log.dropped_from_front(), 99_984);
    }

    #[test]
    fn clear_resets_buffer_and_drop_count() {
        let log = ResultLog::new(2);
        for i in 0..5 {
            log.push(result(200 + i as u16));
        }
        log.clear();
        assert!(log.is_empty());
        assert_eq!(log.dropped_from_front(), 0);
    }

    #[test]
    fn capacity_is_at_least_one() {
        let log = ResultLog::new(0);
        log.push(result(200));
        assert_eq!(
            log.len(),
            1,
            "zero capacity must not panic or drop everything"
        );
    }

    #[test]
    fn zero_capacity_retains_one_and_counts_every_eviction() {
        let log = ResultLog::new(0);
        let evictions = (0..5)
            .map(|_| log.push(result(200)))
            .filter(|evicted| *evicted)
            .count();
        assert_eq!(log.len(), 1);
        assert_eq!(log.capacity(), 1);
        assert_eq!(
            evictions, 4,
            "a zero-capacity request must still account for what it discarded, \
             or the report writer is told a partial view is a complete one"
        );
        assert_eq!(log.dropped_from_front(), 4);
    }

    #[test]
    fn capacity_beyond_the_initial_allocation_grows_without_dropping() {
        // The buffer is pre-sized to 1,024 slots regardless of a larger
        // capacity, so this exercises the growth path against the capacity the
        // caller actually asked for.
        let log = ResultLog::new(2_000);
        for i in 0..2_000 {
            log.push(result(200 + (i % 100) as u16));
        }
        assert_eq!(
            log.len(),
            2_000,
            "a capacity above 1,024 must still be honoured"
        );
        assert_eq!(log.dropped_from_front(), 0);
    }

    #[test]
    fn a_fresh_log_copies_to_an_empty_vec() {
        assert!(ResultLog::new(4).to_vec().is_empty());
    }
}
