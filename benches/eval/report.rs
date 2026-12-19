//! Report generation: raw per-trial JSONL under the run directory and a
//! regenerated docs/eval/report.md with per-pillar tables (median,
//! min–max, pass^k), baseline-vs-current deltas, competitor section,
//! host facts, and an explicit unverified/skipped list. No blended score.

use crate::{
    adapters::TrialResult,
    grader::{self, Grade},
    scenarios::{GradeKind, Scenario, Split},
    target::OracleSnapshot,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrialRecord {
    pub result: TrialResult,
    pub oracle: OracleSnapshot,
    pub grades: Vec<Grade>,
}

#[derive(Debug, Clone, Default)]
pub struct ReportMeta {
    pub tier: String,
    pub split: String,
    pub trials: usize,
    pub host: String,
    pub kernel: String,
    pub cpu_count: usize,
    pub generator_pinned: bool,
    pub generator_cpu: Option<usize>,
    /// Requested oracle pin; the actual pin is per-trial on the oracle
    /// snapshot (`pinned_cpu`) and echoed in the report header.
    pub oracle_cpu: Option<usize>,
    /// Requested and confirmed pin for the harness main thread, kept
    /// distinct from the oracle's CPU (D13).
    pub harness_cpu: Option<usize>,
    pub harness_pinned_cpu: Option<usize>,
    pub baseline_path: Option<String>,
    pub baseline_version: Option<String>,
    pub current_path: String,
    pub current_version: Option<String>,
    pub competitor_versions: BTreeMap<String, Option<String>>,
    pub notes: Vec<String>,
    pub jsonl_path: String,
    /// Explicit ship-gate waivers (check-name prefixes) from the CLI.
    pub waivers: Vec<String>,
}

pub fn append_jsonl(path: &Path, record: &TrialRecord) -> anyhow::Result<()> {
    use std::io::Write;
    let line = serde_json::to_string(record)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{line}")?;
    Ok(())
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = values.len();
    Some(if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    })
}

fn fmt_opt(v: Option<f64>, digits: usize) -> String {
    match v {
        Some(x) => format!("{x:.digits$}"),
        None => "—".to_string(),
    }
}

fn minmax(values: &[f64]) -> String {
    if values.is_empty() {
        return "—".to_string();
    }
    let lo = values.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    format!("{lo:.1}..{hi:.1}")
}

struct Group<'a> {
    scenario: &'a Scenario,
    side: &'a str,
    records: Vec<&'a TrialRecord>,
}

fn groups<'a>(records: &'a [TrialRecord], scenarios: &[&'a Scenario]) -> Vec<Group<'a>> {
    let mut keys: Vec<(&Scenario, &str)> = Vec::new();
    for r in records {
        if let Some(sc) = scenarios
            .iter()
            .copied()
            .find(|s| s.id == r.result.scenario_id)
        {
            let key = (sc, r.result.side.as_str());
            if !keys
                .iter()
                .any(|(s, side)| s.id == key.0.id && *side == key.1)
            {
                keys.push(key);
            }
        }
    }
    keys.into_iter()
        .map(|(sc, side)| Group {
            scenario: sc,
            side,
            records: records
                .iter()
                .filter(|r| r.result.scenario_id == sc.id && r.result.side == side)
                .collect(),
        })
        .collect()
}

fn med(records: &[&TrialRecord], pick: impl Fn(&TrialRecord) -> Option<f64>) -> Option<f64> {
    median(records.iter().filter_map(|r| pick(r)).collect())
}

/// Unbiased `pass@k` estimator (probability at least one of k trials
/// passes) from c passes in n trials: `1 - C(n-c, k) / C(n, k)`.
/// k is clamped to n. Reported alongside pass^k, never blended.
pub fn pass_at_k(passes: usize, n: usize, k: usize) -> f64 {
    if n == 0 || k == 0 || passes == 0 {
        return 0.0;
    }
    if passes >= n {
        return 1.0;
    }
    let k = k.min(n);
    let failures = n - passes;
    if failures < k {
        return 1.0;
    }
    let mut ratio = 1.0f64;
    for i in 0..k {
        ratio *= (failures - i) as f64 / (n - i) as f64;
    }
    1.0 - ratio
}

/// Wilson score 95% interval for a pass proportion (z = 1.959964).
/// n == 0 yields the full [0, 1] interval: no evidence, no shrinkage.
pub fn wilson_interval(passes: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let z = 1.959_964f64;
    let nf = n as f64;
    let phat = passes as f64 / nf;
    let denom = 1.0 + z * z / nf;
    let center = (phat + z * z / (2.0 * nf)) / denom;
    let half = z * (phat * (1.0 - phat) / nf + z * z / (4.0 * nf * nf)).sqrt() / denom;
    (
        (center - half).clamp(0.0, 1.0),
        (center + half).clamp(0.0, 1.0),
    )
}

#[derive(Debug, Clone)]
pub struct GateLine {
    pub check: String,
    /// None = not evaluated in this tier (never counted as a pass).
    pub pass: Option<bool>,
    pub detail: String,
    /// Explicit waiver text when this FAIL was waived by the operator.
    /// The underlying `pass` stays false; only blocking is suppressed.
    pub waived: Option<String>,
}

/// Baseline-relative regression bound for CPU µs/success and peak RSS:
/// current median above baseline median by more than this fails, unless an
/// explicit waiver names the check (eval RULES §7.4).
pub const BASELINE_REGRESSION_MAX_PCT: f64 = 15.0;

/// Minimum median successful requests on both sides before `regression-cpu`
/// evaluates CPU µs/success. Signal-cancelled runs (e.g. S23 with ~1 ok
/// request) are dominated by startup/page-fault noise rather than steady-state
/// per-request CPU cost.
pub const MIN_REQUESTS_FOR_CPU_REGRESSION: u64 = 20;

fn timed_current<'a>(records: &'a [TrialRecord], scenario_id: &str) -> Vec<&'a TrialRecord> {
    records
        .iter()
        .filter(|r| {
            r.result.scenario_id == scenario_id
                && r.result.side == "current"
                && !r.result.status.starts_with("skipped")
        })
        .collect()
}

/// What a gate computation is allowed to demand.
#[derive(Debug, Clone, Copy, Default)]
pub struct GateScope {
    /// A blocking tier (smoke/full) must produce positive evidence:
    /// at least one timed current trial and at least one evaluable
    /// baseline regression line. Compare is exploratory, so false.
    pub blocking: bool,
}

/// Enforced ship thresholds (eval card) computed from recorded trials.
/// Returns the gate lines and whether the ship is BLOCKED (any FAIL).
/// Not-evaluated lines (tier does not include the scenario, or every trial
/// was skipped) never block and never pass: smoke cannot claim full-tier
/// evidence, and a skip cannot silently break or silently pass a campaign.
/// Non-blocking, waiver-free form. It is the grader-test seam
/// (`tests/eval_grader_test.rs` calls this exact signature), so it stays even
/// when the bench binary itself only uses the scoped form.
#[allow(dead_code)]
pub fn ship_gate_verdict(
    records: &[TrialRecord],
    scenarios: &[&Scenario],
) -> (Vec<GateLine>, bool) {
    ship_gate_verdict_scoped(records, scenarios, GateScope::default())
}

pub fn ship_gate_verdict_scoped(
    records: &[TrialRecord],
    scenarios: &[&Scenario],
    scope: GateScope,
) -> (Vec<GateLine>, bool) {
    ship_gate_verdict_scoped_with_waivers(records, scenarios, scope, &[])
}

/// `waivers` are check-name prefixes (e.g. "regression-cpu S01"): a FAIL
/// whose check starts with a waiver is recorded with `waived` set and does
/// not block the campaign. The underlying `pass` stays false.
pub fn ship_gate_verdict_scoped_with_waivers(
    records: &[TrialRecord],
    scenarios: &[&Scenario],
    scope: GateScope,
    waivers: &[String],
) -> (Vec<GateLine>, bool) {
    let mut lines: Vec<GateLine> = Vec::new();
    let mut blocked = false;
    let mut evaluable_regressions = 0usize;
    let push = |check: String,
                pass: Option<bool>,
                detail: String,
                lines: &mut Vec<GateLine>,
                blocked: &mut bool| {
        let waived = if pass == Some(false) {
            waivers
                .iter()
                .find(|w| check.starts_with(w.as_str()))
                .cloned()
        } else {
            None
        };
        if pass == Some(false) && waived.is_none() {
            *blocked = true;
        }
        lines.push(GateLine {
            check,
            pass,
            detail,
            waived,
        });
    };
    for sc in scenarios {
        let cur = timed_current(records, sc.id);
        let skipped: Vec<&str> = records
            .iter()
            .filter(|r| {
                r.result.scenario_id == sc.id
                    && r.result.side == "current"
                    && r.result.status.starts_with("skipped")
            })
            .map(|r| r.result.status.as_str())
            .collect();
        let (verdict, rate) = current_rate(&cur, &skipped);
        match &sc.grade {
            GradeKind::SaturationHonesty
            | GradeKind::InfiniteAbort
            | GradeKind::PtySignal
            | GradeKind::SignalCancel
            | GradeKind::ReportRoundTrip => {
                push(
                    format!("safety/report {} {}", sc.id, sc.name),
                    verdict,
                    format!("{rate}; contract requires every current trial to pass"),
                    &mut lines,
                    &mut blocked,
                );
            }
            GradeKind::FlatAccuracy
            | GradeKind::BimodalAccuracy
            | GradeKind::BytesExact { .. }
            | GradeKind::ChunkedBytesExact { .. }
            | GradeKind::ErrorMix
            | GradeKind::TemplatedUsers => {
                push(
                    format!("accuracy {} {}", sc.id, sc.name),
                    verdict,
                    format!(
                        "{rate}; accuracy requires exact counts/bytes and in-tolerance percentiles"
                    ),
                    &mut lines,
                    &mut blocked,
                );
            }
            GradeKind::FdBound { .. } | GradeKind::MemoryRun { .. } => {
                push(
                    format!("host-bound {} {}", sc.id, sc.name),
                    verdict,
                    rate,
                    &mut lines,
                    &mut blocked,
                );
            }
            GradeKind::NoiseFloor { .. } => {
                push(
                    format!("noise-floor {} {}", sc.id, sc.name),
                    verdict,
                    format!("{rate}; a shedding run cannot pass the noise floor"),
                    &mut lines,
                    &mut blocked,
                );
            }
            GradeKind::CeilingValid => {
                // Every current ceiling trial must pass overall_pass
                // (zero failures, zero shed, valid measurement, count
                // exactness, p99 bound, queue-wait bound). An all-skipped
                // scenario is NOT-EVALUATED (S18 without a TLS oracle),
                // never a block from an empty denominator and never a pass.
                push(
                    format!("ceiling-contract {} {}", sc.id, sc.name),
                    verdict,
                    format!(
                        "{rate}; ceiling requires every current trial to pass overall_pass (zero failures/shed, valid, p99, queue wait)"
                    ),
                    &mut lines,
                    &mut blocked,
                );
                // Baseline throughput comparison when paired.
                let base: Vec<&TrialRecord> = records
                    .iter()
                    .filter(|r| {
                        r.result.scenario_id == sc.id
                            && r.result.side == "baseline"
                            && !r.result.status.starts_with("skipped")
                    })
                    .collect();
                let cur_med = med(&cur, |r| r.result.requests.map(|x| x as f64));
                let base_med = med(&base, |r| r.result.requests.map(|x| x as f64));
                match (cur_med, base_med) {
                    (Some(c), Some(b)) if b > 0.0 => {
                        let ok = c >= b * 0.99;
                        push(
                            format!("ceiling-vs-baseline {} {}", sc.id, sc.name),
                            Some(ok),
                            format!(
                                "median completed current {c:.0} vs baseline {b:.0} (within-noise floor 99%)"
                            ),
                            &mut lines,
                            &mut blocked,
                        );
                    }
                    _ => push(
                        format!("ceiling-vs-baseline {} {}", sc.id, sc.name),
                        None,
                        "not evaluated (no baseline+current pair in this tier)".to_string(),
                        &mut lines,
                        &mut blocked,
                    ),
                }
            }
        }
        // Baseline-relative regression guards (eval RULES §7.4): CPU
        // µs/success and peak RSS may not grow past +15% of the baseline
        // median. The lines are always emitted: a missing baseline side is
        // NOT-EVALUATED, never silently omitted, and a waiver must be
        // explicit.
        let base = timed_side(records, sc.id, "baseline");
        let regression = |name: &str, pick: &dyn Fn(&TrialRecord) -> Option<f64>| {
            let b = med(&base, pick);
            let c = med(&cur, pick);
            match (b, c) {
                (Some(b), Some(c)) if b > 0.0 => (
                    format!("regression-{name} {} {}", sc.id, sc.name),
                    Some(c <= b * (1.0 + BASELINE_REGRESSION_MAX_PCT / 100.0)),
                    format!(
                        "median current {c:.1} vs baseline {b:.1} ({:+.1}%; bound +{BASELINE_REGRESSION_MAX_PCT}%)",
                        (c - b) / b * 100.0
                    ),
                ),
                (None, _) if base.is_empty() => (
                    format!("regression-{name} {} {}", sc.id, sc.name),
                    None,
                    "not evaluated: no baseline side in this tier".to_string(),
                ),
                _ => (
                    format!("regression-{name} {} {}", sc.id, sc.name),
                    None,
                    format!("not evaluated: baseline median {b:?}, current median {c:?}"),
                ),
            }
        };
        let base_succ = med(&base, |r| r.result.success.map(|x| x as f64));
        let cur_succ = med(&cur, |r| r.result.success.map(|x| x as f64));
        let (check, pass, detail) = if let (Some(bs), Some(cs)) = (base_succ, cur_succ)
            && (bs < MIN_REQUESTS_FOR_CPU_REGRESSION as f64
                || cs < MIN_REQUESTS_FOR_CPU_REGRESSION as f64)
        {
            (
                format!("regression-cpu {} {}", sc.id, sc.name),
                None,
                format!(
                    "not evaluated: too few successful requests (baseline median {bs:.0}, current median {cs:.0}; minimum {MIN_REQUESTS_FOR_CPU_REGRESSION})"
                ),
            )
        } else {
            regression("cpu", &|r| r.result.cpu_micros_per_request())
        };
        if pass.is_some() {
            evaluable_regressions += 1;
        }
        push(check, pass, detail, &mut lines, &mut blocked);
        let (check, pass, detail) = regression("rss", &|r| r.result.peak_rss_kb.map(|x| x as f64));
        if pass.is_some() {
            evaluable_regressions += 1;
        }
        push(check, pass, detail, &mut lines, &mut blocked);
    }
    if scope.blocking {
        // Positive evidence is required in a blocking tier: a campaign with
        // no timed current trial (current binary missing) or no evaluable
        // baseline regression is UNVERIFIED, not a pass.
        let any_current = records
            .iter()
            .any(|r| r.result.side == "current" && !r.result.status.starts_with("skipped"));
        push(
            "current-evidence".to_string(),
            Some(any_current),
            if any_current {
                "timed current trials present".to_string()
            } else {
                "UNVERIFIED: zero timed current trials across all scenarios (current binary missing or unusable)"
                    .to_string()
            },
            &mut lines,
            &mut blocked,
        );
        push(
            "regression-evidence".to_string(),
            Some(evaluable_regressions > 0),
            if evaluable_regressions > 0 {
                format!("{evaluable_regressions} evaluable baseline regression line(s)")
            } else {
                "not shippable: zero evaluable baseline regression lines (no baseline side or no paired metrics)"
                    .to_string()
            },
            &mut lines,
            &mut blocked,
        );
    }
    // No fake cancelled errors on natural completion (card threshold).
    let fake: Vec<String> = records
        .iter()
        .filter(|r| r.result.side == "current")
        .flat_map(|r| r.grades.iter())
        .filter(|g| g.taxonomy.as_deref() == Some("cancelled-on-natural-end"))
        .map(|g| g.check.clone())
        .collect();
    push(
        "no-fake-cancelled".to_string(),
        Some(fake.is_empty()),
        if fake.is_empty() {
            "no current trial carries cancelled-on-natural-end".to_string()
        } else {
            format!(
                "current trials carry cancelled-on-natural-end: {}",
                fake.join(", ")
            )
        },
        &mut lines,
        &mut blocked,
    );
    // Memory slope pair (only when both legs are in this tier).
    let has_pair =
        scenarios.iter().any(|s| s.id == "S19") && scenarios.iter().any(|s| s.id == "S20");
    if has_pair {
        let low = timed_current(records, "S19");
        let high = timed_current(records, "S20");
        if low.is_empty() || high.is_empty() {
            push(
                "rss-slope".to_string(),
                None,
                format!(
                    "not evaluated: S19 timed {} / S20 timed {} (need both legs)",
                    low.len(),
                    high.len()
                ),
                &mut lines,
                &mut blocked,
            );
        } else {
            let verdict = grader::memory_pair_verdict(
                "current",
                med(&low, |r| r.result.peak_rss_kb.map(|x| x as f64)),
                med(&high, |r| r.result.peak_rss_kb.map(|x| x as f64)),
            );
            push(
                "rss-slope".to_string(),
                Some(verdict.pass),
                verdict.detail.clone(),
                &mut lines,
                &mut blocked,
            );
        }
    }
    (lines, blocked)
}

/// One-word verdict for a computed gate. UNVERIFIED is distinct from BLOCK:
/// the campaign is missing evidence (no timed current trials), not failing a
/// measured contract.
pub fn ship_verdict_label(lines: &[GateLine], blocked: bool) -> &'static str {
    if !blocked {
        return "PASS";
    }
    if lines
        .iter()
        .any(|l| l.check == "current-evidence" && l.pass == Some(false))
    {
        "UNVERIFIED"
    } else {
        "BLOCK"
    }
}

fn timed_side<'a>(
    records: &'a [TrialRecord],
    scenario_id: &str,
    side: &str,
) -> Vec<&'a TrialRecord> {
    records
        .iter()
        .filter(|r| {
            r.result.scenario_id == scenario_id
                && r.result.side == side
                && !r.result.status.starts_with("skipped")
        })
        .collect()
}

/// Current-side pass ratio. An all-skipped scenario is NOT-EVALUATED:
/// its skip statuses are named, so an empty denominator can neither block
/// nor silently pass. A scenario with timed trials requires all to pass.
fn current_rate(cur: &[&TrialRecord], skipped: &[&str]) -> (Option<bool>, String) {
    if cur.is_empty() {
        let reason = if skipped.is_empty() {
            "no current trials recorded".to_string()
        } else {
            let mut statuses: Vec<&str> = skipped.to_vec();
            statuses.sort_unstable();
            statuses.dedup();
            format!("all current trials skipped ({})", statuses.join(", "))
        };
        return (None, format!("not evaluated: {reason}"));
    }
    let passes = cur
        .iter()
        .filter(|r| grader::overall_pass(&r.grades))
        .count();
    let (lo, hi) = wilson_interval(passes, cur.len());
    (
        Some(passes == cur.len()),
        format!(
            "pass^k {passes}/{} (95% CI [{:.0}%, {:.0}%])",
            cur.len(),
            lo * 100.0,
            hi * 100.0
        ),
    )
}

/// Actual oracle pin confirmed by a serving thread, if any trial
/// recorded one. The header reports this, not the plan.
fn actual_oracle_pin(records: &[TrialRecord]) -> Option<usize> {
    records.iter().find_map(|r| r.oracle.pinned_cpu)
}

fn oracle_pin_status(records: &[TrialRecord], meta: &ReportMeta) -> String {
    match (actual_oracle_pin(records), meta.oracle_cpu) {
        (Some(actual), Some(requested)) => format!(
            "oracle pinned via sched_setaffinity (dedicated serving thread) to CPU {actual} (requested CPU {requested}; distinct from the generator pin)"
        ),
        (Some(actual), None) => format!(
            "oracle pinned via sched_setaffinity (dedicated serving thread) to CPU {actual}"
        ),
        (None, Some(requested)) => format!(
            "oracle pin to CPU {requested} requested but NOT confirmed by any serving thread (unpinned)"
        ),
        (None, None) => {
            "oracle unpinned (no distinct oracle CPU: host has fewer than 2 CPUs)".to_string()
        }
    }
}

pub fn write_report(
    records: &[TrialRecord],
    scenarios: &[&Scenario],
    meta: &ReportMeta,
    report_path: &Path,
) -> anyhow::Result<()> {
    let mut out = String::new();
    out.push_str("# Eval Report — RuStress vs baseline and competitors\n\n");
    out.push_str(&format!(
        "- Tier: `{}` split `{}` (k={}, {} recorded trials incl. skips)\n",
        meta.tier,
        meta.split,
        meta.trials,
        records.len()
    ));
    out.push_str(&format!(
        "- Host: {} CPUs, kernel {}\n",
        meta.cpu_count, meta.kernel
    ));
    out.push_str("- Sequential execution only; warmup runs discarded (not recorded).\n");
    out.push_str(&format!(
        "- Generator pinning: {}\n",
        if meta.generator_pinned {
            match meta.generator_cpu {
                Some(cpu) => format!("pinned via taskset to CPU {cpu} (last CPU)"),
                None => "pinned via taskset (last CPU)".to_string(),
            }
        } else {
            "unpinned (taskset unavailable or disabled)".to_string()
        }
    ));
    out.push_str(&format!(
        "- Oracle pinning: {}; per-trial actual pin is recorded on each oracle snapshot in the raw JSONL\n",
        oracle_pin_status(records, meta)
    ));
    out.push_str(&format!(
        "- Harness main thread: {}\n",
        match (meta.harness_pinned_cpu, meta.harness_cpu) {
            (Some(actual), _) => format!(
                "pinned to CPU {actual} via sched_setaffinity (distinct from the oracle pin)"
            ),
            (None, Some(requested)) =>
                format!("pin to CPU {requested} requested but NOT confirmed (ran unpinned)"),
            (None, None) => "unpinned (no CPU available)".to_string(),
        }
    ));
    out.push_str(
        "- Oracle timing: handler-side percentiles from an HDR histogram over every request (after the request body is drained; excludes socket write/network), not client-observed wire latency.\n",
    );
    match (&meta.baseline_path, &meta.baseline_version) {
        (Some(p), v) => out.push_str(&format!(
            "- Baseline: `{p}` ({})\n",
            v.as_deref().unwrap_or("version unknown")
        )),
        (None, _) => out.push_str("- Baseline: not run (see unverified list)\n"),
    }
    out.push_str(&format!(
        "- Current: `{}` ({})\n",
        meta.current_path,
        meta.current_version.as_deref().unwrap_or("version unknown")
    ));
    out.push_str(&format!("- Raw JSONL: `{}`\n\n", meta.jsonl_path));
    out.push_str(&meta.host);
    if !meta.host.is_empty() {
        out.push('\n');
    }

    // Compute the ship gate up front so the Executive Summary leads with the
    // real verdict, blockers, baseline scorecard, competitor takeaways, and
    // skipped/unverified items before any wide table.
    let scope = GateScope {
        blocking: meta.tier != "compare",
    };
    let (gate_lines, blocked) =
        ship_gate_verdict_scoped_with_waivers(records, scenarios, scope, &meta.waivers);
    let waived = gate_lines.iter().filter(|l| l.waived.is_some()).count();
    let label = ship_verdict_label(&gate_lines, blocked);
    let verdict_display = if label == "PASS" && waived > 0 {
        format!("PASS ({waived} waived failure(s))")
    } else {
        label.to_string()
    };

    out.push_str("## Executive Summary\n\n");
    out.push_str(&format!("- **Ship verdict:** {verdict_display}\n"));

    let unwaived_fails: Vec<&GateLine> = gate_lines
        .iter()
        .filter(|l| l.pass == Some(false) && l.waived.is_none())
        .collect();
    let waived_fails: Vec<&GateLine> = gate_lines.iter().filter(|l| l.waived.is_some()).collect();
    if unwaived_fails.is_empty() && waived_fails.is_empty() {
        out.push_str("- **Blockers / waivers:** None.\n");
    } else {
        out.push_str(&format!(
            "- **Blockers / waivers:** {} blocker(s), {} waiver(s)\n",
            unwaived_fails.len(),
            waived_fails.len()
        ));
        for line in &unwaived_fails {
            out.push_str(&format!(
                "  - BLOCKER: `{}` — {}\n",
                line.check, line.detail
            ));
        }
        for line in &waived_fails {
            out.push_str(&format!(
                "  - WAIVED: `{}` — {} (waiver: {})\n",
                line.check,
                line.detail,
                line.waived.as_deref().unwrap_or("")
            ));
        }
    }

    // Baseline delta scorecard across paired ok scenarios.
    let mut paired = 0usize;
    let mut cpu_improved = 0usize;
    let mut cpu_regressed = 0usize;
    let mut rss_improved = 0usize;
    let mut rss_regressed = 0usize;
    let mut worst_cpu: Option<(&str, f64)> = None;
    let mut worst_rss: Option<(&str, f64)> = None;
    for sc in scenarios.iter() {
        let base: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| {
                r.result.scenario_id == sc.id
                    && r.result.side == "baseline"
                    && r.result.status == "ok"
            })
            .collect();
        let cur: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| {
                r.result.scenario_id == sc.id
                    && r.result.side == "current"
                    && r.result.status == "ok"
            })
            .collect();
        if base.is_empty() || cur.is_empty() {
            continue;
        }
        paired += 1;
        if let (Some(b), Some(c)) = (
            med(&base, |r| r.result.cpu_micros_per_request()),
            med(&cur, |r| r.result.cpu_micros_per_request()),
        ) && b > 0.0
        {
            let pct = (c - b) / b * 100.0;
            if pct > BASELINE_REGRESSION_MAX_PCT {
                cpu_regressed += 1;
            } else if pct < 0.0 {
                cpu_improved += 1;
            }
            if worst_cpu.is_none_or(|(_, w)| pct > w) {
                worst_cpu = Some((sc.id, pct));
            }
        }
        if let (Some(b), Some(c)) = (
            med(&base, |r| r.result.peak_rss_kb.map(|x| x as f64)),
            med(&cur, |r| r.result.peak_rss_kb.map(|x| x as f64)),
        ) && b > 0.0
        {
            let pct = (c - b) / b * 100.0;
            if pct > BASELINE_REGRESSION_MAX_PCT {
                rss_regressed += 1;
            } else if pct < 0.0 {
                rss_improved += 1;
            }
            if worst_rss.is_none_or(|(_, w)| pct > w) {
                worst_rss = Some((sc.id, pct));
            }
        }
    }
    if paired == 0 {
        out.push_str(
            "- **Baseline delta scorecard:** No paired baseline vs current scenarios recorded in this tier.\n",
        );
    } else {
        let fmt_worst = |w: Option<(&str, f64)>| match w {
            Some((id, pct)) => format!("{id} {pct:+.1}%"),
            None => "—".to_string(),
        };
        out.push_str(&format!(
            "- **Baseline delta scorecard ({paired} paired scenarios, bound +{BASELINE_REGRESSION_MAX_PCT}%):** CPU {cpu_improved} improved / {cpu_regressed} over bound (worst: {}); RSS {rss_improved} improved / {rss_regressed} over bound (worst: {})\n",
            fmt_worst(worst_cpu),
            fmt_worst(worst_rss),
        ));
    }

    // Compact 1-line-per-competitor takeaway.
    if meta.competitor_versions.is_empty() {
        out.push_str("- **Competitors:** None requested in this tier.\n");
    } else {
        out.push_str("- **Competitors:**\n");
        let all_groups = groups(records, scenarios);
        for (tool, version) in &meta.competitor_versions {
            let Some(ver) = version.as_deref() else {
                out.push_str(&format!("  - `{tool}`: skipped-not-installed\n"));
                continue;
            };
            let tool_groups: Vec<&Group> = all_groups
                .iter()
                .filter(|gr| gr.side == tool.as_str())
                .collect();
            let mut scenarios_passed = 0usize;
            let mut scenarios_timed = 0usize;
            let mut rss_values: Vec<f64> = Vec::new();
            for gr in &tool_groups {
                let timed: Vec<&TrialRecord> = gr
                    .records
                    .iter()
                    .copied()
                    .filter(|r| !r.result.status.starts_with("skipped"))
                    .collect();
                if timed.is_empty() {
                    continue;
                }
                scenarios_timed += 1;
                if timed.iter().all(|r| grader::overall_pass(&r.grades)) {
                    scenarios_passed += 1;
                }
                if let Some(rss) = med(&timed, |r| r.result.peak_rss_kb.map(|x| x as f64)) {
                    rss_values.push(rss);
                }
            }
            if scenarios_timed == 0 {
                out.push_str(&format!("  - `{tool}` ({ver}): no timed scenarios\n"));
            } else {
                let rss_note = match median(rss_values) {
                    Some(m) => format!(", med RSS {m:.0} KiB"),
                    None => String::new(),
                };
                out.push_str(&format!(
                    "  - `{tool}` ({ver}): {scenarios_passed}/{scenarios_timed} scenarios clean{rss_note}\n"
                ));
            }
        }
    }

    // Compact skipped / unverified summary.
    let mut skipped_summary = std::collections::BTreeSet::new();
    for r in records {
        if r.result.status.starts_with("skipped") {
            skipped_summary.insert(format!(
                "{} {} ({})",
                r.result.scenario_id, r.result.side, r.result.status
            ));
        }
    }
    if skipped_summary.is_empty() {
        out.push_str(
            "- **Skipped / unverified:** No skipped trials (see `## Unverified / skipped` below for host/framing caveats).\n\n",
        );
    } else {
        let items: Vec<String> = skipped_summary.into_iter().collect();
        out.push_str(&format!(
            "- **Skipped / unverified:** {} (see `## Unverified / skipped` below for details).\n\n",
            items.join(", ")
        ));
    }

    out.push_str("## Detailed Tables\n\n");

    // Per-pillar tables.
    for pillar in 1..=5u8 {
        let pillar_groups: Vec<Group> = groups(records, scenarios)
            .into_iter()
            .filter(|gr| gr.scenario.pillar == pillar)
            .collect();
        if pillar_groups.is_empty() {
            continue;
        }
        out.push_str(&format!("### Pillar {pillar}\n\n"));
        out.push_str("| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |\n");
        out.push_str("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
        for gr in &pillar_groups {
            let timed: Vec<&TrialRecord> = gr
                .records
                .iter()
                .copied()
                .filter(|r| !r.result.status.starts_with("skipped"))
                .collect();
            let passes = timed
                .iter()
                .filter(|r| grader::overall_pass(&r.grades))
                .count();
            let n = timed.len();
            // n counts timed trials only; a group with zero timed
            // trials is "skipped", never a denominator trick.
            let passk = if n == 0 {
                "skipped".to_string()
            } else {
                format!("{passes}/{n}")
            };
            let pass_at = if n == 0 {
                "—".to_string()
            } else {
                format!("{:.2}", pass_at_k(passes, n, meta.trials.max(1)))
            };
            let (lo, hi) = wilson_interval(passes, n);
            let ci = if n == 0 {
                "—".to_string()
            } else {
                format!("[{:.0}%, {:.0}%]", lo * 100.0, hi * 100.0)
            };
            let tax: Vec<String> = timed
                .iter()
                .flat_map(|r| r.grades.iter())
                .filter(|g| !g.pass)
                .filter_map(|g| g.taxonomy.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let p99s: Vec<f64> = timed.iter().filter_map(|r| r.result.p99_ms).collect();
            out.push_str(&format!(
                "| {} {} ({}) | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                gr.scenario.id,
                gr.scenario.name,
                gr.scenario.cuj,
                gr.side,
                n,
                passk,
                pass_at,
                ci,
                fmt_opt(med(&timed, |r| r.result.requests.map(|x| x as f64)), 0),
                fmt_opt(med(&timed, |r| Some(r.oracle.distinct_peers_proxy as f64)), 0),
                fmt_opt(med(&timed, |r| r.result.e2e_p50_ms()), 1),
                fmt_opt(med(&timed, |r| r.result.e2e_p95_ms()), 1),
                fmt_opt(med(&timed, |r| r.result.e2e_p99_ms()), 1),
                fmt_opt(med(&timed, |r| r.result.service_p50_ms), 1),
                fmt_opt(med(&timed, |r| r.result.service_p99_ms), 1),
                minmax(&p99s),
                fmt_opt(med(&timed, |r| r.result.peak_rss_kb.map(|x| x as f64)), 0),
                fmt_opt(med(&timed, |r| r.result.cpu_micros_per_request()), 1),
                if tax.is_empty() {
                    "—".to_string()
                } else {
                    tax.join(", ")
                },
            ));
        }
        out.push('\n');
    }

    // A/B deltas.
    out.push_str("## Baseline vs current deltas (median, current relative to baseline)\n\n");
    let mut any_delta = false;
    for sc in scenarios.iter() {
        let base: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| {
                r.result.scenario_id == sc.id
                    && r.result.side == "baseline"
                    && r.result.status == "ok"
            })
            .collect();
        let cur: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| {
                r.result.scenario_id == sc.id
                    && r.result.side == "current"
                    && r.result.status == "ok"
            })
            .collect();
        if base.is_empty() || cur.is_empty() {
            continue;
        }
        any_delta = true;
        let delta = |pick: &dyn Fn(&TrialRecord) -> Option<f64>| -> String {
            match (med(&base, pick), med(&cur, pick)) {
                (Some(b), Some(c)) if b != 0.0 => {
                    format!("{:+.1}% ({b:.1} -> {c:.1})", (c - b) / b * 100.0)
                }
                _ => "—".to_string(),
            }
        };
        out.push_str(&format!(
            "- {} {}: requests {} | p99 {} | CPU µs/succ {} | peak RSS KiB {}\n",
            sc.id,
            sc.name,
            delta(&|r: &TrialRecord| r.result.requests.map(|x| x as f64)),
            delta(&|r: &TrialRecord| r.result.p99_ms),
            delta(&|r: &TrialRecord| r.result.cpu_micros_per_request()),
            delta(&|r: &TrialRecord| r.result.peak_rss_kb.map(|x| x as f64)),
        ));
    }
    if !any_delta {
        out.push_str("- No scenario has both sides recorded.\n");
    }
    out.push('\n');

    // Memory slope pair verdicts (timed trials only; skips excluded).
    let mut slope_lines = Vec::new();
    for side in ["baseline", "current"] {
        let low: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| {
                r.result.scenario_id == "S19"
                    && r.result.side == side
                    && !r.result.status.starts_with("skipped")
            })
            .collect();
        let high: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| {
                r.result.scenario_id == "S20"
                    && r.result.side == side
                    && !r.result.status.starts_with("skipped")
            })
            .collect();
        if !low.is_empty() && !high.is_empty() {
            let verdict = grader::memory_pair_verdict(
                side,
                med(&low, |r| r.result.peak_rss_kb.map(|x| x as f64)),
                med(&high, |r| r.result.peak_rss_kb.map(|x| x as f64)),
            );
            slope_lines.push(format!(
                "- {}: {} ({})",
                if verdict.pass { "PASS" } else { "FAIL" },
                verdict.check,
                verdict.detail
            ));
        }
    }
    if !slope_lines.is_empty() {
        out.push_str(&format!(
            "## Memory slope pair verdicts (S19 60k vs S20 200k at 10k/s, post-plateau one-sided +10% growth (high <= low x1.10) and plateau bound {} KiB)\n\n",
            grader::RSS_PLATEAU_MAX_KIB
        ));
        for line in slope_lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push('\n');
    }

    // Enforced ship gate (eval SPEC thresholds, current side). Compare is
    // exploratory; smoke/full are blocking tiers that must show evidence.
    out.push_str("## Ship gate (enforced)\n\n");
    for line in &gate_lines {
        let verdict = match (line.pass, &line.waived) {
            (Some(true), _) => "PASS",
            (Some(false), Some(_)) => "FAIL-WAIVED",
            (Some(false), None) => "FAIL",
            (None, _) => "NOT-EVALUATED",
        };
        let waiver = match &line.waived {
            Some(w) => format!(" (waiver: {w})"),
            None => String::new(),
        };
        out.push_str(&format!(
            "- {verdict}: {} — {}{waiver}\n",
            line.check, line.detail
        ));
    }
    out.push_str(&format!(
        "- Ship verdict (current side): {verdict_display}\n\n"
    ));

    // Competitor section.
    out.push_str("## Competitors\n\n");
    if meta.competitor_versions.is_empty() {
        out.push_str("- None requested in this tier.\n");
    } else {
        for (tool, version) in &meta.competitor_versions {
            match version {
                Some(v) => out.push_str(&format!("- {tool}: {v}\n")),
                None => out.push_str(&format!("- {tool}: skipped-not-installed\n")),
            }
        }
        out.push('\n');
        out.push_str(
            "| Scenario | Tool | n | pass^k | pass@k | med req | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | med peak RSS KiB | med CPU µs/succ | taxonomies |\n",
        );
        out.push_str("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
        for gr in groups(records, scenarios)
            .iter()
            .filter(|gr| !["baseline", "current"].contains(&gr.side))
        {
            // Skipped trials are excluded from n, passes, and medians
            // (pre-fix they counted as timed trials with empty grades).
            let timed: Vec<&TrialRecord> = gr
                .records
                .iter()
                .copied()
                .filter(|r| !r.result.status.starts_with("skipped"))
                .collect();
            let passes = timed
                .iter()
                .filter(|r| grader::overall_pass(&r.grades))
                .count();
            let n = timed.len();
            let tax: Vec<String> = timed
                .iter()
                .flat_map(|r| r.grades.iter())
                .filter(|g| !g.pass)
                .filter_map(|g| g.taxonomy.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let passk = if n == 0 {
                "skipped".to_string()
            } else {
                format!("{passes}/{n}")
            };
            let pass_at = if n == 0 {
                "—".to_string()
            } else {
                format!("{:.2}", pass_at_k(passes, n, meta.trials.max(1)))
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                gr.scenario.id,
                gr.side,
                n,
                passk,
                pass_at,
                fmt_opt(med(&timed, |r| r.result.requests.map(|x| x as f64)), 0),
                fmt_opt(med(&timed, |r| r.result.e2e_p50_ms()), 1),
                fmt_opt(med(&timed, |r| r.result.e2e_p95_ms()), 1),
                fmt_opt(med(&timed, |r| r.result.e2e_p99_ms()), 1),
                fmt_opt(med(&timed, |r| r.result.service_p50_ms), 1),
                fmt_opt(med(&timed, |r| r.result.service_p99_ms), 1),
                fmt_opt(med(&timed, |r| r.result.peak_rss_kb.map(|x| x as f64)), 0),
                fmt_opt(med(&timed, |r| r.result.cpu_micros_per_request()), 1),
                if tax.is_empty() {
                    "—".to_string()
                } else {
                    tax.join(", ")
                },
            ));
        }
    }
    out.push('\n');

    // Compare-tier metric parity: what each side's number means.
    if meta.tier == "compare" {
        out.push_str("## Compare metric parity\n\n");
        out.push_str(
            "- Pairing rule: competitor end-to-end latency is compared only against RuStress end-to-end latency. Service time has its own columns and is never slotted as latency.\n",
        );
        out.push_str(
            "- Byte definitions: body-only tools are graded against the oracle's body counter; header-including tools (k6, wrk2) are exempt, never failed for the definition mismatch.\n\n",
        );
        out.push_str("| Side | latency definition | service time | byte definition |\n");
        out.push_str("|---|---|---|---|\n");
        let mut seen_sides = std::collections::BTreeSet::new();
        for gr in groups(records, scenarios) {
            if !seen_sides.insert(gr.side.to_string()) {
                continue;
            }
            let Some(first) = gr
                .records
                .iter()
                .find(|r| !r.result.status.starts_with("skipped"))
            else {
                continue;
            };
            let r = &first.result;
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                gr.side,
                if r.e2e_p50_ms().is_some() {
                    "end-to-end"
                } else {
                    "not reported (service only)"
                },
                if r.service_p50_ms.is_some() {
                    "reported"
                } else {
                    "not reported"
                },
                r.bytes_definition.as_deref().unwrap_or("unreported"),
            ));
        }
        out.push('\n');
    }

    // Framing: what a number does and does not mean.
    let framing: Vec<&Scenario> = scenarios
        .iter()
        .copied()
        .filter(|s| s.framing().is_some())
        .collect();
    if !framing.is_empty() {
        out.push_str("## Framing\n\n");
        for sc in framing {
            out.push_str(&format!(
                "- {} {}: {}\n",
                sc.id,
                sc.name,
                sc.framing().unwrap_or("")
            ));
        }
        out.push('\n');
    }

    // Unverified / skipped.
    out.push_str("## Unverified / skipped\n\n");
    let mut unverified: Vec<String> = meta.notes.clone();
    let mut seen = std::collections::BTreeSet::new();
    for r in records {
        if r.result.status.starts_with("skipped") {
            let line = format!(
                "{} {} {}: {}",
                r.result.scenario_id,
                r.result.side,
                r.result.status,
                r.result.notes.join("; ")
            );
            if seen.insert(line.clone()) {
                unverified.push(line);
            }
        }
        for note in &r.result.notes {
            if note.contains("not reported")
                || note.contains("does not")
                || note.contains("not generated")
                || note.contains("derived")
                || note.contains("includes")
                || note.contains("overlap")
            {
                let line = format!("{} {}: {note}", r.result.scenario_id, r.result.side);
                if seen.insert(line.clone()) {
                    unverified.push(line);
                }
            }
        }
    }
    unverified.push(match (actual_oracle_pin(records), meta.oracle_cpu) {
        (Some(actual), _) => format!(
            "Oracle serving thread pinned to CPU {actual} via sched_setaffinity (dedicated thread, distinct from the generator pin); pin recorded per trial on the oracle snapshot."
        ),
        (None, Some(requested)) => format!(
            "Oracle pin to CPU {requested} was requested but no serving thread confirmed it; oracle ran unpinned in this campaign (see header)."
        ),
        (None, None) => "Oracle CPU isolation NOT provided on this host: fewer than 2 CPUs, so no distinct oracle CPU exists; the oracle ran unpinned on the shared CPU. This is a host-size limitation, stated here rather than silently assumed away.".to_string(),
    });
    let heldout_ids: Vec<&str> = scenarios
        .iter()
        .filter(|s| s.split == Split::HeldOut)
        .map(|s| s.id)
        .collect();
    if heldout_ids.is_empty() {
        unverified.push("Held-out split: no held-out scenarios in this tier.".to_string());
    } else {
        unverified.push(format!(
            "Held-out scenarios in this run: {} (evaluate once; never tune against them).",
            heldout_ids.join(", ")
        ));
    }
    unverified.push(
        "S18 ceiling-https uses a local dev TLS oracle (socat + an openssl-generated CA passed via --cacert) when both host tools exist; without them it is recorded skipped-unverified with the missing tool named.".to_string(),
    );
    unverified.push(
        "Oracle duration percentiles are handler-side HDR-histogram values over every request (no 20k FIFO truncation), and exclude socket write/network time.".to_string(),
    );
    unverified.push(
        "Oracle /infinite, /infinite-fast, and /chunked stream bytes are not counted server-side (handler returns first)."
            .to_string(),
    );
    for line in &unverified {
        out.push_str(&format!("- {line}\n"));
    }

    // Per-trial failure detail.
    out.push_str("\n## Failed checks detail\n\n");
    let mut any_fail = false;
    for r in records {
        for grade in &r.grades {
            if !grade.pass {
                any_fail = true;
                out.push_str(&format!(
                    "- {} {} {} [{}] {}: {}\n",
                    r.result.scenario_id,
                    r.result.side,
                    grade.check,
                    grade.taxonomy.as_deref().unwrap_or("?"),
                    if grade.pass { "PASS" } else { "FAIL" },
                    grade.detail
                ));
            }
        }
    }
    if !any_fail {
        out.push_str("- none recorded\n");
    }

    if let Some(parent) = report_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(report_path, out)?;
    Ok(())
}
