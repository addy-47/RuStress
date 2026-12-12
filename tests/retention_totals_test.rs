//! ============================================================================
//! retention_totals_test — totals survive the retention change (ticket 11)
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::LoadEngine` + `runner::stats::RunStats` snapshot,
//!                `export::{export_csv, export_json, export_summary}`
//! Prerequisites: real axum targets on ephemeral ports; the crate dummy server
//! Execution    : cargo test --test retention_totals_test
//! ============================================================================
//!
//! Ticket 11 (F-23, source-review bug 3): `ResultLog` exists only when
//! exporting; status codes move to a lock-free array for 100..=599. These
//! tests pin behaviour preservation, not the optimisation: the same fixed
//! workload must produce identical snapshot totals with and without export
//! retention, reports requested explicitly must still be complete, and
//! status-code accounting must hold for every HTTP code. Bench/alloc proof
//! is backend+QA work (see test-baseline-1c.md for the gate commands).

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use tokio::sync::mpsc;

use rustress::core::config::{Config, Mode};
use rustress::core::constants::STATS_CHANNEL_CAPACITY;
use rustress::core::result::ExperimentResult;
use rustress::core::snapshot::StatsSnapshot;
use rustress::export::{export_csv, export_json, export_summary};
use rustress::runner::RunStats;

use common::{Harness, TestServer, cfg_for, dummy_server, serve};

/// Requests in the fixed workload: enough to prove counting, few enough to
/// stay exact under cancellation (one virtual user, 50 ms think time gives
/// the canceller a wide window after the last counted response).
const TARGET_REQUESTS: u64 = 10;

async fn handler_counted_ok(State(counter): State<Arc<AtomicU64>>) -> &'static str {
    counter.fetch_add(1, Ordering::Relaxed);
    "ok"
}

async fn handler_counted_599(State(counter): State<Arc<AtomicU64>>) -> (StatusCode, &'static str) {
    counter.fetch_add(1, Ordering::Relaxed);
    (
        StatusCode::from_u16(599).expect("599 is a valid status code"),
        "x",
    )
}

async fn counted_ok_server(counter: Arc<AtomicU64>) -> TestServer {
    serve(Router::new().route("/counted", get(handler_counted_ok).with_state(counter))).await
}

async fn counted_599_server(counter: Arc<AtomicU64>) -> TestServer {
    serve(Router::new().route("/counted", get(handler_counted_599).with_state(counter))).await
}

/// Run one virtual user against `url` until the server has counted exactly
/// `target` requests, then cancel inside the think-time window so the
/// executed count is deterministic. Returns (snapshot, retained, observed).
async fn run_until_server_count(
    url: &str,
    counter: &Arc<AtomicU64>,
    target: u64,
    out_prefix: Option<String>,
) -> (StatsSnapshot, Vec<ExperimentResult>, u64) {
    let cfg = Config {
        url: url.to_string(),
        mode: Mode::Users,
        num_users: 1,
        think_time_ms: 50,
        steady_dur_secs: 600,
        timeout_secs: 5,
        out_prefix,
        ..Default::default()
    };
    // Production-default harness: retention follows `out_prefix` exactly as
    // `LoadEngine::new` does in production, so this helper pins that wiring
    // (Some retains, None does not) rather than deriving it test-side.
    let harness = Harness::new_production_default(cfg).expect("engine");
    let stats = Arc::clone(harness.stats());
    let cancel = harness.cancel_token();

    let handle = tokio::spawn(async move {
        harness.run().await;
    });

    let deadline = Instant::now() + Duration::from_secs(15);
    while counter.load(Ordering::Relaxed) < target {
        assert!(
            Instant::now() < deadline,
            "the server counted only {} of {target} requests; the workload never happened",
            counter.load(Ordering::Relaxed)
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    cancel.cancel();
    handle.await.expect("engine task must not panic");

    (
        stats.snapshot(),
        stats.get_results(),
        counter.load(Ordering::Relaxed),
    )
}

fn assert_counters_equal(a: &StatsSnapshot, b: &StatsSnapshot) {
    assert_eq!(a.requests, b.requests, "requests differ");
    assert_eq!(a.success, b.success, "success differs");
    assert_eq!(a.fail, b.fail, "fail differs");
    assert_eq!(a.bytes, b.bytes, "bytes differ");
    assert_eq!(
        a.dropped_scheduled, b.dropped_scheduled,
        "dropped_scheduled differs"
    );
    assert_eq!(
        a.dropped_results, b.dropped_results,
        "dropped_results differs"
    );
    assert_eq!(a.status_codes, b.status_codes, "status_codes differ");
    assert_eq!(
        a.measurement_valid, b.measurement_valid,
        "measurement_valid differs"
    );
    assert_eq!(a.inflight, 0, "run must drain before returning");
    assert_eq!(b.inflight, 0, "run must drain before returning");
}

// SCENE:   operator runs the identical workload twice, once exporting and
//          once not (`--out`-equivalent seam: Config::out_prefix)
// SEAM:    LoadEngine run (Users, cancel-at-count) -> RunStats::snapshot()
// ASSERTS: snapshot counters are identical with and without export
//          retention, and both equal the server-observed count
// MUTANT:  fold totals through the retention ring (or skip counting when
//          not retaining); the no-export snapshot undercounts and the
//          equality assertions go red (F-23, ticket 11)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn totals_are_identical_with_and_without_export_retention() {
    let counter_plain = Arc::new(AtomicU64::new(0));
    let server_plain = counted_ok_server(Arc::clone(&counter_plain)).await;
    let (plain, _retained_plain, observed_plain) = run_until_server_count(
        &server_plain.url("/counted"),
        &counter_plain,
        TARGET_REQUESTS,
        None,
    )
    .await;

    let counter_export = Arc::new(AtomicU64::new(0));
    let server_export = counted_ok_server(Arc::clone(&counter_export)).await;
    let (export, _retained_export, observed_export) = run_until_server_count(
        &server_export.url("/counted"),
        &counter_export,
        TARGET_REQUESTS,
        Some("retention-fixture".to_string()),
    )
    .await;

    assert_eq!(observed_plain, TARGET_REQUESTS);
    assert_eq!(observed_export, TARGET_REQUESTS);
    assert_eq!(
        plain.requests, TARGET_REQUESTS,
        "the no-export run must count every executed request: {plain:?}"
    );
    assert_eq!(plain.success, TARGET_REQUESTS);
    assert_eq!(plain.fail, 0);
    assert_eq!(
        plain.bytes,
        TARGET_REQUESTS * 2,
        "each `ok` response contributes exactly 2 streamed bytes"
    );
    assert_eq!(plain.dropped_scheduled, 0);
    assert_counters_equal(&plain, &export);
}

// SCENE:   operator runs without requesting an export
// SEAM:    LoadEngine run -> RunStats::get_results()
// ASSERTS: no per-request results are retained (the ring is not allocated
//          when exporting is not requested), while totals still count
// MUTANT:  allocate ResultLog unconditionally (0.1.2 behaviour), or drop
//          the `out_prefix` wiring in `LoadEngine::new`; the retained
//          length is TARGET_REQUESTS, not 0, and this goes red
//          (F-23, ticket 11). The helper enters through
//          `Harness::new_production_default` (= `LoadEngine::new`), so
//          this pins the production wiring; the explicit
//          `new_with_retention` seam is pinned separately below.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn requests_are_not_retained_without_an_export_prefix() {
    let counter = Arc::new(AtomicU64::new(0));
    let server = counted_ok_server(Arc::clone(&counter)).await;
    let (snapshot, retained, observed) =
        run_until_server_count(&server.url("/counted"), &counter, TARGET_REQUESTS, None).await;

    assert_eq!(observed, TARGET_REQUESTS);
    assert_eq!(snapshot.requests, TARGET_REQUESTS);
    assert!(
        retained.is_empty(),
        "without `--out` no ResultLog may be allocated, retained {} results",
        retained.len()
    );
}

// SCENE:   operator runs with an export requested
// SEAM:    LoadEngine run -> retained results -> CSV/JSON/summary files
// ASSERTS: all three report files are complete for the fixed workload:
//          header + TARGET_REQUESTS csv rows, TARGET_REQUESTS json records,
//          summary totals equal the snapshot counters
// MUTANT:  drop retention when exporting (or export from counters only
//          with an empty ring); csv/json row counts fall short and this
//          control goes red (ticket 11 preservation pin)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exported_reports_are_complete_when_retention_is_requested() {
    let counter = Arc::new(AtomicU64::new(0));
    let server = counted_ok_server(Arc::clone(&counter)).await;
    let (snapshot, retained, observed) = run_until_server_count(
        &server.url("/counted"),
        &counter,
        TARGET_REQUESTS,
        Some("retention-fixture".to_string()),
    )
    .await;

    assert_eq!(observed, TARGET_REQUESTS);
    assert_eq!(snapshot.requests, TARGET_REQUESTS);
    assert_eq!(
        retained.len() as u64,
        TARGET_REQUESTS,
        "an exporting run must retain every result of this short workload"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("run.csv");
    let json_path = dir.path().join("run.json");
    let summary_path = dir.path().join("run_summary.json");
    export_csv(&retained, csv_path.to_str().unwrap()).expect("csv export");
    export_json(&retained, json_path.to_str().unwrap()).expect("json export");
    export_summary(retained.len(), &snapshot, summary_path.to_str().unwrap())
        .expect("summary export");

    let csv = std::fs::read_to_string(&csv_path).expect("read csv back");
    assert_eq!(
        csv.lines().count() as u64,
        TARGET_REQUESTS + 1,
        "csv holds a header plus one row per retained result"
    );

    let decoded: Vec<ExperimentResult> =
        serde_json::from_str(&std::fs::read_to_string(&json_path).expect("read json back"))
            .expect("json must deserialize back to results");
    assert_eq!(decoded.len() as u64, TARGET_REQUESTS);

    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&summary_path).expect("read summary back"))
            .expect("summary must be valid JSON");
    assert_eq!(summary["total_requests"], TARGET_REQUESTS);
    assert_eq!(summary["total_success"], TARGET_REQUESTS);
    assert_eq!(summary["total_fail"], 0);
    assert_eq!(summary["results_retained"], TARGET_REQUESTS);
    assert_eq!(summary["dropped_scheduled"], 0);
    assert_eq!(summary["measurement_valid"], true);
}

// SCENE:   library embedder requests retained samples explicitly, with no
//          export prefix on the config (the ticket 11 seam the harness
//          `results()` contract now uses)
// SEAM:    Harness::new_with_retention -> LoadEngine::new_with_retention
//          -> RunStats::record -> results() / snapshot()
// ASSERTS: retain=true holds the recorded result, retain=false holds
//          nothing, and both count the request in the snapshot totals
// MUTANT:  ignore the flag (always retain, or never retain) in
//          `new_with_retention`; one arm's retained length goes red
//          (ticket 11 expand step, test-baseline-1c §11)
#[test]
fn explicit_retention_flag_controls_what_results_holds() {
    let retaining =
        Harness::new_with_retention(cfg_for("http://127.0.0.1:9/x"), true).expect("engine");
    retaining.stats().record(sample_result(200, true, None));

    let plain =
        Harness::new_with_retention(cfg_for("http://127.0.0.1:9/x"), false).expect("engine");
    plain.stats().record(sample_result(200, true, None));

    assert_eq!(
        retaining.results().len(),
        1,
        "retain=true must hold the recorded result for results()"
    );
    assert!(
        plain.results().is_empty(),
        "retain=false must hold nothing while totals still count"
    );
    assert_eq!(retaining.snapshot().requests, 1);
    assert_eq!(plain.snapshot().requests, 1);
}

fn sample_result(status: u16, success: bool, error: Option<&str>) -> ExperimentResult {
    ExperimentResult {
        timestamp: chrono::Utc::now(),
        latency: Duration::from_micros(1_000),
        service_time: Duration::from_micros(1_000),
        queue_wait: Duration::from_micros(1),
        status,
        success,
        bytes: 0,
        user_id: "seam".to_string(),
        query: "custom".to_string(),
        error: error.map(str::to_string),
        response_body: None,
    }
}

// SCENE:   results arrive carrying every HTTP status code, the edges of
//          the 100..=599 array, one out-of-range code, and one transport 0
// SEAM:    RunStats::record (the executor's production fold) -> snapshot()
// ASSERTS: every code 100..=599 is counted exactly once, 600 lands in the
//          cold fallback, and 0 never enters the status map
// MUTANT:  index the lock-free array with an off-by-one or drop codes
//          outside 200..=599; one present-and-equal assertion per code
//          goes red (F-23 cold-fallback/array edges, ticket 11)
#[test]
fn every_http_status_code_is_accounted_at_the_aggregation_seam() {
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    let stats = RunStats::new(tx);

    for code in 100..=599u16 {
        stats.record(sample_result(code, (200..300).contains(&code), None));
    }
    stats.record(sample_result(600, false, None));
    stats.record(sample_result(0, false, Some("transport down")));

    let snap = stats.snapshot();
    assert_eq!(snap.requests, 502, "every recorded result counts once");
    assert!(
        !snap.status_codes.contains_key(&0),
        "a transport failure has no status and must not enter the map"
    );
    assert_eq!(
        snap.status_codes.get(&600),
        Some(&1),
        "an out-of-array code must survive in the cold fallback"
    );
    let missing: Vec<u16> = (100..=599u16)
        .filter(|code| snap.status_codes.get(code) != Some(&1))
        .collect();
    assert!(
        missing.is_empty(),
        "every code in 100..=599 must be counted exactly once; missing/wrong: {missing:?}"
    );
    let accounted: u64 = snap.status_codes.values().sum();
    assert_eq!(
        accounted, 501,
        "500 array codes plus the 600 cold fallback; transport 0 excluded"
    );
}

// SCENE:   operator runs against the crate dummy target and against a real
//          axum route returning the top edge code 599
// SEAM:    LoadEngine run -> real dummy/axum responses -> snapshot()
// ASSERTS: dummy 200s sum to the request total, and the live 599 edge is
//          accounted with the exact server-observed count
// MUTANT:  drop or clamp codes outside a hardcoded set (e.g. 200..=599
//          treated as an exclusive range); the 599 assertion goes red
//          (ticket 11 edge preservation)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dummy_and_edge_status_codes_reach_the_snapshot() {
    let dummy = dummy_server().await;
    let mut cfg = Config {
        url: dummy.url("/fast"),
        target_rps: 100,
        steady_dur_secs: 1,
        timeout_secs: 5,
        ..Default::default()
    };
    cfg.max_concurrency = 32;
    let harness = Harness::new(cfg).expect("engine");
    harness.run().await;
    let snap = harness.snapshot();
    assert!(
        snap.requests > 0,
        "the dummy run must have executed requests"
    );
    assert_eq!(snap.dropped_scheduled, 0);
    let accounted: u64 = snap.status_codes.values().sum();
    assert_eq!(
        accounted, snap.requests,
        "every dummy response must be accounted exactly once: {snap:?}"
    );
    assert_eq!(
        snap.status_codes.get(&200),
        Some(&snap.requests),
        "the /fast dummy route answers only 200"
    );

    let counter = Arc::new(AtomicU64::new(0));
    let edge = counted_599_server(Arc::clone(&counter)).await;
    let (snap599, _retained, observed) =
        run_until_server_count(&edge.url("/counted"), &counter, TARGET_REQUESTS, None).await;
    assert_eq!(observed, TARGET_REQUESTS);
    assert_eq!(snap599.requests, TARGET_REQUESTS);
    assert_eq!(snap599.success, 0, "599 is not a success status");
    assert_eq!(
        snap599.status_codes.get(&599),
        Some(&TARGET_REQUESTS),
        "the top 100..=599 edge must be accounted from a real response"
    );
}
