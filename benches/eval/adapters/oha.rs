//! oha adapter (verified against oha 1.17.0 `--help` and a live run):
//! `--no-tui -q <rps> -z <dur>s -o <file> --output-format json <url>`;
//! users mode uses `-c <connections>`. JSON keys used here are the
//! `metrics.latency_ms`, `summary.totalData` and
//! `statusCodeDistribution` / `errorDistribution` maps oha emits.
//! Note: oha's error distribution can count deadline-aborted requests
//! that also appear in the status distribution; requests here are the
//! status-distribution sum and the overlap is noted, never hidden.

use super::{LoadToolAdapter, RunCtx, TrialResult, json_f64, json_u64, tool_version};
use crate::metrics;
use std::path::Path;

pub struct OhaAdapter;

impl LoadToolAdapter for OhaAdapter {
    fn tool_name(&self) -> &'static str {
        "oha"
    }
    fn locate(&self) -> Option<std::path::PathBuf> {
        metrics::which("oha")
    }
    fn version(&self, binary: &Path) -> Option<String> {
        tool_version(binary, &["--version"])
    }
    fn run(&self, ctx: &RunCtx) -> TrialResult {
        let mut result = TrialResult::new(ctx);
        result.bytes_definition = Some("body".to_string());
        let out_file = ctx.out_dir.join(format!("oha_{}.json", ctx.trial_label));
        let mut args: Vec<String> = vec![
            "--no-tui".to_string(),
            "-z".to_string(),
            format!("{}s", ctx.duration_secs),
            "-o".to_string(),
            out_file.display().to_string(),
            "--output-format".to_string(),
            "json".to_string(),
        ];
        if let Some(rate) = ctx.rate {
            args.push("-q".to_string());
            args.push(rate.to_string());
        }
        match ctx.users.or(ctx.max_concurrency) {
            Some(c) => {
                args.push("-c".to_string());
                args.push(c.to_string());
            }
            None => result.notes.push(
                "oha open-loop runs with its tool-default connection cap (scenario sets no explicit max_concurrency)"
                    .to_string(),
            ),
        }
        for h in &ctx.headers {
            args.push("-H".to_string());
            args.push(h.clone());
        }
        if ctx.think_time_ms.is_some() {
            result
                .notes
                .push("oha adapter does not set think time between iterations".to_string());
        }
        if let Some(t) = ctx.request_timeout_secs {
            args.push("-t".to_string());
            args.push(format!("{t}s"));
        }
        if let Some(body) = &ctx.body_file {
            args.push("-D".to_string());
            args.push(body.display().to_string());
            args.push("-m".to_string());
            args.push("POST".to_string());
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
        result.artifacts.push(out_file.display().to_string());
        result.report_consistent = Some(out_file.exists());

        match std::fs::read_to_string(&out_file) {
            Ok(text) => parse(&mut result, &text),
            Err(e) => {
                result.status = "parse-failed".to_string();
                result.notes.push(format!("oha output missing: {e}"));
            }
        }
        result
    }
}

fn parse(r: &mut TrialResult, text: &str) {
    let v: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            r.status = "parse-failed".to_string();
            r.notes.push(format!("oha JSON parse failed: {e}"));
            return;
        }
    };
    r.p50_ms = json_f64(&v, &["metrics", "latency_ms", "p50"]);
    r.p95_ms = json_f64(&v, &["metrics", "latency_ms", "p95"]);
    r.p99_ms = json_f64(&v, &["metrics", "latency_ms", "p99"]);
    r.latency_source = Some("end-to-end".to_string());
    r.bytes = json_u64(&v, &["summary", "totalData"]);
    let mut success = 0u64;
    let mut total = 0u64;
    if let Some(dist) = v.get("statusCodeDistribution").and_then(|d| d.as_object()) {
        for (code, count) in dist {
            let n = count.as_u64().unwrap_or(0);
            total += n;
            if code.starts_with('2') {
                success += n;
            }
        }
    }
    if let Some(errors) = v.get("errorDistribution").and_then(|d| d.as_object()) {
        let mut fail = 0u64;
        for (msg, count) in errors {
            let n = count.as_u64().unwrap_or(0);
            fail += n;
            r.error_counts.insert(msg.clone(), n);
        }
        r.failures = Some(fail);
        if fail > 0 {
            r.notes.push(
                "oha errorDistribution may overlap statusDistribution (deadline aborts)"
                    .to_string(),
            );
        }
    }
    r.requests = Some(total);
    r.success = Some(success);
    if r.failures.is_none() && total > success {
        r.failures = Some(total - success);
    }
    // oha reports no queue wait and no shed count.
    r.notes
        .push("oha: avg_queue_wait and dropped not reported".to_string());
}
