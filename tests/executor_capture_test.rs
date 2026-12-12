//! ============================================================================
//! executor_capture_test — tech-lead blockers B2 (capture alloc) and B9
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::LoadEngine` -> executor -> real axum target ->
//!                retained `ExperimentResult`s, `StatsSnapshot` counters
//! Prerequisites: real in-test axum servers on ephemeral ports
//! Execution    : cargo test --test executor_capture_test
//! ============================================================================
//!
//! B2: a >2 KB 200 body is truncated at the 2 KB capture cap, so today every
//! such response allocates a 2 KB String (plus marker) that is retained in
//! the result ring although a successful body is never read back. The
//! retained result for a clean 200 must carry `response_body: None`; a
//! 4 KB 500 must still retain its capped diagnostic body with the marker.
//!
//! B9 (integration half): an error-heavy run's counts stay exact. The
//! allocation/lock half is bench-only — see the baseline report.

mod common;

use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;

use rustress::core::constants::{MAX_CAPTURED_BODY_BYTES, TRUNCATION_MARKER};

use common::{Harness, cfg_for, serve};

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
