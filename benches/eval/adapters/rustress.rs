//! rustress adapter: works for any rustress binary (published baseline,
//! HEAD, future). Primary parse is the `<prefix>_<ts>_summary.json`
//! artifact; stdout summary parsing is the fallback. The two schemas
//! differ (0.1.2 lacks `bytes`, `avg_queue_wait_ms`, error keys and uses
//! "Latency" labels on stdout): every missing field stays `None`.

use super::{LoadToolAdapter, RunCtx, TrialResult, number_after, tool_version, u64_after};
use crate::metrics;
use std::{collections::BTreeMap, path::Path};

pub struct RustressAdapter;

impl LoadToolAdapter for RustressAdapter {
    fn tool_name(&self) -> &'static str {
        "rustress"
    }

    fn locate(&self) -> Option<std::path::PathBuf> {
        metrics::which("rustress")
    }

    fn version(&self, binary: &Path) -> Option<String> {
        tool_version(binary, &["--version"])
    }

    fn run(&self, ctx: &RunCtx) -> TrialResult {
        let mut result = TrialResult::new(ctx);
        let prefix = ctx.out_dir.join(format!("run_{}", ctx.trial_label));
        let prefix_str = prefix.display().to_string();

        let mut args: Vec<String> = vec![
            "--quiet".to_string(),
            "--url".to_string(),
            ctx.url.clone(),
            "--duration".to_string(),
            ctx.duration_secs.to_string(),
            "--out".to_string(),
            prefix_str,
        ];
        if let Some(rate) = ctx.rate {
            args.push("--rate".to_string());
            args.push(rate.to_string());
        }
        if let Some(users) = ctx.users {
            args.push("--users".to_string());
            args.push(users.to_string());
        }
        if let Some(mc) = ctx.max_concurrency {
            args.push("--max-concurrency".to_string());
            args.push(mc.to_string());
        }
        if let Some(t) = ctx.request_timeout_secs {
            args.push("--timeout".to_string());
            args.push(t.to_string());
        }
        if let Some(body) = &ctx.body_file {
            args.push("--body".to_string());
            args.push(format!("@{}", body.display()));
        }

        let program = ctx.binary.display().to_string();
        let run = if ctx.pty {
            let pidfile = ctx.out_dir.join(format!("pty_{}.pid", ctx.trial_label));
            let after = ctx
                .signal_after
                .unwrap_or(std::time::Duration::from_secs(2));
            let r = metrics::pty_signal_run(&program, &args, &pidfile, after, ctx.trial_timeout);
            if let Some(text) = r.stdout.rsplit("RUSTRESS_EXIT=").next() {
                let tokens: Vec<&str> = text.split_whitespace().collect();
                let restored = tokens.contains(&"icanon")
                    && tokens.contains(&"echo")
                    && !tokens.contains(&"-icanon")
                    && !tokens.contains(&"-echo");
                result.terminal_restored = Some(restored);
                result
                    .notes
                    .push("PTY probe: stty -a tokens after SIGINT".to_string());
            } else {
                result.terminal_restored = Some(false);
            }
            r
        } else {
            metrics::run_monitored(
                &program,
                &args,
                ctx.trial_timeout,
                ctx.pin_cpu,
                ctx.signal_after,
            )
        };
        result.apply_monitored(&run);

        let stdout = &run.stdout;
        let from_stdout = parse_stdout(stdout);
        let summary = find_summary(&ctx.out_dir, &format!("run_{}", ctx.trial_label));

        if let Some(path) = &summary {
            result.artifacts.push(path.display().to_string());
            match std::fs::read_to_string(path) {
                Ok(text) => apply_summary(&mut result, &text, &from_stdout),
                Err(e) => result.notes.push(format!("summary read failed: {e}")),
            }
        } else {
            apply_stdout(&mut result, &from_stdout);
            if result.requests.is_none() {
                result.status = "parse-failed".to_string();
                result
                    .notes
                    .push("no summary artifact and no parseable stdout RESULTS block".to_string());
            }
        }
        if summary.is_some() {
            result.report_consistent = Some(
                result.requests == from_stdout.requests && result.success == from_stdout.success,
            );
            if result.report_consistent == Some(false) {
                result
                    .notes
                    .push("summary totals disagree with stdout totals".to_string());
            }
        }
        // Materialise the raw stdout for the record; capped by the pump.
        let log = ctx
            .out_dir
            .join(format!("run_{}_stdout.txt", ctx.trial_label));
        if std::fs::write(&log, stdout.as_bytes()).is_ok() {
            result.artifacts.push(log.display().to_string());
        }
        result
    }
}

#[derive(Default, Clone)]
struct StdoutParse {
    requests: Option<u64>,
    success: Option<u64>,
    failures: Option<u64>,
    p50_ms: Option<f64>,
    p95_ms: Option<f64>,
    p99_ms: Option<f64>,
    avg_queue_wait_ms: Option<f64>,
    dropped: Option<u64>,
    measurement_valid: Option<bool>,
    error_counts: BTreeMap<String, u64>,
}

fn parse_stdout(text: &str) -> StdoutParse {
    // HEAD prints "P50 Service Time:", 0.1.2 prints "P50 Latency:".
    let mut p = StdoutParse {
        requests: u64_after(text, "Requests:"),
        success: u64_after(text, "Success:"),
        failures: u64_after(text, "Failed:"),
        p50_ms: number_after(text, "P50 Service Time:")
            .or_else(|| number_after(text, "P50 Latency:")),
        p95_ms: number_after(text, "P95 Service Time:")
            .or_else(|| number_after(text, "P95 Latency:")),
        p99_ms: number_after(text, "P99 Service Time:")
            .or_else(|| number_after(text, "P99 Latency:")),
        avg_queue_wait_ms: number_after(text, "Avg Queue Wait:"),
        ..Default::default()
    };
    // The invalid-measurement block states "<dropped> of <scheduled> ... shed".
    if text.contains("MEASUREMENT INVALID") {
        p.measurement_valid = Some(false);
        for line in text.lines() {
            let t = line.trim();
            if t.contains("scheduled requests were shed") {
                p.dropped = t.split_whitespace().next().and_then(|n| n.parse().ok());
            }
        }
    }
    // Error lines: "    <count>  <text>" under the Errors: heading.
    let mut in_errors = false;
    for line in text.lines() {
        let t = line.trim();
        if t == "Errors:" {
            in_errors = true;
            continue;
        }
        if in_errors {
            if t.is_empty() || t.starts_with("Status Codes") {
                in_errors = false;
                continue;
            }
            let mut parts = t.splitn(2, "  ");
            if let (Some(count), Some(msg)) = (parts.next(), parts.next())
                && let Ok(n) = count.trim().parse::<u64>()
            {
                let key = msg.trim().to_string();
                if !key.is_empty() {
                    *p.error_counts.entry(key).or_insert(0) += n;
                }
            }
        }
    }
    p
}

fn apply_stdout(r: &mut TrialResult, p: &StdoutParse) {
    r.requests = p.requests;
    r.success = p.success;
    r.failures = p.failures;
    r.p50_ms = p.p50_ms;
    r.p95_ms = p.p95_ms;
    r.p99_ms = p.p99_ms;
    r.avg_queue_wait_ms = p.avg_queue_wait_ms;
    r.dropped = p.dropped;
    r.measurement_valid = p.measurement_valid;
    r.error_counts = p.error_counts.clone();
}

fn apply_summary(r: &mut TrialResult, text: &str, stdout: &StdoutParse) {
    let v: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            r.notes
                .push(format!("summary JSON parse failed ({e}); stdout used"));
            apply_stdout(r, stdout);
            return;
        }
    };
    let get_u64 = |key: &str| v.get(key).and_then(|x| x.as_u64());
    let get_f64 = |key: &str| v.get(key).and_then(|x| x.as_f64());
    r.requests = get_u64("total_requests").or(stdout.requests);
    r.success = get_u64("total_success").or(stdout.success);
    r.failures = get_u64("total_fail").or(stdout.failures);
    r.bytes = get_u64("bytes");
    r.dropped = get_u64("dropped_scheduled").or(stdout.dropped);
    r.measurement_valid = v
        .get("measurement_valid")
        .and_then(|x| x.as_bool())
        .or(stdout.measurement_valid);
    // Percentile microseconds -> ms; present in both 0.1.2 and HEAD.
    let us_ms = |key: &str| get_f64(key).map(|us| us / 1000.0);
    r.p50_ms = us_ms("p50_us").or(stdout.p50_ms);
    r.p95_ms = us_ms("p95_us").or(stdout.p95_ms);
    r.p99_ms = us_ms("p99_us").or(stdout.p99_ms);
    r.avg_queue_wait_ms = get_f64("avg_queue_wait_ms").or(stdout.avg_queue_wait_ms);
    if let Some(errors) = v.get("error_counts").and_then(|e| e.as_object()) {
        for (k, val) in errors {
            if let Some(n) = val.as_u64() {
                r.error_counts.insert(k.clone(), n);
            }
        }
    } else {
        r.error_counts = stdout.error_counts.clone();
    }
    if stdout.measurement_valid.is_some() && r.measurement_valid.is_none() {
        r.measurement_valid = stdout.measurement_valid;
    }
}

fn find_summary(dir: &Path, stem_prefix: &str) -> Option<std::path::PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut found: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with(stem_prefix) && name.ends_with("_summary.json")
        })
        .collect();
    found.sort();
    found.pop()
}
