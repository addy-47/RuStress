//! ============================================================================
//! script_capture_test — script stderr capture and single-clock identity
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::engine::LoadEngine` (script path), `runner::executor`
//! Prerequisites: real `sh` child processes; real axum target for the HTTP path
//! Execution    : cargo test --test script_capture_test
//! ============================================================================
//!
//! Ticket 07 seam: a script's stderr is attacker-class input, exactly like a
//! response body. The executor retains a bounded, UTF-8-safe prefix and
//! marks truncation exactly once. The pre-existing unit tests exercise
//! `run_script_capped` directly and therefore cannot see the second
//! truncation in `execute_script` that stripped the marker (F-24/D8); these
//! tests enter through a real engine run and read the retained result.

mod common;

use axum::Router;
use axum::routing::get;

use rustress::core::config::{Config, Mode};
use rustress::core::constants::MAX_CAPTURED_BODY_BYTES;
use rustress::runner::executor::TRUNCATION_MARKER;

use common::{Harness, cfg_for, serve};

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
async fn http_results_read_the_finish_instant_once() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;
    let harness = Harness::new(cfg_for(&server.url("/fast"))).expect("engine");
    harness.run().await;

    let results = harness.results();
    assert!(
        !results.is_empty(),
        "the run must have produced results (upstream producer silent)"
    );
    for result in &results {
        assert_eq!(
            result.latency,
            result.queue_wait + result.service_time,
            "latency must decompose exactly into queue_wait + service_time \
             (single clock read): latency={:?} queue_wait={:?} service_time={:?}",
            result.latency,
            result.queue_wait,
            result.service_time
        );
    }
}

// SCENE:   operator compares latency decomposition on retained script results
// SEAM:    LoadEngine run (script mode) -> retained ExperimentResults
// ASSERTS: for every script result, latency == queue_wait + service_time
//          exactly (single clock read on the script path too)
// MUTANT:  leave the two Instant::now() reads in execute_script (or in
//          failed_outcome); the decomposition disagrees and this test
//          goes red (F-07, ticket 07)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn script_results_read_the_finish_instant_once() {
    let harness = Harness::new(script_cfg("echo hello")).expect("engine");
    harness.run().await;

    let results = harness.results();
    assert!(
        !results.is_empty(),
        "the script must have been attempted (upstream producer silent)"
    );
    for result in &results {
        assert_eq!(
            result.latency,
            result.queue_wait + result.service_time,
            "latency must decompose exactly into queue_wait + service_time \
             (single clock read): latency={:?} queue_wait={:?} service_time={:?}",
            result.latency,
            result.queue_wait,
            result.service_time
        );
    }
}
