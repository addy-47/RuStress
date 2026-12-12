//! ============================================================================
//! snapshot_authority_test — one snapshot owner, measurement_valid on the snap
//! ============================================================================
//! Category     : Integration Test
//! Component    : `rustress::runner::LoadEngine` -> `stats().snapshot()`,
//!                published snapshot channel frames, `metrics::StatsCollector`
//! Prerequisites: real axum/dummy targets on ephemeral ports
//! Execution    : cargo test --test snapshot_authority_test
//! ============================================================================
//!
//! Ticket 08 seam: the production entry is an engine run; the observable
//! exits are the authoritative snapshot read from RunStats and the final
//! frame published on the snapshot channel. Both must agree field for
//! field, and the snapshot itself must carry measurement_valid.
//!
//! measurement_valid does not exist as a typed field on StatsSnapshot yet
//! (ticket 08 adds it). These tests therefore read it through the
//! snapshot's public serde form, which compiles today, is red today
//! (the key is absent), and turns green when the backend lands the field
//! under its spec-locked name. Expand step for the backend/QA: once the
//! field exists, add direct `snap.measurement_valid` assertions alongside
//! the serde ones (see test-baseline-1b.md).

mod common;

use std::time::Duration;

use axum::Router;
use axum::routing::get;

use rustress::core::result::ExperimentResult;
use rustress::core::snapshot::StatsSnapshot;
use rustress::metrics::StatsCollector;
use rustress::runner::executor::TRUNCATION_MARKER;

use common::{Harness, cfg_for, dummy_server, serve};

/// The snapshot's measurement_valid as exposed by its serde form.
fn measurement_valid_of(snap: &StatsSnapshot) -> serde_json::Value {
    serde_json::to_value(snap).expect("snapshot serializes")["measurement_valid"].clone()
}

/// Drain the harness snapshot channel and return the newest published frame.
fn last_published_frame(harness: &mut Harness) -> StatsSnapshot {
    let mut last = None;
    while let Ok(frame) = harness.updates.try_recv() {
        last = Some(frame);
    }
    last.expect("the engine must publish at least the final snapshot frame")
}

/// Same run, two access paths: field-for-field equality of run counters.
fn assert_paths_agree(authoritative: &StatsSnapshot, frame: &StatsSnapshot) {
    assert_eq!(
        frame.requests, authoritative.requests,
        "requests differ by path"
    );
    assert_eq!(
        frame.success, authoritative.success,
        "success differs by path"
    );
    assert_eq!(frame.fail, authoritative.fail, "fail differs by path");
    assert_eq!(frame.bytes, authoritative.bytes, "bytes differ by path");
    assert_eq!(
        frame.dropped_scheduled, authoritative.dropped_scheduled,
        "dropped_scheduled differs by path"
    );
    assert_eq!(
        frame.dropped_results, authoritative.dropped_results,
        "dropped_results differs by path"
    );
    assert_eq!(
        measurement_valid_of(frame),
        measurement_valid_of(authoritative),
        "measurement_valid differs by path"
    );
}

// SCENE:   operator runs a valid load test against a fast target
// SEAM:    LoadEngine run -> RunStats::snapshot() and the final published
//          channel frame
// ASSERTS: both paths agree on every run counter, dropped_scheduled is 0,
//          requests > 0 (upstream not silent), and measurement_valid is
//          present as `true` on the snapshot's public form
// MUTANT:  zero the run fields in the collector snapshot (the 0.1.2
//          behaviour) or leave measurement_valid off the snapshot; the
//          present-and-true assertion goes red (F-09/F-11, ticket 08)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_valid_run_snapshot_is_measurement_valid_on_every_path() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;
    let mut harness = Harness::new(cfg_for(&server.url("/fast"))).expect("engine");
    harness.run().await;

    let snap = harness.snapshot();
    assert!(snap.requests > 0, "the run must have executed requests");
    assert_eq!(snap.dropped_scheduled, 0, "a fast target sheds nothing");
    assert_eq!(
        measurement_valid_of(&snap),
        serde_json::Value::Bool(true),
        "a run with no shed requests is measurement-valid and the snapshot \
         must say so itself: {snap:?}"
    );

    let frame = last_published_frame(&mut harness);
    assert_paths_agree(&snap, &frame);
}

// SCENE:   operator saturates the generator against a slow target
// SEAM:    LoadEngine run -> RunStats::snapshot() and the final published
//          channel frame
// ASSERTS: dropped_scheduled > 0 on the authoritative snapshot and both
//          paths agree, and measurement_valid is present as `false`
// MUTANT:  derive validity in each consumer instead of the snapshot, or
//          zero dropped_scheduled on one path; the paths disagree or the
//          present-and-false assertion goes red (F-09/F-11, ticket 08)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shed_run_snapshot_is_measurement_invalid_on_every_path() {
    let server = dummy_server().await;
    let mut cfg = cfg_for(&server.url("/slow"));
    cfg.target_rps = 10_000;
    cfg.max_concurrency = 1;
    let mut harness = Harness::new(cfg).expect("engine");
    harness.run().await;

    let snap = harness.snapshot();
    assert!(
        snap.dropped_scheduled > 0,
        "the saturated fixture must actually shed: {snap:?}"
    );
    assert_eq!(
        measurement_valid_of(&snap),
        serde_json::Value::Bool(false),
        "a shed run is measurement-invalid and the snapshot must say so \
         itself: {snap:?}"
    );

    let frame = last_published_frame(&mut harness);
    assert_paths_agree(&snap, &frame);
}

fn sample_result(status: u16, success: bool) -> ExperimentResult {
    ExperimentResult {
        timestamp: chrono::Utc::now(),
        latency: Duration::from_millis(11),
        service_time: Duration::from_millis(10),
        queue_wait: Duration::from_millis(1),
        status,
        success,
        bytes: 0,
        user_id: "u-1".to_string(),
        query: "custom".to_string(),
        error: None,
        response_body: None,
    }
}

// SCENE:   a result carries success=true together with an error
// SEAM:    StatsCollector::add (the production aggregation entry every
//          executor path feeds) -> collector snapshot counters. The
//          executors never construct this combination, so the collector
//          is the only seam that can inject it; it must still count it
//          as a failure, never trust the flag.
// ASSERTS: success == 0, fail == 1, and the error is still recorded
// MUTANT:  branch on result.success alone (the 0.1.2 behaviour); the
//          contradictory result counts as success and `success == 0`
//          goes red (F-23 defensive derivation, ticket 08)
#[test]
fn a_success_flag_with_an_error_counts_as_failure() {
    let collector = StatsCollector::new();
    let mut result = sample_result(200, true);
    result.error = Some("body stream closed".to_string());
    collector.add(&result);

    let snap = collector.snapshot();
    assert_eq!(snap.requests, 1);
    assert_eq!(
        snap.success, 0,
        "success && error.is_some() must derive to failure, not success"
    );
    assert_eq!(snap.fail, 1);
    assert_eq!(
        snap.error_counts.get("body stream closed"),
        Some(&1),
        "the error must still be recorded independently"
    );
}

// SCENE:   a failing response body exceeds the diagnostic sample cap
// SEAM:    StatsCollector::add -> snapshot response_samples
// ASSERTS: the retained sample is the 200-char spec prefix plus exactly
//          one TRUNCATION_MARKER (never a silent cut)
// MUTANT:  cut the sample at MAX_SAMPLE_CHARS with no marker (the 0.1.2
//          behaviour); the sample does not end with the marker and this
//          test goes red (F-24, ticket 08)
#[test]
fn a_truncated_response_sample_carries_one_truncation_marker() {
    let collector = StatsCollector::new();
    let mut result = sample_result(500, false);
    result.error = Some("internal".to_string());
    result.response_body = Some("x".repeat(5_000));
    collector.add(&result);

    let snap = collector.snapshot();
    let sample = snap
        .response_samples
        .get(&500)
        .expect("a 500 with a body must retain a diagnostic sample");
    assert!(
        sample.ends_with(TRUNCATION_MARKER),
        "a truncated sample must say so with the marker, got tail {:?}",
        &sample[sample.len().saturating_sub(40)..]
    );
    assert_eq!(
        sample.matches(TRUNCATION_MARKER).count(),
        1,
        "exactly one truncation marker must be present"
    );
    assert_eq!(
        sample.chars().count(),
        200 + TRUNCATION_MARKER.chars().count(),
        "the sample is the 200-char cap (spec literal) plus the marker"
    );
}
