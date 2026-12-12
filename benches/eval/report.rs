//! Report generation: raw per-trial JSONL under the run directory and a
//! regenerated docs/eval/report.md with per-pillar tables (median,
//! min–max, pass^k), baseline-vs-current deltas, competitor section,
//! host facts, and an explicit unverified/skipped list. No blended score.

use crate::{
    adapters::TrialResult,
    grader::{self, Grade},
    scenarios::Scenario,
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
    pub trials: usize,
    pub host: String,
    pub kernel: String,
    pub cpu_count: usize,
    pub generator_pinned: bool,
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

pub fn write_report(
    records: &[TrialRecord],
    scenarios: &[&Scenario],
    meta: &ReportMeta,
    report_path: &Path,
) -> anyhow::Result<()> {
    let mut out = String::new();
    out.push_str("# Eval Report — RuStress vs baseline and competitors\n\n");
    out.push_str(&format!(
        "- Tier: `{}` (k={}, {} recorded trials incl. skips)\n",
        meta.tier,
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
            "pinned via taskset (last CPU); oracle target runs in-process in the harness and is unpinned"
        } else {
            "unpinned (taskset unavailable or disabled)"
        }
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
        out.push_str("| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |\n");
        out.push_str("|---|---|---|---|---|---|---|---|---|---|---|---|\n");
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
            let passk = if gr
                .records
                .iter()
                .any(|r| r.result.status.starts_with("skipped"))
            {
                "skipped".to_string()
            } else {
                format!("{passes}/{n}")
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
                "| {} {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                gr.scenario.id,
                gr.scenario.name,
                gr.side,
                gr.records.len(),
                passk,
                fmt_opt(med(&timed, |r| r.result.requests.map(|x| x as f64)), 0),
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
            .filter(|r| r.result.scenario_id == sc.id && r.result.side == "baseline")
            .collect();
        let cur: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| r.result.scenario_id == sc.id && r.result.side == "current")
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
            "- {} {}: requests {} | p99 {} | CPU µs/req {} | peak RSS KiB {}\n",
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

    // Memory slope pair verdicts.
    let mut slope_lines = Vec::new();
    for side in ["baseline", "current"] {
        let low: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| r.result.scenario_id == "S19" && r.result.side == side)
            .collect();
        let high: Vec<&TrialRecord> = records
            .iter()
            .filter(|r| r.result.scenario_id == "S20" && r.result.side == side)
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
        out.push_str("## Memory slope pair verdicts (S19 10k vs S20 200k, ±10%)\n\n");
        for line in slope_lines {
            out.push_str(&line);
            out.push('\n');
        }
        out.push('\n');
    }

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
            "| Scenario | Tool | n | pass^k | med p99 ms | med CPU µs/req | taxonomies |\n",
        );
        out.push_str("|---|---|---|---|---|---|---|\n");
        for gr in groups(records, scenarios)
            .iter()
            .filter(|gr| !["baseline", "current"].contains(&gr.side))
        {
            let timed: Vec<&TrialRecord> = gr.records.clone();
            let passes = timed
                .iter()
                .filter(|r| grader::overall_pass(&r.grades))
                .count();
            let tax: Vec<String> = timed
                .iter()
                .flat_map(|r| r.grades.iter())
                .filter(|g| !g.pass)
                .filter_map(|g| g.taxonomy.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            out.push_str(&format!(
                "| {} | {} | {} | {}/{} | {} | {} | {} |\n",
                gr.scenario.id,
                gr.side,
                timed.len(),
                passes,
                timed.len(),
                fmt_opt(med(&timed, |r| r.result.p99_ms), 1),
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
    unverified.push(
        "Oracle target runs in-process (unpinned); generator pinning via taskset only.".to_string(),
    );
    unverified.push(
        "S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run."
            .to_string(),
    );
    unverified.push(
        "Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first)."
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
