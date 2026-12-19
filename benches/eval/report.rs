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
    pub baseline_path: Option<String>,
    pub baseline_version: Option<String>,
    pub current_path: String,
    pub current_version: Option<String>,
    pub competitor_versions: BTreeMap<String, Option<String>>,
    pub notes: Vec<String>,
    pub jsonl_path: String,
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
}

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

/// Enforced ship thresholds (eval card) computed from recorded trials.
/// Returns the gate lines and whether the ship is BLOCKED (any FAIL).
/// Not-evaluated lines (tier does not include the scenario) never block
/// and never pass: smoke cannot claim full-tier evidence.
pub fn ship_gate_verdict(
    records: &[TrialRecord],
    scenarios: &[&Scenario],
) -> (Vec<GateLine>, bool) {
    let mut lines: Vec<GateLine> = Vec::new();
    let mut blocked = false;
    let push = |check: &str,
                pass: Option<bool>,
                detail: String,
                lines: &mut Vec<GateLine>,
                blocked: &mut bool| {
        if pass == Some(false) {
            *blocked = true;
        }
        lines.push(GateLine {
            check: check.to_string(),
            pass,
            detail,
        });
    };
    for sc in scenarios {
        let cur = timed_current(records, sc.id);
        let passes = cur
            .iter()
            .filter(|r| grader::overall_pass(&r.grades))
            .count();
        let (lo, hi) = wilson_interval(passes, cur.len());
        let rate = format!(
            "pass^k {passes}/{} (95% CI [{:.0}%, {:.0}%])",
            cur.len(),
            lo * 100.0,
            hi * 100.0
        );
        match &sc.grade {
            GradeKind::SaturationHonesty
            | GradeKind::InfiniteAbort
            | GradeKind::PtySignal
            | GradeKind::SignalCancel
            | GradeKind::ReportRoundTrip => {
                let ok = !cur.is_empty() && passes == cur.len();
                push(
                    &format!("safety/report {} {}", sc.id, sc.name),
                    Some(ok),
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
                let ok = !cur.is_empty() && passes == cur.len();
                push(
                    &format!("accuracy {} {}", sc.id, sc.name),
                    Some(ok),
                    format!(
                        "{rate}; accuracy requires exact counts/bytes and in-tolerance percentiles"
                    ),
                    &mut lines,
                    &mut blocked,
                );
            }
            GradeKind::FdBound { .. } | GradeKind::MemoryRun { .. } => {
                let ok = !cur.is_empty() && passes == cur.len();
                push(
                    &format!("host-bound {} {}", sc.id, sc.name),
                    Some(ok),
                    rate.to_string(),
                    &mut lines,
                    &mut blocked,
                );
            }
            GradeKind::NoiseFloor { .. } => {
                let ok = !cur.is_empty() && passes == cur.len();
                push(
                    &format!("noise-floor {} {}", sc.id, sc.name),
                    Some(ok),
                    format!("{rate}; a shedding run cannot pass the noise floor"),
                    &mut lines,
                    &mut blocked,
                );
            }
            GradeKind::CeilingValid => {
                // Every current ceiling trial must pass overall_pass
                // (zero failures, zero shed, valid measurement, count
                // exactness, p99 bound, queue-wait bound).
                let ok_contract = !cur.is_empty() && passes == cur.len();
                push(
                    &format!("ceiling-contract {} {}", sc.id, sc.name),
                    Some(ok_contract),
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
                            &format!("ceiling-vs-baseline {} {}", sc.id, sc.name),
                            Some(ok),
                            format!(
                                "median completed current {c:.0} vs baseline {b:.0} (within-noise floor 99%)"
                            ),
                            &mut lines,
                            &mut blocked,
                        );
                    }
                    _ => push(
                        &format!("ceiling-vs-baseline {} {}", sc.id, sc.name),
                        None,
                        "not evaluated (no baseline+current pair in this tier)".to_string(),
                        &mut lines,
                        &mut blocked,
                    ),
                }
            }
        }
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
        "no-fake-cancelled",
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
        let verdict = grader::memory_pair_verdict(
            "current",
            med(&low, |r| r.result.peak_rss_kb.map(|x| x as f64)),
            med(&high, |r| r.result.peak_rss_kb.map(|x| x as f64)),
        );
        push(
            "rss-slope",
            Some(verdict.pass),
            verdict.detail.clone(),
            &mut lines,
            &mut blocked,
        );
    }
    (lines, blocked)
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

    // Per-pillar tables.
    for pillar in 1..=5u8 {
        let pillar_groups: Vec<Group> = groups(records, scenarios)
            .into_iter()
            .filter(|gr| gr.scenario.pillar == pillar)
            .collect();
        if pillar_groups.is_empty() {
            continue;
        }
        out.push_str(&format!("## Pillar {pillar}\n\n"));
        out.push_str("| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |\n");
        out.push_str("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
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
                "| {} {} ({}) | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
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
                fmt_opt(med(&timed, |r| r.result.p50_ms), 1),
                fmt_opt(med(&timed, |r| r.result.p95_ms), 1),
                fmt_opt(med(&timed, |r| r.result.p99_ms), 1),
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

    // Enforced ship gate (eval SPEC thresholds, current side).
    let (gate_lines, blocked) = ship_gate_verdict(records, scenarios);
    out.push_str("## Ship gate (enforced)\n\n");
    for line in &gate_lines {
        let verdict = match line.pass {
            Some(true) => "PASS",
            Some(false) => "FAIL",
            None => "NOT-EVALUATED",
        };
        out.push_str(&format!("- {verdict}: {} — {}\n", line.check, line.detail));
    }
    out.push_str(&format!(
        "- Ship verdict (current side): {}\n\n",
        if blocked { "BLOCK" } else { "PASS" }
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
            "| Scenario | Tool | n | pass^k | pass@k | med req | med p50 ms | med p95 ms | med p99 ms | med peak RSS KiB | med CPU µs/succ | taxonomies |\n",
        );
        out.push_str("|---|---|---|---|---|---|---|---|---|---|---|---|\n");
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
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                gr.scenario.id,
                gr.side,
                n,
                passk,
                pass_at,
                fmt_opt(med(&timed, |r| r.result.requests.map(|x| x as f64)), 0),
                fmt_opt(med(&timed, |r| r.result.p50_ms), 1),
                fmt_opt(med(&timed, |r| r.result.p95_ms), 1),
                fmt_opt(med(&timed, |r| r.result.p99_ms), 1),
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
        "S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run."
            .to_string(),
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
