//! rustress adapter: works for any rustress binary (published baseline,
//! HEAD, future). Primary parse is the `<prefix>_<ts>_summary.json`
//! artifact; stdout summary parsing is the fallback. Both summary
//! schemas are understood: schema v2 (`*_service_ms` + `*_latency_ms`,
//! `task_panics`, `abandoned_at_drain`) and schema v1 / legacy 0.1.3
//! (`p50_us`-style service percentiles only, no end-to-end latency).
//! Every missing field stays `None`; a legacy summary never has service
//! time promoted into the latency column silently.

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
        result.bytes_definition = Some("body".to_string());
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
            // Workload parity: keep idle sockets at the concurrency window.
            // The 64-idle default closes and re-dials whenever a scenario
            // runs wider (S15: 512), which competitors do not do. Guard on
            // the binary so an older baseline without the flag still runs.
            if super::supports_flag(&ctx.binary, "--pool-max-idle-per-host") {
                args.push("--pool-max-idle-per-host".to_string());
                args.push(mc.to_string());
            }
        }
        if let Some(t) = ctx.request_timeout_secs {
            args.push("--timeout".to_string());
            args.push(t.to_string());
        }
        if let Some(body) = &ctx.body_file {
            args.push("--body".to_string());
            args.push(format!("@{}", body.display()));
        }
        // Optional flags the harness asks for. The binary's own `--help`
        // decides whether each flag exists: the published 0.1.3 baseline
        // has no --cacert/--insecure/--http2, so its trial is a named skip,
        // never a silent verification failure or pass.
        let extras = super::adapter_extras();
        if extras.http2 {
            if super::supports_flag(&ctx.binary, "--http2") {
                args.push("--http2".to_string());
            } else {
                return TrialResult::skipped(
                    ctx,
                    "skipped-unverified",
                    "binary has no --http2; cannot enable HTTP/2 option",
                );
            }
        }
        // TLS trust for the harness-owned HTTPS oracle.
        if ctx.url.starts_with("https://") {
            let insecure = extras.insecure;
            let ca = extras.ca_cert.clone();
            if insecure {
                if super::supports_flag(&ctx.binary, "--insecure") {
                    args.push("--insecure".to_string());
                } else {
                    return TrialResult::skipped(
                        ctx,
                        "skipped-unverified",
                        "binary has no --insecure; cannot skip dev-oracle TLS verification",
                    );
                }
            } else if let Some(ca) = ca {
                if super::supports_flag(&ctx.binary, "--cacert") {
                    args.push("--cacert".to_string());
                    args.push(ca.display().to_string());
                } else {
                    return TrialResult::skipped(
                        ctx,
                        "skipped-unverified",
                        "binary has no --cacert; cannot trust the local dev TLS oracle CA",
                    );
                }
            }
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
    /// The stdout summary prints service time only; the legacy 0.1.2/0.1.3
    /// "Latency" label was service time under another name.
    p50_service_ms: Option<f64>,
    p95_service_ms: Option<f64>,
    p99_service_ms: Option<f64>,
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
        p50_service_ms: number_after(text, "P50 Service Time:")
            .or_else(|| number_after(text, "P50 Latency:")),
        p95_service_ms: number_after(text, "P95 Service Time:")
            .or_else(|| number_after(text, "P95 Latency:")),
        p99_service_ms: number_after(text, "P99 Service Time:")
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
    r.service_p50_ms = p.p50_service_ms;
    r.service_p95_ms = p.p95_service_ms;
    r.service_p99_ms = p.p99_service_ms;
    // Stdout exposes service time only; keep it as the fallback percentile
    // but label it so no Compare table reads it as end-to-end latency.
    r.p50_ms = p.p50_service_ms;
    r.p95_ms = p.p95_service_ms;
    r.p99_ms = p.p99_service_ms;
    if p.p50_service_ms.is_some() {
        r.latency_source = Some("service-legacy".to_string());
    }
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
    match v.get("schema_version").and_then(|x| x.as_u64()) {
        Some(2) => apply_summary_v2(r, &v, stdout),
        _ => apply_summary_v1(r, &v, stdout),
    }
}

/// Schema v2 (current): explicit `_service_ms` and `_latency_ms`
/// vocabularies plus panic/abandon counters. End-to-end latency is the
/// primary percentile; service time is kept in its own fields.
fn apply_summary_v2(r: &mut TrialResult, v: &serde_json::Value, stdout: &StdoutParse) {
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
    r.task_panics = get_u64("task_panics");
    r.abandoned_at_drain = get_u64("abandoned_at_drain");
    r.service_p50_ms = get_f64("p50_service_ms").or(stdout.p50_service_ms);
    r.service_p95_ms = get_f64("p95_service_ms").or(stdout.p95_service_ms);
    r.service_p99_ms = get_f64("p99_service_ms").or(stdout.p99_service_ms);
    // Grader-facing primary stays the canonical summary percentile
    // (service time); end-to-end latency is carried separately for the
    // Compare tables.
    r.p50_ms = r.service_p50_ms;
    r.p95_ms = r.service_p95_ms;
    r.p99_ms = r.service_p99_ms;
    r.latency_p50_ms = get_f64("p50_latency_ms");
    r.latency_p95_ms = get_f64("p95_latency_ms");
    r.latency_p99_ms = get_f64("p99_latency_ms");
    r.latency_source = Some(
        if r.latency_p50_ms.is_some() {
            "end-to-end"
        } else {
            "service-legacy"
        }
        .to_string(),
    );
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
    if let Some(panics) = r.task_panics
        && panics > 0
    {
        r.notes.push(format!(
            "schema v2 reports task_panics={panics}: panicked tasks are never recorded, totals undercount"
        ));
    }
    if let Some(abandoned) = r.abandoned_at_drain
        && abandoned > 0
    {
        r.notes.push(format!(
            "schema v2 reports abandoned_at_drain={abandoned}: drain backstop expired, totals frozen"
        ));
    }
}

/// Schema v1 / legacy (published 0.1.3 and older): `p50_us`-style fields
/// are *service* percentiles, and no end-to-end latency percentile exists.
/// Service time is recorded as service time, never promoted to latency.
fn apply_summary_v1(r: &mut TrialResult, v: &serde_json::Value, stdout: &StdoutParse) {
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
    // Percentile microseconds are service-time percentiles in schema v1.
    let us_ms = |key: &str| get_f64(key).map(|us| us / 1000.0);
    r.service_p50_ms = us_ms("p50_us").or(stdout.p50_service_ms);
    r.service_p95_ms = us_ms("p95_us").or(stdout.p95_service_ms);
    r.service_p99_ms = us_ms("p99_us").or(stdout.p99_service_ms);
    r.p50_ms = r.service_p50_ms;
    r.p95_ms = r.service_p95_ms;
    r.p99_ms = r.service_p99_ms;
    if r.p50_ms.is_some() {
        r.latency_source = Some("service-legacy".to_string());
        r.notes.push(
            "schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency"
                .to_string(),
        );
    }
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
