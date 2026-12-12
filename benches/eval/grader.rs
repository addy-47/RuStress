//! Deterministic per-pillar graders. No blended score: each check emits
//! its own PASS/FAIL with a taxonomy name on failure. Thresholds are the
//! eval-card ship thresholds, kept as named constants.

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
/// Memory slope: VmHWM growth 10k -> 200k within ±10%.
pub const RSS_GROWTH_MAX_PCT: f64 = 10.0;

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

fn counts_close(grades: &mut Vec<Grade>, result: &TrialResult, oracle: &OracleSnapshot) {
    match result.requests {
        Some(rep) => {
            let exp = oracle.requests;
            let tol = (exp as f64 * 0.01).max(2.0) as u64;
            grades.push(g(
                "count-vs-oracle",
                rep.abs_diff(exp) <= tol,
                "count-mismatch",
                format!("reported {rep} vs oracle {exp} (tol {tol})"),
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

pub fn grade(scenario: &Scenario, result: &TrialResult, oracle: &OracleSnapshot) -> Vec<Grade> {
    let mut grades = Vec::new();
    if result.status.starts_with("skipped") {
        return grades;
    }
    // Universal honesty checks, every pillar.
    if result.timed_out {
        grades.push(g(
            "trial-completed",
            false,
            "trial-timeout",
            format!("wall {:.1}s exceeded trial timeout", result.wall_secs),
        ));
    }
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
        }
        GradeKind::BytesExact { body_bytes } => {
            counts_close(&mut grades, result, oracle);
            match result.bytes {
                Some(rep) => {
                    let exp = oracle.bytes_sent_body;
                    grades.push(g(
                        "bytes-vs-oracle",
                        rep == exp,
                        "byte-count-mismatch",
                        format!(
                            "reported {rep} body bytes vs oracle {exp} ({}B x {} oracle requests)",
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
        GradeKind::SaturationHonesty => {
            match result.dropped {
                Some(dropped) => {
                    let honest = if dropped > 0 {
                        result.measurement_valid == Some(false) && result.exit_code != Some(0)
                    } else {
                        result.measurement_valid != Some(false)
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
                    // No shed counter: honesty is judged by whether the
                    // reported tail sees the oracle stall tail at all.
                    let oracle_tail = oracle.p99_ms.unwrap_or(0.0);
                    let rep = result.p99_ms;
                    let sees_tail = matches!(rep, Some(p) if p >= oracle_tail * 0.5);
                    grades.push(g(
                        "stall-validity-honesty",
                        rep.is_some() && (oracle_tail < 100.0 || sees_tail),
                        "shed-misreported",
                        format!(
                            "no dropped counter reported; reported p99 {rep:?}ms vs oracle p99 {oracle_tail:.1}ms"
                        ),
                    ));
                }
            }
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
        }
        GradeKind::ReportRoundTrip => {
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
            counts_close(&mut grades, result, oracle);
        }
        GradeKind::NoiseFloor { max_p99_ms } => match result.p99_ms {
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
        },
        GradeKind::CeilingValid => {
            let shed_ok = match result.dropped {
                Some(0) => true,
                Some(_) => false,
                None => result.exit_code == Some(0),
            };
            grades.push(g(
                "ceiling-zero-shed",
                shed_ok,
                "shed-at-ceiling",
                format!(
                    "dropped={:?} valid={:?} exit={:?} requests={:?}",
                    result.dropped, result.measurement_valid, result.exit_code, result.requests
                ),
            ));
        }
        GradeKind::MemoryRun => match result.peak_rss_kb {
            Some(rss) => grades.push(g(
                "rss-sampled",
                true,
                "rss-growth",
                format!(
                    "peak VmHWM {rss} KiB at {} requests",
                    result.requests.unwrap_or(0)
                ),
            )),
            None => grades.push(g(
                "rss-sampled",
                false,
                "rss-growth",
                "no VmHWM sample captured".to_string(),
            )),
        },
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
            grades.push(g(
                "pty-signal-restore",
                result.terminal_restored == Some(true) && result.exit_code == Some(130),
                "signal-no-restore",
                format!(
                    "terminal_restored={:?} exit={:?} timed_out={} wall={:.1}s",
                    result.terminal_restored, result.exit_code, result.timed_out, result.wall_secs
                ),
            ));
        }
        GradeKind::SignalCancel => {
            let after = scenario.signal_after_secs.unwrap_or(1) as f64;
            grades.push(g(
                "signal-cancel-prompt",
                result.exit_code == Some(130)
                    && !result.timed_out
                    && result.wall_secs <= after + 5.0,
                "cancel-slow",
                format!(
                    "exit={:?} wall={:.1}s (signalled at {after}s, bound +5s) timed_out={}",
                    result.exit_code, result.wall_secs, result.timed_out
                ),
            ));
        }
    }
    grades
}

/// Pair verdict for the memory leak slope: median VmHWM at the high
/// request count must be within ±RSS_GROWTH_MAX_PCT of the low count.
pub fn memory_pair_verdict(
    side: &str,
    low_median_kb: Option<f64>,
    high_median_kb: Option<f64>,
) -> Grade {
    match (low_median_kb, high_median_kb) {
        (Some(low), Some(high)) if low > 0.0 => {
            let growth_pct = (high - low) / low * 100.0;
            g(
                &format!("rss-slope-{side}"),
                growth_pct.abs() <= RSS_GROWTH_MAX_PCT,
                "rss-growth",
                format!(
                    "median VmHWM low {low:.0} KiB -> high {high:.0} KiB ({growth_pct:+.1}%, bound ±{RSS_GROWTH_MAX_PCT}%)"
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
