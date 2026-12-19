use crate::core::constants::{
    HISTOGRAM_HIGH_US, HISTOGRAM_LOW_US, HISTOGRAM_SHARDS, HISTOGRAM_SIGFIGS,
};
use hdrhistogram::Histogram;
use parking_lot::Mutex;
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Next shard index handed to a thread on its first record.
static NEXT_SHARD: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// This thread's shard, assigned once from [`NEXT_SHARD`].
    ///
    /// A thread-local pick costs one cell read per record: no hashing, and no
    /// shared atomic to bounce between cores on the hot path (a global
    /// round-robin counter would). Threads are tokio workers; a task that
    /// migrates workers simply records into that worker's shard, which is
    /// correct because shards are merged by summing counts.
    static SHARD_INDEX: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The calling thread's shard index, assigned on first use.
fn shard_index() -> usize {
    SHARD_INDEX.with(|slot| {
        slot.get().unwrap_or_else(|| {
            let index = NEXT_SHARD.fetch_add(1, Ordering::Relaxed) % HISTOGRAM_SHARDS;
            slot.set(Some(index));
            index
        })
    })
}

/// One histogram shard, padded to a full cache line.
///
/// Threads record into different shards. Without padding, neighbouring
/// shards share a cache line. Each record then invalidates the line for
/// the other shard's thread (false sharing).
#[repr(align(64))]
#[derive(Debug)]
struct PaddedShard(Mutex<Histogram<u64>>);

/// Sharded HDR histogram for latency recording.
///
/// Configured for 1 microsecond to 10 minutes range with 3 significant figures.
/// Recording folds into one of [`HISTOGRAM_SHARDS`] shards chosen per thread,
/// so concurrent workers do not serialise on a single mutex per request.
/// Reads merge the shards by summing counts, which makes every aggregate
/// (quantiles, mean, min, max, len) identical to a single histogram fed the
/// same samples.
#[derive(Debug)]
pub struct LatencyHistogram {
    shards: [PaddedShard; HISTOGRAM_SHARDS],
    /// Reused merge target for the snapshot batch read.
    ///
    /// The snapshot tick runs every 100 ms. Reusing this histogram avoids
    /// allocating a fresh histogram (its count array) on every tick.
    /// `merged()` does not use it, so per-call merges stay independent.
    merge_scratch: Mutex<Histogram<u64>>,
}

/// Batch snapshot of a histogram in milliseconds, built from one merge pass.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HistogramSnapshotMs {
    pub(crate) min_ms: f64,
    pub(crate) p50_ms: f64,
    pub(crate) p90_ms: f64,
    pub(crate) p95_ms: f64,
    pub(crate) p99_ms: f64,
    pub(crate) p999_ms: f64,
    pub(crate) max_ms: f64,
    pub(crate) mean_ms: f64,
}

impl LatencyHistogram {
    /// Create a new HDR histogram with the standard range.
    pub fn new() -> Self {
        Self {
            shards: std::array::from_fn(|_| PaddedShard(Mutex::new(new_hdr_histogram()))),
            merge_scratch: Mutex::new(new_hdr_histogram()),
        }
    }

    /// Record a latency value in microseconds.
    ///
    /// `record` returns `Err` and stores nothing above
    /// `HISTOGRAM_HIGH_US`, which would drop the very worst latencies from
    /// every percentile while `requests` and `fail` still counted them —
    /// reporting a healthy p99 for the requests that went worst.
    /// `saturating_record` clamps instead, so the sample survives at the
    /// ceiling and p99/max still see it.
    pub fn record(&self, value_us: u64) {
        let mut hist = self.shards[shard_index()].0.lock();
        hist.saturating_record(value_us);
    }

    /// Merge all shards into `target`, resetting it first.
    ///
    /// Shards are locked one at a time and dropped before the next, so no
    /// merge ever holds more than one shard lock.
    fn merge_into(&self, target: &mut Histogram<u64>) {
        target.reset();
        for shard in &self.shards {
            let hist = shard.0.lock();
            // Every shard is built with these bounds, so an add can only fail
            // if the constants change under one shard — a construction-time
            // invariant, not a runtime condition.
            target
                .add(&*hist)
                .expect("shards share histogram bounds by construction");
        }
    }

    /// Merge all shards into a fresh histogram.
    ///
    /// Each call allocates a new histogram, including its count array.
    /// `PercentileExt` callers pay that cost on every call. Batch reads
    /// through [`Self::snapshot_percentiles_ms`] reuse a scratch histogram
    /// instead, so batch reads are preferred when several percentiles are
    /// needed together.
    fn merged(&self) -> Histogram<u64> {
        let mut merged = new_hdr_histogram();
        self.merge_into(&mut merged);
        merged
    }

    /// Get the value at a quantile fraction in the range 0.0–1.0.
    ///
    /// Passing 50.0 instead of 0.5 clamps every percentile to the maximum —
    /// the P0 quantile-scale bug this API must not invite again.
    ///
    /// Each call merges every shard, so reads through `PercentileExt`
    /// (p50/p90/p95/p99/…) are expensive per call and torn across calls:
    /// separate calls can observe different merged images while recording
    /// continues. Prefer one batch read (`Self::snapshot_percentiles_ms`)
    /// when several percentiles are needed together.
    pub fn value_at_quantile(&self, quantile: f64) -> u64 {
        self.merged().value_at_quantile(quantile)
    }

    /// Read min, p50, p90, p95, p99, p99.9, max, and mean (ms) from one merged
    /// image, reusing `merge_scratch` so snapshot ticks stay allocation-free.
    pub(crate) fn snapshot_stats_ms(&self) -> HistogramSnapshotMs {
        let mut scratch = self.merge_scratch.lock();
        self.merge_into(&mut scratch);
        if scratch.is_empty() {
            return HistogramSnapshotMs::default();
        }
        HistogramSnapshotMs {
            min_ms: scratch.min() as f64 / 1000.0,
            p50_ms: scratch.value_at_quantile(0.50) as f64 / 1000.0,
            p90_ms: scratch.value_at_quantile(0.90) as f64 / 1000.0,
            p95_ms: scratch.value_at_quantile(0.95) as f64 / 1000.0,
            p99_ms: scratch.value_at_quantile(0.99) as f64 / 1000.0,
            p999_ms: scratch.value_at_quantile(0.999) as f64 / 1000.0,
            max_ms: scratch.max() as f64 / 1000.0,
            mean_ms: scratch.mean() / 1000.0,
        }
    }

    /// Get the mean value in microseconds.
    pub fn mean(&self) -> f64 {
        self.merged().mean()
    }

    /// Get the max recorded value in microseconds.
    pub fn max(&self) -> u64 {
        self.shards
            .iter()
            .map(|shard| shard.0.lock().max())
            .max()
            .unwrap_or(0)
    }

    /// Get the min recorded value in microseconds.
    pub fn min(&self) -> u64 {
        // An empty shard reports min 0, which would falsely win the minimum;
        // only non-empty shards carry a real minimum.
        self.shards
            .iter()
            .filter_map(|shard| {
                let hist = shard.0.lock();
                (!hist.is_empty()).then(|| hist.min())
            })
            .min()
            .unwrap_or(0)
    }

    /// Get the total count of recorded values.
    pub fn len(&self) -> u64 {
        self.shards.iter().map(|shard| shard.0.lock().len()).sum()
    }

    /// Check if no values have been recorded.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reset the histogram to empty.
    pub fn reset(&self) {
        for shard in &self.shards {
            shard.0.lock().reset();
        }
    }
}

impl Default for LatencyHistogram {
    fn default() -> Self {
        Self::new()
    }
}

/// One empty HDR histogram with the standard range.
fn new_hdr_histogram() -> Histogram<u64> {
    Histogram::<u64>::new_with_bounds(HISTOGRAM_LOW_US, HISTOGRAM_HIGH_US, HISTOGRAM_SIGFIGS)
        .expect("valid HDR histogram parameters")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::percentiles::PercentileExt;
    use std::sync::Arc;

    #[test]
    fn a_sample_above_the_ceiling_is_kept_at_the_ceiling() {
        let hist = LatencyHistogram::new();
        hist.record(HISTOGRAM_HIGH_US * 2);

        assert_eq!(
            hist.len(),
            1,
            "the worst possible sample must be stored; `record` returns Err above \
             the ceiling and stores nothing, which drops the requests that hurt \
             most out of every percentile while `requests` still counts them"
        );
        assert!(
            hist.max() >= HISTOGRAM_HIGH_US,
            "the clamped sample must land at the ceiling, got {}",
            hist.max()
        );
        assert!(
            hist.p99_ms() >= HISTOGRAM_HIGH_US as f64 / 1000.0 * 0.99,
            "p99 must reflect the worst sample, got {}",
            hist.p99_ms()
        );
    }

    #[test]
    fn a_sub_microsecond_sample_is_still_counted() {
        let hist = LatencyHistogram::new();
        hist.record(0);

        assert_eq!(
            hist.len(),
            1,
            "a zero-microsecond service time is a real measurement and must be \
              counted, or `requests` and the histogram disagree about how much \
              traffic the run produced"
        );
        assert_eq!(
            hist.max(),
            0,
            "characterisation, not endorsement: hdrhistogram stores 0 at index 0 \
             and leaves its max unchanged, so a sub-microsecond request is \
             counted but reports a zero service time. The value is bounded below \
             by 1us in practice, so this is display precision, not data loss."
        );
    }

    #[test]
    fn a_sample_exactly_at_the_ceiling_is_kept_without_clamping() {
        let hist = LatencyHistogram::new();
        hist.record(HISTOGRAM_HIGH_US);

        assert_eq!(hist.len(), 1);
        assert!(hist.max() >= HISTOGRAM_HIGH_US);
        assert!(
            hist.p99_ms() >= HISTOGRAM_HIGH_US as f64 / 1000.0 * 0.99,
            "p99 at the exact ceiling must reflect it, got {}",
            hist.p99_ms()
        );
    }

    #[test]
    fn an_empty_histogram_reports_nothing_recorded() {
        let hist = LatencyHistogram::new();
        assert!(hist.is_empty());
        assert_eq!(hist.len(), 0);
        assert_eq!(hist.min(), 0);
    }

    #[test]
    fn reset_empties_the_histogram() {
        let hist = LatencyHistogram::new();
        hist.record(1_000);
        hist.reset();
        assert!(hist.is_empty());
        assert_eq!(hist.p99_ms(), 0.0);
    }

    #[test]
    fn concurrent_recording_across_shards_merges_losslessly() {
        let hist = Arc::new(LatencyHistogram::new());
        let recorders: Vec<_> = (0..8)
            .map(|_| {
                let hist = Arc::clone(&hist);
                std::thread::spawn(move || {
                    for _ in 0..1_000 {
                        hist.record(10_000);
                    }
                })
            })
            .collect();
        for recorder in recorders {
            recorder.join().unwrap();
        }

        assert_eq!(hist.len(), 8_000);
        // 3-significant-figure buckets quantize 10,000us to a bucket whose
        // bounds sit just above it; assert the bucket, not the raw input.
        assert!(
            (10_000..=10_010).contains(&hist.min()),
            "min was {}",
            hist.min()
        );
        assert!(
            (10_000..=10_010).contains(&hist.max()),
            "max was {}",
            hist.max()
        );
        assert!(
            (hist.p50_ms() - 10.0).abs() < 0.1,
            "p50 was {}",
            hist.p50_ms()
        );
        assert!(
            (hist.mean_ms() - 10.0).abs() < 0.1,
            "mean was {}",
            hist.mean_ms()
        );
    }

    /// Threads recording disjoint value ranges must merge to the same
    /// percentiles as one histogram fed the same values single-threaded.
    /// The oracle is that single-threaded histogram; tolerance is one HDR
    /// bucket width (3 significant figures), not exact equality, so shard
    /// assignment can never be the reason this test is written.
    #[test]
    fn multithreaded_disjoint_ranges_match_single_threaded_oracle() {
        fn values_for(thread: u64) -> Vec<u64> {
            // Disjoint ranges: thread t owns [t*10_000, t*10_000 + 1_000) us
            // in 100 us steps, repeated thrice.
            let base = thread * 10_000;
            (0..10)
                .map(|i| base + 1_000 + i * 100)
                .flat_map(|v| [v; 3])
                .collect()
        }

        let oracle = LatencyHistogram::new();
        for thread in 0..4u64 {
            for value in values_for(thread) {
                oracle.record(value);
            }
        }

        let hist = Arc::new(LatencyHistogram::new());
        let recorders: Vec<_> = (0..4u64)
            .map(|thread| {
                let hist = Arc::clone(&hist);
                std::thread::spawn(move || {
                    for value in values_for(thread) {
                        hist.record(value);
                    }
                })
            })
            .collect();
        for recorder in recorders {
            recorder.join().unwrap();
        }

        assert_eq!(hist.len(), oracle.len());
        for (label, actual, expected) in [
            ("p50", hist.p50_ms(), oracle.p50_ms()),
            ("p90", hist.p90_ms(), oracle.p90_ms()),
            ("p95", hist.p95_ms(), oracle.p95_ms()),
            ("p99", hist.p99_ms(), oracle.p99_ms()),
            ("mean", hist.mean_ms(), oracle.mean_ms()),
        ] {
            // 3 sig figs: allow 1% of the expected value, floored at 0.01 ms.
            let tolerance = (expected * 0.01).max(0.01);
            assert!(
                (actual - expected).abs() <= tolerance,
                "{label}: multithreaded merge gave {actual} ms, oracle {expected} ms",
            );
        }
        assert_eq!(hist.min(), oracle.min());
        assert_eq!(hist.max(), oracle.max());
    }
}
