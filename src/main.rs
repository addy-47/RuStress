mod cli;

use anyhow::Result;
use clap::Parser;
use rustress::RunnerError;
use rustress::runner::controller::{MeasurementInvalid, SignalShutdown};

use cli::commands;
use cli::{Cli, Commands};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let result = match cli.command {
        Some(Commands::Dummy { port }) => commands::dummy::run(port).await,
        Some(Commands::Report { input }) => commands::report::run(&input),
        None => {
            let quiet = cli.quiet;
            let cfg = cli.build_config();

            if cfg.url.is_empty() && cfg.command.is_none() {
                commands::tui_mode::run_tui(cfg).await
            } else {
                commands::headless::run_headless(cfg, quiet).await
            }
        }
    };

    // Exit 130 is reserved for a run that a process signal ended after its
    // drain completed. The marker arrives only on that path, and by then the
    // terminal is restored and any partial summary is flushed, so exiting
    // here cannot skip a Drop guard.
    //
    // A completed run whose measurement is invalid (the generator shed
    // scheduled work) exits 1 by the same marker mechanism, so no `Error:`
    // line is printed after the summary a pipeline just consumed. A valid
    // run returns `Ok` and exits 0. Every other error keeps the default
    // anyhow exit (1) with its diagnostic.
    // Search the whole anyhow chain, not only the top level, so a future
    // `.context(...)` wrapping a marker cannot silently degrade 130 to 1.
    match result {
        Err(e)
            if e.chain().any(|cause| {
                cause.downcast_ref::<SignalShutdown>().is_some()
                    || cause
                        .downcast_ref::<RunnerError>()
                        .is_some_and(|err| matches!(err, RunnerError::SignalShutdown))
            }) =>
        {
            std::process::exit(130);
        }
        Err(e)
            if e.chain()
                .any(|cause| cause.downcast_ref::<MeasurementInvalid>().is_some()) =>
        {
            std::process::exit(1);
        }
        other => other,
    }
}
