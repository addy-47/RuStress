//! engine_scheduling_test — schedule, shed, cancel, snapshot authority
//!
//! Category     : Integration Test
//! Component    : `runner::engine` (schedule, shed, drain, cancel) +
//!                `runner::stats` snapshot channel
//! Prerequisites: none (real axum/dummy targets on ephemeral ports)
//! Execution    : cargo test --test engine_scheduling_test

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::routing::get;
use tokio::time::sleep;

use rustress::core::config::{Config, Mode};
use rustress::core::snapshot::StatsSnapshot;

use common::{Harness, TestServer, cfg_for, dummy_server, last_published_frame, serve};

/// Latency of the deliberately slow fixture. Bounded so a drain can never be
/// unbounded; the crate's own `/slow` is 1-2 s of jitter, which would make this
/// file's wall time unpredictable.
const STALL_MS: u64 = 300;

async fn handler_stalled() -> &'static str {
    sleep(Duration::from_millis(STALL_MS)).await;
    "ok"
}

async fn handler_fast() -> &'static str {
    "ok"
}

/// A real target with one instant route and one that always stalls `STALL_MS`.
async fn latency_server() -> TestServer {
    serve(
        Router::new()
            .route("/fast", get(handler_fast))
            .route("/stalled", get(handler_stalled)),
    )
    .await
}

/// Sample `stats.inflight_count()` on a tight cadence; resolves to the maximum.
///
/// Returns the handle rather than awaiting, so the caller can run the engine
/// and only then release the sampler.
fn start_inflight_sampler(
    stats: Arc<rustress::runner::RunStats>,
    stop: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<i64> {
    let peak = Arc::new(AtomicI64::new(0));
    tokio::spawn(async move {
        while !stop.load(Ordering::Relaxed) {
            peak.fetch_max(stats.inflight_count(), Ordering::Relaxed);
            sleep(Duration::from_millis(2)).await;
        }
        peak.load(Ordering::Relaxed)
    })
}

/// The snapshot's measurement_valid as exposed by its serde form.
fn measurement_valid_of(snap: &StatsSnapshot) -> serde_json::Value {
    serde_json::to_value(snap).expect("snapshot serializes")["measurement_valid"].clone()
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
        frame.measurement_valid, authoritative.measurement_valid,
        "typed measurement_valid differs by path"
    );
    assert_eq!(
        measurement_valid_of(frame),
        measurement_valid_of(authoritative),
        "measurement_valid differs by path"
    );
}

// SCENE:   operator runs open loop at 100 rps for 2 s against an instant target
// SEAM:    LoadEngine::run (RPS mode) -> snapshot counters + retained results
// ASSERTS: executed requests are within +/-15% of 200, dropped_scheduled == 0, and inflight returns to 0
// MUTANT:  double the dispatch period in the RPS scheduler; only ~100 of 200 requests execute and the count goes red
/// The open loop executes the rate it was asked for, within a stated tolerance.
///
/// Catches a scheduler that drifts, dispatches on a fixed sleep instead of a
/// timeline, or silently sheds while reporting a clean run. Tolerance is +/-15%
/// of `target_rps x steady_dur_secs`, which absorbs timer jitter and a debug
/// build while still failing any real rate error.
#[tokio::test]
async fn open_loop_executes_the_requested_rate() {
    const RPS: u32 = 100;
    const SECONDS: u64 = 2;
    const TOLERANCE: f64 = 0.15;

    let server = latency_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.target_rps = RPS;
    cfg.steady_dur_secs = SECONDS;
    cfg.max_concurrency = 64;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;
    let snapshot = harness.snapshot();

    let expected = RPS as f64 * SECONDS as f64;
    let executed = snapshot.requests as f64;
    assert!(
        (executed - expected).abs() <= expected * TOLERANCE,
        "executed {executed} requests, expected about {expected} (+/-{:.0}%)",
        TOLERANCE * 100.0
    );
    assert_eq!(
        snapshot.dropped_scheduled, 0,
        "a target that answers instantly must never saturate the ceiling; a \
         non-zero drop count here means the rate is being met by shedding"
    );
    assert_eq!(
        snapshot.inflight, 0,
        "run() must not return until every admitted request has finished"
    );
    assert_eq!(
        snapshot.dropped_results, 0,
        "this run is far shorter than the retention capacity"
    );
    assert_eq!(
        harness.results().len() as u64,
        snapshot.requests,
        "every executed request must leave a retained result"
    );
}

// SCENE:   operator saturates the generator (200 rps, ceiling 2) against a 300 ms target
// SEAM:    LoadEngine::run (RPS mode) -> shed counter + sampled inflight high-water mark
// ASSERTS: dropped_scheduled > 0, executed < shed, and the observed inflight peak equals the ceiling exactly
// MUTANT:  queue instead of shedding when no permit is free; dropped_scheduled stays 0 and latency absorbs the generator limit
/// A saturated generator sheds, says so, and never exceeds its ceiling.
///
/// Catches the three ways open-loop honesty breaks: queueing instead of
/// dropping (which converts a generator limit into apparent target latency),
/// dropping without counting, and letting the in-flight count run past the
/// configured ceiling because the permit is acquired inside the spawned task.
#[tokio::test]
async fn a_saturated_generator_sheds_and_holds_the_concurrency_ceiling() {
    const RPS: u32 = 200;
    const CEILING: u32 = 2;
    const SECONDS: u64 = 1;

    let server = latency_server().await;
    let mut cfg = cfg_for(&server.url("/stalled"));
    cfg.target_rps = RPS;
    cfg.steady_dur_secs = SECONDS;
    cfg.max_concurrency = CEILING;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    let stop = Arc::new(AtomicBool::new(false));
    let sampler = start_inflight_sampler(Arc::clone(harness.stats()), Arc::clone(&stop));

    harness.run().await;
    stop.store(true, Ordering::Relaxed);
    let observed_peak = sampler.await.expect("sampler must not panic");

    let snapshot = harness.snapshot();
    assert!(
        snapshot.dropped_scheduled > 0,
        "two permits against a {STALL_MS} ms target at {RPS} rps must saturate; \
         a zero drop count means requests are being queued instead, which \
         reports a generator limit as target latency"
    );
    assert!(
        snapshot.requests < snapshot.dropped_scheduled,
        "the generator, not the target, was the bottleneck: {} executed vs {} shed",
        snapshot.requests,
        snapshot.dropped_scheduled
    );
    assert!(
        snapshot.requests <= 20,
        "two permits at one request per {STALL_MS} ms cannot execute {} requests in \
         {SECONDS}s",
        snapshot.requests
    );
    assert_eq!(
        observed_peak, CEILING as i64,
        "the ceiling must be reached (proving the sampler can see in-flight work) \
         and never exceeded (proving the permit bounds it). Observed high-water \
         mark: {observed_peak}, ceiling: {CEILING}"
    );
    assert_eq!(
        snapshot.inflight, 0,
        "run() must drain every admitted request before returning"
    );
    assert_eq!(
        harness.results().len() as u64,
        snapshot.requests,
        "a drained run must retain one result per executed request"
    );
}

// SCENE:   operator runs the same slow target with ample permits (10 rps, ceiling 64)
// SEAM:    LoadEngine::run (RPS mode) -> snapshot dropped_scheduled
// ASSERTS: requests > 0 and dropped_scheduled == 0 despite the slow target
// MUTANT:  count every dispatch against a slow target as shed; dropped_scheduled goes non-zero and validity is permanently false
/// The shed counter is not simply always non-zero.
///
/// Catches a drop counter that increments unconditionally, or a ceiling check
/// that sheds even when there is spare capacity — either would make the
/// measurement-validity flag permanently false and train operators to ignore it.
#[tokio::test]
async fn spare_concurrency_sheds_nothing_on_the_same_slow_target() {
    const RPS: u32 = 10;
    const CEILING: u32 = 64;
    const SECONDS: u64 = 1;

    let server = latency_server().await;
    let mut cfg = cfg_for(&server.url("/stalled"));
    cfg.target_rps = RPS;
    cfg.steady_dur_secs = SECONDS;
    cfg.max_concurrency = CEILING;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    harness.run().await;
    let snapshot = harness.snapshot();

    assert!(
        snapshot.requests > 0,
        "the run must have executed requests, otherwise the negative control is vacuous"
    );
    assert_eq!(
        snapshot.dropped_scheduled, 0,
        "64 permits against a {STALL_MS} ms target at {RPS} rps has ample headroom; \
         shedding here would mean the drop path fires without saturation"
    );
    assert_eq!(snapshot.inflight, 0, "run() must drain before returning");
}

// SCENE:   operator cancels a 100 rps run after 300 ms against a fast target
// SEAM:    LoadEngine::run (RPS mode) -> cancellation token -> drain barrier -> snapshot
// ASSERTS: run returns promptly, inflight == 0, one retained result per counted request, and requests are frozen at quiescence (poll inflight==0, then equality read)
// MUTANT:  bypass the drain barrier on cancellation; inflight stays non-zero after run() returns
/// Cancelling mid-run stops scheduling, drains, and leaves nothing running.
///
/// Catches an engine that abandons admitted work on cancellation (the drain
/// barrier is bypassed), that keeps dispatching after the token fires, or that
/// deadlocks the drain barrier and hangs the process.
#[tokio::test]
async fn cancellation_stops_scheduling_and_drains_cleanly() {
    const RPS: u32 = 100;
    /// Long enough that an uncancelled run would clearly not finish in time.
    const WOULD_RUN_SECONDS: u64 = 30;
    const CANCEL_AFTER: Duration = Duration::from_millis(300);
    const DEADLINE: Duration = Duration::from_secs(10);

    let server = latency_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.target_rps = RPS;
    cfg.steady_dur_secs = WOULD_RUN_SECONDS;
    cfg.max_concurrency = 64;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    let started = Instant::now();
    tokio::time::timeout(DEADLINE, harness.run_cancelling_after(CANCEL_AFTER))
        .await
        .expect("a cancelled run must return; a hang here is a wedged drain barrier");
    let elapsed = started.elapsed();

    let snapshot = harness.snapshot();
    assert!(snapshot.requests > 0, "the run must have done some work");
    assert!(
        elapsed < Duration::from_secs(5),
        "cancellation must take effect promptly, took {elapsed:?}"
    );
    assert!(
        snapshot.requests < RPS as u64 * 5,
        "scheduling must stop on cancel: {} requests is more than a cancelled \
         {}ms run can account for",
        snapshot.requests,
        CANCEL_AFTER.as_millis()
    );
    assert_eq!(
        snapshot.inflight, 0,
        "cancellation must not abandon counted work: in-flight must return to zero"
    );
    assert_eq!(
        harness.results().len() as u64,
        snapshot.requests,
        "every request counted before cancellation must have completed and been retained"
    );

    // Quiescence proof: run() has returned (drained), so poll with a deadline
    // until inflight == 0, then take two back-to-back reads that must agree.
    // No fixed sleep stands in for the drain barrier.
    let deadline = Instant::now() + Duration::from_secs(5);
    while harness.snapshot().inflight != 0 && Instant::now() < deadline {
        sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        harness.snapshot().inflight,
        0,
        "inflight must drain to zero"
    );
    let settled = harness.snapshot().requests;
    assert_eq!(
        harness.snapshot().requests,
        settled,
        "no request may still be counted after run() drained to inflight == 0"
    );
}

// SCENE:   operator cancels the token before a run starts
// SEAM:    LoadEngine::run (RPS mode) -> pre-cancelled token -> snapshot
// ASSERTS: run returns in < 2 s with inflight == 0 and dropped_scheduled == 0
// MUTANT:  check the token only after the dispatch loop; the full schedule runs before cancellation is noticed
/// Cancelling before the first dispatch still returns cleanly.
///
/// Catches a cancellation check placed only after the dispatch loop, which
/// would run a full schedule before noticing the token.
#[tokio::test]
async fn cancellation_before_the_first_tick_terminates_immediately() {
    let server = latency_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.target_rps = 100;
    cfg.steady_dur_secs = 30;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    let cancel = harness.cancel_token();
    cancel.cancel();

    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(5), harness.run())
        .await
        .expect("an already-cancelled run must return promptly");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "a pre-cancelled run must not execute a schedule, took {:?}",
        started.elapsed()
    );
    assert_eq!(harness.snapshot().inflight, 0);
    assert_eq!(
        harness.snapshot().dropped_scheduled,
        0,
        "nothing was scheduled, so nothing can have been shed"
    );
}

// SCENE:   a closed-loop Users run completes against a stalled target
// SEAM:    LoadEngine::run (Users mode) -> snapshot channel final frame
// ASSERTS: the last published frame's requests equal the authoritative snapshot counters
// MUTANT:  stop the stats ticker before joining the user handles with no final frame; the last frame undercounts
/// Closed-loop mode ends on a frame that contains the final counters.
///
/// The stats ticker stops on cancellation, which happens before Users-mode
/// handles finish. Without a final frame after the join, a dashboard consumer
/// can end the run displaying fewer requests than actually completed.
#[tokio::test]
async fn users_mode_publishes_a_final_frame_after_drain() {
    let server = latency_server().await;
    let cfg = Config {
        url: server.url("/stalled"),
        mode: Mode::Users,
        num_users: 4,
        target_rps: 20,
        steady_dur_secs: 1,
        timeout_secs: 5,
        ..Default::default()
    };
    let mut harness = Harness::new(cfg).expect("engine");

    harness.run().await;

    let counters = harness.snapshot();
    let latest = common::last_published_frame(&mut harness);

    assert!(
        counters.requests > 0,
        "the users must have executed requests"
    );
    assert_eq!(
        latest.requests, counters.requests,
        "the last frame must not undercount a completed Users-mode run"
    );
}

// SCENE:   operator cancels a run parked in a very long open-loop sleep
// SEAM:    LoadEngine::run (RPS mode) -> sleep_until -> cancelled() branch
// ASSERTS: cancelling during the ~600 s period sleep returns in well under
//          one period, with in-flight work drained to zero
// MUTANT:  remove the `cancelled()` branch from the sleep; the scheduler
//          stays parked until the sleep elapses and the 7 s deadline fires
#[tokio::test]
async fn cancelling_a_run_parked_in_a_long_low_rps_sleep_returns_immediately() {
    // A 600 s ramp to 1 RPS crosses the 0.001 RPS idle threshold at ~0.6 s,
    // after which the dispatch period is ~600 s: the scheduler parks in
    // sleep_until for minutes unless cancellation interrupts the sleep.
    let server = latency_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.target_rps = 1;
    cfg.ramp_up_secs = 600;
    cfg.steady_dur_secs = 600;
    cfg.max_concurrency = 8;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    let started = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(7),
        harness.run_cancelling_after(Duration::from_millis(2_500)),
    )
    .await
    .expect(
        "cancelling during a minutes-long sleep must return at once; \
         waiting out the period is the low-RPS hang (ticket 02)",
    );
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_secs(7),
        "cancellation took {elapsed:?} against a ~600 s period"
    );
    let snapshot = harness.snapshot();
    assert!(
        snapshot.requests > 0,
        "the run must have dispatched at least the slot at the threshold \
         crossing before parking: {snapshot:?}"
    );
    assert_eq!(
        snapshot.inflight, 0,
        "run() must drain admitted work before returning on cancellation"
    );
}

// SCENE:   operator runs a script command that hangs for 30 s with a 1 s request timeout
// SEAM:    LoadEngine script mode -> executor timeout kill -> snapshot fail + error keys
// ASSERTS: run ends promptly, every attempt fails, and an error key names the timeout
// MUTANT:  never kill the timed-out script child; the drain barrier waits out the hang
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hanging_script_is_killed_by_the_request_timeout() {
    let cfg = Config {
        command: Some("sleep 30".to_string()),
        target_rps: 2,
        steady_dur_secs: 1,
        timeout_secs: 1,
        ..Default::default()
    };
    let harness = Harness::new(cfg).expect("a script run needs no target url");

    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(12), harness.run())
        .await
        .expect("a timed-out script must not hold the drain barrier");

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(12),
        "the run took {elapsed:?}; a hung child kept the terminal alive"
    );

    let snap = harness.snapshot();
    assert!(snap.requests > 0, "the script must have been attempted");
    assert_eq!(
        snap.fail, snap.requests,
        "a timed-out script is a failure, not a success: {snap:?}"
    );
    assert!(
        snap.error_counts.keys().any(|k| k.contains("timed out")),
        "the abort must be diagnosable: {:?}",
        snap.error_counts
    );
}

// SCENE:   operator cancels a run while a request is parked 30 s in flight
// SEAM:    LoadEngine::run -> cancellation token -> executor abort -> snapshot
// ASSERTS: run ends promptly, the cancelled request is counted as failed with a 'cancelled' error key
// MUTANT:  ignore the cancellation token inside the executor await; the run waits for the target timeout
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_a_request_in_flight_ends_the_run_promptly() {
    let server = serve(Router::new().route(
        "/forever",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(30)).await;
            "ok"
        }),
    ))
    .await;
    let harness = Harness::new(cfg_for(&server.url("/forever"))).expect("engine");

    let started = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(8),
        harness.run_cancelling_after(Duration::from_millis(300)),
    )
    .await
    .expect("cancellation must stop an in-flight request");

    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(8),
        "cancellation took {elapsed:?}; the run waited for the target's timeout"
    );

    let snap = harness.snapshot();
    assert!(
        snap.fail > 0,
        "the cancelled in-flight request must still be counted: {snap:?}"
    );
    assert!(
        snap.error_counts.keys().any(|k| k.contains("cancelled")),
        "a cancelled request must be labelled: {:?}",
        snap.error_counts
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
    assert!(
        snap.measurement_valid,
        "the typed measurement_valid field must agree with the serde form: {snap:?}"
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
    assert!(
        !snap.measurement_valid,
        "the typed measurement_valid field must agree with the serde form: {snap:?}"
    );

    let frame = last_published_frame(&mut harness);
    assert_paths_agree(&snap, &frame);
}

// SCENE:   operator runs open loop at 1 rps with a 1 s steady phase and a
//          2 s ramp-down (total 3 s) against a fast target, nobody cancels
// SEAM:    LoadEngine::run -> run_rps loop -> natural expiry at
//          start+total_duration -> await_drain -> snapshot
// ASSERTS: run() returns on its own in <= 4 s (1 s of slack over the 3 s
//          total), executed at least one request (upstream not silent),
//          and inflight == 0 at return
// MUTANT:  sleep_until(period) without clamping the wait to
//          start+total_duration; near the ramp-down tail the period grows
//          to tens of seconds, the loop parks past the end of the run,
//          and the 4 s bound (ticket 03, scaled-down
//          `--rate 1 --duration 5 --ramp-down 10` shape) goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ramped_low_rps_run_expires_naturally_within_four_seconds() {
    let server = latency_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.target_rps = 1;
    cfg.steady_dur_secs = 1;
    cfg.ramp_down_secs = 2;
    cfg.max_concurrency = 8;
    let harness = Harness::new(cfg).expect("config should construct an engine");

    let started = Instant::now();
    let completed = tokio::time::timeout(Duration::from_secs(6), harness.run()).await;
    let elapsed = started.elapsed();

    assert!(
        completed.is_ok(),
        "a ramped 1+2 s run must expire on its own; it was still parked \
         {elapsed:?} after start (the ramp-down tail period is not \
         clamped to the run end)"
    );
    assert!(
        elapsed <= Duration::from_secs(4),
        "natural expiry must land within 4 s for a 3 s total-duration run, \
         took {elapsed:?}"
    );
    let snapshot = harness.snapshot();
    assert!(
        snapshot.requests >= 1,
        "the run must have dispatched before expiring: {snapshot:?}"
    );
    assert_eq!(
        snapshot.inflight, 0,
        "run() must drain admitted work before returning"
    );
}
