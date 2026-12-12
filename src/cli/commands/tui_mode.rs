use rustress::core::config::Config;
use rustress::core::snapshot::StatsSnapshot;
use rustress::runner::controller::{MeasurementInvalid, SignalShutdown};

/// Run the interactive TUI.
///
/// The engine is created, started and drained by `runner::RunController` inside
/// the event loop. This function previously built a `LoadEngine`, never ran it,
/// and printed a summary of zero requests -- the dashboard's "RUNNING" state
/// had no traffic behind it.
pub async fn run_tui(cfg: Config) -> anyhow::Result<()> {
    let out_prefix = cfg.out_prefix.clone();
    let outcome = rustress::tui::run_tui(cfg).await?;

    // Report from the authoritative counters. The retention ring holds at most
    // RESULT_RING_CAPACITY samples, so deriving totals from it would print
    // "Total: 50000" for a three-million-request run and compute the success
    // rate over the last 50k alone.
    let mut measurement_invalid = false;
    let signalled = outcome.signalled;
    if let Some(stats) = outcome.stats {
        let final_snap = stats.snapshot();
        measurement_invalid = !final_snap.measurement_valid;
        if final_snap.requests > 0 {
            print_summary(&final_snap);
        }

        // Same export path headless uses (B7): a TUI-launched run honours
        // --out exactly like a headless one. A drained signal exit exports
        // its partial results too, mirroring headless; a force-quit never
        // reaches here (run_tui returned the marker error instead).
        if let Some(prefix) = out_prefix.as_deref() {
            let results = stats.get_results();
            super::headless::export_reports(&results, &final_snap, prefix)?;
        }
    }

    // Signal precedence matches headless: 130 wins over an invalid
    // measurement. Same marker pattern: the entry point maps it to exit 130.
    if signalled {
        return Err(SignalShutdown.into());
    }

    // The entry point maps MeasurementInvalid to exit 1.
    if measurement_invalid {
        return Err(MeasurementInvalid.into());
    }

    Ok(())
}

/// Print a post-run summary from a stats snapshot.
fn print_summary(snap: &StatsSnapshot) {
    let total = snap.requests;

    println!("\n{}", "═".repeat(60));
    println!("  SUMMARY");
    println!("{}", "═".repeat(60));
    println!("  Total:     {}", total);
    println!("  Success:   {}", snap.success);
    println!("  Failed:    {}", snap.fail);
    if total > 0 {
        println!(
            "  Rate:      {:.1}%",
            snap.success as f64 / total as f64 * 100.0
        );
    }
    println!("  P50:       {:.1}ms", snap.p50_service_ms);
    println!("  P90:       {:.1}ms", snap.p90_service_ms);
    println!("  P95:       {:.1}ms", snap.p95_service_ms);
    println!("  P99:       {:.1}ms", snap.p99_service_ms);
    println!("  Max:       {:.1}ms", snap.max_service_ms);
    println!("  Bytes:     {}", snap.bytes);

    if snap.dropped_scheduled > 0 {
        println!();
        println!(
            "  ⚠ {} REQUEST(S) SHED — the generator was saturated, so the",
            snap.dropped_scheduled
        );
        println!("    latency figures above do not describe the target.");
    }
    if snap.dropped_results > 0 {
        println!();
        println!(
            "  {} result(s) were evicted from the retention ring and are",
            snap.dropped_results
        );
        println!("    absent from any exported report.");
    }

    println!("{}", "═".repeat(60));
}
