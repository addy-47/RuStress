//! k6 adapter (verified against k6 v2.4.0 `--help` and a live run):
//! generates a threshold-free script per scenario and runs
//! `k6 run --summary-export <file> --new-machine-readable-summary`.
//! Requests/bytes come from the machine-readable summary; percentiles
//! come from the stdout trend line, because the export's trend values
//! leave p50/p99 null on this k6 version (p95 present). Bytes are k6's
//! `data_received`, which includes headers — recorded as `wire`, never
//! compared against the oracle's body-only counter.
//!
//! Workload parity (eval RULES §7): rate scenarios use the true
//! open-loop `constant-arrival-rate` executor, with
//! `preAllocatedVUs`/`maxVUs` equal to the scenario's explicit
//! concurrency cap when it has one (never a silent closed-loop
//! substitution). Per-request timeout and think time are script options.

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
        result.bytes_definition = Some("wire".to_string());
        let script = ctx.out_dir.join(format!("k6_{}.js", ctx.trial_label));
        let summary = ctx
            .out_dir
            .join(format!("k6_{}_summary.json", ctx.trial_label));
        let (source, notes) = build_script(ctx);
        result.notes.extend(notes);
        if std::fs::write(&script, source).is_err() {
            result.status = "spawn-failed".to_string();
            result.notes.push("could not write k6 script".to_string());
            return result;
        }

        let args: Vec<String> = vec![
            "run".to_string(),
            "--no-usage-report".to_string(),
            "--summary-trend-stats".to_string(),
            "p(50),p(95),p(99),avg,max".to_string(),
            "--summary-export".to_string(),
            summary.display().to_string(),
            "--new-machine-readable-summary".to_string(),
            script.display().to_string(),
        ];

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

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

/// The generated k6 script plus notes about anything the harness had to
/// derive or could not express.
fn build_script(ctx: &RunCtx) -> (String, Vec<String>) {
    let mut notes = Vec::new();
    let mut params_parts: Vec<String> = Vec::new();
    if let Some(t) = ctx.request_timeout_secs {
        params_parts.push(format!("timeout: \"{t}s\""));
    }
    let mut header_pairs: Vec<String> = Vec::new();
    for h in &ctx.headers {
        if h.contains("{{") {
            notes.push(format!(
                "k6 cannot render the templated header '{h}'; omitted from the script"
            ));
            continue;
        }
        if let Some((k, v)) = h.split_once(':') {
            header_pairs.push(format!("{}: {}", json_str(k.trim()), json_str(v.trim())));
        }
    }
    if !header_pairs.is_empty() {
        params_parts.push(format!("headers: {{ {} }}", header_pairs.join(", ")));
    }
    let params = format!("{{ {} }}", params_parts.join(", "));

    let request = match &ctx.body_file {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(content) => format!("http.post(url, {}, params)", json_str(&content)),
            Err(e) => {
                notes.push(format!("k6 could not read body file: {e}; sent GET"));
                "http.get(url, params)".to_string()
            }
        },
        None => "http.get(url, params)".to_string(),
    };
    let think = match ctx.think_time_ms {
        Some(ms) => format!(" sleep({});", ms as f64 / 1000.0),
        None => String::new(),
    };

    let scenario = if let Some(rate) = ctx.rate {
        let vus = match ctx.max_concurrency {
            Some(cap) => cap,
            None => {
                let derived = rate.clamp(10, 500);
                notes.push(format!(
                    "k6 VU pool derived (no explicit cap in this scenario): preAllocatedVUs=maxVUs={derived}"
                ));
                derived
            }
        };
        format!(
            "executor: \"constant-arrival-rate\", rate: {rate}, timeUnit: \"1s\", duration: \"{}s\", preAllocatedVUs: {vus}, maxVUs: {vus}, gracefulStop: \"5s\"",
            ctx.duration_secs
        )
    } else {
        let vus = ctx.users.or(ctx.max_concurrency).unwrap_or(50);
        format!(
            "executor: \"constant-vus\", vus: {vus}, duration: \"{}s\", gracefulStop: \"5s\"",
            ctx.duration_secs
        )
    };

    let sleep_import = if think.is_empty() {
        ""
    } else {
        "import { sleep } from \"k6\";\n"
    };
    let source = format!(
        "import http from \"k6/http\";\n{sleep_import}const url = {};\nconst params = {params};\nexport const options = {{ scenarios: {{ main: {{ {scenario} }} }} }};\nexport default function () {{ {request};{think} }}\n",
        json_str(&ctx.url)
    );
    (source, notes)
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
            r.latency_source = Some("end-to-end".to_string());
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
            "dropped_iterations" => {
                // constant-arrival-rate sheds iterations when maxVUs is
                // exhausted: the tool's own dropped counter.
                r.dropped = values.and_then(|x| x.get("count")).and_then(|x| x.as_u64());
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
                if r.p50_ms.is_some() && r.latency_source.is_none() {
                    r.latency_source = Some("end-to-end".to_string());
                }
            }
            _ => {}
        }
    }
    r.notes.push(
        "k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported"
            .to_string(),
    );
}
