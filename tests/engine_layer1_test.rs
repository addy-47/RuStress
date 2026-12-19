//! engine_layer1_test — Layer 1 engine invariants: drain accounting, user
//! ramp-down, and dynamic template paths under concurrency
//!
//! Category     : Integration Test
//! Component    : `runner::engine` (drain accounting, Users-mode ramp-down) +
//!                `templates::TemplateEngine` (render-time file paths)
//! Prerequisites: none (real axum/dummy targets on ephemeral ports; real
//!                tempfile files)
//! Execution    : cargo test --test engine_layer1_test

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use tokio::time::sleep;

use rustress::core::config::{Config, Mode};

use common::{Harness, cfg_for, dummy_server, serve};

// ---------------------------------------------------------------------------
// A real target that records how many requests overlapped inside its handler.
// ---------------------------------------------------------------------------

/// Per-request occupancy of the target, measured from inside the handler.
///
/// Zero mocks: a real axum server on a real socket records real request
/// intervals. Concurrency is derived afterwards by sweeping the intervals, so
/// the measurement never depends on a sampling cadence winning a race.
#[derive(Clone)]
struct ConcurrencyProbe {
    started: Instant,
    occupied: Arc<Mutex<Vec<(Duration, Duration)>>>,
}

impl ConcurrencyProbe {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            occupied: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn record(&self, entered: Duration, left: Duration) {
        self.occupied
            .lock()
            .expect("probe lock")
            .push((entered, left));
    }

    /// Highest number of requests in flight at any instant within
    /// `[from, to)`, from the recorded intervals clipped to that window.
    fn peak_in(&self, from: Duration, to: Duration) -> usize {
        let mut events: Vec<(Duration, i64)> = Vec::new();
        for &(entered, left) in self.occupied.lock().expect("probe lock").iter() {
            let start = entered.max(from);
            let end = left.min(to);
            if start < end {
                events.push((start, 1));
                events.push((end, -1));
            }
        }
        // On an equal timestamp a departure frees the slot before an arrival
        // claims it, so -1 sorts first and a handover never counts as two.
        events.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let (mut current, mut peak) = (0i64, 0i64);
        for (_, delta) in events {
            current += delta;
            peak = peak.max(current);
        }
        peak as usize
    }
}

/// Deliberately slow handler: every request occupies the target for 100 ms.
const HANDLER_MS: u64 = 100;

async fn slow_probe_handler(State(probe): State<ConcurrencyProbe>) -> &'static str {
    let entered = probe.started.elapsed();
    sleep(Duration::from_millis(HANDLER_MS)).await;
    probe.record(entered, probe.started.elapsed());
    "ok"
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

// SCENE:   operator runs a clean open-loop run against the reference target
// SEAM:    LoadEngine::run (RPS mode) -> drain -> StatsSnapshot
// ASSERTS: task_panics == 0 and abandoned_at_drain == 0, with requests > 0
//          (positive control) and inflight drained to 0
// MUTANT:  count a completed task as a panic (or skip awaiting one spawned
//          handle at drain); the matching counter goes non-zero and the test
//          goes red
/// A clean run reports no panicked tasks and nothing abandoned at drain.
///
/// The two counters are the engine's own admission of dishonesty: a task that
/// panicked, or one still running when `run()` returns, means the snapshot
/// undercounts what actually happened. Both must be zero on a run whose target
/// answers every request.
#[tokio::test]
async fn test_snapshot_exposes_task_panics_and_abandoned_at_drain() {
    let server = dummy_server().await;
    let cfg = cfg_for(&server.url("/fast"));
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;
    let snapshot = harness.snapshot();

    assert!(
        snapshot.requests > 0,
        "positive control: the run must have executed requests, otherwise the \
         zero assertions below are vacuous"
    );
    assert_eq!(
        snapshot.inflight, 0,
        "run() must drain every admitted request before returning"
    );
    assert_eq!(
        snapshot.task_panics, 0,
        "a request task panicked during a clean run; the snapshot must expose it"
    );
    assert_eq!(
        snapshot.abandoned_at_drain, 0,
        "run() returned while a spawned task was still alive; the snapshot must expose it"
    );
}

// SCENE:   operator runs 20 users with no ramp-up, 1 s steady, 2 s ramp-down
//          against a target whose handler takes 100 ms
// SEAM:    LoadEngine::run (Users mode) -> ramp-down thinning -> observed
//          request overlap inside the real handler
// ASSERTS: steady-state peak concurrency is at least 15 (positive control),
//          and the peak during the final 500 ms of ramp-down is strictly lower
// MUTANT:  keep every VU looping until the global deadline (ignore ramp-down);
//          the final-window peak equals the steady peak and the strict-less
//          assertion goes red
/// Ramp-down actually thins the closed-loop user pool.
///
/// With 20 users and a 100 ms target every user is in flight nearly all the
/// time, so steady-state overlap is ~20. If ramp-down is only a duration on the
/// clock, all 20 keep looping to the end and the final window looks exactly
/// like steady state. Thinning means fewer overlapping requests late in
/// ramp-down.
#[tokio::test]
async fn test_users_ramp_down_thins_concurrency() {
    const USERS: u32 = 20;
    const STEADY_SECS: u64 = 1;
    const RAMP_DOWN_SECS: u64 = 2;

    let probe = ConcurrencyProbe::new();
    let server = serve(
        Router::new()
            .route("/probe", get(slow_probe_handler))
            .with_state(probe.clone()),
    )
    .await;

    let cfg = Config {
        url: server.url("/probe"),
        mode: Mode::Users,
        num_users: USERS,
        ramp_up_secs: 0,
        steady_dur_secs: STEADY_SECS,
        ramp_down_secs: RAMP_DOWN_SECS,
        think_time_ms: 0,
        timeout_secs: 5,
        ..Default::default()
    };
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;

    // Windows are anchored at the harness start, which the engine follows by
    // milliseconds; each window keeps a margin from a phase edge so that
    // offset can never move a sample across a boundary.
    let steady_peak = probe.peak_in(Duration::from_millis(300), Duration::from_millis(900));
    let total = Duration::from_secs(STEADY_SECS + RAMP_DOWN_SECS);
    let final_ramp_down_peak = probe.peak_in(total - Duration::from_millis(500), total);

    assert!(
        steady_peak >= (USERS as usize) * 3 / 4,
        "positive control: {USERS} users against a {HANDLER_MS} ms target must \
         overlap in steady state; the probe saw a peak of only {steady_peak}"
    );
    assert!(
        final_ramp_down_peak < steady_peak,
        "ramp-down must thin the user pool: steady peak {steady_peak}, final \
         500 ms peak {final_ramp_down_peak}. Equal peaks mean every VU keeps \
         looping until the global deadline."
    );
}

// SCENE:   operator uses a template whose file path is an expression, not a
//          plain literal, so the file resolves at render time; 100 rps with
//          real tempfile-backed read_file/random_line values in the URL
// SEAM:    LoadEngine::run (RPS mode) -> PreparedRequest::build ->
//          TemplateEngine render of both file functions
// ASSERTS: requests complete (>= 50), task_panics == 0, fail == 0, and no
//          error was recorded
// MUTANT:  make dynamic read_file/random_line error or panic under concurrent
//          renders; fail (or task_panics) goes non-zero and the test goes red
/// Dynamic template file paths stay clean under concurrent requests.
///
/// A path built from an expression cannot be preloaded at construction, so
/// every render reaches the file cache. Under concurrency that path must
/// neither fail nor take a runtime worker down. The run is short, so a
/// blocking read shows up as lost throughput/errors rather than a hang.
#[tokio::test]
async fn test_dynamic_template_path_does_not_fail_or_block_concurrent_requests() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("data.txt"), "abc123").expect("write raw fixture");
    std::fs::write(dir.path().join("lines.txt"), "alpha\nbeta\n").expect("write lines fixture");

    let server = dummy_server().await;
    let dir_str = dir.path().to_str().expect("utf8 tempdir");

    // `'dir' ~ '/file'` is an expression: literal_string_arg sees no plain
    // string literal, so nothing is preloaded and the path is resolved at
    // render time. That is the dynamic path this test covers.
    let raw = format!("{{{{ read_file('{dir_str}' ~ '/data.txt') }}}}");
    let line = format!("{{{{ random_line('{dir_str}' ~ '/lines.txt') }}}}");

    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.url = format!("{}?raw={raw}&line={line}", server.url("/fast"));
    cfg.target_rps = 100;
    cfg.max_concurrency = 16;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;
    let snapshot = harness.snapshot();

    assert!(
        snapshot.requests >= 50,
        "expected the run to complete its requests, got {}",
        snapshot.requests
    );
    assert_eq!(
        snapshot.task_panics, 0,
        "rendering a dynamic template path panicked a request task"
    );
    assert_eq!(
        snapshot.fail, 0,
        "dynamic template rendering must not fail requests: {:?}",
        snapshot.error_counts
    );
    assert!(
        snapshot.error_counts.is_empty(),
        "no error may be recorded for a valid tempfile-backed template: {:?}",
        snapshot.error_counts
    );
}

// SCENE:   closed-loop Users mode runs 20 VUs for 2 s against a 50 ms flat
//          oracle (S24 profile)
// SEAM:    LoadEngine::run (Users mode) -> real axum /flat50 oracle ->
//          StatsSnapshot p50/p95/p99 service and latency percentiles
// ASSERTS: request count matches oracle exactly, fail == 0, percentile
//          ordering holds, and p50/p95/p99 match oracle durations within
//          tolerance (max(5%, 5 ms) for debug-build test runner)
// MUTANT:  corrupt percentile quantile scale (e.g. 99.0 instead of 0.99),
//          swap units (us vs ms), or double-count think time; the tolerance
//          assertions go red
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn users_mode_flat50_p50_p95_p99_match_oracle_within_tolerance() {
    let durations_ms: Arc<Mutex<Vec<f64>>> = Arc::new(Mutex::new(Vec::new()));
    let state = Arc::clone(&durations_ms);

    async fn flat50_handler(State(samples): State<Arc<Mutex<Vec<f64>>>>) -> &'static str {
        let start = Instant::now();
        sleep(Duration::from_millis(50)).await;
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        samples.lock().expect("oracle lock").push(elapsed_ms);
        "ok"
    }

    let server = serve(
        Router::new()
            .route("/flat50", get(flat50_handler))
            .with_state(state),
    )
    .await;

    let cfg = Config {
        url: server.url("/flat50"),
        mode: Mode::Users,
        num_users: 20,
        ramp_up_secs: 0,
        steady_dur_secs: 2,
        ramp_down_secs: 0,
        think_time_ms: 0,
        timeout_secs: 10,
        max_concurrency: 20,
        ..Default::default()
    };
    let harness = Harness::new(cfg).expect("config should construct an engine");
    harness.run().await;
    let snap = harness.snapshot();

    let mut samples = durations_ms.lock().expect("oracle lock").clone();
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    assert!(
        samples.len() >= 100,
        "positive control: 20 users x 2 s at 50 ms should produce many requests, got {}",
        samples.len()
    );
    assert_eq!(
        snap.requests,
        samples.len() as u64,
        "reported request count must match oracle exactly"
    );
    assert_eq!(snap.fail, 0, "clean /flat50 run must record zero failures");
    assert_eq!(snap.success, snap.requests);
    assert!(snap.p50_service_ms <= snap.p95_service_ms);
    assert!(snap.p95_service_ms <= snap.p99_service_ms);
    assert!(snap.p50_latency_ms <= snap.p95_latency_ms);
    assert!(snap.p95_latency_ms <= snap.p99_latency_ms);

    let quantile = |q: f64| -> f64 {
        let idx = ((samples.len() as f64 * q).ceil() as usize)
            .saturating_sub(1)
            .min(samples.len() - 1);
        samples[idx]
    };
    for (label, actual, expected, debug_floor_ms) in [
        ("p50_service", snap.p50_service_ms, quantile(0.50), 5.0),
        ("p95_service", snap.p95_service_ms, quantile(0.95), 10.0),
        ("p99_service", snap.p99_service_ms, quantile(0.99), 15.0),
        ("p50_latency", snap.p50_latency_ms, quantile(0.50), 5.0),
        ("p95_latency", snap.p95_latency_ms, quantile(0.95), 10.0),
        ("p99_latency", snap.p99_latency_ms, quantile(0.99), 15.0),
    ] {
        let min_tol = if cfg!(debug_assertions) {
            debug_floor_ms
        } else {
            5.0
        };
        let tol = (expected * 0.05).max(min_tol);
        assert!(
            (actual - expected).abs() <= tol,
            "{label}: reported {actual:.2} ms vs oracle {expected:.2} ms (tol {tol:.2} ms)"
        );
    }
}
