//! Canonical trial result and the adapter trait. Every tool — rustress
//! baseline, rustress HEAD, oha, vegeta, wrk2, k6 — is normalised into
//! `TrialResult`. Fields a tool does not report stay `None`; nothing is
//! invented. A missing competitor binary is recorded by the caller as a
//! `skipped-not-installed` result, never fabricated numbers.

pub mod k6;
pub mod oha;
pub mod rustress;
pub mod vegeta;
pub mod wrk2;

use crate::metrics;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
    time::Duration,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrialResult {
    pub scenario_id: String,
    pub pillar: u8,
    /// Side label: "baseline", "current", or the competitor tool name.
    pub side: String,
    pub tool: String,
    pub binary: Option<String>,
    pub version: Option<String>,
    /// ok | skipped-not-installed | skipped-not-applicable |
    /// skipped-unverified | timeout | spawn-failed | parse-failed
    pub status: String,
    pub requests: Option<u64>,
    pub success: Option<u64>,
    pub failures: Option<u64>,
    pub dropped: Option<u64>,
    pub bytes: Option<u64>,
    /// Primary percentiles used by the graders: the tool's canonical
    /// summary value (RuStress schema v1/v2 percentile keys are service
    /// time; competitors report end-to-end latency).
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    /// Service-time percentiles (time in flight, excludes queue wait),
    /// kept separate so a Compare table can never slot service time into
    /// the latency column. `None` when the tool does not report them.
    #[serde(default)]
    pub service_p50_ms: Option<f64>,
    #[serde(default)]
    pub service_p95_ms: Option<f64>,
    #[serde(default)]
    pub service_p99_ms: Option<f64>,
    /// End-to-end latency percentiles (queue wait + service time),
    /// reported separately from service time. Competitors' primary
    /// `p*_ms` already is end-to-end and leaves these `None`.
    #[serde(default)]
    pub latency_p50_ms: Option<f64>,
    #[serde(default)]
    pub latency_p95_ms: Option<f64>,
    #[serde(default)]
    pub latency_p99_ms: Option<f64>,
    /// Which definition `p50_ms`/`p95_ms`/`p99_ms` carry: "end-to-end"
    /// or "service-legacy" (schema v1 / stdout summary only).
    #[serde(default)]
    pub latency_source: Option<String>,
    /// Response-byte definition: "body" (comparable to the oracle's
    /// body-only counter) or "wire" (headers + body).
    #[serde(default)]
    pub bytes_definition: Option<String>,
    /// Schema-v2 counters: request tasks that panicked (their result is
    /// never recorded) and requests still in flight when the drain
    /// backstop expired.
    #[serde(default)]
    pub task_panics: Option<u64>,
    #[serde(default)]
    pub abandoned_at_drain: Option<u64>,
    pub avg_queue_wait_ms: Option<f64>,
    pub peak_rss_kb: Option<u64>,
    pub cpu_seconds: Option<f64>,
    pub max_fds: Option<u64>,
    pub exit_code: Option<i32>,
    pub wall_secs: f64,
    pub pinned: bool,
    pub signalled: bool,
    pub timed_out: bool,
    pub measurement_valid: Option<bool>,
    pub error_counts: BTreeMap<String, u64>,
    /// PTY scenarios: canonical+echo restored per `stty -a` tokens.
    pub terminal_restored: Option<bool>,
    /// Adapter internal consistency (e.g. summary totals == stdout totals).
    pub report_consistent: Option<bool>,
    /// `rustress report -i <exported.csv>` parsed totals (S05 seam).
    pub report_csv_total: Option<u64>,
    pub report_csv_success: Option<u64>,
    pub report_csv_fail: Option<u64>,
    /// `rustress report -i` over a legacy 17-column CSV fixture read
    /// back the known 5/3/2 counts.
    pub legacy_csv_ok: Option<bool>,
    /// PTY scenarios: the TUI actually entered the alternate screen
    /// (raw mode taken). A `--quiet` headless run never sets this.
    pub tui_entered: Option<bool>,
    pub artifacts: Vec<String>,
    pub notes: Vec<String>,
}

impl TrialResult {
    pub fn new(ctx: &RunCtx) -> Self {
        Self {
            scenario_id: ctx.scenario_id.clone(),
            pillar: ctx.pillar,
            side: ctx.side.clone(),
            tool: ctx.tool.clone(),
            binary: Some(ctx.binary.display().to_string()),
            version: ctx.version.clone(),
            status: "ok".to_string(),
            requests: None,
            success: None,
            failures: None,
            dropped: None,
            bytes: None,
            p50_ms: None,
            p95_ms: None,
            p99_ms: None,
            service_p50_ms: None,
            service_p95_ms: None,
            service_p99_ms: None,
            latency_p50_ms: None,
            latency_p95_ms: None,
            latency_p99_ms: None,
            latency_source: None,
            bytes_definition: None,
            task_panics: None,
            abandoned_at_drain: None,
            avg_queue_wait_ms: None,
            peak_rss_kb: None,
            cpu_seconds: None,
            max_fds: None,
            exit_code: None,
            wall_secs: 0.0,
            pinned: false,
            signalled: false,
            timed_out: false,
            measurement_valid: None,
            error_counts: BTreeMap::new(),
            terminal_restored: None,
            report_consistent: None,
            report_csv_total: None,
            report_csv_success: None,
            report_csv_fail: None,
            legacy_csv_ok: None,
            tui_entered: None,
            artifacts: Vec::new(),
            notes: Vec::new(),
        }
    }

    pub fn skipped(ctx: &RunCtx, status: &str, note: &str) -> Self {
        let mut r = Self::new(ctx);
        r.status = status.to_string();
        r.notes.push(note.to_string());
        r
    }

    pub fn apply_monitored(&mut self, run: &metrics::MonitoredRun) {
        self.wall_secs = run.wall_secs;
        self.exit_code = run.exit_code;
        self.peak_rss_kb = run.peak_rss_kb;
        self.cpu_seconds = run.cpu_seconds;
        self.max_fds = run.max_fds;
        self.pinned = run.pinned;
        self.signalled = run.signalled;
        self.timed_out = run.timed_out;
        if run.timed_out {
            self.status = "timeout".to_string();
        }
        if let Some(e) = &run.spawn_error {
            self.status = "spawn-failed".to_string();
            self.notes.push(e.clone());
        }
        if run.output_truncated {
            self.notes
                .push("tool stdout/stderr truncated at capture cap".to_string());
        }
        if !run.pinned {
            self.notes
                .push("generator unpinned (taskset unavailable or disabled)".to_string());
        }
        self.notes
            .push(format!("cpu ticks assumed USER_HZ={}", metrics::USER_HZ));
    }

    /// CPU microseconds per *successful* request. Failed attempts do
    /// no useful work for the operator; dividing by attempts flatters
    /// a failing tool (ticket 04). No successes means no figure.
    pub fn cpu_micros_per_request(&self) -> Option<f64> {
        match (self.cpu_seconds, self.success) {
            (Some(cpu), Some(succ)) if succ > 0 => Some(cpu * 1_000_000.0 / succ as f64),
            _ => None,
        }
    }

    /// The oracle counts response body bytes only. A tool that reports wire
    /// bytes (headers included) is exempted from body-only byte checks
    /// instead of being failed for a definition mismatch.
    pub fn body_bytes_comparable(&self) -> bool {
        self.bytes_definition.as_deref() != Some("wire")
    }

    /// End-to-end latency for the Compare tables, never service time.
    /// Competitors' primary percentile is already end-to-end; a tool whose
    /// primary is service time (legacy RuStress) yields `None` rather than
    /// a mislabelled value.
    pub fn e2e_p50_ms(&self) -> Option<f64> {
        self.latency_p50_ms.or_else(|| {
            (self.latency_source.as_deref() != Some("service-legacy"))
                .then_some(self.p50_ms)
                .flatten()
        })
    }

    pub fn e2e_p95_ms(&self) -> Option<f64> {
        self.latency_p95_ms.or_else(|| {
            (self.latency_source.as_deref() != Some("service-legacy"))
                .then_some(self.p95_ms)
                .flatten()
        })
    }

    pub fn e2e_p99_ms(&self) -> Option<f64> {
        self.latency_p99_ms.or_else(|| {
            (self.latency_source.as_deref() != Some("service-legacy"))
                .then_some(self.p99_ms)
                .flatten()
        })
    }
}

/// Per-trial options the adapters cannot get through `RunCtx`.
///
/// `RunCtx` is constructed exhaustively by `tests/eval_grader_test.rs`,
/// which is outside this harness's edit scope, so it cannot gain fields.
/// The harness sets these before each trial (overwriting the previous
/// trial's values); adapters read them. Default = no extras.
#[derive(Debug, Clone, Default)]
pub struct AdapterExtras {
    /// PEM CA bundle generated for the local TLS oracle (`--cacert`).
    pub ca_cert: Option<PathBuf>,
    /// Skip verification instead of trusting a CA (`--insecure`).
    pub insecure: bool,
    /// Enable the binary's HTTP/2 option (`--http2`).
    pub http2: bool,
}

static ADAPTER_EXTRAS: Mutex<Option<AdapterExtras>> = Mutex::new(None);

pub fn set_adapter_extras(extras: AdapterExtras) {
    if let Ok(mut slot) = ADAPTER_EXTRAS.lock() {
        *slot = Some(extras);
    }
}

pub fn adapter_extras() -> AdapterExtras {
    ADAPTER_EXTRAS
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_default()
}

/// True when `<binary> --help` advertises `flag`. Ground truth for optional
/// flags on older baselines (published 0.1.3 has no `--cacert`/`--insecure`).
pub fn supports_flag(binary: &Path, flag: &str) -> bool {
    Command::new(binary)
        .arg("--help")
        .output()
        .map(|out| {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            text.contains(flag)
        })
        .unwrap_or(false)
}

#[derive(Debug, Clone)]
pub struct RunCtx {
    pub scenario_id: String,
    pub pillar: u8,
    pub side: String,
    pub tool: String,
    pub binary: PathBuf,
    pub version: Option<String>,
    pub url: String,
    pub rate: Option<u64>,
    pub users: Option<u64>,
    pub think_time_ms: Option<u64>,
    pub headers: Vec<String>,
    pub duration_secs: u64,
    pub body_file: Option<PathBuf>,
    pub max_concurrency: Option<u64>,
    pub request_timeout_secs: Option<u64>,
    /// Kill the trial (SIGKILL) after this many seconds regardless.
    pub trial_timeout: Duration,
    /// Send SIGINT to the generator after this delay (signal scenarios).
    pub signal_after: Option<Duration>,
    /// Run under a script(1) PTY and probe termios (PTY scenario).
    pub pty: bool,
    pub out_dir: PathBuf,
    pub trial_label: String,
    pub pin_cpu: Option<usize>,
}

pub trait LoadToolAdapter {
    fn tool_name(&self) -> &'static str;
    fn locate(&self) -> Option<PathBuf>;
    fn version(&self, binary: &std::path::Path) -> Option<String>;
    fn run(&self, ctx: &RunCtx) -> TrialResult;
}

/// First line of `<binary> --version` (vegeta: `-version`).
pub fn tool_version(binary: &std::path::Path, version_args: &[&str]) -> Option<String> {
    let out = Command::new(binary).args(version_args).output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.to_string())
}

pub fn json_f64(v: &serde_json::Value, path: &[&str]) -> Option<f64> {
    let mut cur = v;
    for key in path {
        cur = cur.get(key)?;
    }
    cur.as_f64()
}

pub fn json_u64(v: &serde_json::Value, path: &[&str]) -> Option<u64> {
    let mut cur = v;
    for key in path {
        cur = cur.get(key)?;
    }
    cur.as_u64().or_else(|| cur.as_f64().map(|f| f as u64))
}

/// Parse the first `<number>` after `label` in a line, e.g. "P50 ...: 12.3ms".
pub fn number_after(text: &str, label: &str) -> Option<f64> {
    for line in text.lines() {
        if let Some(pos) = line.find(label) {
            let rest = &line[pos + label.len()..];
            let token: String = rest
                .trim_start_matches([' ', ':', '\t'])
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect();
            if let Ok(n) = token.parse::<f64>() {
                return Some(n);
            }
        }
    }
    None
}

pub fn u64_after(text: &str, label: &str) -> Option<u64> {
    number_after(text, label).map(|n| n as u64)
}

/// Parse a duration token like `28.96ms`, `1.2s`, `450us` to milliseconds.
pub fn duration_token_ms(token: &str) -> Option<f64> {
    let t = token.trim();
    if let Some(v) = t.strip_suffix("ms") {
        v.parse().ok()
    } else if let Some(v) = t.strip_suffix("us") {
        v.parse::<f64>().ok().map(|us| us / 1000.0)
    } else if let Some(v) = t.strip_suffix("µs") {
        v.parse::<f64>().ok().map(|us| us / 1000.0)
    } else if let Some(v) = t.strip_suffix('s') {
        v.parse::<f64>().ok().map(|s| s * 1000.0)
    } else {
        t.parse().ok()
    }
}
