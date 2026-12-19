//! engine_results_test — executor results, capture caps, byte accounting
//!
//! Category     : Integration Test
//! Component    : `LoadEngine::run -> executor -> retained ExperimentResult`
//!                and snapshot counters
//! Prerequisites: real axum/dummy/raw-socket targets on ephemeral ports,
//!                real `sh` children for script mode
//! Execution    : cargo test --test engine_results_test

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use futures_util::stream;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::sleep;

use rustress::core::config::{Config, Mode};
use rustress::core::constants::{
    MAX_CAPTURED_BODY_BYTES, MAX_DRAIN_CHUNK_ALLOWANCE_BYTES, MAX_DRAINED_BODY_BYTES,
    MAX_TRACKED_ERROR_KEYS, STATS_CHANNEL_CAPACITY, TRUNCATION_MARKER,
};
use rustress::core::result::ExperimentResult;
use rustress::core::snapshot::StatsSnapshot;
use rustress::dummy::server::BIG_BODY_BYTES;
use rustress::metrics::LatencyHistogram;
use rustress::runner::RunStats;

use common::{Harness, TestServer, cfg_for, dummy_server, serve, serve_capture};

fn is_uuid_v4(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b[14] == b'4'
        && matches!(b[19], b'8' | b'9' | b'a' | b'b')
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 8 | 13 | 18 | 23) || c.is_ascii_hexdigit())
}

fn assert_capture_complete(results: &[ExperimentResult]) {
    assert!(!results.is_empty(), "the engine executed no requests");
    for result in results {
        let body = result
            .response_body
            .as_deref()
            .expect("a 500 body must be captured");
        assert_eq!(body.chars().count(), MAX_CAPTURED_BODY_BYTES);
        assert!(!body.ends_with(TRUNCATION_MARKER));
        assert!(body.bytes().all(|b| b == b'x'));
    }
}

fn assert_capture_truncated_at_cap(results: &[ExperimentResult]) {
    assert!(!results.is_empty(), "no requests executed");
    for result in results {
        let body = result
            .response_body
            .as_deref()
            .expect("a 500 body must be captured");
        assert_eq!(
            body.chars().count(),
            MAX_CAPTURED_BODY_BYTES + TRUNCATION_MARKER.chars().count()
        );
        assert!(body.ends_with(TRUNCATION_MARKER));
    }
}

fn assert_all_bytes(results: &[ExperimentResult], expected: i64) {
    assert!(!results.is_empty(), "no requests attempted");
    for r in results {
        assert_eq!(r.bytes, expected);
    }
}

fn assert_latency_decomposes(results: &[ExperimentResult]) {
    assert!(!results.is_empty(), "the run must have produced results");
    for result in results {
        assert_eq!(result.latency, result.queue_wait + result.service_time);
    }
}

fn assert_all_thread_named_open_loop(results: &[ExperimentResult]) {
    assert!(!results.is_empty(), "the run must have retained rows");
    for r in results {
        assert_eq!(r.user_id, "open-loop");
    }
}

const DRAIN_CHUNK_BYTES: usize = 8 * 1024;
const FINITE_CHUNKS: usize = 2048;
const FINITE_TOTAL_BYTES: u64 = (DRAIN_CHUNK_BYTES * FINITE_CHUNKS) as u64;
static DRAIN_CHUNK: [u8; DRAIN_CHUNK_BYTES] = [b'x'; DRAIN_CHUNK_BYTES];

const SLOW_DRAIN_CHUNK_BYTES: usize = 64 * 1024;
static SLOW_CHUNK: [u8; SLOW_DRAIN_CHUNK_BYTES] = [b'x'; SLOW_DRAIN_CHUNK_BYTES];

#[derive(Clone, Default)]
struct DrainProbe {
    bytes_sent: Arc<AtomicU64>,
    dropped: Arc<AtomicBool>,
}

type BoxedByteStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<Bytes, std::io::Error>> + Send>>;

struct TrackedStream {
    inner: BoxedByteStream,
    bytes_sent: Arc<AtomicU64>,
    dropped: Arc<AtomicBool>,
}

impl futures_util::Stream for TrackedStream {
    type Item = Result<Bytes, std::io::Error>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let poll = std::pin::Pin::new(&mut self.inner).poll_next(cx);
        if let std::task::Poll::Ready(Some(Ok(chunk))) = &poll {
            self.bytes_sent
                .fetch_add(chunk.len() as u64, Ordering::Relaxed);
        }
        poll
    }
}

impl Drop for TrackedStream {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
    }
}

/// A finite 16 MiB chunked 200: exactly twice the drain cap.
async fn handler_finite_oversized(State(probe): State<DrainProbe>) -> Response {
    let stream = stream::unfold(0usize, |sent| async move {
        if sent >= FINITE_CHUNKS {
            return None;
        }
        Some((
            Ok::<Bytes, std::io::Error>(Bytes::from_static(&DRAIN_CHUNK)),
            sent + 1,
        ))
    });
    let tracked = TrackedStream {
        inner: Box::pin(stream),
        bytes_sent: Arc::clone(&probe.bytes_sent),
        dropped: Arc::clone(&probe.dropped),
    };
    Response::builder()
        .status(StatusCode::OK)
        .body(Body::from_stream(tracked))
        .expect("a statically-built response cannot fail to build")
}

/// An endless 200: one 64 KiB chunk every 5 ms, forever. Reading to EOF
/// never terminates; only the drain cap (or the 30 s request timeout) ends it.
async fn handler_endless_slow(State(probe): State<DrainProbe>) -> Response {
    let stream = stream::unfold(0u64, |sent| async move {
        tokio::time::sleep(Duration::from_millis(5)).await;
        Some((
            Ok::<Bytes, std::io::Error>(Bytes::from_static(&SLOW_CHUNK)),
            sent + 1,
        ))
    });
    let tracked = TrackedStream {
        inner: Box::pin(stream),
        bytes_sent: Arc::clone(&probe.bytes_sent),
        dropped: Arc::clone(&probe.dropped),
    };
    Response::builder()
        .status(StatusCode::OK)
        .body(Body::from_stream(tracked))
        .expect("a statically-built response cannot fail to build")
}

async fn oversized_server(probe: DrainProbe) -> TestServer {
    serve(
        Router::new()
            .route("/finite", get(handler_finite_oversized))
            .route("/endless", get(handler_endless_slow))
            .with_state(probe),
    )
    .await
}

/// One scheduled request against `url`, with a request timeout far beyond
/// the drain-cap time so only the cap can end an endless body quickly.
fn one_shot_config(url: &str) -> Config {
    Config {
        url: url.to_string(),
        target_rps: 1,
        steady_dur_secs: 1,
        timeout_secs: 30,
        max_concurrency: 4,
        ..Default::default()
    }
}

/// Every executed request must be a recorded failure whose counted bytes
/// stopped at (within one chunk past) the drain cap.
fn assert_drain_cap_failure(results: &[ExperimentResult], chunk_allowance: u64) {
    assert!(
        !results.is_empty(),
        "no request executed, so nothing was proven about the drain cap"
    );
    for (i, result) in results.iter().enumerate() {
        assert!(
            !result.success,
            "request {i}: a body past the drain cap must not count as \
             success: status={} bytes={}",
            result.status, result.bytes
        );
        assert!(
            result.error.is_some(),
            "request {i}: exceeding the drain cap must record an explicit \
             failure, got error=None with {} bytes",
            result.bytes
        );
        assert!(
            result.bytes > 0,
            "request {i}: bytes delivered before the cap must stay counted"
        );
        assert!(
            (result.bytes as u64) <= MAX_DRAINED_BODY_BYTES + chunk_allowance,
            "request {i}: reading must stop at the {}-byte drain cap (one \
             chunk of slack allowed), counted {} bytes",
            MAX_DRAINED_BODY_BYTES,
            result.bytes
        );
    }
}

/// A real socket that answers every connection with `response`, then closes.
struct RawTarget {
    port: u16,
    handle: JoinHandle<()>,
}

impl Drop for RawTarget {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

/// Accept connections and write `response` to each, then hang up.
async fn raw_target(response: &'static [u8]) -> RawTarget {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let port = listener.local_addr().expect("read bound port").port();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let _ = stream.write_all(response).await;
            let _ = stream.flush().await;
            let _ = stream.shutdown().await;
        }
    });
    RawTarget { port, handle }
}

/// A real port that nothing is listening on.
///
/// Bound then released, so a connect to it is refused by the kernel — a genuine
/// transport failure, not a synthesised one.
async fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    listener.local_addr().expect("read bound port").port()
}

/// Run against `url` long enough to make several attempts, then return the
/// snapshot.
async fn run_against(url: &str) -> rustress::core::snapshot::StatsSnapshot {
    let mut cfg = cfg_for(url);
    cfg.target_rps = 10;
    cfg.steady_dur_secs = 1;
    cfg.timeout_secs = 2;
    let harness = Harness::new(cfg).expect("config should construct an engine");
    harness.run().await;
    harness.snapshot()
}

/// Wire size of each streamed chunk.
const TP_CHUNK_BYTES: usize = 8 * 1024;

/// Number of chunks streamed, for `TP_CHUNKED_TOTAL_BYTES` overall.
const TP_CHUNK_COUNT: usize = 1024;

/// Total bytes the chunked fixture puts on the wire, with no `content-length`.
const TP_CHUNKED_TOTAL_BYTES: u64 = (TP_CHUNK_BYTES * TP_CHUNK_COUNT) as u64;

/// One immutable chunk, shared by every streamed frame.
///
/// Reusing one static buffer keeps the fixture's own footprint at 8 KB so it
/// cannot be mistaken for the client-side memory under test.
static TP_CHUNK: [u8; TP_CHUNK_BYTES] = [b'x'; TP_CHUNK_BYTES];

/// A real `200` whose body arrives as a chunked transfer with no
/// `content-length` header.
///
/// `stream::unfold` is deliberate: `stream::iter` over a `Vec` reports an exact
/// size hint, hyper would set `content-length` from it, and the fixture would
/// silently stop testing the thing it exists to test.
async fn handler_chunked() -> Response {
    let stream = futures_util::stream::unfold(0usize, |sent| async move {
        if sent >= TP_CHUNK_COUNT {
            return None;
        }
        Some((
            Ok::<Bytes, std::io::Error>(Bytes::from_static(&TP_CHUNK)),
            sent + 1,
        ))
    });
    Response::builder()
        .status(StatusCode::OK)
        .body(Body::from_stream(stream))
        .expect("a statically-built response cannot fail to build")
}

async fn chunked_server() -> TestServer {
    serve(Router::new().route("/chunked", get(handler_chunked))).await
}

/// A config whose run transfers a bounded amount of large-body traffic.
fn big_body_config(url: &str) -> rustress::core::config::Config {
    let mut cfg = cfg_for(url);
    cfg.target_rps = 20;
    cfg.steady_dur_secs = 1;
    cfg.max_concurrency = 8;
    cfg.timeout_secs = 10;
    cfg
}

/// Assert every retained result reported exactly `expected` bytes, and that
/// the aggregate is the exact sum of the per-request counts.
fn assert_bytes_measured(
    results: &[rustress::core::result::ExperimentResult],
    snap: &StatsSnapshot,
    expected: u64,
    label: &str,
) {
    assert!(
        !results.is_empty(),
        "{label}: the engine executed no requests, so nothing was proven about byte counting"
    );
    for (i, r) in results.iter().enumerate() {
        assert_eq!(
            r.bytes as u64, expected,
            "{label}: request {i} counted {} bytes, expected {expected}",
            r.bytes
        );
    }
    assert_eq!(
        snap.bytes,
        results.len() as u64 * expected,
        "{label}: the aggregate must be the exact sum of the per-request counts, \
         not a re-derived or clamped figure"
    );
}

/// Service time of the base of the distribution.
const FAST_MS: u64 = 5;

/// Service time of the tail.
const SLOW_MS: u64 = 250;

/// One request in `SLOW_EVERY` is a tail sample.
const SLOW_EVERY: u64 = 20;

/// Fraction of the distribution that is tail: 1 in `SLOW_EVERY`.
const TAIL_FRACTION: f64 = 1.0 / SLOW_EVERY as f64;

/// A real target with a deterministic 5%-at-250ms latency distribution.
///
/// The counter lives in the target, not in the assertions: the point is to
/// measure the engine's percentile maths against a known truth, so the truth
/// must be a property of the server rather than of the test's expectations.
async fn handler_spread(State(served): State<Arc<AtomicU64>>) -> &'static str {
    let n = served.fetch_add(1, Ordering::Relaxed);
    let ms = if n % SLOW_EVERY == 0 {
        SLOW_MS
    } else {
        FAST_MS
    };
    sleep(Duration::from_millis(ms)).await;
    "ok"
}

async fn spread_server() -> TestServer {
    serve(
        Router::new()
            .route("/spread", get(handler_spread))
            .with_state(Arc::new(AtomicU64::new(0))),
    )
    .await
}

/// Run against the known spread and return the resulting snapshot.
async fn run_against_spread() -> (rustress::core::snapshot::StatsSnapshot, u64) {
    let server = spread_server().await;
    let mut cfg = cfg_for(&server.url("/spread"));
    cfg.target_rps = 150;
    cfg.steady_dur_secs = 2;
    cfg.max_concurrency = 32;
    cfg.timeout_secs = 5;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;
    let requests = harness.snapshot().requests;
    (harness.snapshot(), requests)
}

/// Requests in the fixed workload: enough to prove counting, few enough to
/// stay exact under cancellation (one virtual user, 50 ms think time gives
/// the canceller a wide window after the last counted response).
const TARGET_REQUESTS: u64 = 10;

async fn handler_counted_599(State(counter): State<Arc<AtomicU64>>) -> (StatusCode, &'static str) {
    counter.fetch_add(1, Ordering::Relaxed);
    (
        StatusCode::from_u16(599).expect("599 is a valid status code"),
        "x",
    )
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

fn script_cfg(command: &str) -> Config {
    Config {
        url: String::new(),
        command: Some(command.to_string()),
        mode: Mode::Users,
        num_users: 1,
        steady_dur_secs: 1,
        timeout_secs: 5,
        ..Default::default()
    }
}

async fn body_server() -> common::TestServer {
    serve(
        Router::new()
            .route(
                "/ok4k",
                get(|| async { (StatusCode::OK, "x".repeat(4096)) }),
            )
            .route(
                "/err4k",
                get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "e".repeat(4096)) }),
            )
            .route(
                "/always500",
                get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
            ),
    )
    .await
}

// SCENE:   operator load-tests a 500 target returning a body of exactly the 2048-byte capture cap
// SEAM:    LoadEngine run -> executor body capture -> retained ExperimentResult
// ASSERTS: captured body is the full cap of 'x' bytes with no truncation marker on every result
// MUTANT:  mark a body of exactly the cap as truncated (off-by-one >=); the complete-capture assertions go red
/// A 500 whose body is exactly `MAX_CAPTURED_BODY_BYTES` is a *complete*
/// capture.
///
/// Catches the off-by-one that would mark every response truncated. That defect
/// sends an operator hunting for a multi-megabyte error page the target never
/// sent.
#[tokio::test]
async fn body_of_exactly_the_capture_cap_is_complete_not_truncated() {
    let server = dummy_server().await;
    let url = server.url(&format!("/sized?bytes={MAX_CAPTURED_BODY_BYTES}"));
    let harness = Harness::new(cfg_for(&url)).expect("config should construct an engine");

    harness.run().await;

    assert_capture_complete(&harness.results());
}

// SCENE:   operator load-tests a 500 target returning one byte past the capture cap
// SEAM:    LoadEngine run -> executor body capture -> retained ExperimentResult
// ASSERTS: captured body is cap bytes plus exactly one truncation marker on every result
// MUTANT:  keep the over-cap prefix without appending the marker; the truncated assertions go red
/// One byte past the cap is truncated, and says so.
///
/// Catches a capture that keeps the prefix without marking it: the retained text
/// would then be indistinguishable from a complete short body.
#[tokio::test]
async fn body_one_byte_past_the_capture_cap_is_marked_truncated() {
    let server = dummy_server().await;
    let url = server.url(&format!("/sized?bytes={}", MAX_CAPTURED_BODY_BYTES + 1));
    let harness = Harness::new(cfg_for(&url)).expect("config should construct an engine");

    harness.run().await;

    assert_capture_truncated_at_cap(&harness.results());
}

// SCENE:   operator load-tests a target returning a 100 KB body
// SEAM:    LoadEngine run -> executor drain-to-EOF -> per-request and aggregate bytes
// ASSERTS: every result counts 100000 bytes and the snapshot aggregate equals the sum
// MUTANT:  stop counting bytes at the capture cap; per-request bytes read 2048 instead of 100000
/// Capturing a prefix does not stop the transfer from being measured.
///
/// Catches an executor that abandons the body once the capture cap is reached:
/// bytes would stop accumulating and, worse, the connection would be dropped so
/// the next request paid a fresh handshake inside its measured service time.
#[tokio::test]
async fn an_oversized_body_is_drained_to_eof_and_every_byte_is_counted() {
    const BODY_BYTES: u64 = 100_000;

    let server = dummy_server().await;
    let url = server.url(&format!("/sized?bytes={BODY_BYTES}"));
    let harness = Harness::new(cfg_for(&url)).expect("config should construct an engine");

    harness.run().await;

    let results = harness.results();
    assert!(!results.is_empty(), "no requests executed");
    assert_all_bytes(&results, BODY_BYTES as i64);
    for result in &results {
        let body = result
            .response_body
            .as_deref()
            .expect("a 500 body must be captured for diagnostics");
        assert!(
            body.ends_with(TRUNCATION_MARKER),
            "100 KB is far past the 2 KB cap and must be marked truncated"
        );
    }

    let snapshot = harness.snapshot();
    assert_eq!(
        snapshot.bytes,
        results.len() as u64 * BODY_BYTES,
        "the aggregate byte counter must equal the sum of the per-request counts"
    );
}

// SCENE:   operator load-tests a 500 target with an over-cap body
// SEAM:    LoadEngine run -> executor capture + collector status map -> snapshot
// ASSERTS: status_codes[500] == requests, fail == requests, success == 0, and a non-empty 500 response sample is retained
// MUTANT:  swallow the status code with the captured body; status_codes[500] reads 0
/// An over-cap body still leaves the target's status visible.
///
/// Catches a capture path that swallows the status alongside the body, which
/// would let a run report 100% success against a target returning only 500s.
#[tokio::test]
async fn error_status_is_recorded_alongside_the_captured_body() {
    let server = dummy_server().await;
    let url = server.url(&format!("/sized?bytes={}", MAX_CAPTURED_BODY_BYTES * 4));
    let harness = Harness::new(cfg_for(&url)).expect("config should construct an engine");

    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(snapshot.requests > 0, "no requests executed");
    assert_eq!(
        snapshot.status_codes.get(&500),
        Some(&snapshot.requests),
        "the target's status must survive body capture: {:?}",
        snapshot.status_codes
    );
    assert_eq!(snapshot.fail, snapshot.requests);
    assert_eq!(snapshot.success, 0);
    assert!(
        snapshot
            .response_samples
            .get(&500)
            .is_some_and(|s| !s.is_empty()),
        "a 500 sample body must be retained for the report"
    );
}

// SCENE:   operator runs 30 rps for 1 s against a 4096-byte 500 target
// SEAM:    LoadEngine run -> retained results + snapshot counters
// ASSERTS: retained count == requests, dropped_scheduled == 0, and every retained row is a 500 failure
// MUTANT:  return early on the error/body path without recording; retained count lags requests
/// Every dispatched request produces exactly one counted, retained result.
///
/// Catches an executor that returns early on a short read, leaving the run
/// reporting fewer requests than it dispatched and no evidence of which ones.
#[tokio::test]
async fn every_dispatched_request_produces_exactly_one_result() {
    let server = dummy_server().await;
    let mut cfg = cfg_for(&server.url("/sized?bytes=4096"));
    cfg.target_rps = 30;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;

    let snapshot = harness.snapshot();
    let retained = harness.results();
    assert!(
        snapshot.requests > 0,
        "no requests executed, so the accounting below proves nothing"
    );
    assert_eq!(
        retained.len() as u64,
        snapshot.requests,
        "the retention ring must hold one entry per executed request while the \
         run is shorter than its capacity"
    );
    assert_eq!(
        snapshot.dropped_scheduled, 0,
        "an unsaturated run must shed nothing, so the executed count is the honest count"
    );
    assert!(
        retained.iter().all(|r| r.status == 500),
        "every retained result must carry the 500 the target returned"
    );
    assert!(
        retained.iter().all(|r| !r.success),
        "a 500 is not a success"
    );
}

// SCENE:   target streams a finite body twice the drain cap
// SEAM:    LoadEngine::run -> executor read_response -> retained ExperimentResult
// ASSERTS: each result is a failure with an error, and counted bytes stop
//          within one chunk past MAX_DRAINED_BODY_BYTES (not the full 16 MiB)
// MUTANT:  remove the cap check in read_response; the result becomes a 200
//          success counting all 16 MiB and this test goes red
#[tokio::test]
async fn a_body_past_the_drain_cap_is_a_recorded_failure_and_reading_stops() {
    let probe = DrainProbe::default();
    let server = oversized_server(probe.clone()).await;
    assert_eq!(
        FINITE_TOTAL_BYTES,
        2 * MAX_DRAINED_BODY_BYTES,
        "the fixture must stream exactly twice the cap, or it cannot tell \
         cap-stopped reading apart from drain-to-EOF"
    );
    let harness = Harness::new(one_shot_config(&server.url("/finite"))).expect("engine");

    tokio::time::timeout(Duration::from_secs(15), harness.run())
        .await
        .expect("a finite oversized body must finish well inside the deadline");

    let results = harness.results();
    assert_drain_cap_failure(&results, MAX_DRAIN_CHUNK_ALLOWANCE_BYTES);

    let deadline = Instant::now() + Duration::from_secs(2);
    while !probe.dropped.load(Ordering::Acquire) && Instant::now() < deadline {
        sleep(Duration::from_millis(20)).await;
    }
    assert!(
        probe.dropped.load(Ordering::Acquire),
        "server stream must be dropped promptly after drain-cap breach closes the socket"
    );

    let snapshot = harness.snapshot();
    assert_eq!(
        snapshot.success, 0,
        "no over-cap response may count as success: {snapshot:?}"
    );
    assert_eq!(
        snapshot.fail, snapshot.requests,
        "every over-cap response must be counted as a failure: {snapshot:?}"
    );
    assert_eq!(snapshot.inflight, 0, "the run must drain before returning");
}

// SCENE:   target streams an endless body, slowly
// SEAM:    LoadEngine::run -> executor read_response -> retained ExperimentResult
//          + server-side stream Drop & bytes-written counter
// ASSERTS: the run completes by the drain cap in well under the 30 s request
//          timeout, counted bytes stay within MAX_DRAIN_CHUNK_ALLOWANCE_BYTES,
//          the server stream drops promptly, and server bytes stay bounded
// MUTANT:  remove the cap check in read_response or keep the socket open; the
//          deadline fires or server bytes exceed 2 * MAX_DRAINED_BODY_BYTES
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endless_stream_is_cut_at_the_drain_cap_not_by_the_timeout() {
    let probe = DrainProbe::default();
    let server = oversized_server(probe.clone()).await;
    let harness = Harness::new(one_shot_config(&server.url("/endless"))).expect("engine");

    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(8), harness.run())
        .await
        .expect(
            "an endless body must be cut by the drain cap within seconds; \
             waiting for the request timeout pins the permit and the run",
        );
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(8),
        "the cap must end the run promptly, took {elapsed:?}"
    );

    let results = harness.results();
    assert_drain_cap_failure(&results, MAX_DRAIN_CHUNK_ALLOWANCE_BYTES);
    assert_eq!(harness.snapshot().inflight, 0);

    let deadline = Instant::now() + Duration::from_secs(2);
    while !probe.dropped.load(Ordering::Acquire) && Instant::now() < deadline {
        sleep(Duration::from_millis(20)).await;
    }
    assert!(
        probe.dropped.load(Ordering::Acquire),
        "server endless stream must be dropped promptly after drain-cap breach closes the socket"
    );
    let sent = probe.bytes_sent.load(Ordering::Relaxed);
    assert!(
        sent < 2 * MAX_DRAINED_BODY_BYTES,
        "server must stop emitting bytes promptly after socket close, sent {sent} bytes"
    );
}

// SCENE:   a raw socket returns 200 promising 100 bytes, delivers 10, then closes
// SEAM:    LoadEngine run -> executor stream error -> snapshot success/fail partition
// ASSERTS: requests > 0, errors recorded, fail == requests, success == 0
// MUTANT:  derive success from the status code alone and ignore outcome.error; the truncated 200 counts as success
/// A body that stops mid-transfer is a failed request, not a success.
///
/// The executor used to derive `success` from the status code alone and discard
/// `outcome.error`. A `200` whose body failed mid-transfer was recorded as a
/// success while its error message went to `error_counts`, so a run could report
/// 100% success against a target returning unusable responses.
///
/// Do not weaken these assertions. They are the guard for that regression. The
/// status here is a perfectly good `200`; the response never finished arriving.
#[tokio::test]
async fn a_truncated_response_is_counted_as_a_failure_not_a_success() {
    // 200 OK, promise 100 bytes, deliver 10, then close.
    let target = raw_target(
        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nContent-Type: text/plain\r\n\r\n0123456789",
    )
    .await;

    let snapshot = run_against(&format!("http://127.0.0.1:{}/truncated", target.port)).await;

    assert!(
        snapshot.requests > 0,
        "the engine must have attempted requests, otherwise this proves nothing"
    );
    assert!(
        !snapshot.error_counts.is_empty(),
        "a body that stopped mid-transfer must be recorded as an error: {:?}",
        snapshot.error_counts
    );
    assert_eq!(
        snapshot.fail, snapshot.requests,
        "DEFECT (src/runner/executor.rs:62): every request that failed to complete \
         must be counted as a failure, not a success. Got success={} fail={} \
         requests={}. `success` is derived from the status code alone and ignores \
         `outcome.error`.",
        snapshot.success, snapshot.fail, snapshot.requests
    );
    assert_eq!(
        snapshot.success, 0,
        "DEFECT (src/runner/executor.rs:62): a 200 that never delivered its body is \
         not a success. Got success={}",
        snapshot.success
    );
    assert_eq!(
        snapshot.fail + snapshot.success,
        snapshot.requests,
        "success and failure counts must partition the request count"
    );
}

// SCENE:   operator runs against a closed port that refuses every connection
// SEAM:    LoadEngine run -> executor transport error -> snapshot error_counts/status_codes
// ASSERTS: success == 0, fail == requests, no status_codes entry, error keys sum to requests and stay within budget
// MUTANT:  fold transport failures into status_codes[0]; the empty-status-map assertion goes red
/// A refused connection is recorded as a transport error with no status code.
///
/// Catches a connection failure being folded into the status-code map, which
/// would report `0` as a response code the target never sent.
#[tokio::test]
async fn a_refused_connection_is_a_transport_error_with_no_status_code() {
    let port = closed_port().await;
    let snapshot = run_against(&format!("http://127.0.0.1:{port}/refused")).await;

    assert!(snapshot.requests > 0, "no requests attempted");
    assert_eq!(
        snapshot.success, 0,
        "a refused connection cannot be a success"
    );
    assert_eq!(snapshot.fail, snapshot.requests);
    assert!(
        !snapshot.error_counts.is_empty(),
        "the connection error must be recorded: {:?}",
        snapshot.error_counts
    );
    assert!(
        snapshot.status_codes.is_empty(),
        "a request that never received a response has no status code: {:?}",
        snapshot.status_codes
    );
    assert_eq!(snapshot.bytes, 0, "nothing was transferred");
    assert_eq!(
        snapshot.error_counts.values().sum::<u64>(),
        snapshot.requests,
        "every failed request must be counted under some error key"
    );
    assert!(
        snapshot.error_counts.len() <= MAX_TRACKED_ERROR_KEYS + 1,
        "the error key space must stay bounded: {:?}",
        snapshot.error_counts.keys().collect::<Vec<_>>()
    );
}

// SCENE:   a raw socket accepts then closes without sending a byte
// SEAM:    LoadEngine run -> executor empty-response error -> snapshot
// ASSERTS: success == 0, fail == requests, and errors are recorded
// MUTANT:  treat an immediately closed connection as a valid empty 200; success goes non-zero
/// A server that accepts and hangs up without a byte must not be reported as a
/// successful empty response.
///
/// Catches a client that treats an immediately-closed connection as a valid
/// zero-length `200`.
#[tokio::test]
async fn a_connection_closed_before_any_response_is_a_failure() {
    let target = raw_target(b"").await;
    let snapshot = run_against(&format!("http://127.0.0.1:{}/empty", target.port)).await;

    assert!(snapshot.requests > 0, "no requests attempted");
    assert_eq!(snapshot.success, 0, "no response was ever received");
    assert_eq!(snapshot.fail, snapshot.requests);
    assert!(!snapshot.error_counts.is_empty());
}

// SCENE:   a raw socket returns 200, delivers 10 of 100 promised bytes, then closes
// SEAM:    LoadEngine run -> executor partial drain -> retained result bytes
// ASSERTS: every retained result counts exactly the 10 delivered bytes
// MUTANT:  discard partial-transfer bytes on error; retained bytes read 0
/// A response that is cut off must still contribute the bytes it did deliver.
///
/// Catches a counter that discards partial transfers, which under-reports
/// throughput against any target that resets connections.
#[tokio::test]
async fn a_truncated_response_still_counts_the_bytes_it_delivered() {
    let target = raw_target(
        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nContent-Type: text/plain\r\n\r\n0123456789",
    )
    .await;

    let mut cfg = cfg_for(&format!("http://127.0.0.1:{}/truncated", target.port));
    cfg.target_rps = 5;
    cfg.steady_dur_secs = 1;
    cfg.timeout_secs = 2;
    let harness = Harness::new(cfg).expect("config should construct an engine");
    harness.run().await;

    assert_all_bytes(&harness.results(), 10);
}

// SCENE:   operator streams an 8 MiB chunked 200 with no content-length
// SEAM:    LoadEngine run -> executor stream counting -> per-request + aggregate bytes
// ASSERTS: every result and the aggregate count the full streamed bytes
// MUTANT:  trust content_length() instead of the stream; bytes read 0
/// A chunked body with no `content-length` is still measured in full.
///
/// Catches an executor that reads `content_length()` instead of the stream:
/// every request would report `0` bytes and the run would claim zero throughput
/// against a target that actually sent eight megabytes per request.
#[tokio::test]
async fn chunked_bytes_are_counted_from_the_stream_not_from_content_length() {
    let server = chunked_server().await;

    // Fixture validation: prove the response really has no content-length,
    // otherwise the assertions below would pass even against a client that
    // trusted the header.
    let probe = reqwest::Client::new()
        .get(server.url("/chunked"))
        .send()
        .await
        .expect("the chunked fixture must answer a direct GET");
    assert_eq!(probe.status(), StatusCode::OK);
    assert_eq!(
        probe.content_length(),
        None,
        "the chunked fixture must not advertise a content-length, or it is not \
         testing chunked byte counting"
    );
    let mut probed = 0u64;
    let mut probe_body = probe;
    while let Some(chunk) = probe_body
        .chunk()
        .await
        .expect("draining the fixture must succeed")
    {
        probed += chunk.len() as u64;
    }
    assert_eq!(
        probed, TP_CHUNKED_TOTAL_BYTES,
        "the fixture must actually put {TP_CHUNKED_TOTAL_BYTES} bytes on the wire"
    );

    let harness = Harness::new(big_body_config(&server.url("/chunked")))
        .expect("config should construct an engine");
    harness.run().await;

    let results = harness.results();
    let snapshot = harness.snapshot();
    assert_bytes_measured(&results, &snapshot, TP_CHUNKED_TOTAL_BYTES, "chunked");
}

// SCENE:   operator runs against a content-length 8 MiB 200 fixture
// SEAM:    LoadEngine run -> executor counted drain -> per-request + aggregate bytes
// ASSERTS: bytes are counted exactly once per request and in aggregate
// MUTANT:  charge the length header plus the streamed bytes; counts double once
/// A `content-length` body is measured identically, so the two paths agree.
///
/// Catches a drain that double-counts when a length *is* advertised, or that
/// charges the length header plus the streamed bytes.
#[tokio::test]
async fn content_length_bytes_are_counted_exactly_once() {
    let server = dummy_server().await;
    let probe = reqwest::Client::new()
        .get(server.url("/big-ok"))
        .send()
        .await
        .expect("the sized fixture must answer a direct GET");
    assert_eq!(
        probe.content_length(),
        Some(BIG_BODY_BYTES as u64),
        "this fixture must advertise a content-length, or it is not the control"
    );

    let harness = Harness::new(big_body_config(&server.url("/big-ok")))
        .expect("config should construct an engine");
    harness.run().await;

    let results = harness.results();
    let snapshot = harness.snapshot();
    assert_bytes_measured(&results, &snapshot, BIG_BODY_BYTES as u64, "content-length");
}

// SCENE:   operator runs against an always-500 big-body fixture
// SEAM:    LoadEngine run -> executor drain on the error path -> byte counters
// ASSERTS: failed responses still count every body byte
// MUTANT:  accumulate bytes only on success; the 500 run reports 0 bytes
/// A failed response's body is still counted.
///
/// Catches a counter that only accumulates on success, which would report zero
/// throughput for exactly the responses an operator is investigating.
#[tokio::test]
async fn error_response_bytes_are_counted_too() {
    let server = dummy_server().await;
    let harness = Harness::new(big_body_config(&server.url("/big")))
        .expect("config should construct an engine");
    harness.run().await;

    let results = harness.results();
    let snapshot = harness.snapshot();
    assert!(snapshot.fail > 0, "the /big fixture always returns 500");
    assert_bytes_measured(&results, &snapshot, BIG_BODY_BYTES as u64, "500");
}

// SCENE:   a failing script floods stderr past the capture cap (ASCII)
// SEAM:    LoadEngine run (script mode, real `sh -c`) -> retained
//          ExperimentResult.response_body
// ASSERTS: the retained capture ends with exactly one TRUNCATION_MARKER,
//          holds exactly MAX_CAPTURED_BODY_BYTES of stderr plus the marker,
//          and the run attempts at least one script (upstream not silent)
// MUTANT:  keep the second truncate_capture() pass in execute_script; it
//          re-cuts the already-marked capture to 2,048 chars, the marker
//          is sliced off, and this test goes red (F-24, ticket 07)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_flooded_script_stderr_keeps_exactly_one_truncation_marker() {
    let harness = Harness::new(script_cfg(
        "head -c 100000 /dev/zero | tr '\\0' 'E' 1>&2; exit 3",
    ))
    .expect("engine");
    harness.run().await;

    let results = harness.results();
    assert!(
        !results.is_empty(),
        "the script must have been attempted (upstream producer silent)"
    );
    let body = results[0]
        .response_body
        .as_deref()
        .expect("a failed script must retain its stderr capture");
    assert!(
        body.ends_with(TRUNCATION_MARKER),
        "the marker added by the capture cap must survive execute_script, \
         got tail {:?}",
        &body[body.len().saturating_sub(40)..]
    );
    assert_eq!(
        body.matches(TRUNCATION_MARKER).count(),
        1,
        "exactly one truncation marker must be present"
    );
    assert_eq!(
        body.len(),
        MAX_CAPTURED_BODY_BYTES + TRUNCATION_MARKER.len(),
        "the capture is the byte cap of stderr plus the marker"
    );
    assert!(
        body[..MAX_CAPTURED_BODY_BYTES].bytes().all(|b| b == b'E'),
        "the retained prefix must be the script's stderr bytes"
    );
}

// SCENE:   a failing script floods stderr with multibyte text past the cap
// SEAM:    LoadEngine run (script mode, real `sh -c`) -> retained
//          ExperimentResult.response_body
// ASSERTS: the capture is bounded by the BYTE cap (2,048 bytes = 1,024
//          two-byte 'é' characters), stays valid UTF-8 (it is a String),
//          and carries exactly one truncation marker. This is a guard
//          that must stay green while the double truncation is removed:
//          a char-based or byte-slicing reimplementation breaks it.
// MUTANT:  widen the retained capture to 2,048 chars (the old second-pass
//          semantics) or slice bytes without a char-boundary check; the
//          retained 'é' count doubles or the capture panics (ticket 07)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multibyte_script_stderr_is_byte_capped_with_one_marker() {
    let harness = Harness::new(script_cfg(
        "i=0; while [ $i -lt 5000 ]; do printf 'é' 1>&2; i=$((i+1)); done; exit 3",
    ))
    .expect("engine");
    harness.run().await;

    let results = harness.results();
    assert!(
        !results.is_empty(),
        "the script must have been attempted (upstream producer silent)"
    );
    let body = results[0]
        .response_body
        .as_deref()
        .expect("a failed script must retain its stderr capture");
    assert_eq!(
        body.matches(TRUNCATION_MARKER).count(),
        1,
        "exactly one truncation marker must be present: {body:?}"
    );
    let retained = body
        .strip_suffix(TRUNCATION_MARKER)
        .expect("marker checked above");
    assert_eq!(
        retained.len(),
        MAX_CAPTURED_BODY_BYTES,
        "the byte cap retains exactly 2,048 stderr bytes before the marker"
    );
    assert_eq!(
        retained.chars().count(),
        MAX_CAPTURED_BODY_BYTES / 2,
        "2,048 bytes of two-byte 'é' is exactly 1,024 characters"
    );
    assert!(
        retained.chars().all(|c| c == 'é'),
        "the retained prefix must be whole multibyte characters"
    );
}

// SCENE:   operator compares latency decomposition on retained HTTP results
// SEAM:    LoadEngine run -> retained ExperimentResults (public fields)
// ASSERTS: for every result, latency == queue_wait + service_time exactly,
//          which holds only if one finish instant is read per request
// MUTANT:  restore the two successive Instant::now() reads for latency and
//          service_time in execute_http; the fields disagree by the gap
//          between the reads and this test goes red (F-07, ticket 07)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn http_result_latency_equals_queue_wait_plus_service_time() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;
    let harness = Harness::new(cfg_for(&server.url("/fast"))).expect("engine");
    harness.run().await;

    assert_latency_decomposes(&harness.results());
}

// SCENE:   operator compares latency decomposition on retained script results
// SEAM:    LoadEngine run (script mode) -> retained ExperimentResults
// ASSERTS: for every script result, latency == queue_wait + service_time
//          exactly (single clock read on the script path too)
// MUTANT:  leave the two Instant::now() reads in execute_script (or in
//          failed_outcome); the decomposition disagrees and this test
//          goes red (F-07, ticket 07)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_result_latency_equals_queue_wait_plus_service_time() {
    let harness = Harness::new(script_cfg("echo hello")).expect("engine");
    harness.run().await;

    assert_latency_decomposes(&harness.results());
}

// SCENE:   operator runs against a deterministic 95%-at-5ms / 5%-at-250ms latency spread
// SEAM:    LoadEngine run -> executor service times -> snapshot percentiles
// ASSERTS: p50 at the base, p90 below p99 in the tail, p99 <= max, max >= 250 ms and mean < 250 ms
// MUTANT:  pass a percentage where value_at_quantile expects a 0.0-1.0 fraction; every percentile collapses to the max
/// A known latency spread must produce strictly increasing percentiles.
///
/// Fails if the quantile scale is wrong (all four collapse onto the maximum),
/// if the tail is invisible (p99 at the base), or if the base is inflated by
/// queueing (p50 far above the target's own service time).
#[tokio::test]
async fn percentiles_increase_strictly_across_a_known_latency_spread() {
    let (snap, requests) = run_against_spread().await;

    assert!(
        requests >= 150,
        "the run must sample enough requests to place p99 inside the tail, got {requests}"
    );
    assert_eq!(
        snap.dropped_scheduled, 0,
        "a shed run has no valid latency figures to assert on"
    );

    // The tail must be 1% of samples, so p99 has to land in it.
    let tail_pct = TAIL_FRACTION * 100.0;
    let expected_p99 = FAST_MS as f64 + TAIL_FRACTION * (SLOW_MS - FAST_MS) as f64;
    assert!(
        snap.p99_service_ms > 100.0,
        "p99 is {}ms; with {tail_pct:.0}% of requests stalling at {SLOW_MS}ms, \
         p99 must land in the tail (analytic expectation about {expected_p99:.0}ms). \
         A p99 at the base means the tail was never recorded.",
        snap.p99_service_ms
    );

    assert!(
        snap.p50_service_ms < 25.0,
        "p50 is {}ms; 95% of requests complete in {FAST_MS}ms, so the median must sit \
         at the base, not at the tail",
        snap.p50_service_ms
    );
    assert!(
        snap.p50_service_ms <= snap.p90_service_ms,
        "p50 ({}) must not exceed p90 ({})",
        snap.p50_service_ms,
        snap.p90_service_ms
    );
    assert!(
        snap.p90_service_ms < snap.p99_service_ms,
        "p90 ({}) must be below p99 ({}); with a 5% tail, p90 is still in the base \
         and p99 is in the tail",
        snap.p90_service_ms,
        snap.p99_service_ms
    );
    assert!(
        snap.p99_service_ms <= snap.max_service_ms,
        "p99 ({}) cannot exceed the maximum ({})",
        snap.p99_service_ms,
        snap.max_service_ms
    );
    assert!(
        snap.p50_service_ms >= 0.0 && snap.p50_service_ms < snap.max_service_ms,
        "the base of the distribution must be the minimum, got p50={} max={}",
        snap.p50_service_ms,
        snap.max_service_ms
    );
    assert!(
        snap.max_service_ms >= SLOW_MS as f64,
        "max service time is {}ms; the fixture stalls at {SLOW_MS}ms, so the tail was never exercised",
        snap.max_service_ms
    );
    assert!(
        snap.mean_service_ms < SLOW_MS as f64,
        "mean service time is {}ms; a 5% tail cannot lift the mean to {SLOW_MS}ms",
        snap.mean_service_ms
    );
}

// SCENE:   operator points the body at an empty @file
// SEAM:    LoadEngine run -> real axum capture server -> observed headers/body
// ASSERTS: every captured request carries no body bytes and no Content-Type
//          header at all, and the capture count equals the snapshot count
// MUTANT:  treat empty @file content as a present (empty) static body
//          (0.1.2); Content-Type: application/json is injected and this
//          test goes red (F-08/source-review bug 4, ticket 10)
#[tokio::test]
async fn an_empty_body_file_sends_no_body_and_no_content_type() {
    let (server, seen) = serve_capture().await;

    let empty = tempfile::NamedTempFile::new().expect("empty fixture");
    let mut cfg = cfg_for(&server.url("/capture"));
    cfg.method = "POST".to_string();
    cfg.body = Some(format!("@{}", empty.path().display()));

    let harness = Harness::new(cfg).expect("engine");
    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(snapshot.requests > 0, "the run must have sent requests");
    let wire = seen.requests();
    assert_eq!(
        wire.len() as u64,
        snapshot.requests,
        "every counted request must have been captured at the server"
    );
    for req in &wire {
        let (uri, content_type, body) = (
            &req.uri,
            req.headers
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string),
            &req.body,
        );
        assert_eq!(body.len(), 0, "empty @file must send no body bytes: {uri}");
        assert_eq!(
            content_type, None,
            "empty @file must not inject a Content-Type: {uri}"
        );
    }
}

// SCENE:   operator sends a non-empty inline body with no explicit type
// SEAM:    LoadEngine run -> real axum capture server -> observed headers/body
// ASSERTS: the body arrives verbatim and Content-Type is injected; this is
//          the positive control proving the capture can see a Content-Type
// MUTANT:  never inject Content-Type; the positive control goes red and the
//          empty-@file negative above would be vacuous
#[tokio::test]
async fn a_nonempty_body_still_injects_content_type_at_the_server() {
    let (server, seen) = serve_capture().await;

    let mut cfg = cfg_for(&server.url("/capture"));
    cfg.method = "POST".to_string();
    cfg.body = Some("{\"id\":7}".to_string());

    let harness = Harness::new(cfg).expect("engine");
    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(snapshot.requests > 0, "the run must have sent requests");
    let wire = seen.requests();
    assert_eq!(wire.len() as u64, snapshot.requests);
    for req in &wire {
        let (_uri, content_type, body) = (
            &req.uri,
            req.headers
                .get(axum::http::header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string),
            &req.body,
        );
        assert_eq!(body, "{\"id\":7}", "the static body must arrive verbatim");
        assert_eq!(
            content_type.as_deref(),
            Some("application/json"),
            "a carried body with no explicit type must declare one"
        );
    }
}

// SCENE:   closed-loop user whose URL embeds {{ user_id }}
// SEAM:    LoadEngine run (Users mode) -> real axum capture server -> URI
// ASSERTS: every captured URI carries the rendered user id (a UUID-shaped
//          value), never the literal directive text
// MUTANT:  send templated parts verbatim; captured URIs contain the literal
//          `{{ user_id }}` and this control goes red
#[tokio::test]
async fn a_templated_request_still_renders_at_the_server() {
    let (server, seen) = serve_capture().await;

    let cfg = Config {
        url: server.url("/capture?u={{ user_id }}"),
        mode: rustress::core::config::Mode::Users,
        num_users: 1,
        think_time_ms: 50,
        steady_dur_secs: 1,
        timeout_secs: 5,
        ..Default::default()
    };
    let harness = Harness::new(cfg).expect("engine");
    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(snapshot.requests > 0, "the user must have sent requests");
    assert_eq!(snapshot.success, snapshot.requests);
    let wire = seen.requests();
    assert_eq!(wire.len() as u64, snapshot.requests);
    for req in &wire {
        let uri = &req.uri;
        assert!(!uri.contains("{{"), "directive leaked to the wire: {uri}");
        assert!(
            !uri.contains("user_id"),
            "directive leaked to the wire: {uri}"
        );
        let rendered = uri
            .split("?u=")
            .nth(1)
            .expect("the rendered user id query value must be present");
        assert!(
            is_uuid_v4(rendered),
            "the closed-loop user_id renders as its UUID: {uri}"
        );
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

// SCENE:   operator load-tests a target returning 4 KB bodies with 200
// SEAM:    LoadEngine (retention harness) -> executor -> real axum /ok4k
//          -> retained results
// ASSERTS: every retained result has bytes == 4096 (the full body really
//          crossed the wire — positive control) and response_body is None:
//          a clean truncated-at-cap 200 must not allocate/retain a capture
// MUTANT:  retain the truncated 2xx capture with marker (current F-26
//          path); response_body is Some(2 KB + marker) on every result (B2)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_four_kb_200_retains_no_response_body() {
    let server = body_server().await;
    let harness = Harness::new(cfg_for(&server.url("/ok4k"))).expect("engine");

    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(snapshot.requests > 0, "the run must have executed requests");
    assert_eq!(snapshot.success, snapshot.requests);
    assert_eq!(snapshot.fail, 0);

    let results = harness.results();
    assert_eq!(
        results.len() as u64,
        snapshot.requests,
        "every completed request must be retained by the harness"
    );
    for result in &results {
        assert_eq!(
            result.bytes, 4096,
            "the 4 KB body must really have been received: {result:?}"
        );
        assert!(
            result.response_body.is_none(),
            "a clean 200 over the capture cap must retain no body, got {:?}",
            result.response_body.as_ref().map(|b| b.len())
        );
    }
}

// SCENE:   operator load-tests a target returning 4 KB bodies with 500
// SEAM:    LoadEngine (retention harness) -> executor -> real axum /err4k
//          -> retained results
// ASSERTS: every retained result carries the capped diagnostic body:
//          exactly MAX_CAPTURED_BODY_BYTES of payload plus the truncation
//          marker, ending with the marker. Positive control proving the
//          200 case above is not vacuous — capture still works for errors.
// MUTANT:  drop capture for all statuses (return None unconditionally);
//          the 500 body assertion goes red and error diagnosis is lost (B2)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_four_kb_500_retains_the_capped_body_with_marker() {
    let server = body_server().await;
    let harness = Harness::new(cfg_for(&server.url("/err4k"))).expect("engine");

    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(snapshot.requests > 0, "the run must have executed requests");
    assert_eq!(snapshot.fail, snapshot.requests);
    assert_eq!(snapshot.success, 0);

    let results = harness.results();
    assert_eq!(results.len() as u64, snapshot.requests);
    for result in &results {
        assert_eq!(result.bytes, 4096, "full 4 KB body received: {result:?}");
        let body = result
            .response_body
            .as_deref()
            .expect("a 500 over the capture cap must retain its diagnostic body");
        assert!(
            body.ends_with(TRUNCATION_MARKER),
            "a truncated capture must carry the marker: ...{:?}",
            &body[body.len().saturating_sub(32)..]
        );
        let retained = body
            .strip_suffix(TRUNCATION_MARKER)
            .expect("marker checked above");
        assert_eq!(
            retained.len(),
            MAX_CAPTURED_BODY_BYTES,
            "the retained prefix must be exactly the capture cap"
        );
        assert!(
            retained.bytes().all(|b| b == b'e'),
            "the retained prefix must be body bytes, not filler"
        );
    }
}

// SCENE:   operator load-tests a target that always returns 500
// SEAM:    LoadEngine (retention harness) -> executor -> real axum
//          /always500 -> StatsSnapshot counters + retained results
// ASSERTS: counts remain exact under an all-error run: fail == requests,
//          success == 0, status_codes[500] == requests, and the retained
//          ring holds exactly one result per request. Integration control
//          for B9 (the merge-allocation/lock half is bench-only).
// MUTANT:  drop or double-count results on the error path (e.g. record
//          under the samples lock only); a count here diverges (B9)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_all_error_run_counts_every_request_exactly() {
    let server = body_server().await;
    let harness = Harness::new(cfg_for(&server.url("/always500"))).expect("engine");

    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(
        snapshot.requests >= 10,
        "the run must have executed many requests, got {}",
        snapshot.requests
    );
    assert_eq!(snapshot.success, 0);
    assert_eq!(snapshot.fail, snapshot.requests);
    assert_eq!(
        snapshot.status_codes.get(&500),
        Some(&snapshot.requests),
        "every request must land in the 500 counter"
    );
    assert_eq!(
        snapshot.success + snapshot.fail,
        snapshot.requests,
        "success + fail must equal requests exactly"
    );
    let results = harness.results();
    assert_eq!(
        results.len() as u64,
        snapshot.requests,
        "the ring must hold one retained result per request"
    );
    assert!(
        results.iter().all(|r| r.status == 500 && !r.success),
        "every retained result must be the observed 500 failure"
    );
}

// SCENE:   operator runs a static open-loop (RPS) request against a fast target with retention
// SEAM:    LoadEngine run (RPS mode, static URL) -> retained ExperimentResults -> CSV threadName column
// ASSERTS: every retained row and every CSV threadName cell is exactly "open-loop"
// MUTANT:  copy the static context's empty user_id into threadName verbatim; rows read "" and this pin goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rps_mode_rows_carry_the_open_loop_thread_name() {
    let server = dummy_server().await;
    let harness = Harness::new(cfg_for(&server.url("/fast"))).expect("engine");
    harness.run().await;

    let results = harness.results();
    assert_all_thread_named_open_loop(&results);

    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("rps.csv");
    rustress::export::export_csv(&results, csv_path.to_str().unwrap()).expect("csv export");
    let csv = std::fs::read_to_string(csv_path).expect("read csv back");
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    let headers = reader.headers().expect("csv header").clone();
    let thread_idx = headers
        .iter()
        .position(|h| h == "thread_name")
        .expect("csv must carry a thread_name column");
    let rows: Vec<csv::StringRecord> = reader
        .records()
        .collect::<Result<_, _>>()
        .expect("every csv row must parse");
    assert_eq!(rows.len(), results.len());
    for row in &rows {
        assert_eq!(
            &row[thread_idx], "open-loop",
            "every RPS row must name the open-loop thread: {row:?}"
        );
    }
}

// SCENE:   multiple idle LatencyHistograms are constructed, then a low-request
//          small-body LoadEngine run executes against /fast
// SEAM:    LatencyHistogram::new / LoadEngine::run -> /proc/self/status VmRSS
// ASSERTS: 16 idle histograms fault < 4 MiB (lazy allocation; eager allocates
//          16 * 17 * ~210 KiB ~= 57 MiB), and the low-req run stays < 20 MiB
// MUTANT:  allocate all 16 shards + merge_scratch eagerly in
//          LatencyHistogram::new(); the idle RSS delta jumps past 50 MiB and
//          this non-ignored ceiling test goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn small_body_idle_and_low_req_rss_ceiling() {
    let Some(before_idle) = common::rss_bytes() else {
        return;
    };
    let histograms: Vec<LatencyHistogram> = (0..16).map(|_| LatencyHistogram::new()).collect();
    std::hint::black_box(&histograms);
    let after_idle = common::rss_bytes().expect("linux exposes VmRSS");
    let idle_delta = after_idle.saturating_sub(before_idle);
    assert!(
        idle_delta < 4 * 1024 * 1024,
        "16 idle LatencyHistograms must stay under 4 MiB (lazy allocation), grew by {} KiB",
        idle_delta / 1024
    );
    drop(std::hint::black_box(histograms));

    let server = dummy_server().await;
    let before_run = common::rss_bytes().expect("linux exposes VmRSS");
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.target_rps = 20;
    cfg.steady_dur_secs = 1;
    cfg.max_concurrency = 4;
    let harness = Harness::new(cfg).expect("engine");
    harness.run().await;
    let after_run = common::rss_bytes().expect("linux exposes VmRSS");

    let snap = harness.snapshot();
    assert!(
        snap.requests > 0,
        "positive control: run must send requests"
    );
    assert_eq!(snap.fail, 0, "small-body run must succeed cleanly");
    let run_delta = after_run.saturating_sub(before_run);
    assert!(
        run_delta < 20 * 1024 * 1024,
        "low-request small-body run must stay under 20 MiB RSS delta, grew by {} KiB",
        run_delta / 1024
    );
}
