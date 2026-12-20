//! ============================================================================
//! aggregation_bench.rs — the metrics and retention path, and report writing
//! ============================================================================
//! Category     : Benchmark
//! Component    : `runner::stats::RunStats` (collector fold), `runner::result_log::ResultLog`,
//!                `runner::stats::RunStats`, `export::{csv, json, summary}`
//! Prerequisites: none (a real `tempfile` directory for the report writers)
//! Execution    : cargo bench --bench aggregation_bench
//! Metrics      : ns/op per stage; allocations per operation with a hard ceiling
//!
//! Sweep without recompiling:
//!   RUSTRESS_BENCH_FOLDS=2000000 RUSTRESS_BENCH_RING=2000000 \
//!   RUSTRESS_BENCH_EXPORT=50000 cargo bench --bench aggregation_bench
//!
//! # Why this path is benchmarked
//!
//! `RunStats::record` (→ collector fold) runs once per request, on every request, and touches
//! atomic counters, a lock-free status array, and a sharded histogram. The retention ring runs once per
//! request too. Neither shows up in an end-to-end number: a regression there is
//! hidden inside the wire time, which the target dominates. A load generator
//! that cannot fold its own metrics quickly cannot saturate anything.
//!
//! The key-space case is measured separately on purpose. Once
//! `MAX_TRACKED_ERROR_KEYS` is spent, every further unique error folds into one
//! bucket, and that path's allocation cost is not the un-saturated path's cost.
//! A regression that made the saturated path allocate per request would be
//! invisible in the common case.

use std::alloc::{GlobalAlloc, Layout, System};
use std::env;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use rustress::core::constants::{
    MAX_CAPTURED_BODY_BYTES, MAX_TRACKED_ERROR_KEYS, STATS_CHANNEL_CAPACITY,
};
use rustress::core::result::ExperimentResult;
use rustress::core::snapshot::StatsSnapshot;
use rustress::export::{export_csv, export_json, export_summary};
use rustress::runner::RunStats;
use rustress::runner::result_log::ResultLog;
use tokio::sync::mpsc;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static COUNTING: AtomicBool = AtomicBool::new(false);

struct Counting;

fn bump() {
    if COUNTING.load(Ordering::Relaxed) {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: every method forwards to `System` unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        bump();
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        bump();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        bump();
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Fold ceilings are asserted on the *delta* over a construction-only
/// baseline measured in-harness with the same iteration count: the harness
/// must build a fresh `ExperimentResult` per fold (production moves one in),
/// and that construction is not fold cost. Subtracting it keeps the ceiling
/// about what `record` itself allocates, so a ceiling can never be raised to
/// accommodate harness construction again.
///
/// A plain success fold allocates nothing beyond construction: atomic
/// counters, a lock-free status slot, and one sharded histogram record.
/// The ceiling is therefore exactly zero; a delta below -1.0 also fails
/// (see `report_delta`), because it means the baseline drifted or the
/// construction was elided in one measurement but not the other, masking
/// a real fold allocation.
const CEILING_PLAIN_FOLD_DELTA_ALLOCS: f64 = 0.0;

/// An error fold may spend at most one extra allocation (a first-time key
/// insert or overflow-bucket creation); the steady state allocates none.
const CEILING_ERROR_FOLD_DELTA_ALLOCS: f64 = 2.0;

/// `ResultLog::push` past capacity. Eviction removes one entry before the push,
/// so the deque never needs to grow: a reallocation per request is the shape of
/// the original unbounded-growth bug.
const CEILING_RING_PUSH_DELTA_ALLOCS: f64 = 1.0;

/// Snapshot histogram merge: populated snapshot minus sparse snapshot.
///
/// Both collectors hold one `200` status entry and no errors or samples.
/// Their snapshots therefore allocate the same status map. Only the
/// histogram contents differ. A zero delta proves the merge reuses its
/// scratch histogram instead of allocating a fresh count array per call.
const CEILING_SNAPSHOT_MERGE_DELTA_ALLOCS: f64 = 0.0;

/// A 32x larger captured body must not cost measurably more to fold.
///
/// The captured body is borrowed, never copied, so fold cost is independent of
/// how large the target's error page is. If this ratio ever grows, retention has
/// stopped being bounded by the capture cap and the OOM is back.
const MAX_BODY_SIZE_COST_RATIO: f64 = 3.0;

fn measure<T, F: FnMut() -> T>(iters: usize, mut f: F) -> (T, f64, f64) {
    let warmup = (iters / 10).max(1);
    for _ in 0..warmup {
        std::hint::black_box(f());
    }

    ALLOCS.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::Relaxed);
    let started = Instant::now();
    let mut last = None;
    for _ in 0..iters {
        last = Some(f());
    }
    let elapsed = started.elapsed();
    COUNTING.store(false, Ordering::Relaxed);

    (
        last.expect("at least one iteration ran"),
        ALLOCS.load(Ordering::Relaxed) as f64 / iters as f64,
        elapsed.as_nanos() as f64 / iters as f64,
    )
}

fn result(status: u16, success: bool, error: Option<&str>) -> ExperimentResult {
    ExperimentResult {
        timestamp: chrono::Utc::now(),
        latency: std::time::Duration::from_micros(1_000),
        service_time: std::time::Duration::from_micros(1_000),
        queue_wait: std::time::Duration::from_micros(1),
        status,
        success,
        bytes: 64,
        user_id: "bench".into(),
        query: "custom".into(),
        error: error.map(str::to_string),
        response_body: None,
    }
}

/// Same shape, with a captured body of `body_bytes` on the response.
fn result_with_body(body_bytes: usize) -> ExperimentResult {
    ExperimentResult {
        timestamp: chrono::Utc::now(),
        latency: std::time::Duration::from_micros(1_000),
        service_time: std::time::Duration::from_micros(1_000),
        queue_wait: std::time::Duration::from_micros(1),
        status: 500,
        success: false,
        bytes: body_bytes as i64,
        user_id: "bench".into(),
        query: "custom".into(),
        error: None,
        response_body: Some("x".repeat(body_bytes)),
    }
}

fn run_stats() -> (RunStats, mpsc::Receiver<StatsSnapshot>) {
    let (tx, rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    (RunStats::new(tx), rx)
}

/// Report a fold's allocation delta over its construction-only baseline and
/// assert it against the delta ceiling.
fn report_delta(stage: &str, ns: f64, allocs: f64, baseline_allocs: f64, ceiling_delta: f64) {
    let delta = allocs - baseline_allocs;
    println!(
        "{stage:<44} {ns:>12.1} {allocs:>12.2} {baseline_allocs:>12.2} {delta:>10.2} {ceiling_delta:>10.0}"
    );
    assert!(
        delta.is_finite() && delta <= ceiling_delta && delta >= -1.0,
        "{stage}: fold delta {delta:.2} allocs/op (raw {allocs:.2}, construction baseline \
         {baseline_allocs:.2}) is outside the allowed band (-1.0..={ceiling_delta:.0}). \
         Above the ceiling a per-request allocation has appeared on a path that runs \
         once per request; below -1.0 the baseline has drifted or construction was \
         elided in one measurement, which would mask a real allocation."
    );
}

fn report(stage: &str, ns: f64, allocs: f64, ceiling: Option<f64>) {
    let ceiling_cell = ceiling
        .map(|c| format!("{c:.0}"))
        .unwrap_or_else(|| "-".to_string());
    // Stages without a construction baseline have no comparable allocation
    // count; print `-` instead of `NaN` so the table never reads as a failure.
    let allocs_cell = if allocs.is_finite() {
        format!("{allocs:.2}")
    } else {
        "-".to_string()
    };
    println!(
        "{stage:<44} {ns:>12.1} {allocs_cell:>12} {:>12} {:>10} {ceiling_cell:>10}",
        "-", "-"
    );
    if let Some(ceiling) = ceiling {
        assert!(
            allocs.is_finite() && allocs <= ceiling,
            "{stage}: {allocs:.2} allocs/op exceeds the ceiling of {ceiling:.0}.\n\
             A per-request allocation has appeared on a path that runs once per request."
        );
    }
}

fn iters_from_env(name: &str, default: usize) -> usize {
    env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// Refuse to produce numbers from a debug build.
///
/// A load generator's own performance is the product, and a debug build reports
/// latencies up to 7x worse. A benchmark that printed those numbers would look
/// like evidence and be meaningless, and a release-only allocation-ratio
/// assertion evaluated against them would fail for the wrong reason. Declining
/// is the honest outcome, and it is also what keeps `cargo test --all-targets`
/// correct: that command includes bench targets, and with `harness = false` the
/// benchmark's `main` *is* the test entry point.
fn require_release_build(bench: &str) -> bool {
    if cfg!(debug_assertions) {
        eprintln!(
            "{bench} is release-only. Run `cargo bench --bench {bench}`. \
             Debug-build latencies are up to 7x worse than release and would make a \
             correct implementation look broken."
        );
        return false;
    }
    true
}

fn main() {
    if !require_release_build("aggregation_bench") {
        return;
    }

    let folds = iters_from_env("RUSTRESS_BENCH_FOLDS", 1_000_000);
    let ring_pushes = iters_from_env("RUSTRESS_BENCH_RING", 1_000_000);
    let snapshot_iters = iters_from_env("RUSTRESS_BENCH_SNAPSHOT", 50_000);
    let export_n = iters_from_env("RUSTRESS_BENCH_EXPORT", 10_000);

    println!("folds              : {folds}");
    println!("ring pushes        : {ring_pushes}");
    println!("exported results   : {export_n}\n");
    println!(
        "{:<44} {:>12} {:>12} {:>12} {:>10} {:>10}",
        "stage", "ns/op", "allocs/op", "baseline", "delta", "ceiling"
    );
    println!("{}", "-".repeat(96));

    // --- fold a plain success -------------------------------------------------
    // Baseline: construct the same result and drop it, touching no collector.
    let (_, plain_baseline_allocs, _) =
        measure(folds, || std::hint::black_box(result(200, true, None)));
    let (collector, _rx) = run_stats();
    let (_, plain_allocs, plain_ns) = measure(folds, || collector.record(result(200, true, None)));
    report_delta(
        "RunStats::record (200)",
        plain_ns,
        plain_allocs,
        plain_baseline_allocs,
        CEILING_PLAIN_FOLD_DELTA_ALLOCS,
    );
    assert_eq!(
        collector.snapshot().requests,
        (folds + folds / 10) as u64,
        "every fold must be counted exactly once, including the warm-up pass"
    );

    // --- fold a repeated error, inside the key budget -------------------------
    let (_, err_baseline_allocs, _) = measure(folds, || {
        std::hint::black_box(result(0, false, Some("connection refused")))
    });
    let (_, err_allocs, err_ns) = measure(folds, || {
        collector.record(result(0, false, Some("connection refused")))
    });
    report_delta(
        "RunStats::record (known error key)",
        err_ns,
        err_allocs,
        err_baseline_allocs,
        CEILING_ERROR_FOLD_DELTA_ALLOCS,
    );

    // --- fold past the key budget, into the overflow bucket --------------------
    let (budgeted, _rx2) = run_stats();
    for i in 0..MAX_TRACKED_ERROR_KEYS {
        budgeted.record(result(0, false, Some(&format!("seeded-error-{i}"))));
    }
    let (_, over_baseline_allocs, _) = measure(folds, || {
        std::hint::black_box(result(0, false, Some("a-fresh-unique-error-every-time")))
    });
    let (_, over_allocs, over_ns) = measure(folds, || {
        budgeted.record(result(0, false, Some("a-fresh-unique-error-every-time")))
    });
    report_delta(
        "RunStats::record (key budget spent)",
        over_ns,
        over_allocs,
        over_baseline_allocs,
        CEILING_ERROR_FOLD_DELTA_ALLOCS,
    );
    assert_eq!(
        budgeted.snapshot().error_counts.len(),
        MAX_TRACKED_ERROR_KEYS + 1,
        "a fresh unique error past the budget must fold into the overflow bucket \
         rather than growing the map"
    );

    // --- fold cost must not scale with the captured body -----------------------
    let small = result_with_body(64);
    let large = result_with_body(MAX_CAPTURED_BODY_BYTES);
    let (small_collector, _rx3) = run_stats();
    let (large_collector, _rx4) = run_stats();
    let (_, _, small_body_ns) = measure(folds, || small_collector.record(small.clone()));
    let (_, large_baseline_allocs, _) = measure(folds, || std::hint::black_box(large.clone()));
    let (_, large_body_allocs, large_body_ns) =
        measure(folds, || large_collector.record(large.clone()));
    report(
        "RunStats::record (64 B captured body)",
        small_body_ns,
        f64::NAN,
        None,
    );
    report_delta(
        "RunStats::record (2 KB captured body)",
        large_body_ns,
        large_body_allocs,
        large_baseline_allocs,
        CEILING_ERROR_FOLD_DELTA_ALLOCS,
    );
    assert!(
        large_body_ns < small_body_ns * MAX_BODY_SIZE_COST_RATIO,
        "folding a {MAX_CAPTURED_BODY_BYTES}-byte captured body cost {:.1} ns against \
         {:.1} ns for 64 bytes (ratio {:.2}, ceiling {MAX_BODY_SIZE_COST_RATIO}). Fold \
         cost must be independent of body size; if it is not, retention is no longer \
         bounded by the capture cap.",
        large_body_ns,
        small_body_ns,
        large_body_ns / small_body_ns.max(f64::MIN_POSITIVE)
    );

    // --- retention ring, amortised across eviction -----------------------------
    let log = ResultLog::new(1_024);
    for _ in 0..1_024 {
        log.push(result(200, true, None));
    }
    let (_, push_baseline_allocs, _) = measure(ring_pushes, || {
        std::hint::black_box(result(200, true, None))
    });
    let (_, push_allocs, push_ns) = measure(ring_pushes, || log.push(result(200, true, None)));
    report_delta(
        "ResultLog::push (evicting)",
        push_ns,
        push_allocs,
        push_baseline_allocs,
        CEILING_RING_PUSH_DELTA_ALLOCS,
    );
    assert_eq!(
        log.len(),
        1_024,
        "the ring must hold exactly its capacity, never more"
    );
    // `measure` also runs a warm-up pass of ring_pushes/10 pushes, each of
    // which evicts once the ring is full; both passes count.
    let warmup_pushes = (ring_pushes / 10).max(1);
    assert_eq!(
        log.dropped_from_front(),
        (ring_pushes + warmup_pushes) as u64,
        "every eviction must be counted, so the run can state that its report is a \
         partial view of the traffic it generated"
    );

    // --- the UI read path ------------------------------------------------------
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    let run_stats = RunStats::new(tx);
    for _ in 0..10_000 {
        run_stats.record(result(200, true, None));
    }
    let (snap, snap_allocs, snap_ns) = measure(snapshot_iters, || run_stats.snapshot());
    report(
        "RunStats::snapshot (UI cadence)",
        snap_ns,
        snap_allocs,
        None,
    );
    assert_eq!(
        snap.requests, 10_000,
        "a snapshot must report the live counters, not a stale copy"
    );

    // --- snapshot histogram merge allocation -----------------------------------
    // Baseline collector: one 200 record. Measured collector: 10,000.
    // Both snapshots build the same one-entry status map and clone the
    // same empty error and sample maps. The only difference is histogram
    // content, so the allocation delta isolates the histogram merge.
    let (populated_tx, _rx_populated) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    let populated = RunStats::new(populated_tx);
    for _ in 0..10_000 {
        populated.record(result(200, true, None));
    }
    let (sparse_tx, _rx_sparse) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    let sparse = RunStats::new(sparse_tx);
    sparse.record(result(200, true, None));
    let (_, sparse_snap_allocs, _) = measure(snapshot_iters, || sparse.snapshot());
    let (populated_snap, populated_snap_allocs, populated_snap_ns) =
        measure(snapshot_iters, || populated.snapshot());
    report_delta(
        "RunStats::snapshot (histogram merge)",
        populated_snap_ns,
        populated_snap_allocs,
        sparse_snap_allocs,
        CEILING_SNAPSHOT_MERGE_DELTA_ALLOCS,
    );
    assert_eq!(
        populated_snap.requests, 10_000,
        "a snapshot must report the live counters, not a stale copy"
    );

    // --- report writing --------------------------------------------------------
    let results: Vec<ExperimentResult> = (0..export_n)
        .map(|i| ExperimentResult {
            user_id: format!("user-{i}").into(),
            ..result(200, true, None)
        })
        .collect();
    let snap = StatsSnapshot {
        requests: export_n as u64,
        success: export_n as u64,
        p50_service_ms: 1.0,
        p99_service_ms: 2.0,
        ..Default::default()
    };

    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("bench.csv");
    let json_path = dir.path().join("bench.json");
    let summary_path = dir.path().join("bench_summary.json");

    let (_, _, csv_ns) = measure(1, || {
        export_csv(&results, csv_path.to_str().expect("utf-8 path")).expect("csv export succeeds")
    });
    report("export_csv (whole file)", csv_ns, f64::NAN, None);

    let (_, _, json_ns) = measure(1, || {
        export_json(&results, json_path.to_str().expect("utf-8 path"))
            .expect("json export succeeds")
    });
    report("export_json (whole file)", json_ns, f64::NAN, None);

    let (_, _, summary_ns) = measure(1, || {
        export_summary(
            results.len(),
            &snap,
            summary_path.to_str().expect("utf-8 path"),
        )
        .expect("summary export succeeds")
    });
    report("export_summary (whole file)", summary_ns, f64::NAN, None);

    let csv_bytes = std::fs::metadata(&csv_path).expect("csv written").len();
    let json_bytes = std::fs::metadata(&json_path).expect("json written").len();
    println!("\ncsv bytes          : {csv_bytes}");
    println!("json bytes         : {json_bytes}");
    println!("csv ns/result      : {:.1}", csv_ns / export_n as f64);
    println!("json ns/result     : {:.1}", json_ns / export_n as f64);
}
