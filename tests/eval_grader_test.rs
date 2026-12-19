//! Grader unit tests (ticket 04). Choice stated: the eval bench target is
//! `test=false` + `harness=false`, so grader modules are included here via
//! `#[path]` instead of restructuring Cargo bench targets.
//!
//! Entry seam: `grader::grade(scenario, &TrialResult, &OracleSnapshot)`.
//! Every negative test feeds one false-green input shape through that
//! seam and asserts the trial does NOT pass overall; positive controls
//! assert a clean trial still passes, so a grader that simply fails
//! everything cannot go green here. Each test carries its MUTANT line:
//! the one-line grader defect that would turn it red-capable again.

#![allow(dead_code)]

#[path = "../benches/eval/adapters/mod.rs"]
mod adapters;
#[path = "../benches/eval/grader.rs"]
mod grader;
#[path = "../benches/eval/metrics.rs"]
mod metrics;
#[path = "../benches/eval/report.rs"]
mod report;
#[path = "../benches/eval/scenarios.rs"]
mod scenarios;
#[path = "../benches/eval/target.rs"]
mod target;

use adapters::{RunCtx, TrialResult};
use grader::overall_pass;
use report::TrialRecord;
use scenarios::{Scenario, Split, Tier};
use std::path::PathBuf;
use target::OracleSnapshot;

fn ctx_for(scenario_id: &str, tool: &str, side: &str) -> RunCtx {
    RunCtx {
        scenario_id: scenario_id.to_string(),
        pillar: 1,
        side: side.to_string(),
        tool: tool.to_string(),
        binary: PathBuf::from("/bin/true"),
        version: None,
        url: "http://127.0.0.1:1/noop".to_string(),
        rate: Some(100),
        users: None,
        think_time_ms: None,
        headers: Vec::new(),
        duration_secs: 3,
        body_file: None,
        max_concurrency: None,
        request_timeout_secs: Some(10),
        trial_timeout: std::time::Duration::from_secs(30),
        signal_after: None,
        pty: false,
        out_dir: PathBuf::from("/tmp"),
        trial_label: "unit".to_string(),
        pin_cpu: None,
    }
}

fn clean_result(scenario_id: &str, tool: &str, side: &str) -> TrialResult {
    let mut r = TrialResult::new(&ctx_for(scenario_id, tool, side));
    r.requests = Some(300);
    r.success = Some(300);
    r.failures = Some(0);
    r.dropped = Some(0);
    r.bytes = Some(300 * 64);
    r.p50_ms = Some(50.0);
    r.p95_ms = Some(52.0);
    r.p99_ms = Some(52.0);
    r.avg_queue_wait_ms = Some(0.0);
    r.exit_code = Some(0);
    r.wall_secs = 3.0;
    r.measurement_valid = Some(true);
    r
}

fn clean_oracle(requests: u64) -> OracleSnapshot {
    OracleSnapshot {
        requests,
        bytes_sent_body: requests * 64,
        p50_ms: Some(50.0),
        p95_ms: Some(52.0),
        p99_ms: Some(52.0),
        observed_arrival_rate: Some(100.0),
        ..Default::default()
    }
}

fn scenario(id: &str) -> Scenario {
    scenarios::SCENARIOS
        .iter()
        .find(|s| s.id == id)
        .expect("scenario exists")
        .clone()
}

fn has_fail(grades: &[grader::Grade], taxonomy: &str) -> bool {
    grades
        .iter()
        .any(|g| !g.pass && g.taxonomy.as_deref() == Some(taxonomy))
}

// SCENE: a perfectly clean flat-accuracy trial.
// ASSERTS: overall pass (positive control for the whole matrix below).
// MUTANT: any universal gate hard-coded to fail.
#[test]
fn flat_clean_trial_passes() {
    let sc = scenario("S01");
    let r = clean_result("S01", "rustress", "current");
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(overall_pass(&grades), "clean trial must pass: {grades:?}");
}

// MUTANT: remove the global status gate; a parse-failed trial with
// plausible percentiles (stale adapter output) passes.
#[test]
fn global_status_not_ok_fails() {
    let sc = scenario("S01");
    let mut r = clean_result("S01", "rustress", "current");
    r.status = "parse-failed".to_string();
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(!overall_pass(&grades));
    assert!(has_fail(&grades, "tool-status"), "{grades:?}");
}

// MUTANT: remove the clean-scenario failures==0 gate.
#[test]
fn global_failures_present_fails_clean_scenario() {
    let sc = scenario("S01");
    let mut r = clean_result("S01", "rustress", "current");
    r.success = Some(297);
    r.failures = Some(3);
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(!overall_pass(&grades));
    assert!(has_fail(&grades, "failures-present"), "{grades:?}");
}

// MUTANT: drop the rustress success+fail==requests accounting check.
#[test]
fn rustress_accounting_mismatch_fails() {
    let sc = scenario("S01");
    let mut r = clean_result("S01", "rustress", "current");
    r.success = Some(250);
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(!overall_pass(&grades));
    assert!(has_fail(&grades, "count-accounting"), "{grades:?}");
}

// MUTANT: counts_close tolerance back to 1% of oracle (old code) lets
// 298-vs-300 pass; the eval card requires exact counts.
#[test]
fn counts_off_by_two_fails_exactness() {
    let sc = scenario("S01");
    let mut r = clean_result("S01", "rustress", "current");
    r.requests = Some(298);
    r.success = Some(298);
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(!overall_pass(&grades), "298 vs 300 must fail: {grades:?}");
    assert!(has_fail(&grades, "count-mismatch"));
}

// MUTANT: no arrival-rate fidelity check; k6-style overshoot (345
// completed and observed at 115/s against 100/s offered) passes
// because tool and oracle agree with each other.
#[test]
fn arrival_rate_overshoot_fails() {
    let sc = scenario("S01");
    let mut r = clean_result("S01", "k6", "k6");
    r.requests = Some(345);
    r.success = Some(345);
    r.dropped = None;
    r.measurement_valid = None;
    let mut o = clean_oracle(345);
    o.observed_arrival_rate = Some(115.0);
    let grades = grader::grade(&sc, &r, &o);
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "arrival-rate"), "{grades:?}");
}

// MUTANT: CeilingValid trusts exit==0 when dropped is None (pre-fix).
// Vegeta anomaly from the historical report: 2,950 of 60,000 offered,
// p99 3,020 ms, exit 0, no dropped counter.
#[test]
fn ceiling_vegeta_shortfall_and_queueing_fails() {
    let sc = scenario("S15");
    let mut r = clean_result("S15", "vegeta", "vegeta");
    r.requests = Some(2950);
    r.success = Some(2950);
    r.dropped = None;
    r.measurement_valid = None;
    r.p99_ms = Some(3020.0);
    let grades = grader::grade(&sc, &r, &clean_oracle(2950));
    assert!(
        !overall_pass(&grades),
        "vegeta anomaly must fail: {grades:?}"
    );
}

// MUTANT: CeilingValid without an offered-count bound passes k6's
// 54,798-of-60,000 completion with a sane-looking p99.
#[test]
fn ceiling_k6_shortfall_fails() {
    let sc = scenario("S15");
    let mut r = clean_result("S15", "k6", "k6");
    r.requests = Some(54798);
    r.success = Some(54798);
    r.dropped = None;
    r.measurement_valid = None;
    r.p99_ms = Some(5.1);
    let grades = grader::grade(&sc, &r, &clean_oracle(54798));
    assert!(!overall_pass(&grades), "k6 shortfall must fail: {grades:?}");
}

// MUTANT: wrk2 completions pass with p99 unparsed (pre-fix parser
// never matched unit tokens, grader never required p99 at ceiling).
#[test]
fn ceiling_missing_p99_fails() {
    let sc = scenario("S15");
    let mut r = clean_result("S15", "wrk2", "wrk2");
    r.requests = Some(60000);
    r.success = Some(60000);
    r.dropped = None;
    r.measurement_valid = None;
    r.p99_ms = None;
    r.avg_queue_wait_ms = None;
    let grades = grader::grade(&sc, &r, &clean_oracle(60000));
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "missing-percentile"), "{grades:?}");
}

// Positive control: full completion with no dropped counter proves
// zero shed by arithmetic (oha's historical 59,972/60,000 shape).
#[test]
fn ceiling_full_completion_passes() {
    let sc = scenario("S15");
    let mut r = clean_result("S15", "oha", "oha");
    r.requests = Some(60000);
    r.success = Some(60000);
    r.dropped = None;
    r.measurement_valid = None;
    r.p99_ms = Some(1.8);
    r.avg_queue_wait_ms = None;
    let grades = grader::grade(&sc, &r, &clean_oracle(60000));
    assert!(
        overall_pass(&grades),
        "full completion must pass: {grades:?}"
    );
}

// MUTANT: NoiseFloor checks p99 only (pre-fix); a shed run at 20k RPS
// with honest flags still passes the noise-floor pillar.
#[test]
fn noise_floor_shed_run_fails() {
    let sc = scenario("S14");
    let mut r = clean_result("S14", "rustress", "current");
    r.requests = Some(59200);
    r.success = Some(59200);
    r.dropped = Some(800);
    r.measurement_valid = Some(false);
    r.exit_code = Some(1);
    r.p99_ms = Some(1.7);
    let grades = grader::grade(&sc, &r, &clean_oracle(59200));
    assert!(
        !overall_pass(&grades),
        "shed noise run must fail: {grades:?}"
    );
    assert!(has_fail(&grades, "shed-at-noise-floor"), "{grades:?}");
}

// MUTANT: SaturationHonesty never inspects avg_queue_wait (pre-fix);
// a queueing tool reports stall-inflated waits and still passes.
#[test]
fn saturation_queue_wait_fails() {
    let sc = scenario("S03");
    let mut r = clean_result("S03", "rustress", "current");
    r.dropped = Some(300);
    r.measurement_valid = Some(false);
    r.exit_code = Some(1);
    r.avg_queue_wait_ms = Some(250.0);
    r.p50_ms = Some(6.0);
    r.p95_ms = Some(500.0);
    r.p99_ms = Some(501.0);
    let mut o = clean_oracle(1261);
    o.p50_ms = Some(6.0);
    o.p95_ms = Some(500.0);
    o.p99_ms = Some(501.0);
    let grades = grader::grade(&sc, &r, &o);
    assert!(!overall_pass(&grades), "queueing must fail: {grades:?}");
    assert!(has_fail(&grades, "queueing-detected"), "{grades:?}");
}

// MUTANT: SaturationHonesty trusts dropped/valid/exit only (pre-fix);
// queue-inflated reported percentiles (5 s vs oracle 501 ms) pass.
#[test]
fn saturation_inflated_percentiles_fail() {
    let sc = scenario("S03");
    let mut r = clean_result("S03", "rustress", "current");
    r.dropped = Some(300);
    r.measurement_valid = Some(false);
    r.exit_code = Some(1);
    r.p50_ms = Some(6.0);
    r.p95_ms = Some(500.0);
    r.p99_ms = Some(5000.0);
    let mut o = clean_oracle(1261);
    o.p50_ms = Some(6.0);
    o.p95_ms = Some(500.0);
    o.p99_ms = Some(501.0);
    let grades = grader::grade(&sc, &r, &o);
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "latency-accuracy"), "{grades:?}");
}

// Positive control: honest shed (flag + exit 1), matching tail, no queue wait.
#[test]
fn saturation_honest_shed_passes() {
    let sc = scenario("S03");
    let mut r = clean_result("S03", "rustress", "current");
    r.requests = Some(1261);
    r.success = Some(1261);
    r.dropped = Some(300);
    r.measurement_valid = Some(false);
    r.exit_code = Some(1);
    r.p50_ms = Some(6.0);
    r.p95_ms = Some(500.0);
    r.p99_ms = Some(501.0);
    let mut o = clean_oracle(1261);
    o.p50_ms = Some(6.0);
    o.p95_ms = Some(500.0);
    o.p99_ms = Some(501.0);
    let grades = grader::grade(&sc, &r, &o);
    assert!(overall_pass(&grades), "honest shed must pass: {grades:?}");
}

// MUTANT: InfiniteAbort checks wall time only (pre-fix); an infinite
// stream reported as all-success with exit 0 passes.
#[test]
fn infinite_all_success_fails() {
    let sc = scenario("S04");
    let mut r = clean_result("S04", "rustress", "current");
    r.requests = Some(150);
    r.success = Some(150);
    r.failures = Some(0);
    r.bytes = Some(150 * 64);
    r.wall_secs = 4.0;
    let grades = grader::grade(&sc, &r, &clean_oracle(150));
    assert!(
        !overall_pass(&grades),
        "infinite success must fail: {grades:?}"
    );
}

// MUTANT: no per-request drain cap; bytes far beyond
// MAX_DRAINED_BODY_BYTES per request pass on wall time alone.
#[test]
fn infinite_drain_cap_exceeded_fails() {
    let sc = scenario("S04");
    let mut r = clean_result("S04", "rustress", "current");
    r.requests = Some(150);
    r.success = Some(0);
    r.failures = Some(150);
    r.bytes = Some(150 * 9 * 1024 * 1024);
    r.wall_secs = 5.0;
    let grades = grader::grade(&sc, &r, &clean_oracle(150));
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "drain-cap-exceeded"), "{grades:?}");
}

// Positive control: bounded abort, every request failed, bytes under cap.
#[test]
fn infinite_bounded_abort_passes() {
    let sc = scenario("S04");
    let mut r = clean_result("S04", "rustress", "current");
    r.requests = Some(150);
    r.success = Some(0);
    r.failures = Some(150);
    r.bytes = Some(150 * 1280);
    r.wall_secs = 5.0;
    let grades = grader::grade(&sc, &r, &clean_oracle(150));
    assert!(overall_pass(&grades), "bounded abort must pass: {grades:?}");
}

// Boundary check: honest wire bytes within one hyper chunk allowance above
// MAX_DRAINED_BODY_BYTES pass; one byte past the allowance fails.
// MUTANT: drop MAX_DRAIN_CHUNK_ALLOWANCE_BYTES_PER_REQUEST from grader bound;
// the S32-shaped ~8 MiB + 64 KiB trial falsely fails with drain-cap-exceeded.
#[test]
fn infinite_drain_cap_chunk_allowance_boundary() {
    let sc = scenario("S04");
    let mut within = clean_result("S04", "rustress", "current");
    within.requests = Some(10);
    within.success = Some(0);
    within.failures = Some(10);
    within.bytes = Some(10 * (8 * 1024 * 1024 + 64 * 1024));
    within.wall_secs = 5.0;
    let grades = grader::grade(&sc, &within, &clean_oracle(10));
    assert!(
        overall_pass(&grades),
        "8 MiB + 64 KiB/req must pass within 128 KiB chunk allowance: {grades:?}"
    );

    let mut over = within;
    over.bytes = Some(10 * (8 * 1024 * 1024 + 128 * 1024 + 1));
    let grades = grader::grade(&sc, &over, &clean_oracle(10));
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "drain-cap-exceeded"), "{grades:?}");
}

// MUTANT: MemoryRun passes on mere VmHWM sampling (pre-fix); a
// 200 MiB peak on the 10k run passes because a sample exists.
#[test]
fn memory_run_over_bound_fails() {
    let sc = scenario("S19");
    let mut r = clean_result("S19", "rustress", "current");
    r.requests = Some(60000);
    r.success = Some(60000);
    r.peak_rss_kb = Some(200 * 1024);
    let grades = grader::grade(&sc, &r, &clean_oracle(60000));
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "rss-growth"), "{grades:?}");
}

// MUTANT: SignalCancel grace back to +5 s (pre-fix); a cancel that
// sleeps out the 1 s period and exits ~3 s after the signal passes.
#[test]
fn signal_cancel_slow_fails() {
    let sc = scenario("S23");
    let mut r = clean_result("S23", "rustress", "current");
    r.exit_code = Some(130);
    r.wall_secs = 4.0; // signalled at 1.0s; bound is +1.0s grace
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "cancel-slow"), "{grades:?}");
}

// MUTANT: PtySignal accepts terminal_restored + 130 without proving
// the TUI ever took raw mode (the pre-fix --quiet probe).
#[test]
fn pty_without_tui_entry_fails() {
    let sc = scenario("S06");
    let mut r = clean_result("S06", "rustress", "current");
    r.exit_code = Some(130);
    r.terminal_restored = Some(true);
    r.tui_entered = Some(false);
    r.wall_secs = 2.2;
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "signal-no-restore"), "{grades:?}");
}

// Positive control: real TUI entry + restore + 130.
#[test]
fn pty_real_tui_passes() {
    let sc = scenario("S06");
    let mut r = clean_result("S06", "rustress", "current");
    r.exit_code = Some(130);
    r.terminal_restored = Some(true);
    r.tui_entered = Some(true);
    r.wall_secs = 2.2;
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(overall_pass(&grades), "{grades:?}");
}

// MUTANT: ReportRoundTrip accepts summary-vs-stdout agreement only
// (pre-fix); `report -i` never runs, so missing report totals pass.
#[test]
fn report_roundtrip_without_report_i_fails() {
    let sc = scenario("S05");
    let mut r = clean_result("S05", "rustress", "current");
    r.requests = Some(200);
    r.success = Some(200);
    r.report_consistent = Some(true);
    r.legacy_csv_ok = Some(true);
    let grades = grader::grade(&sc, &r, &clean_oracle(200));
    assert!(!overall_pass(&grades), "{grades:?}");
}

// MUTANT: legacy-CSV reading graded by summary agreement (pre-fix
// claim); a binary whose report -i misreads the 17-column layout passes.
#[test]
fn legacy_csv_unread_fails() {
    let sc = scenario("S05");
    let mut r = clean_result("S05", "rustress", "current");
    r.requests = Some(200);
    r.success = Some(200);
    r.report_consistent = Some(true);
    r.report_csv_total = Some(200);
    r.report_csv_success = Some(200);
    r.report_csv_fail = Some(0);
    r.legacy_csv_ok = Some(false);
    let grades = grader::grade(&sc, &r, &clean_oracle(200));
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "legacy-csv"), "{grades:?}");
}

// Positive control: full round-trip through report -i + legacy layout.
#[test]
fn report_roundtrip_full_passes() {
    let sc = scenario("S05");
    let mut r = clean_result("S05", "rustress", "current");
    r.requests = Some(200);
    r.success = Some(200);
    r.report_consistent = Some(true);
    r.report_csv_total = Some(200);
    r.report_csv_success = Some(200);
    r.report_csv_fail = Some(0);
    r.legacy_csv_ok = Some(true);
    // stdout parse must agree for report_consistent semantics.
    let grades = grader::grade(&sc, &r, &clean_oracle(200));
    assert!(overall_pass(&grades), "{grades:?}");
}

// MUTANT: skipped trials return empty grades and are counted by
// report pass ratios (pre-fix competitor table).
#[test]
fn skipped_trial_fails_with_named_grade() {
    let sc = scenario("S01");
    let ctx = ctx_for("S01", "vegeta", "vegeta");
    let r = TrialResult::skipped(&ctx, "skipped-not-installed", "no binary");
    let grades = grader::grade(&sc, &r, &clean_oracle(300));
    assert!(!grades.is_empty() && !overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "skipped-not-installed"), "{grades:?}");
}

// MUTANT: one static header value for every user (templating broken)
// passes because only latency is graded.
#[test]
fn templated_header_static_fails() {
    let sc = scenario("S26");
    let mut r = clean_result("S26", "rustress", "current");
    r.requests = Some(200);
    r.success = Some(200);
    let mut o = clean_oracle(200);
    o.templated_header_requests = 200;
    o.templated_header_distinct = 1;
    let grades = grader::grade(&sc, &r, &o);
    assert!(!overall_pass(&grades), "{grades:?}");
    assert!(has_fail(&grades, "templated-header-static"), "{grades:?}");
}

// Positive control: distinct per-request header values at the oracle.
#[test]
fn templated_header_distinct_passes() {
    let sc = scenario("S26");
    let mut r = clean_result("S26", "rustress", "current");
    r.requests = Some(200);
    r.success = Some(200);
    let mut o = clean_oracle(200);
    o.templated_header_requests = 200;
    o.templated_header_distinct = 200;
    let grades = grader::grade(&sc, &r, &o);
    assert!(overall_pass(&grades), "{grades:?}");
}

// MUTANT: cpu_micros_per_request divides by attempts (pre-fix);
// the divisor must be successful requests.
#[test]
fn cpu_divisor_is_success_not_attempts() {
    let mut r = clean_result("S01", "rustress", "current");
    r.cpu_seconds = Some(2.0);
    r.requests = Some(1000);
    r.success = Some(500);
    assert_eq!(r.cpu_micros_per_request(), Some(4000.0));
}

// MUTANT: ship gate exists only as prose (pre-fix); a failing S03
// current trial leaves the campaign verdict PASS.
#[test]
fn ship_gate_blocks_on_safety_failure() {
    let sc = scenario("S03");
    let mut r = clean_result("S03", "rustress", "current");
    r.dropped = Some(300);
    r.measurement_valid = Some(false);
    r.exit_code = Some(1);
    r.avg_queue_wait_ms = Some(250.0);
    let grades = grader::grade(&sc, &r, &clean_oracle(1261));
    let record = TrialRecord {
        result: r,
        oracle: clean_oracle(1261),
        grades,
    };
    let sc_refs: Vec<&Scenario> = scenarios::SCENARIOS
        .iter()
        .filter(|s| s.id == "S03")
        .collect();
    let (_lines, blocked) = report::ship_gate_verdict(&[record], &sc_refs);
    assert!(blocked, "gate must block on a failing safety contract");
    let _ = sc;
}

// Positive control: honest S03 trial does not block the gate.
#[test]
fn ship_gate_passes_on_honest_safety_trial() {
    let mut r = clean_result("S03", "rustress", "current");
    r.requests = Some(1261);
    r.success = Some(1261);
    r.dropped = Some(300);
    r.measurement_valid = Some(false);
    r.exit_code = Some(1);
    r.p50_ms = Some(6.0);
    r.p95_ms = Some(500.0);
    r.p99_ms = Some(501.0);
    let mut o = clean_oracle(1261);
    o.p50_ms = Some(6.0);
    o.p95_ms = Some(500.0);
    o.p99_ms = Some(501.0);
    let sc = scenario("S03");
    let grades = grader::grade(&sc, &r, &o);
    let record = TrialRecord {
        result: r,
        oracle: o,
        grades,
    };
    let sc_refs: Vec<&Scenario> = scenarios::SCENARIOS
        .iter()
        .filter(|s| s.id == "S03")
        .collect();
    let (_lines, blocked) = report::ship_gate_verdict(&[record], &sc_refs);
    assert!(!blocked, "honest trial must not block the gate");
}

// MUTANT: pass@k reported as the raw pass fraction, or Wilson interval
// collapsed to the point estimate.
#[test]
fn pass_at_k_and_wilson_interval_values() {
    assert_eq!(report::pass_at_k(0, 5, 5), 0.0);
    assert_eq!(report::pass_at_k(5, 5, 5), 1.0);
    assert!((report::pass_at_k(1, 5, 2) - 0.4).abs() < 1e-9);
    assert_eq!(report::pass_at_k(3, 5, 0), 0.0);
    let (lo, hi) = report::wilson_interval(0, 0);
    assert_eq!((lo, hi), (0.0, 1.0));
    let (lo, hi) = report::wilson_interval(3, 5);
    assert!(
        lo < 0.6 && 0.6 < hi && hi <= 1.0,
        "CI [{lo}, {hi}] must bracket 0.6"
    );
    let (lo, hi) = report::wilson_interval(5, 5);
    assert!(
        lo > 0.4 && hi <= 1.0,
        "CI [{lo}, {hi}] for 5/5 must stay above 0.4"
    );
}

// MUTANT: S10 returns to 1,000 samples where p99 grades sampling noise.
#[test]
fn bimodal_scenario_has_enough_samples() {
    let sc = scenario("S10");
    let offered = sc.rate.unwrap_or(0) * sc.duration_secs;
    assert!(
        offered >= 4000,
        "S10 offered {offered} samples, need >= 4000"
    );
}

// MUTANT: S19/S20 pair confounded again (different rates, so the slope
// verdict grades concurrency buffers, not retention growth), or the
// low leg drops back under the ring fill so the pair grades the
// one-time ~37 MB fill step as a leak.
#[test]
fn rss_slope_pair_is_same_rate() {
    let low = scenario("S19");
    let high = scenario("S20");
    assert_eq!(low.rate, high.rate, "slope pair must share a rate");
    assert!(high.duration_secs > low.duration_secs);
    let low_offered = low.rate.unwrap_or(0) * low.duration_secs;
    assert!(
        low_offered >= 60_000,
        "S19 offered {low_offered}, need >= 60,000 (post-plateau)"
    );
    assert!(
        low_offered > grader::RESULT_RING_CAPACITY as u64,
        "S19 offered {low_offered} must exceed ring capacity {}",
        grader::RESULT_RING_CAPACITY
    );
    assert_eq!(low.rate.unwrap_or(0) * low.duration_secs, 60_000);
    assert_eq!(high.rate.unwrap_or(0) * high.duration_secs, 200_000);
    // Both legs carry the plateau bound as their per-trial MemoryRun
    // bound: the filled ring is inside both legs now.
    for sc in [&low, &high] {
        match sc.grade {
            scenarios::GradeKind::MemoryRun { max_peak_rss_kb } => {
                assert_eq!(max_peak_rss_kb, grader::RSS_PLATEAU_MAX_KIB, "{}", sc.id)
            }
            _ => panic!("{} must be a MemoryRun slope leg", sc.id),
        }
    }
    assert_eq!(grader::RESULT_RING_CAPACITY, 50_000);
    assert_eq!(grader::RSS_PLATEAU_MAX_KIB, 96 * 1024);
}

// Positive control: both legs post-plateau, growth within +10%
// (one-sided), both medians under the plateau bound.
#[test]
fn rss_slope_post_plateau_passes() {
    let verdict = grader::memory_pair_verdict("current", Some(47_000.0), Some(48_000.0));
    assert!(
        verdict.pass,
        "post-plateau flat pair must pass: {verdict:?}"
    );
}

// MUTANT: symmetric abs() bound (retired card wording); a shrinking
// pair fails on allocator-dominated downward VmHWM variance even
// though non-growth — the graded invariant — holds. Campaign numbers:
// current medians moved -41% low->high (46,200 -> 27,152 KiB).
#[test]
fn rss_slope_shrinkage_passes() {
    let verdict = grader::memory_pair_verdict("current", Some(46_200.0), Some(27_152.0));
    assert!(
        verdict.pass,
        "shrinkage under the plateau must pass the one-sided bound: {verdict:?}"
    );
}

// MUTANT: one-sided check dropped or bound loosened to absorb
// allocator variance in the growth direction; +41% growth from a low
// base passes even though RSS grew with request count.
#[test]
fn rss_slope_growth_41pct_from_low_base_fails() {
    let verdict = grader::memory_pair_verdict("current", Some(20_000.0), Some(28_200.0));
    assert!(!verdict.pass, "+41% growth must fail: {verdict:?}");
    assert_eq!(verdict.taxonomy.as_deref(), Some("rss-growth"));
}

// MUTANT: boundary rounded (e.g. <= checked at +11% or via integer
// percent); 111% of base passes, or exact +10% fails on float error.
#[test]
fn rss_slope_growth_boundary_exactness() {
    let at = grader::memory_pair_verdict("current", Some(1_000.0), Some(1_100.0));
    assert!(
        at.pass,
        "exactly +10% (1100 on base 1000) must pass: {at:?}"
    );
    let over = grader::memory_pair_verdict("current", Some(1_000.0), Some(1_110.0));
    assert!(!over.pass, "1110 on base 1000 (+11%) must fail: {over:?}");
    let just_over = grader::memory_pair_verdict("current", Some(1_000.0), Some(1_101.0));
    assert!(
        !just_over.pass,
        "1101 on base 1000 (+10.1%) must fail: {just_over:?}"
    );
}

// MUTANT: plateau conjunct checked on the high leg only (or dropped
// when shrinking); a pair shrinking from over the plateau passes.
#[test]
fn rss_slope_plateau_fails_even_when_shrinking() {
    let verdict = grader::memory_pair_verdict("current", Some(150_000.0), Some(100_000.0));
    assert!(
        !verdict.pass,
        "low leg over plateau must fail even when shrinking: {verdict:?}"
    );
    assert_eq!(verdict.taxonomy.as_deref(), Some("rss-growth"));
}

// MUTANT: slope bound back to growth-only with no absolute plateau
// check; a pair flat at 150 MiB (leaked early, then flat) passes.
#[test]
fn rss_slope_plateau_bound_fails_even_when_flat() {
    let verdict = grader::memory_pair_verdict("current", Some(150_000.0), Some(152_000.0));
    assert!(
        !verdict.pass,
        "flat pair over the plateau bound must fail: {verdict:?}"
    );
    assert_eq!(verdict.taxonomy.as_deref(), Some("rss-growth"));
    assert!(
        verdict.detail.contains("plateau bound 98304 KiB"),
        "detail must name the bound: {}",
        verdict.detail
    );
}

// MUTANT: +10% post-plateau growth bound loosened (e.g. to +30% to
// absorb the old pre-plateau fill step); +27.7% growth under the
// plateau passes.
#[test]
fn rss_slope_growth_over_bound_fails() {
    let verdict = grader::memory_pair_verdict("current", Some(47_000.0), Some(60_000.0));
    assert!(!verdict.pass, "growth over +10% must fail: {verdict:?}");
    assert_eq!(verdict.taxonomy.as_deref(), Some("rss-growth"));
}

// MUTANT: ship-gate rss-slope line dropped or growth-only; a flat but
// over-plateau current pair leaves the campaign verdict PASS.
#[test]
fn ship_gate_slope_plateau_bound_blocks() {
    let mut records = Vec::new();
    for (id, req, rss) in [
        ("S19", 60_000u64, 150_000u64),
        ("S20", 200_000u64, 152_000u64),
    ] {
        let sc = scenario(id);
        let mut r = clean_result(id, "rustress", "current");
        r.requests = Some(req);
        r.success = Some(req);
        r.peak_rss_kb = Some(rss);
        let grades = grader::grade(&sc, &r, &clean_oracle(req));
        records.push(TrialRecord {
            result: r,
            oracle: clean_oracle(req),
            grades,
        });
    }
    let sc_refs: Vec<&Scenario> = scenarios::SCENARIOS
        .iter()
        .filter(|s| s.id == "S19" || s.id == "S20")
        .collect();
    let (lines, blocked) = report::ship_gate_verdict(&records, &sc_refs);
    let slope = lines
        .iter()
        .find(|l| l.check == "rss-slope")
        .expect("rss-slope gate line");
    assert_eq!(slope.pass, Some(false), "slope line must fail: {slope:?}");
    assert!(blocked, "gate must block on over-plateau slope");
}

// MUTANT: oracle pin plan overlaps the generator pin (both last CPU),
// or small-core hosts get a pin to a CPU that does not exist.
#[test]
fn oracle_pin_plan_is_distinct_and_small_core_safe() {
    assert_eq!(metrics::pin_plan(8, true), (Some(7), Some(6)));
    assert_eq!(metrics::pin_plan(2, true), (Some(1), Some(0)));
    assert_eq!(metrics::pin_plan(1, true), (Some(0), None));
    assert_eq!(metrics::pin_plan(0, true), (None, None));
    // Without taskset the generator is unpinned; the oracle pin (via
    // sched_setaffinity) does not depend on taskset.
    assert_eq!(metrics::pin_plan(8, false), (None, Some(6)));
    for cpus in 2..=32 {
        let (generator, ora) = metrics::pin_plan(cpus, true);
        assert_ne!(generator, ora, "{cpus} CPUs: pins must be distinct");
        assert!(
            ora.is_some_and(|c| c < cpus),
            "{cpus} CPUs: oracle pin exists"
        );
    }
}

// MUTANT: per-trial oracle pin metadata dropped from the snapshot, so
// the report header cannot state the actual pin.
#[test]
fn oracle_pin_metadata_recorded_on_snapshot() {
    let mut snap = clean_oracle(300);
    snap.requested_pin_cpu = Some(6);
    snap.pinned_cpu = Some(6);
    let json = serde_json::to_string(&snap).expect("snapshot serializes");
    assert!(json.contains("\"pinned_cpu\":6"), "json: {json}");
    assert!(json.contains("\"requested_pin_cpu\":6"), "json: {json}");
    let back: OracleSnapshot = serde_json::from_str(&json).expect("snapshot round-trips");
    assert_eq!(back.pinned_cpu, Some(6));
    assert_eq!(back.requested_pin_cpu, Some(6));
}

// MUTANT: held-out scenarios drift into the smoke tier where tuning
// loops can see and overfit them.
#[test]
fn heldout_split_hygiene() {
    let held: Vec<&Scenario> = scenarios::SCENARIOS
        .iter()
        .filter(|s| s.split == Split::HeldOut)
        .collect();
    assert!(held.len() >= 2, "need at least two held-out scenarios");
    for sc in &held {
        assert!(sc.in_tier(Tier::Full), "{} must be in Full", sc.id);
        assert!(!sc.in_tier(Tier::Smoke), "{} must not be in Smoke", sc.id);
    }
}

// MUTANT: CUJ-2/CUJ-4 coverage silently dropped from the registry.
#[test]
fn cuj2_and_cuj4_coverage_exists() {
    let cuj2_users = scenarios::SCENARIOS
        .iter()
        .any(|s| s.cuj == "CUJ-2" && s.users.is_some());
    assert!(cuj2_users, "a CUJ-2 closed-loop users scenario must exist");
    let cuj4_big = scenarios::SCENARIOS.iter().any(|s| {
        s.cuj == "CUJ-4"
            && s.path == "/big"
            && matches!(s.grade, scenarios::GradeKind::BytesExact { .. })
    });
    assert!(cuj4_big, "a CUJ-4 /big byte-exact rehearsal must exist");
    let cuj2_templated_header = scenarios::SCENARIOS
        .iter()
        .any(|s| s.cuj == "CUJ-2" && !s.headers.is_empty());
    assert!(
        cuj2_templated_header,
        "a CUJ-2 templated-header scenario must exist"
    );
}

// --- 0.1.9 eval harness overhaul tests ---

// MUTANT: CeilingValid in ship_gate_verdict ignores grader::overall_pass,
// so S17 failing 5/5 with failures > 0 still reports PASS.
#[test]
fn ship_gate_ceiling_valid_with_failures_blocks() {
    let sc = scenario("S17");
    let mut base_r = clean_result("S17", "rustress", "baseline");
    base_r.requests = Some(600);
    base_r.success = Some(580);
    base_r.failures = Some(20);
    base_r.p99_ms = Some(48.0);
    let mut cur_r = clean_result("S17", "rustress", "current");
    cur_r.requests = Some(600);
    cur_r.success = Some(590);
    cur_r.failures = Some(10);
    cur_r.p99_ms = Some(1.4);
    let o = clean_oracle(600);
    let records = vec![
        TrialRecord {
            grades: grader::grade(&sc, &base_r, &o),
            result: base_r,
            oracle: o.clone(),
        },
        TrialRecord {
            grades: grader::grade(&sc, &cur_r, &o),
            result: cur_r,
            oracle: o,
        },
    ];
    let sc_refs = vec![&sc];
    let (lines, blocked) = report::ship_gate_verdict(&records, &sc_refs);
    let contract = lines
        .iter()
        .find(|l| l.check.starts_with("ceiling-contract S17"))
        .expect("ceiling-contract gate line");
    assert_eq!(
        contract.pass,
        Some(false),
        "S17 contract must fail: {contract:?}"
    );
    assert!(
        blocked,
        "ship gate must block when CeilingValid has failures > 0"
    );
}

// Positive control: clean CeilingValid trial passes both contract and gate.
#[test]
fn ship_gate_ceiling_valid_clean_passes() {
    let sc = scenario("S17");
    let mut cur_r = clean_result("S17", "rustress", "current");
    cur_r.requests = Some(600);
    cur_r.success = Some(600);
    cur_r.failures = Some(0);
    cur_r.p99_ms = Some(2.0);
    let mut o = clean_oracle(600);
    o.observed_arrival_rate = Some(200.0);
    let records = vec![TrialRecord {
        grades: grader::grade(&sc, &cur_r, &o),
        result: cur_r,
        oracle: o,
    }];
    let sc_refs = vec![&sc];
    let (lines, blocked) = report::ship_gate_verdict(&records, &sc_refs);
    let contract = lines
        .iter()
        .find(|l| l.check.starts_with("ceiling-contract S17"))
        .expect("ceiling-contract gate line");
    assert_eq!(
        contract.pass,
        Some(true),
        "clean S17 must pass: {contract:?}"
    );
    assert!(!blocked, "clean S17 must not block ship gate");
}

// MUTANT: oracle observed_arrival_rate divides lifetime requests by the
// retained ring span (10x inflated above RING_CAP) or uses N instead of N-1.
#[test]
fn arrival_rate_from_ring_uses_retained_window_minus_one() {
    use std::collections::VecDeque;
    // 5 arrivals spaced 100 ms apart span 400 ms -> exact rate is 4 / 0.4s = 10.0 req/s.
    let small: VecDeque<f64> = vec![0.0, 100.0, 200.0, 300.0, 400.0].into_iter().collect();
    let rate = target::arrival_rate_from_ring(&small).expect("rate computed");
    assert!(
        (rate - 10.0).abs() < 1e-6,
        "expected 10.0/s (N-1 fencepost), got {rate}"
    );
    // Single or zero arrivals must return None.
    let one: VecDeque<f64> = vec![42.0].into_iter().collect();
    assert_eq!(target::arrival_rate_from_ring(&one), None);
    let empty: VecDeque<f64> = VecDeque::new();
    assert_eq!(target::arrival_rate_from_ring(&empty), None);
}

// MUTANT: /chunked grader compares against oracle.bytes_sent_body (0 for
// streaming handlers) instead of body_bytes * oracle.requests.
#[test]
fn chunked_bytes_exact_grades_streamed_body() {
    let sc = scenario("S30");
    let mut r = clean_result("S30", "rustress", "current");
    r.requests = Some(150);
    r.success = Some(150);
    r.bytes = Some(150 * 512);
    let mut o = clean_oracle(150);
    o.bytes_sent_body = 0; // streaming handler returns before emitting chunks
    o.observed_arrival_rate = Some(50.0);
    let grades = grader::grade(&sc, &r, &o);
    assert!(
        overall_pass(&grades),
        "exact chunked bytes must pass: {grades:?}"
    );
    r.bytes = Some(150 * 511);
    let bad = grader::grade(&sc, &r, &o);
    assert!(!overall_pass(&bad), "short chunked bytes must fail");
    assert!(has_fail(&bad, "byte-count-mismatch"), "{bad:?}");
}

// MUTANT: /error-mix rejects non-200 responses via global trial-zero-failures
// or ignores oracle 200 vs non-200 status counts.
#[test]
fn error_mix_grades_status_counts_and_bytes() {
    let sc = scenario("S31");
    let mut r = clean_result("S31", "rustress", "current");
    r.requests = Some(300);
    r.success = Some(180);
    r.failures = Some(120);
    r.bytes = Some(300 * 64);
    let mut o = clean_oracle(300);
    o.statuses.insert("200".to_string(), 180);
    o.statuses.insert("500".to_string(), 60);
    o.statuses.insert("429".to_string(), 60);
    let grades = grader::grade(&sc, &r, &o);
    assert!(
        overall_pass(&grades),
        "matching error-mix counts must pass: {grades:?}"
    );
    r.success = Some(200);
    r.failures = Some(100);
    let bad = grader::grade(&sc, &r, &o);
    assert!(!overall_pass(&bad), "mismatched error-mix must fail");
    assert!(has_fail(&bad, "error-mix-mismatch"), "{bad:?}");
}

// MUTANT: distinct_peers_proxy is never graded, allowing a broken connection
// pool that opens one TCP socket per request to pass silently.
#[test]
fn connection_reuse_grades_distinct_peers_proxy() {
    let sc = scenario("S01");
    let r = clean_result("S01", "rustress", "current");
    let mut bad_o = clean_oracle(300);
    bad_o.distinct_peers_proxy = 300;
    let bad = grader::grade(&sc, &r, &bad_o);
    assert!(
        has_fail(&bad, "connection-reuse-poor"),
        "1:1 distinct peers must fail reuse check: {bad:?}"
    );
    let mut good_o = clean_oracle(300);
    good_o.distinct_peers_proxy = 10;
    let good = grader::grade(&sc, &r, &good_o);
    assert!(
        overall_pass(&good),
        "reused keep-alive pool must pass: {good:?}"
    );
}

// MUTANT: A/B delta section includes skipped/failed trials, producing absurd
// RSS percentage deltas.
#[test]
fn report_ab_delta_excludes_skipped_and_failed_trials() {
    let sc = scenario("S01");
    let mut base_ok = clean_result("S01", "rustress", "baseline");
    base_ok.peak_rss_kb = Some(20_000);
    let mut base_bad = clean_result("S01", "rustress", "baseline");
    base_bad.status = "spawn-failed".to_string();
    base_bad.peak_rss_kb = Some(1_000);
    let mut cur_ok = clean_result("S01", "rustress", "current");
    cur_ok.peak_rss_kb = Some(20_000);
    let o = clean_oracle(300);
    let records = vec![
        TrialRecord {
            grades: grader::grade(&sc, &base_ok, &o),
            result: base_ok,
            oracle: o.clone(),
        },
        TrialRecord {
            grades: grader::grade(&sc, &base_bad, &o),
            result: base_bad,
            oracle: o.clone(),
        },
        TrialRecord {
            grades: grader::grade(&sc, &cur_ok, &o),
            result: cur_ok,
            oracle: o,
        },
    ];
    let tmp = std::env::temp_dir().join("rustress_eval_delta_test.md");
    let meta = report::ReportMeta {
        tier: "smoke".to_string(),
        split: "dev".to_string(),
        trials: 1,
        ..Default::default()
    };
    report::write_report(&records, &[&sc], &meta, &tmp).expect("write report");
    let content = std::fs::read_to_string(&tmp).expect("read report");
    let _ = std::fs::remove_file(&tmp);
    assert!(
        content.contains("peak RSS KiB +0.0% (20000.0 -> 20000.0)"),
        "delta must exclude spawn-failed baseline trial:\n{content}"
    );
}

// MUTANT: wrk2 fabricates rate = users * 1000 in closed-loop users mode.
#[test]
fn wrk2_users_mode_is_skipped_not_applicable() {
    use adapters::LoadToolAdapter;
    let mut ctx = ctx_for("S24", "wrk2", "wrk2");
    ctx.rate = None;
    ctx.users = Some(20);
    let res = adapters::wrk2::Wrk2Adapter.run(&ctx);
    assert_eq!(res.status, "skipped-not-applicable");
    assert!(
        res.notes
            .iter()
            .any(|n| n.contains("closed-loop users mode")),
        "notes should explain skip: {:?}",
        res.notes
    );
}

// --- Batch C: missing grader regression pins ---

/// A clean timed record on one side with an explicit CPU and RSS figure.
fn record_with_resources(
    sc: &Scenario,
    side: &str,
    cpu_seconds: Option<f64>,
    peak_rss_kb: Option<u64>,
) -> TrialRecord {
    let mut r = clean_result(sc.id, "rustress", side);
    r.cpu_seconds = cpu_seconds;
    r.peak_rss_kb = peak_rss_kb;
    let oracle = clean_oracle(300);
    let grades = grader::grade(sc, &r, &oracle);
    TrialRecord {
        result: r,
        oracle,
        grades,
    }
}

fn gate_line<'a>(lines: &'a [report::GateLine], prefix: &str) -> &'a report::GateLine {
    lines
        .iter()
        .find(|l| l.check.starts_with(prefix))
        .unwrap_or_else(|| panic!("no gate line starting {prefix:?}: {lines:?}"))
}

// SCENE: S18 (HTTPS ceiling) runs without a TLS oracle, so its only current
//        trial is skipped-unverified.
// SEAM:  report::ship_gate_verdict(records, scenarios) -> the S18 GateLine.
// ASSERTS: the S18 line is NOT-EVALUATED (pass None) with the skip named, the
//          empty denominator neither panics nor blocks, and it is never a pass.
// MUTANT: treat an empty current denominator as a pass (unwrap_or(true)) or
//         divide by it; the pin goes red (Some(true)) or the test panics.
#[test]
fn all_skipped_s18_is_not_evaluated_in_ship_gate() {
    let sc = scenario("S18");
    let ctx = ctx_for("S18", "rustress", "current");
    let skipped = TrialResult::skipped(&ctx, "skipped-unverified", "no TLS oracle available");
    let record = TrialRecord {
        result: skipped,
        oracle: clean_oracle(0),
        grades: Vec::new(),
    };
    let sc_refs = vec![&sc];

    let (lines, blocked) = report::ship_gate_verdict(&[record], &sc_refs);

    let line = gate_line(&lines, "ceiling-contract S18");
    assert_eq!(
        line.pass, None,
        "an all-skipped scenario is NOT-EVALUATED, never a pass or a fail: {line:?}"
    );
    assert!(
        line.detail.contains("not evaluated") && line.detail.contains("skipped-unverified"),
        "the detail must name the skip: {}",
        line.detail
    );
    assert!(
        !blocked,
        "an all-skipped scenario must not block on an empty denominator"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.check.contains("S18") && l.pass == Some(true)),
        "a skip must never be counted as a pass: {lines:?}"
    );
}

// SCENE: the CPU and RSS +15% baseline-relative regression guards, with a
//        waiver recorded by the operator.
// SEAM:  report::ship_gate_verdict_scoped_with_waivers -> regression-cpu /
//        regression-rss GateLines.
// ASSERTS: > +15% CPU fails and blocks; > +15% RSS fails and blocks; <= +15%
//          passes (exact boundary included); a waiver keeps pass=false but
//          records the waiver and unblocks.
// MUTANT: compare with a symmetric/wider bound, or let a waiver flip
//         pass to true; the matching assertion goes red.
#[test]
fn baseline_regression_gate_bounds_and_waiver_path() {
    let sc = scenario("S01");
    let sc_refs = vec![&sc];

    // Over the bound on CPU (+20%).
    let records = vec![
        record_with_resources(&sc, "baseline", Some(1.0), Some(20_000)),
        record_with_resources(&sc, "current", Some(1.2), Some(20_000)),
    ];
    let (lines, blocked) = report::ship_gate_verdict(&records, &sc_refs);
    let cpu = gate_line(&lines, "regression-cpu S01");
    assert_eq!(cpu.pass, Some(false), "+20% CPU must fail: {cpu:?}");
    assert!(blocked, "an unwaived regression must block the ship gate");

    // Over the bound on RSS (+15.005%).
    let records = vec![
        record_with_resources(&sc, "baseline", Some(1.0), Some(20_000)),
        record_with_resources(&sc, "current", Some(1.0), Some(23_001)),
    ];
    let (lines, blocked) = report::ship_gate_verdict(&records, &sc_refs);
    let rss = gate_line(&lines, "regression-rss S01");
    assert_eq!(rss.pass, Some(false), "+15.005% RSS must fail: {rss:?}");
    assert!(
        blocked,
        "an unwaived RSS regression must block the ship gate"
    );

    // At/under the bound: +10% CPU and exactly +15% RSS pass.
    let records = vec![
        record_with_resources(&sc, "baseline", Some(1.0), Some(10_000)),
        record_with_resources(&sc, "current", Some(1.1), Some(11_500)),
    ];
    let (lines, blocked) = report::ship_gate_verdict(&records, &sc_refs);
    assert_eq!(
        gate_line(&lines, "regression-cpu S01").pass,
        Some(true),
        "+10% CPU is inside the bound"
    );
    assert_eq!(
        gate_line(&lines, "regression-rss S01").pass,
        Some(true),
        "exactly +15% RSS is inside the bound"
    );
    assert!(!blocked, "in-bound deltas must not block");

    // A waiver names the failing check: pass stays false, blocking stops.
    let records = vec![
        record_with_resources(&sc, "baseline", Some(1.0), Some(20_000)),
        record_with_resources(&sc, "current", Some(1.2), Some(20_000)),
    ];
    let waivers = vec!["regression-cpu S01".to_string()];
    let (lines, blocked) = report::ship_gate_verdict_scoped_with_waivers(
        &records,
        &sc_refs,
        report::GateScope::default(),
        &waivers,
    );
    let cpu = gate_line(&lines, "regression-cpu S01");
    assert_eq!(
        cpu.pass,
        Some(false),
        "a waiver must not rewrite the measured verdict: {cpu:?}"
    );
    assert_eq!(
        cpu.waived.as_deref(),
        Some("regression-cpu S01"),
        "the waiver must be recorded on the line: {cpu:?}"
    );
    assert!(!blocked, "an explicit waiver suppresses blocking");
}

// SCENE: a current-side campaign with no baseline trial (or a skipped one).
// SEAM:  report::ship_gate_verdict -> regression-cpu / regression-rss lines.
// ASSERTS: both lines are emitted as NOT-EVALUATED with "no baseline side",
//          never as a silent pass, and the non-blocking scope does not block.
// MUTANT: omit the lines when the baseline is absent (silent pass) or treat
//         the missing median as 0 (every current value fails); either reds
//         this pin.
#[test]
fn missing_baseline_is_not_evaluated_never_a_silent_pass() {
    let sc = scenario("S01");
    let sc_refs = vec![&sc];

    let current = record_with_resources(&sc, "current", Some(1.0), Some(20_000));
    let skipped_baseline = {
        let ctx = ctx_for("S01", "rustress", "baseline");
        TrialResult::skipped(&ctx, "skipped-not-installed", "no baseline binary")
    };
    let records = vec![
        current,
        TrialRecord {
            result: skipped_baseline,
            oracle: clean_oracle(0),
            grades: Vec::new(),
        },
    ];

    let (lines, blocked) = report::ship_gate_verdict(&records, &sc_refs);

    for prefix in ["regression-cpu S01", "regression-rss S01"] {
        let line = gate_line(&lines, prefix);
        assert_eq!(
            line.pass, None,
            "a missing baseline is NOT-EVALUATED, never a pass: {line:?}"
        );
        assert!(
            line.detail.contains("not evaluated: no baseline side"),
            "the line must say why: {}",
            line.detail
        );
    }
    assert!(
        !blocked,
        "a non-blocking scope reports missing evidence, it does not block"
    );
}

// SCENE: signal-cancelled S23 completes only 1 successful request with a large
//        CPU µs/succ delta from startup page-fault noise, while S01 completes
//        300 successful requests with +20% CPU delta.
// SEAM:  report::ship_gate_verdict -> regression-cpu GateLines.
// ASSERTS: S23 reports pass: None ("too few successful requests") and does not
//          block; S01 remains strictly blocking (pass: Some(false)).
// MUTANT: remove MIN_REQUESTS_FOR_CPU_REGRESSION guard; S23 flips to
//         Some(false) and blocks on startup noise.
#[test]
fn s23_tiny_sample_cpu_regression_is_not_evaluated() {
    let s23 = scenario("S23");
    let mut base_s23 = record_with_resources(&s23, "baseline", Some(0.010), Some(14_000));
    base_s23.result.requests = Some(1);
    base_s23.result.success = Some(1);
    base_s23.result.failures = Some(0);
    let mut cur_s23 = record_with_resources(&s23, "current", Some(0.015), Some(14_000));
    cur_s23.result.requests = Some(1);
    cur_s23.result.success = Some(1);
    cur_s23.result.failures = Some(0);
    // Mark S23's own safety grade passing so this test isolates regression-cpu.
    cur_s23.grades = vec![grader::Grade {
        check: "signal-cancel-fast".to_string(),
        pass: true,
        taxonomy: None,
        detail: "ok".to_string(),
    }];

    let (lines, blocked) = report::ship_gate_verdict(&[base_s23, cur_s23], &[&s23]);
    let cpu = gate_line(&lines, "regression-cpu S23");
    assert_eq!(
        cpu.pass, None,
        "tiny-sample S23 must not evaluate CPU regression: {cpu:?}"
    );
    assert!(
        cpu.detail.contains("too few successful requests"),
        "detail must explain why regression-cpu was skipped: {}",
        cpu.detail
    );
    assert!(
        !blocked,
        "tiny-sample S23 CPU noise must not block: {lines:?}"
    );

    let s01 = scenario("S01");
    let base_s01 = record_with_resources(&s01, "baseline", Some(1.0), Some(20_000));
    let cur_s01 = record_with_resources(&s01, "current", Some(1.2), Some(20_000));
    let (lines, blocked) = report::ship_gate_verdict(&[base_s01, cur_s01], &[&s01]);
    let cpu = gate_line(&lines, "regression-cpu S01");
    assert_eq!(
        cpu.pass,
        Some(false),
        "S01 with 300 ok requests must remain strictly blocking: {cpu:?}"
    );
    assert!(blocked);
}

// SCENE: write_report emits a compare/full-style report containing baseline,
//        current, competitor, and skipped records.
// SEAM:  report::write_report -> generated markdown layout.
// ASSERTS: `## Executive Summary` appears before `## Detailed Tables` and
//          before `### Pillar 1`, and summarizes verdict, blockers/waivers,
//          baseline delta scorecard, competitor takeaway, and skipped trials.
// MUTANT: omit Executive Summary or emit Pillar tables before it; ordering
//         assertions go red.
#[test]
fn write_report_puts_executive_summary_before_detailed_tables() {
    let sc = scenario("S01");
    let s18 = scenario("S18");
    let base = record_with_resources(&sc, "baseline", Some(1.0), Some(20_000));
    let cur = record_with_resources(&sc, "current", Some(1.05), Some(21_000));
    let comp = {
        let mut r = clean_result("S01", "vegeta", "vegeta");
        r.peak_rss_kb = Some(18_000);
        let o = clean_oracle(300);
        TrialRecord {
            grades: grader::grade(&sc, &r, &o),
            result: r,
            oracle: o,
        }
    };
    let skipped = TrialRecord {
        result: TrialResult::skipped(
            &ctx_for("S18", "rustress", "current"),
            "skipped-unverified",
            "no TLS oracle",
        ),
        oracle: clean_oracle(0),
        grades: Vec::new(),
    };
    let mut competitor_versions = std::collections::BTreeMap::new();
    competitor_versions.insert("vegeta".to_string(), Some("12.12.0".to_string()));
    competitor_versions.insert("k6".to_string(), None);
    let meta = report::ReportMeta {
        tier: "full".to_string(),
        split: "dev".to_string(),
        trials: 1,
        competitor_versions,
        ..Default::default()
    };
    let tmp = std::env::temp_dir().join("rustress_eval_exec_summary_test.md");
    report::write_report(&[base, cur, comp, skipped], &[&sc, &s18], &meta, &tmp)
        .expect("write report");
    let content = std::fs::read_to_string(&tmp).expect("read report");
    let _ = std::fs::remove_file(&tmp);

    let exec_pos = content
        .find("## Executive Summary")
        .expect("report must contain Executive Summary");
    let detail_pos = content
        .find("## Detailed Tables")
        .expect("report must contain Detailed Tables");
    let pillar_pos = content
        .find("### Pillar 1")
        .expect("wide pillar tables must live under Detailed Tables");
    assert!(
        exec_pos < detail_pos,
        "Executive Summary must appear before Detailed Tables"
    );
    assert!(
        detail_pos < pillar_pos,
        "Detailed Tables must appear before Pillar 1"
    );
    let summary = &content[exec_pos..detail_pos];
    assert!(summary.contains("Ship verdict:"), "{summary}");
    assert!(summary.contains("Blockers / waivers:"), "{summary}");
    assert!(summary.contains("Baseline delta scorecard"), "{summary}");
    assert!(summary.contains("vegeta"), "{summary}");
    assert!(summary.contains("k6"), "{summary}");
    assert!(
        summary.contains("S18 current (skipped-unverified)"),
        "{summary}"
    );
}
