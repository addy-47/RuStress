use rustress::core::config::Config;
use rustress::runner::controller::{MeasurementInvalid, SignalShutdown};

/// Run the interactive TUI.
///
/// The engine is created, started and drained by `runner::RunController` inside
/// the event loop. This function previously built a `LoadEngine`, never ran it,
/// and printed a summary of zero requests -- the dashboard's "RUNNING" state
/// had no traffic behind it.
pub async fn run_tui(cfg: Config) -> anyhow::Result<()> {
    let out_prefix = cfg.out_prefix.clone();
    let cfg_for_summary = cfg.clone();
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
            super::headless::print_summary(&final_snap, Some(&cfg_for_summary), &[]);
        }

        // Same export path headless uses (B7): a TUI-launched run honours
        // --out exactly like a headless one. A drained signal exit exports
        // its partial results too, mirroring headless; a force-quit never
        // reaches here (run_tui returned the marker error instead).
        if let Some(prefix) = out_prefix.as_deref() {
            let results = stats.get_results();
            super::headless::export_reports(&results, &final_snap, &[], prefix)?;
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
