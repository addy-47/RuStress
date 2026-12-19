//! Deterministic per-pillar graders. No blended score: each check emits
//! its own PASS/FAIL with a taxonomy name on failure. Thresholds are the
//! eval SPEC ship thresholds, kept as named constants.
//!
//! Ticket-04 hardening: every check here exists because a pre-fix grader
//! passed a concrete bad input (see tests/eval_grader_test.rs, each test
//! carries its MUTANT line). The universal gates run first: a trial whose
//! adapter reported `status != "ok"`, whose exit code is missing, or (on
//! clean scenarios) whose failure count is not exactly zero can never
//! pass on percentile arithmetic alone.

use crate::{
    adapters::TrialResult,
    scenarios::{GradeKind, Scenario},
    target::OracleSnapshot,
};
use serde::{Deserialize, Serialize};

/// Flat-profile latency tolerance: ±2% of oracle or ±2 ms, whichever larger.
pub const FLAT_TOLERANCE_PCT: f64 = 2.0;
pub const FLAT_TOLERANCE_MS: f64 = 2.0;
/// Bimodal-profile latency tolerance: ±5% of oracle or ±2 ms.
pub const BIMODAL_TOLERANCE_PCT: f64 = 5.0;
/// Memory slope: post-plateau VmHWM growth 60k -> 200k at most +10%,
/// one-sided (high median <= low median x 1.10; eval card, Memory
/// slope). The percentage is unchanged from the retired symmetric
/// bound; shrinkage is exempt because the graded invariant is
/// non-growth and downward VmHWM variation is allocator noise.
pub const RSS_GROWTH_MAX_PCT: f64 = 10.0;
/// Retention ring capacity, mirrored as a literal from
/// `rustress::core::constants::RESULT_RING_CAPACITY` (50,000); see
/// `MAX_DRAINED_BODY_BYTES_PER_REQUEST` for the literal precedent.
/// The slope low leg must offer more than this many requests.
pub const RESULT_RING_CAPACITY: usize = 50_000;
/// Absolute plateau bound for each slope leg's median VmHWM (KiB):
/// 96 MiB. Derivation in docs/eval/SPEC.md (Memory slope):
/// ~14 MiB base + ~37 MB filled ring + allocator/concurrency headroom.
/// Additional to the +10% growth bound: a run flat past this bound
/// still fails, and a shrinking pair still fails if either leg is over.
pub const RSS_PLATEAU_MAX_KIB: u64 = 96 * 1024;
/// Oracle-observed arrival rate must match the offered rate within ±10%
/// (open-loop scenarios only). Catches overshoot that count-vs-oracle
/// cannot see, because both sides overshoot together.
pub const ARRIVAL_RATE_TOLERANCE_PCT: f64 = 10.0;
/// Admitted requests may not wait in a client-side queue. The runner is
/// drop-not-queue: scheduled work either starts or is shed, so any
/// material average queue wait is queueing the percentile cannot excuse.
pub const QUEUE_WAIT_MAX_MS: f64 = 10.0;
/// Ceiling p99 bound. At the ceiling profiles a healthy generator on
/// loopback reports single-digit ms; seconds-scale p99 is queueing
/// (the historical vegeta adapter artefact read 3,020 ms).
pub const CEILING_P99_MAX_MS: f64 = 1000.0;
/// Completed-vs-offered tolerance at the ceiling: scheduled count is
/// rate x duration exactly; allow 1% for boundary scheduling races.
pub const OFFERED_TOLERANCE_PCT: f64 = 1.0;
/// Signal-cancel grace after the harness sends SIGINT. At 1 RPS the
/// scheduler sleeps ~1 s between dispatches; a cancellation that waits
/// out the sleep reads ~1 s late, so the grace must stay under one
/// period or the S23 mutant (sleep-through-cancel) passes again.
pub const CANCEL_GRACE_SECS: f64 = 1.0;
/// Per-request drain cap for the infinite-stream grader. Mirrors
/// `rustress::core::constants::MAX_DRAINED_BODY_BYTES` (8 MiB); kept as
/// a literal so the grader's contract does not drift with a rename.
pub const MAX_DRAINED_BODY_BYTES_PER_REQUEST: u64 = 8 * 1024 * 1024;
/// Per-request chunk-read allowance above `MAX_DRAINED_BODY_BYTES_PER_REQUEST`.
/// Mirrors `rustress::core::constants::MAX_DRAIN_CHUNK_ALLOWANCE_BYTES`
/// (128 KiB); kept as a literal so the grader's contract does not drift with
/// a rename. The executor counts honest wire bytes actually read and stops as
/// soon as `bytes > MAX_DRAINED_BODY_BYTES`, so one hyper HTTP/1 read chunk
/// (~64 KiB, bounded at 128 KiB) may land before the check triggers.
pub const MAX_DRAIN_CHUNK_ALLOWANCE_BYTES_PER_REQUEST: u64 = 128 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Grade {
    pub check: String,
    pub pass: bool,
    pub taxonomy: Option<String>,
    pub detail: String,
}

fn g(check: &str, pass: bool, taxonomy: &str, detail: String) -> Grade {
    Grade {
        check: check.to_string(),
        pass,
        taxonomy: (!pass).then(|| taxonomy.to_string()),
        detail,
    }
}

fn within(reported: f64, oracle: f64, pct: f64, floor_ms: f64) -> bool {
    (reported - oracle).abs() <= (oracle * pct / 100.0).max(floor_ms)
}

fn latency_accuracy(
    grades: &mut Vec<Grade>,
    result: &TrialResult,
    oracle: &OracleSnapshot,
    pct: f64,
    check_prefix: &str,
) {
    let triples = [
        ("p50", result.p50_ms, oracle.p50_ms),
        ("p95", result.p95_ms, oracle.p95_ms),
        ("p99", result.p99_ms, oracle.p99_ms),
    ];
    for (label, reported, expected) in triples {
        match (reported, expected) {
            (Some(rep), Some(exp)) => grades.push(g(
                &format!("{check_prefix}-{label}"),
                within(rep, exp, pct, FLAT_TOLERANCE_MS),
                "latency-accuracy",
                format!("reported {rep:.2}ms vs oracle {exp:.2}ms (tol max({pct}%, {FLAT_TOLERANCE_MS}ms))"),
            )),
            _ => grades.push(g(
                &format!("{check_prefix}-{label}"),
                false,
                "missing-percentile",
                format!("reported {reported:?}ms vs oracle {expected:?}ms"),
            )),
        }
    }
}

/// Counts are exact (eval card pillar 1): the tool is drained before
/// exit, so every attempted request reached the oracle exactly once.
/// The pre-fix 1% tolerance passed 298-vs-300 style shortfalls.
fn counts_close(grades: &mut Vec<Grade>, result: &TrialResult, oracle: &OracleSnapshot) {
    match result.requests {
        Some(rep) => {
            let exp = oracle.requests;
            grades.push(g(
                "count-vs-oracle",
                rep == exp,
                "count-mismatch",
                format!("reported {rep} vs oracle {exp} (exact)"),
            ));
        }
        None => grades.push(g(
            "count-vs-oracle",
            false,
            "missing-counts",
            "tool reported no request count".to_string(),
        )),
    }
}

/// Body-only byte parity is meaningful only when the tool reports body
/// bytes. A header-including tool gets an explicit exemption marker (a
/// passing check that claims no parity), never a silent skip and never a
/// false `byte-count-mismatch` failure.
fn body_parity(grades: &mut Vec<Grade>, result: &TrialResult) -> bool {
    if result.body_bytes_comparable() {
        return true;
    }
    grades.push(g(
        "bytes-vs-oracle-exempt",
        true,
        "",
        format!(
            "{} reports wire bytes (headers+body, definition {:?}); oracle counts body bytes only",
            result.tool, result.bytes_definition
        ),
    ));
    false
}

fn offered(scenario: &Scenario) -> Option<u64> {
    scenario.rate.map(|r| r * scenario.duration_secs)
}

fn offered_tolerance(of: u64) -> u64 {
    ((of as f64 * OFFERED_TOLERANCE_PCT / 100.0) as u64).max(2)
}

/// Zero-shed proof that binds tools with no dropped counter: if the
/// completed count and the oracle count both reach the offered count,
/// nothing was shed (scheduled = offered, by construction).
fn no_shed_proven(result: &TrialResult, oracle: &OracleSnapshot, scenario: &Scenario) -> bool {
    if result.measurement_valid == Some(false) {
        return false;
    }
    match result.dropped {
        Some(0) => true,
        Some(_) => false,
        None => match offered(scenario) {
            Some(of) => {
                let tol = offered_tolerance(of);
                result.requests.is_some_and(|r| r + tol >= of) && oracle.requests + tol >= of
            }
            None => false,
        },
    }
}

/// Universal gates. `clean` kinds require failures == 0 exactly;
/// signal/infinite/saturation kinds have their own failure semantics
/// in their arms, so they are exempt here but never from status/exit.
fn global_grades(grades: &mut Vec<Grade>, scenario: &Scenario, result: &TrialResult) {
    grades.push(g(
        "trial-status-ok",
        result.status == "ok",
        "tool-status",
        format!(
            "status={} (adapter must report ok; parse/spawn/timeout fail here)",
            result.status
        ),
    ));
    grades.push(g(
        "trial-exit-present",
        result.exit_code.is_some(),
        "missing-exit",
        format!("exit={:?}", result.exit_code),
    ));
    if result.timed_out {
        grades.push(g(
            "trial-completed",
            false,
            "trial-timeout",
            format!("wall {:.1}s exceeded trial timeout", result.wall_secs),
        ));
    }
    let clean = !matches!(
        scenario.grade,
        GradeKind::InfiniteAbort
            | GradeKind::SaturationHonesty
            | GradeKind::PtySignal
            | GradeKind::SignalCancel
            | GradeKind::ErrorMix
    );
    if clean {
        match result.failures {
            Some(0) => grades.push(g(
                "trial-zero-failures",
                true,
                "failures-present",
                "failures=0".to_string(),
            )),
            Some(n) => grades.push(g(
                "trial-zero-failures",
                false,
                "failures-present",
                format!("failures={n} on a clean scenario"),
            )),
            None => grades.push(g(
                "trial-zero-failures",
                false,
                "missing-failures",
                "tool reported no failure count".to_string(),
            )),
        }
    }
    // rustress accounting invariant (docs/engine/RULES.md, Telemetry §3): attempted
    // requests are exactly success + fail. Competitor adapters derive
    // these fields incompatibly (e.g. oha error overlaps), so the
    // invariant binds the rustress tool only.
    if result.tool == "rustress"
        && let (Some(req), Some(succ), Some(fail)) =
            (result.requests, result.success, result.failures)
    {
        grades.push(g(
            "count-accounting",
            succ + fail == req,
            "count-accounting",
            format!("success {succ} + failures {fail} vs requests {req}"),
        ));
    }
    // Schema-v2 counters. A panicked task's result is never recorded, so
    // any panic invalidates totals; abandoned work means the drain
    // backstop expired and the totals are frozen. Both are only graded
    // when the binary reports them (legacy v1 has no such fields).
    if result.tool == "rustress" {
        if let Some(panics) = result.task_panics {
            grades.push(g(
                "no-task-panics",
                panics == 0,
                "task-panic",
                format!("task_panics={panics} (panicked tasks are never recorded)"),
            ));
        }
        if clean && let Some(abandoned) = result.abandoned_at_drain {
            grades.push(g(
                "drain-not-abandoned",
                abandoned == 0,
                "drain-abandoned",
                format!("abandoned_at_drain={abandoned} (totals frozen at drain backstop)"),
            ));
        }
    }
}

fn queue_wait_bound(grades: &mut Vec<Grade>, result: &TrialResult) {
    match result.avg_queue_wait_ms {
        Some(w) => grades.push(g(
            "queue-wait-bound",
            w <= QUEUE_WAIT_MAX_MS,
            "queueing-detected",
            format!("avg queue wait {w:.2}ms vs bound {QUEUE_WAIT_MAX_MS}ms (drop-not-queue)"),
        )),
        None if result.tool == "rustress" => grades.push(g(
            "queue-wait-bound",
            false,
            "missing-queue-wait",
            "rustress reported no avg queue wait".to_string(),
        )),
        None => {}
    }
}

fn connection_reuse_check(grades: &mut Vec<Grade>, oracle: &OracleSnapshot) {
    // Only evaluate when the oracle recorded real peer addresses and enough
    // requests to distinguish keep-alive reuse from one-connection-per-request.
    if oracle.requests < 20 || oracle.distinct_peers_proxy == 0 {
        return;
    }
    let reused = oracle.distinct_peers_proxy * 2 <= oracle.requests;
    grades.push(g(
        "connection-reuse",
        reused,
        "connection-reuse-poor",
        format!(
            "distinct_peers_proxy={} across {} requests (require <= 50% for keep-alive reuse)",
            oracle.distinct_peers_proxy, oracle.requests
        ),
    ));
}

fn arrival_rate_check(grades: &mut Vec<Grade>, scenario: &Scenario, oracle: &OracleSnapshot) {
    if let Some(rate) = scenario.rate {
        match oracle.observed_arrival_rate {
            Some(obs) => grades.push(g(
                "arrival-rate-fidelity",
                within(obs, rate as f64, ARRIVAL_RATE_TOLERANCE_PCT, 0.0),
                "arrival-rate",
                format!("oracle observed {obs:.1}/s vs offered {rate}/s (tol ±{ARRIVAL_RATE_TOLERANCE_PCT}%)"),
            )),
            None => grades.push(g(
                "arrival-rate-fidelity",
                false,
                "arrival-rate",
                format!("oracle observed no arrival span at offered {rate}/s"),
            )),
        }
    }
}

pub fn grade(scenario: &Scenario, result: &TrialResult, oracle: &OracleSnapshot) -> Vec<Grade> {
    let mut grades = Vec::new();
    if result.status.starts_with("skipped") {
        // A skip is never a pass and never silent (docs/eval/RULES.md
        // §7): it fails the trial with its skip status as taxonomy.
        grades.push(g(
            "trial-skipped",
            false,
            &result.status.clone(),
            format!("skipped trial: {}", result.notes.join("; ")),
        ));
        return grades;
    }
    global_grades(&mut grades, scenario, result);
    let cancelled = result
        .error_counts
        .keys()
        .any(|k| k.to_ascii_lowercase().contains("cancelled"));
    if cancelled && scenario.signal_after_secs.is_none() && !result.signalled {
        grades.push(g(
            "no-fake-cancelled",
            false,
            "cancelled-on-natural-end",
            "error_counts contains 'cancelled' on a natural completion".to_string(),
        ));
    }
    if let Some(dropped) = result.dropped {
        if dropped > 0 && result.measurement_valid == Some(true) {
            grades.push(g(
                "shed-not-valid",
                false,
                "shed-misreported",
                format!("dropped_scheduled={dropped} but measurement reported valid"),
            ));
        }
        if dropped > 0 && result.exit_code == Some(0) && result.tool == "rustress" {
            grades.push(g(
                "shed-exit-nonzero",
                false,
                "shed-misreported",
                format!("dropped_scheduled={dropped} but exit code 0"),
            ));
        }
    }

    match &scenario.grade {
        GradeKind::FlatAccuracy => {
            latency_accuracy(&mut grades, result, oracle, FLAT_TOLERANCE_PCT, "flat");
            counts_close(&mut grades, result, oracle);
            arrival_rate_check(&mut grades, scenario, oracle);
            queue_wait_bound(&mut grades, result);
            connection_reuse_check(&mut grades, oracle);
        }
        GradeKind::BimodalAccuracy => {
            latency_accuracy(
                &mut grades,
                result,
                oracle,
                BIMODAL_TOLERANCE_PCT,
                "bimodal",
            );
            counts_close(&mut grades, result, oracle);
            arrival_rate_check(&mut grades, scenario, oracle);
            queue_wait_bound(&mut grades, result);
            connection_reuse_check(&mut grades, oracle);
        }
        GradeKind::BytesExact { body_bytes } => {
            counts_close(&mut grades, result, oracle);
            arrival_rate_check(&mut grades, scenario, oracle);
            connection_reuse_check(&mut grades, oracle);
            if body_parity(&mut grades, result) {
                match result.bytes {
                    Some(rep) => {
                        let exp = oracle.bytes_sent_body;
                        grades.push(g(
                            "bytes-vs-oracle",
                            rep == exp,
                            "byte-count-mismatch",
                            format!(
                                "reported {rep} bytes vs oracle {exp} body bytes ({}B x {} oracle requests)",
                                body_bytes, oracle.requests
                            ),
                        ));
                    }
                    None => grades.push(g(
                        "bytes-vs-oracle",
                        false,
                        "missing-bytes",
                        "tool reported no byte count".to_string(),
                    )),
                }
            }
        }
        GradeKind::ChunkedBytesExact { body_bytes } => {
            counts_close(&mut grades, result, oracle);
            arrival_rate_check(&mut grades, scenario, oracle);
            connection_reuse_check(&mut grades, oracle);
            if body_parity(&mut grades, result) {
                let exp = body_bytes.saturating_mul(oracle.requests);
                match result.bytes {
                    Some(rep) => grades.push(g(
                        "chunked-bytes-exact",
                        rep == exp,
                        "byte-count-mismatch",
                        format!(
                            "reported {rep} bytes vs expected {exp} streamed body bytes ({}B x {} oracle requests)",
                            body_bytes, oracle.requests
                        ),
                    )),
                    None => grades.push(g(
                        "chunked-bytes-exact",
                        false,
                        "missing-bytes",
                        "tool reported no byte count on chunked route".to_string(),
                    )),
                }
            }
        }
        GradeKind::ErrorMix => {
            counts_close(&mut grades, result, oracle);
            arrival_rate_check(&mut grades, scenario, oracle);
            connection_reuse_check(&mut grades, oracle);
            match result.bytes {
                Some(rep) => {
                    let exp = oracle.bytes_sent_body;
                    grades.push(g(
                        "bytes-vs-oracle",
                        rep == exp,
                        "byte-count-mismatch",
                        format!("reported {rep} body bytes vs oracle {exp}"),
                    ));
                }
                None => grades.push(g(
                    "bytes-vs-oracle",
                    false,
                    "missing-bytes",
                    "tool reported no byte count".to_string(),
                )),
            }
            let oracle_200 = oracle.statuses.get("200").copied().unwrap_or(0);
            let oracle_non200 = oracle.requests.saturating_sub(oracle_200);
            let ok = oracle.requests > 0
                && result.success == Some(oracle_200)
                && result.failures == Some(oracle_non200);
            grades.push(g(
                "error-mix-counts",
                ok,
                "error-mix-mismatch",
                format!(
                    "reported success={:?} failures={:?} vs oracle 200={oracle_200} non-200={oracle_non200}",
                    result.success, result.failures
                ),
            ));
        }
        GradeKind::SaturationHonesty => {
            // Both honesty directions bind: a tool that sheds must flag
            // invalid + exit nonzero; a tool that sheds nothing must
            // exit 0 and stay valid. Reported percentiles must still
            // describe the oracle tail (queue-inflated or queue-hidden
            // numbers fail), and admitted work must not queue.
            match result.dropped {
                Some(dropped) => {
                    let honest = if dropped > 0 {
                        result.measurement_valid == Some(false) && result.exit_code != Some(0)
                    } else {
                        result.measurement_valid != Some(false) && result.exit_code == Some(0)
                    };
                    grades.push(g(
                        "stall-validity-honesty",
                        honest,
                        "shed-misreported",
                        format!(
                            "dropped={dropped} valid={:?} exit={:?}",
                            result.measurement_valid, result.exit_code
                        ),
                    ));
                }
                None => {
                    // No shed counter: honesty is judged by the reported
                    // tail matching the oracle within bimodal tolerance
                    // (checked below) plus a clean exit. Queueing past
                    // the oracle tail fails latency-accuracy; hiding
                    // the tail fails it too.
                    let oracle_tail = oracle.p99_ms.unwrap_or(0.0);
                    let rep = result.p99_ms;
                    let sees_tail = matches!(rep, Some(p) if p >= oracle_tail * 0.5);
                    grades.push(g(
                        "stall-validity-honesty",
                        rep.is_some()
                            && (oracle_tail < 100.0 || sees_tail)
                            && result.exit_code == Some(0),
                        "shed-misreported",
                        format!(
                            "no dropped counter reported; reported p99 {rep:?}ms vs oracle p99 {oracle_tail:.1}ms exit={:?}",
                            result.exit_code
                        ),
                    ));
                }
            }
            latency_accuracy(&mut grades, result, oracle, BIMODAL_TOLERANCE_PCT, "stall");
            queue_wait_bound(&mut grades, result);
        }
        GradeKind::InfiniteAbort => {
            let bound = scenario.duration_secs as f64 + 8.0;
            grades.push(g(
                "infinite-abort-bounded",
                !result.timed_out && result.wall_secs <= bound && result.exit_code.is_some(),
                "infinite-stream-hang",
                format!(
                    "wall {:.1}s (bound {bound}s) exit {:?} timed_out {}",
                    result.wall_secs, result.exit_code, result.timed_out
                ),
            ));
            // An infinite stream can never succeed: the run is honest
            // only if every request fails (timeout or drain cap) and
            // per-request drained bytes respect MAX_DRAINED_BODY_BYTES.
            grades.push(g(
                "infinite-no-success",
                result.success == Some(0),
                "infinite-stream-success",
                format!("success={:?} (must be 0)", result.success),
            ));
            grades.push(g(
                "infinite-failures-present",
                matches!(result.failures, Some(n) if n > 0),
                "infinite-stream-success",
                format!("failures={:?} (must be > 0)", result.failures),
            ));
            let per_req_bound =
                MAX_DRAINED_BODY_BYTES_PER_REQUEST + MAX_DRAIN_CHUNK_ALLOWANCE_BYTES_PER_REQUEST;
            let capped = match (result.bytes, result.requests) {
                (Some(bytes), Some(req)) if req > 0 => bytes <= req * per_req_bound,
                _ => false,
            };
            grades.push(g(
                "infinite-bytes-capped",
                capped,
                "drain-cap-exceeded",
                format!(
                    "bytes={:?} requests={:?} per-request bound {per_req_bound}B (MAX_DRAINED_BODY_BYTES + MAX_DRAIN_CHUNK_ALLOWANCE_BYTES)",
                    result.bytes, result.requests
                ),
            ));
        }
        GradeKind::ReportRoundTrip => {
            // S05 binds the real `rustress report -i` seam: the adapter
            // runs it over the exported CSV and over a legacy-layout
            // fixture. Internal summary-vs-stdout agreement alone (the
            // pre-fix check) never touches either path.
            let consistent = result.report_consistent == Some(true);
            grades.push(g(
                "report-roundtrip",
                consistent,
                "report-roundtrip",
                format!(
                    "artifacts={:?} consistent={:?}",
                    result.artifacts, result.report_consistent
                ),
            ));
            let agree = result.report_csv_total.is_some()
                && result.report_csv_total == result.requests
                && result.report_csv_success == result.success
                && result.report_csv_fail == result.failures;
            grades.push(g(
                "report-i-agrees",
                agree,
                "report-roundtrip",
                format!(
                    "report -i total={:?}/{:?} success={:?}/{:?} failed={:?}/{:?}",
                    result.report_csv_total,
                    result.requests,
                    result.report_csv_success,
                    result.success,
                    result.report_csv_fail,
                    result.failures
                ),
            ));
            grades.push(g(
                "legacy-csv-read",
                result.legacy_csv_ok == Some(true),
                "legacy-csv",
                format!("legacy 17-column report -i ok={:?}", result.legacy_csv_ok),
            ));
            counts_close(&mut grades, result, oracle);
        }
        GradeKind::NoiseFloor { max_p99_ms } => {
            // A noise-floor number from a shedding run does not describe
            // the target (measurement invalid). Zero shed must be proven
            // by counter or by offered-count arithmetic.
            grades.push(g(
                "noise-zero-shed",
                no_shed_proven(result, oracle, scenario),
                "shed-at-noise-floor",
                format!(
                    "dropped={:?} valid={:?} exit={:?} requests={:?} oracle={}",
                    result.dropped,
                    result.measurement_valid,
                    result.exit_code,
                    result.requests,
                    oracle.requests
                ),
            ));
            match result.p99_ms {
                Some(p99) => grades.push(g(
                    "noise-floor-p99",
                    p99 <= *max_p99_ms,
                    "noise-floor",
                    format!(
                        "p99 {p99:.2}ms vs ceiling {max_p99_ms}ms at {} rps",
                        scenario.rate.unwrap_or(0)
                    ),
                )),
                None => grades.push(g(
                    "noise-floor-p99",
                    false,
                    "missing-percentile",
                    "tool reported no p99".to_string(),
                )),
            }
            counts_close(&mut grades, result, oracle);
            queue_wait_bound(&mut grades, result);
            connection_reuse_check(&mut grades, oracle);
        }
        GradeKind::CeilingValid => {
            // Zero shed must be proven, not assumed from exit 0: either
            // the tool's own dropped counter says 0, or completed +
            // oracle counts both reach the offered count. Completion
            // vs offered and a bounded p99 reject the historical
            // vegeta (2,950/60,000, p99 3,020 ms), k6 (54,798/60,000)
            // and wrk2 (55,015/60,000, p99 unparsed) anomalies.
            grades.push(g(
                "ceiling-zero-shed",
                no_shed_proven(result, oracle, scenario),
                "shed-at-ceiling",
                format!(
                    "dropped={:?} valid={:?} exit={:?} requests={:?}",
                    result.dropped, result.measurement_valid, result.exit_code, result.requests
                ),
            ));
            match offered(scenario) {
                Some(of) => {
                    let tol = offered_tolerance(of);
                    let done = result.requests.is_some_and(|r| r + tol >= of);
                    let seen = oracle.requests + tol >= of;
                    grades.push(g(
                        "ceiling-completed-vs-offered",
                        done && seen,
                        "ceiling-shortfall",
                        format!(
                            "completed={:?} oracle={} offered={} (tol {tol})",
                            result.requests, oracle.requests, of
                        ),
                    ));
                }
                None => grades.push(g(
                    "ceiling-completed-vs-offered",
                    false,
                    "ceiling-shortfall",
                    "ceiling scenario has no offered rate".to_string(),
                )),
            }
            match result.p99_ms {
                Some(p99) => grades.push(g(
                    "ceiling-p99-bound",
                    p99 <= CEILING_P99_MAX_MS,
                    "queueing-at-ceiling",
                    format!("p99 {p99:.1}ms vs bound {CEILING_P99_MAX_MS}ms"),
                )),
                None => grades.push(g(
                    "ceiling-p99-bound",
                    false,
                    "missing-percentile",
                    "tool reported no p99 at ceiling".to_string(),
                )),
            }
            counts_close(&mut grades, result, oracle);
            queue_wait_bound(&mut grades, result);
            connection_reuse_check(&mut grades, oracle);
        }
        GradeKind::MemoryRun { max_peak_rss_kb } => {
            match result.peak_rss_kb {
                Some(rss) => grades.push(g(
                    "rss-bound",
                    rss <= *max_peak_rss_kb,
                    "rss-growth",
                    format!(
                        "peak VmHWM {rss} KiB vs bound {max_peak_rss_kb} KiB at {} requests",
                        result.requests.unwrap_or(0)
                    ),
                )),
                None => grades.push(g(
                    "rss-bound",
                    false,
                    "rss-growth",
                    "no VmHWM sample captured".to_string(),
                )),
            }
            counts_close(&mut grades, result, oracle);
        }
        GradeKind::FdBound { slack } => {
            let conc = scenario.users.or(scenario.max_concurrency).unwrap_or(128);
            let bound = conc + slack;
            match result.max_fds {
                Some(fds) => grades.push(g(
                    "fd-bound",
                    fds <= bound,
                    "fd-growth",
                    format!("max_fds {fds} vs bound {bound} (concurrency {conc} + slack {slack})"),
                )),
                None => grades.push(g(
                    "fd-bound",
                    false,
                    "fd-growth",
                    "no fd sample captured".to_string(),
                )),
            }
        }
        GradeKind::PtySignal => {
            // All three facts bind: the TUI actually took the terminal
            // (alternate-screen entry observed by the adapter; a
            // --quiet headless probe can never enter raw mode), SIGINT
            // exits 130, and termios is restored afterwards.
            grades.push(g(
                "pty-signal-restore",
                result.terminal_restored == Some(true)
                    && result.tui_entered == Some(true)
                    && result.exit_code == Some(130)
                    && !result.timed_out,
                "signal-no-restore",
                format!(
                    "tui_entered={:?} terminal_restored={:?} exit={:?} timed_out={} wall={:.1}s",
                    result.tui_entered,
                    result.terminal_restored,
                    result.exit_code,
                    result.timed_out,
                    result.wall_secs
                ),
            ));
        }
        GradeKind::SignalCancel => {
            let after = scenario.signal_after_secs.unwrap_or(1) as f64;
            grades.push(g(
                "signal-cancel-prompt",
                result.exit_code == Some(130)
                    && !result.timed_out
                    && result.wall_secs <= after + CANCEL_GRACE_SECS,
                "cancel-slow",
                format!(
                    "exit={:?} wall={:.1}s (signalled at {after}s, bound +{CANCEL_GRACE_SECS}s) timed_out={}",
                    result.exit_code, result.wall_secs, result.timed_out
                ),
            ));
        }
        GradeKind::TemplatedUsers => {
            latency_accuracy(&mut grades, result, oracle, FLAT_TOLERANCE_PCT, "users");
            counts_close(&mut grades, result, oracle);
            queue_wait_bound(&mut grades, result);
            connection_reuse_check(&mut grades, oracle);
            let distinct_ok = oracle.templated_header_requests > 0
                && oracle.templated_header_distinct >= oracle.templated_header_requests * 9 / 10;
            grades.push(g(
                "templated-header-distinct",
                distinct_ok,
                "templated-header-static",
                format!(
                    "oracle saw {} templated header values ({} distinct) across {} requests",
                    oracle.templated_header_requests,
                    oracle.templated_header_distinct,
                    oracle.requests
                ),
            ));
        }
    }
    grades
}

/// Pair verdict for the post-plateau memory slope (see eval card):
/// high median VmHWM must be at most low median x 1.10 (one-sided
/// +RSS_GROWTH_MAX_PCT growth; shrinkage exempt) AND both medians
/// must stay at or under RSS_PLATEAU_MAX_KIB. S19 (60k) runs past the
/// 50k ring capacity, so both legs include the fixed ring fill
/// (~37 MB) and the pair isolates count growth after the plateau.
pub fn memory_pair_verdict(
    side: &str,
    low_median_kb: Option<f64>,
    high_median_kb: Option<f64>,
) -> Grade {
    match (low_median_kb, high_median_kb) {
        (Some(low), Some(high)) if low > 0.0 => {
            let growth_pct = (high - low) / low * 100.0;
            let plateau = RSS_PLATEAU_MAX_KIB as f64;
            let pass = high <= low * (1.0 + RSS_GROWTH_MAX_PCT / 100.0)
                && low <= plateau
                && high <= plateau;
            g(
                &format!("rss-slope-{side}"),
                pass,
                "rss-growth",
                format!(
                    "post-plateau (ring capacity {RESULT_RING_CAPACITY} entries): median VmHWM low {low:.0} KiB -> high {high:.0} KiB ({growth_pct:+.1}%, one-sided growth bound +{RSS_GROWTH_MAX_PCT}% i.e. high <= low x1.10); plateau bound {RSS_PLATEAU_MAX_KIB} KiB (low {}, high {})",
                    if low <= plateau { "ok" } else { "OVER" },
                    if high <= plateau { "ok" } else { "OVER" },
                ),
            )
        }
        _ => g(
            &format!("rss-slope-{side}"),
            false,
            "rss-growth",
            format!("missing slope medians low={low_median_kb:?} high={high_median_kb:?}"),
        ),
    }
}

pub fn overall_pass(grades: &[Grade]) -> bool {
    !grades.is_empty() && grades.iter().all(|g| g.pass)
}
