//! Layer-2 eval harness entry point (`cargo bench --bench eval`).
//!
//! Usage: eval --tier smoke|full|compare [--split dev|heldout|all]
//!             [--baseline PATH] [--current PATH]
//!             [--competitors oha,vegeta,wrk2,k6]
//!             [--trials N] [--out-dir PATH]
//!             [--waiver CHECK-PREFIX]... [--insecure-tls]
//!
//! Defaults: baseline is the published 0.1.3 binary
//! (`$RUSTRESS_EVAL_BASELINE`, else `$HOME/.cargo/bin/rustress`) when it
//! exists; otherwise the baseline side is skipped with a note. Current is
//! `target/release/rustress`. Sequential runs only, alternating side order
//! per trial, one discarded warmup per scenario/side, every trial bounded
//! by a timeout. Amplification guard: refuses to run under
//! debug_assertions (meaningless timings) like the other benches.

mod adapters;
mod grader;
mod metrics;
mod report;
mod scenarios;
mod target;

use adapters::{
    LoadToolAdapter, RunCtx, k6::K6Adapter, oha::OhaAdapter, rustress::RustressAdapter,
    vegeta::VegetaAdapter, wrk2::Wrk2Adapter,
};
use report::{ReportMeta, TrialRecord};
use scenarios::{Scenario, Split, Tier};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

const DEFAULT_CURRENT: &str = "target/release/rustress";
const DEFAULT_COMPETITORS: &[&str] = &["oha", "vegeta", "wrk2", "k6"];

/// Baseline defaults to the published 0.1.3 binary, not the stale 0.1.2
/// tree install. `RUSTRESS_EVAL_BASELINE` overrides; a missing path skips
/// the baseline side with a note, never silently.
fn default_baseline() -> PathBuf {
    if let Some(p) = std::env::var_os("RUSTRESS_EVAL_BASELINE") {
        return PathBuf::from(p);
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".cargo/bin/rustress"))
        .unwrap_or_else(|| PathBuf::from("rustress"))
}

#[derive(Debug, Clone)]
enum SideKind {
    Rustress { path: PathBuf },
    Competitor { tool: &'static str },
}

#[derive(Debug, Clone)]
struct Side {
    label: String,
    kind: SideKind,
}

struct Cli {
    tier: Tier,
    split: Option<Split>,
    baseline: Option<PathBuf>,
    baseline_explicit: bool,
    current: PathBuf,
    competitors: Vec<&'static str>,
    trials: usize,
    out_dir: Option<PathBuf>,
    /// Check-name prefixes whose FAIL does not block the ship gate.
    waivers: Vec<String>,
    /// Pass `--insecure` instead of `--cacert` for the HTTPS oracle.
    insecure_tls: bool,
}

fn parse_cli() -> anyhow::Result<Cli> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut tier = Tier::Smoke;
    let mut split: Option<Split> = None;
    let mut baseline = default_baseline();
    let mut baseline_explicit = false;
    let mut current = PathBuf::from(DEFAULT_CURRENT);
    let mut competitors: Vec<&'static str> = Vec::new();
    let mut trials: Option<usize> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut waivers: Vec<String> = Vec::new();
    let mut insecure_tls = false;
    let mut i = 0;
    while i < args.len() {
        let next = |i: &mut usize| -> anyhow::Result<String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("flag {} needs a value", args[*i - 1]))
        };
        match args[i].as_str() {
            "--tier" => {
                let v = next(&mut i)?;
                tier = Tier::parse(&v)
                    .ok_or_else(|| anyhow::anyhow!("unknown tier '{v}' (smoke|full|compare)"))?;
            }
            "--split" => {
                let v = next(&mut i)?;
                if v == "all" {
                    split = None;
                } else {
                    split =
                        Some(Split::parse(&v).ok_or_else(|| {
                            anyhow::anyhow!("unknown split '{v}' (dev|heldout|all)")
                        })?);
                }
            }
            "--baseline" => {
                baseline = PathBuf::from(next(&mut i)?);
                baseline_explicit = true;
            }
            "--current" => {
                current = PathBuf::from(next(&mut i)?);
            }
            "--competitors" => {
                let v = next(&mut i)?;
                for name in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    let known = DEFAULT_COMPETITORS
                        .iter()
                        .find(|c| **c == name)
                        .ok_or_else(|| anyhow::anyhow!("unknown competitor '{name}'"))?;
                    competitors.push(known);
                }
            }
            "--trials" => {
                trials = Some(next(&mut i)?.parse::<usize>()?);
            }
            "--out-dir" => {
                out_dir = Some(PathBuf::from(next(&mut i)?));
            }
            "--waiver" => {
                waivers.push(next(&mut i)?);
            }
            "--insecure-tls" => {
                insecure_tls = true;
            }
            // cargo injects `--bench` after our args when run via cargo.
            "--bench" | "--test" => {}
            other => anyhow::bail!("unexpected argument '{other}'"),
        }
        i += 1;
    }
    if tier == Tier::Compare && competitors.is_empty() {
        competitors = DEFAULT_COMPETITORS.to_vec();
    }
    Ok(Cli {
        tier,
        split,
        baseline: Some(baseline),
        baseline_explicit,
        current,
        competitors,
        trials: trials.unwrap_or_else(|| tier.default_trials()),
        out_dir,
        waivers,
        insecure_tls,
    })
}

/// Preflight check: when evaluating the in-tree release binary, confirm its
/// `--version` matches this crate's `CARGO_PKG_VERSION` so a stale binary is
/// never benchmarked silently.
fn check_current_version_parity(
    current_abs: &Path,
    default_current_abs: &Path,
    current_version: Option<&str>,
    expected_version: &str,
) -> anyhow::Result<()> {
    let same_path = match (
        current_abs.canonicalize(),
        default_current_abs.canonicalize(),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => current_abs == default_current_abs,
    };
    if !same_path {
        return Ok(());
    }
    let Some(ver) = current_version else {
        anyhow::bail!(
            "in-tree release binary {} missing or failed `--version`; rebuild with `./scripts/safe-cargo.sh build --release`",
            current_abs.display()
        );
    };
    let matches_version = ver.split_whitespace().any(|tok| tok == expected_version);
    anyhow::ensure!(
        matches_version,
        "stale in-tree release binary {}: `--version` reported '{ver}', expected '{expected_version}'. Rebuild with `./scripts/safe-cargo.sh build --release`.",
        current_abs.display()
    );
    Ok(())
}

/// Workload parity is a registry invariant, not a per-adapter hope:
/// every Compare scenario must name an explicit concurrency cap and
/// request timeout (eval RULES §7.2).
fn check_compare_parity() -> anyhow::Result<()> {
    for sc in scenarios::SCENARIOS
        .iter()
        .filter(|s| s.in_tier(Tier::Compare))
    {
        anyhow::ensure!(
            sc.max_concurrency.is_some(),
            "Compare scenario {} {} has no explicit concurrency cap",
            sc.id,
            sc.name
        );
        anyhow::ensure!(
            sc.request_timeout_secs.is_some(),
            "Compare scenario {} {} has no explicit request timeout",
            sc.id,
            sc.name
        );
    }
    Ok(())
}

fn adapter_for(kind: &SideKind) -> Box<dyn LoadToolAdapter + Send> {
    match kind {
        SideKind::Rustress { .. } => Box::new(RustressAdapter),
        SideKind::Competitor { tool } => match *tool {
            "oha" => Box::new(OhaAdapter),
            "vegeta" => Box::new(VegetaAdapter),
            "wrk2" => Box::new(Wrk2Adapter),
            "k6" => Box::new(K6Adapter),
            other => panic!("unknown competitor adapter: {other}"),
        },
    }
}

fn locate_side(kind: &SideKind) -> Option<PathBuf> {
    match kind {
        SideKind::Rustress { path, .. } => path.is_file().then(|| path.clone()),
        SideKind::Competitor { tool } => metrics::which(tool),
    }
}

/// `(generator, oracle)` pin plan for this host (eval card):
/// generator on the last CPU, oracle on the second-to-last.
fn pin_plan() -> (Option<usize>, Option<usize>) {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    metrics::pin_plan(cpus, metrics::taskset_available())
}

fn trial_timeout(scenario: &Scenario) -> Duration {
    // Natural duration plus drain/startup grace; signal scenarios are
    // bounded by signal time plus the same grace.
    let base = if scenario.signal_after_secs.is_some() && !scenario.pty {
        scenario.signal_after_secs.unwrap_or(1) + 10
    } else {
        scenario.duration_secs + 15
    };
    Duration::from_secs(base.max(20))
}

#[allow(clippy::too_many_arguments)]
async fn run_one(
    scenario: &'static Scenario,
    side: &Side,
    binary: &Path,
    version: Option<String>,
    body_file: Option<PathBuf>,
    out_dir: &Path,
    trial_label: &str,
    pin: Option<usize>,
    oracle_pin: Option<usize>,
    insecure_tls: bool,
) -> TrialRecord {
    let server = match target::OracleServer::start(oracle_pin).await {
        Ok(s) => s,
        Err(e) => {
            let ctx = make_ctx(
                scenario,
                side,
                binary,
                version,
                String::new(),
                body_file,
                out_dir,
                trial_label,
                pin,
            );
            let mut result = adapters::TrialResult::skipped(
                &ctx,
                "skipped-unverified",
                &format!("oracle start failed: {e}"),
            );
            result.status = "spawn-failed".to_string();
            let oracle = Default::default();
            let grades = grader::grade(scenario, &result, &oracle);
            return TrialRecord {
                result,
                oracle,
                grades,
            };
        }
    };
    // HTTPS scenarios run against a local dev TLS terminator in front of
    // the same oracle. Missing host tools are a named skip, never a pass.
    let mut extras = adapters::AdapterExtras {
        http2: scenario.http2,
        ..Default::default()
    };
    let tls = if scenario.https {
        match target::TlsFront::start(server.addr()) {
            Ok(front) => {
                extras.ca_cert = Some(front.ca_cert.clone());
                extras.insecure = insecure_tls;
                Some(front)
            }
            Err(e) => {
                let ctx = make_ctx(
                    scenario,
                    side,
                    binary,
                    version,
                    String::new(),
                    body_file,
                    out_dir,
                    trial_label,
                    pin,
                );
                let mut result = adapters::TrialResult::skipped(
                    &ctx,
                    "skipped-unverified",
                    &format!("no TLS oracle: {e}"),
                );
                result.status = "skipped-unverified".to_string();
                let oracle = Default::default();
                let grades = grader::grade(scenario, &result, &oracle);
                server.shutdown();
                return TrialRecord {
                    result,
                    oracle,
                    grades,
                };
            }
        }
    } else {
        None
    };
    // The TLS terminator lives until this trial function returns (Drop
    // kills socat); only its URL is needed here.
    let base_url = match &tls {
        Some(front) => front.base_url.clone(),
        None => server.base_url.clone(),
    };
    let full_url = format!("{base_url}{}", scenario.path);
    // RunCtx cannot carry these (pinned by the grader test's exhaustive
    // literal), so they go through the adapter extras store, reset per
    // trial so a prior HTTPS trial cannot leak trust into this one.
    adapters::set_adapter_extras(extras);
    let ctx = make_ctx(
        scenario,
        side,
        binary,
        version,
        full_url,
        body_file,
        out_dir,
        trial_label,
        pin,
    );
    let adapter = adapter_for(&side.kind);
    debug_assert_eq!(adapter.tool_name(), ctx.tool);
    let ctx_inner = ctx.clone();
    let result = tokio::task::spawn_blocking(move || adapter.run(&ctx_inner))
        .await
        .unwrap_or_else(|e| {
            let mut r = adapters::TrialResult::new(&ctx);
            r.status = "spawn-failed".to_string();
            r.notes.push(format!("adapter task panicked: {e}"));
            r
        });
    let oracle = server.snapshot().await;
    server.shutdown();
    let grades = grader::grade(scenario, &result, &oracle);
    TrialRecord {
        result,
        oracle,
        grades,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_ctx(
    scenario: &Scenario,
    side: &Side,
    binary: &Path,
    version: Option<String>,
    url: String,
    body_file: Option<PathBuf>,
    out_dir: &Path,
    trial_label: &str,
    pin: Option<usize>,
) -> RunCtx {
    RunCtx {
        scenario_id: scenario.id.to_string(),
        pillar: scenario.pillar,
        side: side.label.clone(),
        tool: match &side.kind {
            SideKind::Rustress { .. } => "rustress".to_string(),
            SideKind::Competitor { tool } => tool.to_string(),
        },
        binary: binary.to_path_buf(),
        version,
        url,
        rate: scenario.rate,
        users: scenario.users,
        think_time_ms: scenario.think_time_ms,
        headers: scenario.headers.iter().map(|s| s.to_string()).collect(),
        duration_secs: scenario.duration_secs,
        body_file,
        max_concurrency: scenario.max_concurrency,
        request_timeout_secs: scenario.request_timeout_secs,
        trial_timeout: trial_timeout(scenario),
        signal_after: scenario.signal_after_secs.map(Duration::from_secs),
        pty: scenario.pty,
        out_dir: out_dir.to_path_buf(),
        trial_label: trial_label.to_string(),
        pin_cpu: pin,
    }
}

fn body_file_for(scenario: &Scenario, out_dir: &Path) -> anyhow::Result<Option<PathBuf>> {
    match scenario.body_bytes {
        Some(n) => {
            let path = out_dir.join(format!("body_{}b.bin", scenario.id));
            if !path.exists() {
                if scenario.template_body {
                    // One {{ uuid() }} token + padding: the runner's
                    // per-request templating path renders a fresh UUID
                    // per request (S17). Competitors receive the same
                    // file statically; S17 is rustress-only (Full tier).
                    let token = "{{ uuid() }}";
                    let mut content = Vec::with_capacity(n);
                    content.extend_from_slice(token.as_bytes());
                    content.resize(n, b'x');
                    std::fs::write(&path, content)?;
                } else {
                    std::fs::write(&path, vec![b'x'; n])?;
                }
            }
            Ok(Some(path))
        }
        None => Ok(None),
    }
}

#[tokio::main(flavor = "multi_thread")]
async fn main() -> anyhow::Result<()> {
    if cfg!(debug_assertions) {
        // Declining (exit 0) is what keeps `cargo test --all-targets`
        // correct: it includes bench targets, and with harness = false
        // this main is the test entry point. See hot_path_bench.
        eprintln!("eval harness is release-only. Run `cargo bench --bench eval -- --tier smoke`.");
        return Ok(());
    }
    let cli = parse_cli()?;
    check_compare_parity()?;
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let out_root = cli
        .out_dir
        .clone()
        .unwrap_or_else(|| manifest.join("target/eval"));
    let out_dir = out_root.join(&ts);
    std::fs::create_dir_all(&out_dir)?;
    let jsonl_path = out_dir.join("trials.jsonl");
    let (pin, oracle_pin) = pin_plan();
    // D13: the harness main thread must not share the oracle's CPU.
    let cpu_count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(0);
    let harness_cpu = metrics::harness_pin(cpu_count, oracle_pin);
    let harness_pinned_cpu = harness_cpu.filter(|cpu| metrics::pin_current_thread(*cpu));

    let mut notes: Vec<String> = Vec::new();
    let mut sides: Vec<Side> = Vec::new();
    let current_abs = if cli.current.is_absolute() {
        cli.current.clone()
    } else {
        manifest.join(&cli.current)
    };
    let mut baseline_version = None;
    let mut baseline_path_used: Option<String> = None;

    let include_baseline = cli.tier != Tier::Compare || cli.baseline_explicit;
    if include_baseline && let Some(bp) = &cli.baseline {
        if bp.is_file() {
            let adapter = RustressAdapter;
            baseline_version = adapter.version(bp);
            baseline_path_used = Some(bp.display().to_string());
            sides.push(Side {
                label: "baseline".to_string(),
                kind: SideKind::Rustress { path: bp.clone() },
            });
        } else {
            notes.push(format!(
                "baseline binary not found at {} — baseline side skipped",
                bp.display()
            ));
        }
    }
    let current_version = RustressAdapter.version(&current_abs);
    check_current_version_parity(
        &current_abs,
        &manifest.join(DEFAULT_CURRENT),
        current_version.as_deref(),
        env!("CARGO_PKG_VERSION"),
    )?;
    sides.push(Side {
        label: "current".to_string(),
        kind: SideKind::Rustress {
            path: current_abs.clone(),
        },
    });

    let mut competitor_versions: BTreeMap<String, Option<String>> = BTreeMap::new();
    if cli.tier == Tier::Compare {
        for tool in &cli.competitors {
            let adapter = adapter_for(&SideKind::Competitor { tool });
            let located = adapter.locate();
            let version = located.as_ref().and_then(|p| adapter.version(p));
            competitor_versions.insert(tool.to_string(), version.clone());
            if located.is_none() {
                notes.push(format!(
                    "competitor {tool} not installed — recorded skipped-not-installed"
                ));
            }
            sides.push(Side {
                label: tool.to_string(),
                kind: SideKind::Competitor { tool },
            });
        }
    }

    // PTY scenarios are rustress-only; HTTPS scenarios run against the
    // local dev TLS oracle when socat+openssl exist (named skip otherwise).
    let scenarios: Vec<&'static Scenario> = scenarios::SCENARIOS
        .iter()
        .filter(|s| s.in_tier(cli.tier) && s.split.matches(cli.split))
        .collect();
    if scenarios.iter().any(|s| s.pty) {
        notes.push("S06 PTY probe runs the real TUI (no --quiet) under script(1) with SIGINT to the binary pid; grader requires alternate-screen entry, exit 130, and termios restore".to_string());
    }

    // Resolve binaries/versions once per side.
    let resolved: Vec<(Side, Option<PathBuf>, Option<String>)> = sides
        .iter()
        .map(|side| {
            let binary = locate_side(&side.kind);
            let version = binary.as_ref().and_then(|p| {
                let a = adapter_for(&side.kind);
                a.version(p)
            });
            (side.clone(), binary, version)
        })
        .collect();

    let mut records: Vec<TrialRecord> = Vec::new();
    for scenario in &scenarios {
        let body_file = body_file_for(scenario, &out_dir)?;
        // Warmup: one untimed run per side, discarded.
        for (side, binary, version) in &resolved {
            let applicable = applicable(scenario, side);
            if !applicable {
                continue;
            }
            let Some(binary) = binary else { continue };
            let warmup = run_one(
                scenario,
                side,
                binary,
                version.clone(),
                body_file.clone(),
                &out_dir,
                &format!("{}_warmup_{}", scenario.id, side.label),
                pin,
                oracle_pin,
                cli.insecure_tls,
            )
            .await;
            println!(
                "warmup discarded: {} {} (req={:?} status={})",
                scenario.id, side.label, warmup.result.requests, warmup.result.status
            );
        }

        for trial in 0..cli.trials {
            // Alternating side order per trial.
            let mut order: Vec<&(Side, Option<PathBuf>, Option<String>)> =
                resolved.iter().collect();
            if trial % 2 == 1 {
                order.reverse();
            }
            for (side, binary, version) in order {
                let label = format!("{}_{}_t{}", scenario.id, side.label, trial);
                if !applicable(scenario, side) {
                    let record = skipped_record(
                        scenario,
                        side,
                        "skipped-not-applicable",
                        "scenario is rustress-only (PTY probe)",
                        binary.clone(),
                        version.clone(),
                        &out_dir,
                        &label,
                        pin,
                    );
                    report::append_jsonl(&jsonl_path, &record)?;
                    records.push(record);
                    continue;
                }
                let Some(binary) = binary else {
                    let record = skipped_record(
                        scenario,
                        side,
                        "skipped-not-installed",
                        "binary not found via PATH/tool dirs",
                        None,
                        None,
                        &out_dir,
                        &label,
                        pin,
                    );
                    report::append_jsonl(&jsonl_path, &record)?;
                    records.push(record);
                    println!("{label}: skipped-not-installed");
                    continue;
                };
                let record = run_one(
                    scenario,
                    side,
                    binary,
                    version.clone(),
                    body_file.clone(),
                    &out_dir,
                    &label,
                    pin,
                    oracle_pin,
                    cli.insecure_tls,
                )
                .await;
                println!(
                    "{}: status={} req={:?} p50={:?} p99={:?} dropped={:?} exit={:?} wall={:.1}s grades={}",
                    label,
                    record.result.status,
                    record.result.requests,
                    record.result.p50_ms.map(|v| (v * 10.0).round() / 10.0),
                    record.result.p99_ms.map(|v| (v * 10.0).round() / 10.0),
                    record.result.dropped,
                    record.result.exit_code,
                    record.result.wall_secs,
                    record
                        .grades
                        .iter()
                        .map(|g| if g.pass { "P" } else { "F" })
                        .collect::<String>()
                );
                report::append_jsonl(&jsonl_path, &record)?;
                records.push(record);
            }
        }
    }

    let kernel = std::process::Command::new("uname")
        .arg("-sr")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    if !cli.waivers.is_empty() {
        notes.push(format!(
            "ship-gate waivers recorded: {}",
            cli.waivers.join(", ")
        ));
    }
    let meta = ReportMeta {
        tier: cli.tier.name().to_string(),
        split: match cli.split {
            Some(s) => s.name().to_string(),
            None => "all".to_string(),
        },
        trials: cli.trials,
        host: format!("- Kernel detail: {kernel}; CPUs (available_parallelism): {cpu_count}\n"),
        kernel,
        cpu_count,
        generator_pinned: pin.is_some(),
        generator_cpu: pin,
        oracle_cpu: oracle_pin,
        harness_cpu,
        harness_pinned_cpu,
        baseline_path: baseline_path_used,
        baseline_version,
        current_path: current_abs.display().to_string(),
        current_version,
        competitor_versions,
        notes,
        jsonl_path: jsonl_path.display().to_string(),
        waivers: cli.waivers.clone(),
    };
    let report_path = manifest.join("docs/eval/report.md");
    report::write_report(&records, &scenarios, &meta, &report_path)?;
    println!("wrote {} ({} trials)", report_path.display(), records.len());
    println!("raw JSONL: {}", jsonl_path.display());
    // Ship gate enforcement (eval card): smoke/full runs exit nonzero
    // when a current-side contract fails OR the campaign has no evidence
    // (UNVERIFIED: zero timed current trials / zero evaluable baseline
    // regressions). The report above is already written; compare runs stay
    // exploratory and always exit 0 here.
    let scope = report::GateScope {
        blocking: cli.tier != Tier::Compare,
    };
    let (lines, blocked) = if cli.waivers.is_empty() {
        report::ship_gate_verdict_scoped(&records, &scenarios, scope)
    } else {
        report::ship_gate_verdict_scoped_with_waivers(&records, &scenarios, scope, &cli.waivers)
    };
    if blocked && cli.tier != Tier::Compare {
        eprintln!(
            "ship gate {} for current side (see report.md Ship gate section)",
            report::ship_verdict_label(&lines, blocked)
        );
        std::process::exit(1);
    }
    Ok(())
}

fn applicable(scenario: &Scenario, side: &Side) -> bool {
    // The PTY probe drives rustress under script(1); competitors have no
    // equivalent terminal-restore surface here.
    if scenario.pty {
        matches!(side.kind, SideKind::Rustress { .. })
    } else {
        true
    }
}

#[allow(clippy::too_many_arguments)]
fn skipped_record(
    scenario: &Scenario,
    side: &Side,
    status: &str,
    note: &str,
    binary: Option<PathBuf>,
    version: Option<String>,
    out_dir: &Path,
    label: &str,
    pin: Option<usize>,
) -> TrialRecord {
    let ctx = RunCtx {
        scenario_id: scenario.id.to_string(),
        pillar: scenario.pillar,
        side: side.label.clone(),
        tool: match &side.kind {
            SideKind::Rustress { .. } => "rustress".to_string(),
            SideKind::Competitor { tool } => tool.to_string(),
        },
        binary: binary.unwrap_or_default(),
        version,
        url: String::new(),
        rate: scenario.rate,
        users: scenario.users,
        think_time_ms: scenario.think_time_ms,
        headers: scenario.headers.iter().map(|s| s.to_string()).collect(),
        duration_secs: scenario.duration_secs,
        body_file: None,
        max_concurrency: scenario.max_concurrency,
        request_timeout_secs: scenario.request_timeout_secs,
        trial_timeout: trial_timeout(scenario),
        signal_after: scenario.signal_after_secs.map(Duration::from_secs),
        pty: scenario.pty,
        out_dir: out_dir.to_path_buf(),
        trial_label: label.to_string(),
        pin_cpu: pin,
    };
    let result = adapters::TrialResult::skipped(&ctx, status, note);
    let oracle = Default::default();
    let grades = grader::grade(scenario, &result, &oracle);
    TrialRecord {
        result,
        oracle,
        grades,
    }
}
