//! vegeta adapter: `vegeta attack -rate=R/1s -duration=Ds
//! -targets=<file> -output=<results.gob>`, then
//! `vegeta report -type=json <gob>`.
//! Latencies in the JSON report are nanoseconds; converted to ms here.
//! Users mode maps to `-workers`/`-max-workers` with an unbounded rate.
//!
//! vegeta is installed at `~/go/bin` on this host and this adapter
//! ran live in the compare tier (ticket 06 campaign; ticket 08
//! removes the stale "unverified on this host" note). The historical
//! report's vegeta byte counts read 0 because this adapter passed
//! `-max-body=0`, discarding response bodies before counting; that
//! flag is removed. Fields vegeta does not report (avg queue wait,
//! dropped) stay blank (`None`) here, never invented.

use super::{LoadToolAdapter, RunCtx, TrialResult, tool_version};
use crate::metrics;
use std::{path::Path, time::Duration};

pub struct VegetaAdapter;

impl LoadToolAdapter for VegetaAdapter {
    fn tool_name(&self) -> &'static str {
        "vegeta"
    }
    fn locate(&self) -> Option<std::path::PathBuf> {
        metrics::which("vegeta")
    }
    fn version(&self, binary: &Path) -> Option<String> {
        // vegeta prints its version block for `-version`, nothing on stdout
        // for a `version` subcommand (verified live).
        tool_version(binary, &["-version"])
    }
    fn run(&self, ctx: &RunCtx) -> TrialResult {
        let mut result = TrialResult::new(ctx);
        result.bytes_definition = Some("body".to_string());
        let targets = ctx
            .out_dir
            .join(format!("vegeta_{}_targets.txt", ctx.trial_label));
        let gob = ctx.out_dir.join(format!("vegeta_{}.gob", ctx.trial_label));
        let method = if ctx.body_file.is_some() {
            "POST"
        } else {
            "GET"
        };
        if std::fs::write(&targets, format!("{method} {}\n", ctx.url)).is_err() {
            result.status = "spawn-failed".to_string();
            result
                .notes
                .push("could not write vegeta targets file".to_string());
            return result;
        }
        let mut args: Vec<String> = vec![
            "attack".to_string(),
            format!("-duration={}s", ctx.duration_secs),
            format!("-targets={}", targets.display()),
            format!("-output={}", gob.display()),
            // No -max-body: the pre-fix `-max-body=0` discarded every
            // response body, so bytes_in read 0 and the grader blamed
            // the tool. Default (unlimited) keeps byte accounting real.
        ];
        match (ctx.rate, ctx.users) {
            (Some(rate), _) => {
                args.push(format!("-rate={rate}/1s"));
                if let Some(c) = ctx.max_concurrency {
                    args.push(format!("-workers={c}"));
                    args.push(format!("-max-workers={c}"));
                } else {
                    result.notes.push(
                        "vegeta rate mode uses its tool-default dynamic worker pool (scenario sets no explicit max_concurrency)"
                            .to_string(),
                    );
                }
            }
            (None, Some(users)) => {
                args.push("-rate=0".to_string());
                args.push(format!("-workers={users}"));
                args.push(format!("-max-workers={users}"));
            }
            (None, None) => args.push("-rate=50/1s".to_string()),
        }
        if let Some(t) = ctx.request_timeout_secs {
            args.push(format!("-timeout={t}s"));
        }
        if let Some(body) = &ctx.body_file {
            args.push(format!("-body={}", body.display()));
        }
        if ctx.think_time_ms.is_some() {
            result
                .notes
                .push("vegeta adapter does not set think time between iterations".to_string());
        }
        if !ctx.headers.is_empty() {
            result
                .notes
                .push("vegeta adapter does not set per-request templated headers".to_string());
        }

        let run = metrics::run_monitored(
            &ctx.binary.display().to_string(),
            &args,
            ctx.trial_timeout,
            ctx.pin_cpu,
            ctx.signal_after,
        );
        result.apply_monitored(&run);
        result.artifacts.push(gob.display().to_string());

        // The report step is not part of the measured attack, but it is
        // still monitored (D14): a hung or crashing `vegeta report` must
        // surface its own exit/timeout, not hang the harness or be
        // mistaken for an attack result.
        let report_args: Vec<String> = vec![
            "report".to_string(),
            "-type=json".to_string(),
            gob.display().to_string(),
        ];
        let report = metrics::run_monitored(
            &ctx.binary.display().to_string(),
            &report_args,
            Duration::from_secs(60),
            None,
            None,
        );
        result.notes.push(format!(
            "vegeta report step: exit={:?} wall={:.2}s cpu={:?}s timed_out={}",
            report.exit_code, report.wall_secs, report.cpu_seconds, report.timed_out
        ));
        match report.exit_code {
            Some(0) => {
                result.report_consistent = Some(true);
                parse(&mut result, &report.stdout);
            }
            code => {
                result.status = "parse-failed".to_string();
                result.notes.push(format!(
                    "vegeta report exited {code:?}: {}",
                    report.stderr.trim()
                ));
            }
        }
        result
    }
}

fn ns_ms(v: &serde_json::Value) -> Option<f64> {
    v.as_f64().map(|ns| ns / 1_000_000.0)
}

fn parse(r: &mut TrialResult, text: &str) {
    let v: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            r.status = "parse-failed".to_string();
            r.notes
                .push(format!("vegeta report JSON parse failed: {e}"));
            return;
        }
    };
    let lat = v.get("latencies");
    r.p50_ms = lat.and_then(|l| l.get("50th")).and_then(ns_ms);
    r.p95_ms = lat.and_then(|l| l.get("95th")).and_then(ns_ms);
    r.p99_ms = lat.and_then(|l| l.get("99th")).and_then(ns_ms);
    r.latency_source = Some("end-to-end".to_string());
    r.bytes = v
        .get("bytes_in")
        .and_then(|b| b.get("total"))
        .and_then(|b| b.as_u64());
    r.requests = v.get("requests").and_then(|x| x.as_u64());
    if let (Some(req), Some(ratio)) = (r.requests, v.get("success").and_then(|x| x.as_f64())) {
        r.success = Some((ratio * req as f64).round() as u64);
        r.failures = Some(req - r.success.unwrap_or(0));
    }
    if let Some(errors) = v.get("errors").and_then(|e| e.as_array()) {
        for e in errors {
            if let Some(s) = e.as_str() {
                *r.error_counts.entry(s.to_string()).or_insert(0) += 1;
            }
        }
        if !errors.is_empty() {
            r.notes
                .push("vegeta error_counts are per-result samples, not totals".to_string());
        }
    }
    r.notes
        .push("vegeta: avg_queue_wait and dropped not reported".to_string());
}
