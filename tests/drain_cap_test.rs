//! ============================================================================
//! drain_cap_test — a body past MAX_DRAINED_BODY_BYTES stops the read
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::executor::read_response` via `LoadEngine::run`
//! Prerequisites: none (real axum targets streaming on ephemeral ports)
//! Execution    : cargo test --test drain_cap_test
//! ============================================================================
//!
//! Ticket 03 / F-06: the executor drains every body to EOF, so an unbounded
//! stream pins its concurrency permit until the request timeout. The Phase 1
//! contract stops reading at `MAX_DRAINED_BODY_BYTES` (8 MiB), records a
//! failure, and drops the dirty socket. Assertions are on the retained
//! `ExperimentResult`s and the snapshot — the observable exit.

mod common;

use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use futures_util::stream;

use rustress::core::config::Config;
use rustress::core::constants::MAX_DRAINED_BODY_BYTES;
use rustress::core::result::ExperimentResult;

use common::{Harness, TestServer, serve};

const CHUNK_BYTES: usize = 8 * 1024;
const FINITE_CHUNKS: usize = 2048;
const FINITE_TOTAL_BYTES: u64 = (CHUNK_BYTES * FINITE_CHUNKS) as u64;
static CHUNK: [u8; CHUNK_BYTES] = [b'x'; CHUNK_BYTES];

const SLOW_CHUNK_BYTES: usize = 64 * 1024;
static SLOW_CHUNK: [u8; SLOW_CHUNK_BYTES] = [b'x'; SLOW_CHUNK_BYTES];

/// A finite 16 MiB chunked 200: exactly twice the drain cap.
async fn handler_finite_oversized() -> Response {
    let stream = stream::unfold(0usize, |sent| async move {
        if sent >= FINITE_CHUNKS {
            return None;
        }
        Some((
            Ok::<Bytes, std::io::Error>(Bytes::from_static(&CHUNK)),
            sent + 1,
        ))
    });
    Response::builder()
        .status(StatusCode::OK)
        .body(Body::from_stream(stream))
        .expect("a statically-built response cannot fail to build")
}

/// An endless 200: one 64 KiB chunk every 5 ms, forever. Reading to EOF
/// never terminates; only the drain cap (or the 30 s request timeout) ends it.
async fn handler_endless_slow() -> Response {
    let stream = stream::unfold(0u64, |sent| async move {
        tokio::time::sleep(Duration::from_millis(5)).await;
        Some((
            Ok::<Bytes, std::io::Error>(Bytes::from_static(&SLOW_CHUNK)),
            sent + 1,
        ))
    });
    Response::builder()
        .status(StatusCode::OK)
        .body(Body::from_stream(stream))
        .expect("a statically-built response cannot fail to build")
}

async fn oversized_server() -> TestServer {
    serve(
        Router::new()
            .route("/finite", get(handler_finite_oversized))
            .route("/endless", get(handler_endless_slow)),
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

// SCENE:   target streams a finite body twice the drain cap
// SEAM:    LoadEngine::run -> executor read_response -> retained ExperimentResult
// ASSERTS: each result is a failure with an error, and counted bytes stop
//          within one chunk past MAX_DRAINED_BODY_BYTES (not the full 16 MiB)
// MUTANT:  remove the cap check in read_response; the result becomes a 200
//          success counting all 16 MiB and this test goes red
#[tokio::test]
async fn a_body_past_the_drain_cap_is_a_recorded_failure_and_reading_stops() {
    let server = oversized_server().await;
    assert_eq!(
        FINITE_TOTAL_BYTES,
        2 * MAX_DRAINED_BODY_BYTES,
        "the fixture must stream exactly twice the cap, or it cannot tell \
         cap-stopped reading apart from drain-to-EOF"
    );
    let harness =
        Harness::new(one_shot_config(&server.url("/finite"))).expect("engine");

    tokio::time::timeout(Duration::from_secs(15), harness.run())
        .await
        .expect("a finite oversized body must finish well inside the deadline");

    let results = harness.results();
    assert_drain_cap_failure(&results, CHUNK_BYTES as u64);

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
// ASSERTS: the run completes by the drain cap in well under the 30 s request
//          timeout, and each result is the same recorded cap failure
// MUTANT:  remove the cap check in read_response; the permit stays pinned in
//          the stream until the 30 s client timeout and the 8 s deadline
//          below fires instead
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endless_stream_is_cut_at_the_drain_cap_not_by_the_timeout() {
    let server = oversized_server().await;
    let harness =
        Harness::new(one_shot_config(&server.url("/endless"))).expect("engine");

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
    assert_drain_cap_failure(&results, SLOW_CHUNK_BYTES as u64);
    assert_eq!(harness.snapshot().inflight, 0);
}
