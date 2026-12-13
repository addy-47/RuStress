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

        // PTY scenarios must take the real TUI (raw mode). Passing
        // --quiet there ran headless and could never leave the
        // terminal unrestored: the S06 probe was vacuous.
        let mut args: Vec<String> = Vec::new();
        if !ctx.pty {
            args.push("--quiet".to_string());
        }
        args.extend([
            "--url".to_string(),
            ctx.url.clone(),
            "--duration".to_string(),
            ctx.duration_secs.to_string(),
            "--out".to_string(),
            prefix_str,
        ]);
        if let Some(rate) = ctx.rate {
            args.push("--rate".to_string());
            args.push(rate.to_string());
        }
        if let Some(users) = ctx.users {
            args.push("--users".to_string());
            args.push(users.to_string());
        }
        if let Some(ms) = ctx.think_time_ms {
            args.push("--think-time".to_string());
            args.push(ms.to_string());
        }
        for h in &ctx.headers {
            args.push("-H".to_string());
            args.push(h.clone());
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
            // Real TUI form: prefill flags only, NO --url (that routes
            // headless per src/main.rs) and NO --quiet. The probe types
            // the URL into the form and starts the run with Ctrl+R.
            let mut prefill: Vec<String> = vec![
                "--duration".to_string(),
                ctx.duration_secs.to_string(),
                "--out".to_string(),
                prefix.display().to_string(),
            ];
            if let Some(rate) = ctx.rate {
                prefill.push("--rate".to_string());
                prefill.push(rate.to_string());
            }
            if let Some(users) = ctx.users {
                prefill.push("--users".to_string());
                prefill.push(users.to_string());
            }
            if let Some(t) = ctx.request_timeout_secs {
                prefill.push("--timeout".to_string());
                prefill.push(t.to_string());
            }
            let r = metrics::pty_signal_run(
                &program,
                &prefill,
                &ctx.url,
                &pidfile,
                after,
                ctx.trial_timeout,
            );
            // Evidence the TUI actually took the terminal: crossterm/
            // ratatui enters the alternate screen (ESC[?1049h) on entry.
            // Without it, "terminal restored" grades a terminal that
            // was never taken.
            result.tui_entered = Some(r.stdout.contains("\u{1b}[?1049h"));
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
        // S05 seam: summarise the exported CSV through the real
        // `rustress report -i` binary path, and read back a legacy
        // 17-column fixture with known 5/3/2 counts. Neither path was
        // exercised by the pre-fix harness (which only compared the
        // summary against stdout).
        if summary.is_some() {
            if let Some(csv) =
                find_artifact(&ctx.out_dir, &format!("run_{}", ctx.trial_label), ".csv")
            {
                apply_report_i(&mut result, &ctx.binary, &csv);
            } else {
                result
                    .notes
                    .push("no exported CSV found for report -i".to_string());
            }
        }
        apply_legacy_report(&mut result, ctx);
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
    find_artifact(dir, stem_prefix, "_summary.json")
}

fn find_artifact(dir: &Path, stem_prefix: &str, suffix: &str) -> Option<std::path::PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut found: Vec<std::path::PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with(stem_prefix) && name.ends_with(suffix)
        })
        .collect();
    found.sort();
    found.pop()
}

/// Run `<binary> report -i <csv>` and parse its printed totals into the
/// result. Any failure leaves the fields `None` (the S05 grader then
/// fails the trial) and records why.
fn apply_report_i(result: &mut TrialResult, binary: &Path, csv: &Path) {
    let out = std::process::Command::new(binary)
        .args(["report", "-i", &csv.display().to_string()])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout);
            result.report_csv_total = u64_after(&text, "Total Requests:");
            result.report_csv_success = u64_after(&text, "Success:");
            result.report_csv_fail = u64_after(&text, "Failed:");
            if result.report_csv_total.is_none() {
                result
                    .notes
                    .push("report -i output had no parseable Total Requests".to_string());
            }
        }
        Ok(o) => result.notes.push(format!(
            "report -i exited {}: {}",
            o.status,
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => result.notes.push(format!("report -i spawn failed: {e}")),
    }
}

/// Legacy 17-column (pre-0.1.3 JMeter layout) fixture with known
/// counts: 5 rows, 3 successes, 2 failures. `report -i` must locate
/// `success`/`failureMessage` by header name, not position.
fn apply_legacy_report(result: &mut TrialResult, ctx: &RunCtx) {
    let fixture = ctx.out_dir.join(format!("legacy_{}.csv", ctx.trial_label));
    let body = concat!(
        "timeStamp,elapsed,label,responseCode,responseMessage,threadName,dataType,success,failureMessage,bytes,sentBytes,grpThreads,allThreads,URL,Latency,IdleTime,Connect\n",
        "1700000000000,1000,alpha,200,,user-1,text,true,,512,0,1,1,http://127.0.0.1/alpha,1100,0,3\n",
        "1700000001000,2000,beta,200,,user-2,text,true,,256,0,1,1,http://127.0.0.1/beta,2100,0,3\n",
        "1700000002000,3000,gamma,500,boom-gamma,user-3,text,false,boom-gamma,128,0,1,1,http://127.0.0.1/gamma,3100,0,3\n",
        "1700000003000,4000,delta,429,boom-delta,user-4,text,false,boom-delta,129,0,1,1,http://127.0.0.1/delta,4100,0,3\n",
        "1700000004000,5000,epsilon,200,,user-5,text,true,,999,0,1,1,http://127.0.0.1/epsilon,5100,0,3\n",
    );
    if std::fs::write(&fixture, body).is_err() {
        result.legacy_csv_ok = Some(false);
        result
            .notes
            .push("could not write legacy CSV fixture".to_string());
        return;
    }
    let mut probe = TrialResult::new(ctx);
    apply_report_i(&mut probe, &ctx.binary, &fixture);
    result.legacy_csv_ok = Some(
        probe.report_csv_total == Some(5)
            && probe.report_csv_success == Some(3)
            && probe.report_csv_fail == Some(2),
    );
    if result.legacy_csv_ok != Some(true) {
        result.notes.push(format!(
            "legacy CSV report -i read total={:?} success={:?} failed={:?} (want 5/3/2)",
            probe.report_csv_total, probe.report_csv_success, probe.report_csv_fail
        ));
    }
}
