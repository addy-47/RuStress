//! k6 adapter (verified against k6 v2.4.0 `--help` and a live run):
//! generates a threshold-free script per scenario and runs
//! `k6 run --summary-export <file> --new-machine-readable-summary`.
//! Requests/bytes come from the machine-readable summary; percentiles
//! come from the stdout trend line, because the export's trend values
//! leave p50/p99 null on this k6 version (p95 present). Bytes are k6's
//! `data_received`, which includes headers — noted, not hidden.

use super::{LoadToolAdapter, RunCtx, TrialResult, duration_token_ms, tool_version};
use crate::metrics;
use std::path::Path;

pub struct K6Adapter;

impl LoadToolAdapter for K6Adapter {
    fn tool_name(&self) -> &'static str {
        "k6"
    }
    fn locate(&self) -> Option<std::path::PathBuf> {
        metrics::which("k6")
    }
    fn version(&self, binary: &Path) -> Option<String> {
        tool_version(binary, &["--version"])
    }
    fn run(&self, ctx: &RunCtx) -> TrialResult {
        let mut result = TrialResult::new(ctx);
        let script = ctx.out_dir.join(format!("k6_{}.js", ctx.trial_label));
        let summary = ctx
            .out_dir
            .join(format!("k6_{}_summary.json", ctx.trial_label));
        let body_expr = match &ctx.body_file {
            Some(path) => match std::fs::read_to_string(path) {
                Ok(content) => format!(
                    "http.post(url, {})",
                    serde_json::to_string(&content).unwrap_or_else(|_| "\"\"".to_string())
                ),
                Err(_) => "http.get(url)".to_string(),
            },
            None => "http.get(url)".to_string(),
        };
        let source = format!(
            "import http from \"k6/http\";\nconst url = {};\nexport default function () {{ {} }}\n",
            serde_json::to_string(&ctx.url).unwrap_or_else(|_| "\"\"".to_string()),
            body_expr
        );
        if std::fs::write(&script, source).is_err() {
            result.status = "spawn-failed".to_string();
            result.notes.push("could not write k6 script".to_string());
            return result;
        }

        let mut args: Vec<String> = vec![
            "run".to_string(),
            "--no-usage-report".to_string(),
            "--summary-trend-stats".to_string(),
            "p(50),p(95),p(99),avg,max".to_string(),
            "--summary-export".to_string(),
            summary.display().to_string(),
            "--new-machine-readable-summary".to_string(),
            "--vus".to_string(),
            ctx.users.unwrap_or(50).to_string(),
            "--duration".to_string(),
            format!("{}s", ctx.duration_secs),
        ];
        if let Some(rate) = ctx.rate {
            args.push("--rps".to_string());
            args.push(rate.to_string());
            result.notes.push(
                "k6 uses --vus/--rps ceiling (not constant-arrival-rate open-loop executor); arrival rate may undershoot under high latency"
                    .to_string(),
            );
        }
        if ctx.request_timeout_secs.is_some() {
            result.notes.push(
                "k6 adapter does not set a per-request timeout (script-level option not generated)"
                    .to_string(),
            );
        }
        if ctx.think_time_ms.is_some() {
            result.notes.push(
                "k6 adapter does not generate think time (sleep) between iterations".to_string(),
            );
        }
        if !ctx.headers.is_empty() {
            result
                .notes
                .push("k6 adapter does not set per-request templated headers".to_string());
        }
        args.push(script.display().to_string());

        let run = metrics::run_monitored(
            &ctx.binary.display().to_string(),
            &args,
            ctx.trial_timeout,
            ctx.pin_cpu,
            ctx.signal_after,
        );
        result.apply_monitored(&run);
        result.artifacts.push(summary.display().to_string());
        result.report_consistent = Some(summary.exists());

        parse_stdout_trend(&mut result, &run.stdout);
        match std::fs::read_to_string(&summary) {
            Ok(text) => parse_summary(&mut result, &text),
            Err(e) => {
                result.status = "parse-failed".to_string();
                result.notes.push(format!("k6 summary export missing: {e}"));
            }
        }
        result
    }
}

fn parse_stdout_trend(r: &mut TrialResult, text: &str) {
    for line in text.lines() {
        if line.contains("http_req_duration") && line.contains("p(50)=") {
            for (label, slot) in [
                ("p(50)=", &mut r.p50_ms),
                ("p(95)=", &mut r.p95_ms),
                ("p(99)=", &mut r.p99_ms),
            ] {
                if let Some(pos) = line.find(label) {
                    let tok = line[pos + label.len()..]
                        .split_whitespace()
                        .next()
                        .unwrap_or("");
                    *slot = duration_token_ms(tok);
                }
            }
            return;
        }
    }
}

fn parse_summary(r: &mut TrialResult, text: &str) {
    let v: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            r.status = "parse-failed".to_string();
            r.notes.push(format!("k6 summary JSON parse failed: {e}"));
            return;
        }
    };
    let metrics = v
        .get("results")
        .and_then(|x| x.get("metrics"))
        .and_then(|x| x.as_array());
    let Some(metrics) = metrics else {
        r.status = "parse-failed".to_string();
        r.notes
            .push("k6 summary has no results.metrics array".to_string());
        return;
    };
    for m in metrics {
        let name = m.get("name").and_then(|n| n.as_str()).unwrap_or("");
        let values = m.get("values");
        match name {
            "http_reqs" => {
                r.requests = values.and_then(|x| x.get("count")).and_then(|x| x.as_u64());
            }
            "http_req_failed" => {
                if let (Some(total), Some(rate)) = (
                    values.and_then(|x| x.get("total")).and_then(|x| x.as_u64()),
                    values.and_then(|x| x.get("rate")).and_then(|x| x.as_f64()),
                ) {
                    let fail = (rate * total as f64).round() as u64;
                    r.failures = Some(fail);
                    if let Some(req) = r.requests {
                        r.success = Some(req.saturating_sub(fail));
                    }
                }
            }
            "data_received" => {
                r.bytes = values.and_then(|x| x.get("count")).and_then(|x| x.as_u64());
            }
            "http_req_duration" if !name.contains('{') => {
                if r.p95_ms.is_none() {
                    r.p95_ms = values.and_then(|x| x.get("p95")).and_then(|x| x.as_f64());
                }
                if r.p50_ms.is_none() {
                    r.p50_ms = values.and_then(|x| x.get("med")).and_then(|x| x.as_f64());
                }
            }
            _ => {}
        }
    }
    r.notes.push(
        "k6 bytes = data_received (includes HTTP headers; not comparable to oracle body-only BytesExact); avg_queue_wait and dropped not reported"
            .to_string(),
    );
}
