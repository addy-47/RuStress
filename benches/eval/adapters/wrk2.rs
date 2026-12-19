//! wrk2 adapter (verified against the installed wrk2 `--help` and a live
//! run): `wrk2 -R <rate> -d <dur>s -t <threads> -c <conns> --latency
//! --timeout <t>s <url>`. `-R` is required by wrk2, so users-mode
//! scenarios derive rate = users * 1000 and say so in notes.
//! Percentiles come from the Detailed Percentile spectrum rows
//! (0.500000 / 0.950000 / 0.990000), values in milliseconds.
//! Bytes are parsed from the "<n> requests in <t>s, <size> read" line.

use super::{LoadToolAdapter, RunCtx, TrialResult, duration_token_ms, tool_version};
use crate::metrics;
use std::path::Path;

pub struct Wrk2Adapter;

impl LoadToolAdapter for Wrk2Adapter {
    fn tool_name(&self) -> &'static str {
        "wrk2"
    }
    fn locate(&self) -> Option<std::path::PathBuf> {
        metrics::which("wrk2")
    }
    fn version(&self, binary: &Path) -> Option<String> {
        tool_version(binary, &["-v"])
    }
    fn run(&self, ctx: &RunCtx) -> TrialResult {
        let mut result = TrialResult::new(ctx);
        result.bytes_definition = Some("wire".to_string());
        let Some(rate) = ctx.rate else {
            return TrialResult::skipped(
                ctx,
                "skipped-not-applicable",
                "wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable",
            );
        };
        // An explicit scenario cap is used verbatim. Only when a scenario
        // sets none does the harness derive a pool, and it says so.
        let conns = match ctx.max_concurrency.or(ctx.users) {
            Some(c) => c,
            None => {
                let derived = (rate / 10).clamp(10, 500);
                result.notes.push(format!(
                    "wrk2 connections derived (no explicit cap in this scenario): rate/10 clamped 10..500 = {derived}"
                ));
                derived
            }
        };
        let threads = conns.clamp(1, 8);
        let mut args: Vec<String> = vec![
            "-R".to_string(),
            rate.to_string(),
            "-d".to_string(),
            format!("{}s", ctx.duration_secs),
            "-t".to_string(),
            threads.to_string(),
            "-c".to_string(),
            conns.to_string(),
            "--latency".to_string(),
        ];
        if let Some(t) = ctx.request_timeout_secs {
            args.push("--timeout".to_string());
            args.push(format!("{t}s"));
        }
        // wrk2 has no body-file flag on the CLI (Lua script only); a body
        // scenario is recorded honestly as unsupported-by-this-adapter.
        if ctx.body_file.is_some() {
            result
                .notes
                .push("wrk2 adapter does not send a request body (no CLI body flag)".to_string());
        }
        if ctx.think_time_ms.is_some() {
            result
                .notes
                .push("wrk2 adapter does not set think time between iterations".to_string());
        }
        if !ctx.headers.is_empty() {
            result
                .notes
                .push("wrk2 adapter does not set per-request templated headers".to_string());
        }
        args.push(ctx.url.clone());

        let run = metrics::run_monitored(
            &ctx.binary.display().to_string(),
            &args,
            ctx.trial_timeout,
            ctx.pin_cpu,
            ctx.signal_after,
        );
        result.apply_monitored(&run);
        parse(&mut result, &run.stdout);
        result
    }
}

fn parse_size(token: &str) -> Option<u64> {
    let units = [
        ("GB", 1024f64.powi(3)),
        ("MB", 1024f64.powi(2)),
        ("KB", 1024.0),
        ("B", 1.0),
    ];
    for (suffix, mult) in units {
        if let Some(num) = token.strip_suffix(suffix) {
            return num.parse::<f64>().ok().map(|n| (n * mult) as u64);
        }
    }
    token.parse::<f64>().ok().map(|n| n as u64)
}

fn parse(r: &mut TrialResult, text: &str) {
    let mut socket_errors: u64 = 0;
    for line in text.lines() {
        let t = line.trim();
        if let Some(pos) = t.find(" requests in ") {
            let head = &t[..pos];
            if let Ok(n) = head.trim().parse::<u64>() {
                r.requests = Some(n);
            }
            // "..., 5.08KB read"
            if let Some(comma) = t.rfind(", ") {
                let size_token = t[comma + 2..].split_whitespace().next().unwrap_or("");
                r.bytes = parse_size(size_token);
            }
        }
        if t.starts_with("Socket errors:") {
            for tok in t
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
            {
                socket_errors += tok.parse::<u64>().unwrap_or(0);
            }
        }
        // Detailed spectrum rows: "<value> <percentile> <total> <inv>".
        // Values carry units ("1.71ms", "52.3us"): parse with the unit
        // helper. The pre-fix raw f64 parse never matched, so wrk2 p99
        // always read missing-percentile.
        let fields: Vec<&str> = t.split_whitespace().collect();
        if fields.len() >= 2
            && let Some(v) = duration_token_ms(fields[0])
        {
            match fields[1] {
                "0.500000" if r.p50_ms.is_none() => r.p50_ms = Some(v),
                "0.950000" if r.p95_ms.is_none() => r.p95_ms = Some(v),
                "0.990000" if r.p99_ms.is_none() => r.p99_ms = Some(v),
                _ => {}
            }
        }
    }
    if let Some(req) = r.requests {
        let fail = socket_errors.min(req);
        r.failures = Some(fail);
        r.success = Some(req - fail);
    } else {
        r.status = "parse-failed".to_string();
        r.notes
            .push("wrk2 summary line not found in stdout".to_string());
    }
    if r.p50_ms.is_some() {
        r.latency_source = Some("end-to-end".to_string());
    }
    r.notes.push(
        "wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported"
            .to_string(),
    );
}
