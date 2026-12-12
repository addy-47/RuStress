use indicatif::{ProgressBar, ProgressStyle};
use rustress::core::config::Config;
use rustress::core::constants::{PROGRESS_UPDATE_INTERVAL_MS, STATS_CHANNEL_CAPACITY};
use rustress::core::snapshot::StatsSnapshot;
use rustress::runner::LoadEngine;
use rustress::runner::controller::{MeasurementInvalid, ShutdownSignals, SignalShutdown};
use std::io::IsTerminal;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

/// Run in headless (non-TUI) mode.
///
/// `quiet` suppresses the banner, preamble and progress bar. It never gates
/// the final summary: the counters and the measurement-validity warning are
/// results, not progress, and must reach a script's log.
pub async fn run_headless(cfg: Config, quiet: bool) -> anyhow::Result<()> {
    // Register the process-signal streams eagerly, before the engine is
    // spawned: on Unix, `signal()` installs the handler at creation, so a
    // signal arriving during startup is captured, not fatal.
    let mut shutdown_signals = ShutdownSignals::new();
    // Banner and preamble are diagnostics: they go to stderr so stdout
    // carries only the final summary. ANSI colour is stripped when stderr
    // (the banner's destination) is not a TTY or NO_COLOR is set.
    if !quiet {
        let banner = rustress::tui::banner();
        if crate::cli::args::ansi_allowed(std::io::stderr().is_terminal()) {
            eprintln!("{banner}");
        } else {
            eprintln!("{}", crate::cli::args::strip_ansi(&banner));
        }
        eprintln!("  URL:          {}", cfg.url);
        eprintln!("  Method:       {}", cfg.method);
        eprintln!("  Mode:         {:?}", cfg.mode);
        if cfg.mode == rustress::core::config::Mode::Rps {
            eprintln!("  Target RPS:   {}", cfg.target_rps);
        } else {
            eprintln!("  Users:        {}", cfg.num_users);
        }
        eprintln!("  Duration:     {}s", cfg.steady_dur_secs);
        if cfg.ramp_up_secs > 0 {
            eprintln!("  Ramp Up:      {}s", cfg.ramp_up_secs);
        }
        if cfg.ramp_down_secs > 0 {
            eprintln!("  Ramp Down:    {}s", cfg.ramp_down_secs);
        }
        eprintln!();
    }

    let (tx, rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    let engine = LoadEngine::new(cfg.clone(), tx)?;
    let stats = Arc::clone(engine.stats());

    let cancel = CancellationToken::new();
    let engine_cancel = cancel.clone();

    // Run engine in background
    let mut engine_handle = tokio::spawn(async move {
        engine.run(engine_cancel).await;
    });

    let total_dur = cfg.total_duration();
    let start = Instant::now();

    // A hidden target makes every update a no-op, so the monitor loop below
    // stays identical in both modes. No spinner frames reach a log.
    let pb = if quiet {
        ProgressBar::hidden()
    } else {
        let pb = ProgressBar::new(100);
        pb.set_style(
            ProgressStyle::default_bar()
                .template("{spinner:.green} [{bar:40.cyan/blue}] {pos:>3}% {msg}")
                .expect("progress template is a literal and cannot fail to parse")
                .progress_chars("█▉▊▋▌▍▎▏  "),
        );
        pb
    };

    // Monitor loop
    let mut stats_rx = rx;
    let mut last_snap = StatsSnapshot::default();
    // Race the monitor against the shared signal owner. The streams stay
    // registered between ticks because the owner holds them. How the loop
    // exits decides the drain below: a signal cancels (prompt drain), a
    // natural expiry does not (the engine stops dispatch itself, B3).
    let mut signalled = false;

    loop {
        let elapsed = start.elapsed();
        let pct = if total_dur.is_zero() {
            0.0
        } else {
            (elapsed.as_secs_f64() / total_dur.as_secs_f64() * 100.0).min(100.0)
        };

        // Drain every pending snapshot and keep only the newest. Taking a
        // single frame per tick lets the channel grow without bound whenever
        // the engine ticks faster than this loop wakes up, and reporting a
        // frame that is already stale understates the run.
        while let Ok(newer) = stats_rx.try_recv() {
            last_snap = newer;
        }

        let avg_rps = if elapsed.as_secs_f64() > 0.0 {
            last_snap.requests as f64 / elapsed.as_secs_f64()
        } else {
            0.0
        };
        pb.set_position(pct as u64);
        pb.set_message(format!(
            "  Req: {} | RPS: {:.0} | P99 Service: {:.0}ms | Err: {}",
            last_snap.requests, avg_rps, last_snap.p99_service_ms, last_snap.fail,
        ));

        if elapsed >= total_dur || engine_handle.is_finished() {
            break;
        }

        tokio::select! {
            _ = shutdown_signals.wait() => {
                signalled = true;
                break;
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(
                PROGRESS_UPDATE_INTERVAL_MS,
            )) => {}
        }
    }

    // Wait for engine to drain, then read counters directly. The final
    // snapshot is produced during drain, after the monitor loop has stopped
    // reading, so a channel frame cannot be trusted to carry the run's totals.
    //
    // Natural expiry must NOT cancel (B3): the engine stops dispatch itself
    // at duration and its own drain lets in-flight requests complete.
    // Cancelling here recorded the last period's in-flight requests as
    // "cancelled" failures. Only a signalled exit cancels, to prompt the
    // drain. Keep a JoinError instead of dropping it: the summary and
    // export below still print, then the error propagates so the binary
    // exits 1. No tracing subscriber is installed in `src/` by this path,
    // so the returned error is the propagation for the binary.
    let mut engine_error = None;
    let mut drained = false;
    while !drained {
        if signalled {
            cancel.cancel();
            // Second signal during drain force-quits (B5a): race the drain
            // against a fresh signal registration, so it sees the *next*
            // signal, not the one that broke the monitor loop.
            let mut drain_signals = ShutdownSignals::new();
            tokio::select! {
                joined = &mut engine_handle => {
                    if let Err(e) = joined {
                        tracing::error!("load engine task failed during drain: {e}");
                        engine_error = Some(e);
                    }
                    drained = true;
                }
                _ = drain_signals.wait() => {
                    eprintln!("second shutdown signal received; forcing exit");
                    return Err(SignalShutdown.into());
                }
            }
        } else {
            tokio::select! {
                joined = &mut engine_handle => {
                    if let Err(e) = joined {
                        tracing::error!("load engine task failed during drain: {e}");
                        engine_error = Some(e);
                    }
                    drained = true;
                }
                _ = shutdown_signals.wait() => {
                    // First signal landed during the natural drain: it
                    // decides the exit code, and the loop re-enters through
                    // the signalled branch (cancel + second-signal race).
                    signalled = true;
                }
            }
        }
    }

    // A signal that landed at the same moment the engine finished still
    // decides the exit code.
    if !signalled && shutdown_signals.is_signalled() {
        signalled = true;
    }

    pb.finish_with_message("Complete");
    if !quiet {
        eprintln!();
    }

    // Print summary from the authoritative counters. Never gated by `quiet`.
    let final_snap = stats.snapshot();
    print_summary(&final_snap);

    // Only materialise the retention ring when an export actually needs it.
    if let Some(ref prefix) = cfg.out_prefix {
        let results = stats.get_results();
        export_reports(&results, &final_snap, prefix)?;
    }

    // The partial summary above is already flushed. Report the signal marker
    // so the binary entry point maps this drained run to exit 130.
    // Signal precedence: 130 still wins over an engine panic or an invalid
    // measurement, so the signal marker is checked before both.
    if signalled {
        return Err(SignalShutdown.into());
    }

    if let Some(e) = engine_error {
        return Err(e.into());
    }

    // A shed run is a completed run with numbers that do not describe the
    // target. Report the typed marker (not a plain error) so the entry point
    // maps it to exit 1 without printing an `Error:` line after the summary.
    if !final_snap.measurement_valid {
        return Err(MeasurementInvalid.into());
    }

    Ok(())
}

fn print_summary(snap: &StatsSnapshot) {
    let total = snap.requests;
    let success = snap.success;
    let fail = snap.fail;

    println!();
    println!("{}", "═".repeat(60));
    println!("  RESULTS");
    println!("{}", "═".repeat(60));
    println!("  Requests:       {}", total);
    println!("  Success:        {}", success);
    println!("  Failed:         {}", fail);
    if total > 0 {
        println!(
            "  Success Rate:   {:.1}%",
            success as f64 / total as f64 * 100.0
        );
    }
    println!("  P50 Service Time: {:.1}ms", snap.p50_service_ms);
    println!("  P90 Service Time: {:.1}ms", snap.p90_service_ms);
    println!("  P95 Service Time: {:.1}ms", snap.p95_service_ms);
    println!("  P99 Service Time: {:.1}ms", snap.p99_service_ms);
    println!("  Max Service Time: {:.1}ms", snap.max_service_ms);
    println!("  Avg Queue Wait: {:.1}ms", snap.avg_queue_wait_ms);

    // A non-zero drop count means the generator, not the target, was the
    // bottleneck. The service-time figures above do not describe the target,
    // so this must not be buried in a report file. Validity is read from the
    // snapshot field; nobody recomputes it here.
    if !snap.measurement_valid {
        let scheduled = total + snap.dropped_scheduled;
        println!();
        println!("  ⚠ MEASUREMENT INVALID");
        println!(
            "    {} of {} scheduled requests were shed because the",
            snap.dropped_scheduled, scheduled
        );
        println!("    concurrency ceiling was saturated. The generator was the");
        println!("    bottleneck, not the target. Raise --max-concurrency or");
        println!("    lower --rate, then re-run.");
    }
    if snap.dropped_results > 0 {
        println!();
        println!(
            "  Results:        {} evicted from the retention ring",
            snap.dropped_results
        );
        println!("    (report contains only the most recent samples)");
    }

    if !snap.error_counts.is_empty() {
        println!();
        println!("  Errors:");
        for (err, count) in &snap.error_counts {
            println!("    {}  {}", count, err);
        }
    }

    if !snap.status_codes.is_empty() {
        println!();
        println!("  Status Codes:");
        for (code, count) in &snap.status_codes {
            println!("    {}  {}", code, count);
        }
    }

    println!("{}", "═".repeat(60));
}

pub(crate) fn export_reports(
    results: &[rustress::core::result::ExperimentResult],
    snap: &StatsSnapshot,
    prefix: &str,
) -> anyhow::Result<()> {
    let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    let base = format!("{}_{}", prefix, ts);

    // CSV
    let csv_path = format!("{}.csv", base);
    rustress::export::export_csv(results, &csv_path)?;
    eprintln!("  Exported: {}", csv_path);

    // JSON
    let json_path = format!("{}.json", base);
    rustress::export::export_json(results, &json_path)?;
    eprintln!("  Exported: {}", json_path);

    // Summary
    let summary_path = format!("{}_summary.json", base);
    rustress::export::export_summary(results.len(), snap, &summary_path)?;
    eprintln!("  Exported: {}", summary_path);

    Ok(())
}
