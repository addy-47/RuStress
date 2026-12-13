mod cli;

use std::io::IsTerminal;

use anyhow::Result;
use clap::Parser;
use rustress::RunnerError;
use rustress::runner::controller::{MeasurementInvalid, SignalShutdown};

use cli::commands;
use cli::{Cli, Commands};

/// Parse arguments, rendering clap errors ourselves so ANSI is stripped
/// when the destination is not a TTY or `NO_COLOR` is set.
fn parse_cli() -> Cli {
    match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            let use_stderr = err.use_stderr();
            let is_terminal = if use_stderr {
                std::io::stderr().is_terminal()
            } else {
                std::io::stdout().is_terminal()
            };
            let raw = err.render().ansi().to_string();
            let text = if cli::args::ansi_allowed(is_terminal) {
                raw
            } else {
                cli::args::strip_ansi(&raw)
            };
            if use_stderr {
                eprint!("{text}");
            } else {
                print!("{text}");
            }
            std::process::exit(err.exit_code());
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = parse_cli();

    let result = match cli.command {
        Some(Commands::Dummy { port, bind }) => commands::dummy::run(port, bind).await,
        Some(Commands::Report { input }) => commands::report::run(&input),
        None => {
            let quiet = cli.quiet;
            let cfg = match cli.build_config() {
                Ok(cfg) => cfg,
                Err(err) => {
                    eprintln!("{err}");
                    std::process::exit(2);
                }
            };

            if cfg.url.is_empty() && cfg.command.is_none() {
                if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
                    eprintln!(
                        "error: the interactive TUI requires a TTY on both stdin and stdout.\n\
                         usage: rustress --url <URL> [--rate N | --users N] [--duration S]\n\
                         Run `rustress --help` for all flags."
                    );
                    std::process::exit(2);
                }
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
    // run returns `Ok` and exits 0. A configuration rejected when the engine
    // was constructed exits 2 (the spec's invalid-config code) with its
    // `invalid configuration:` diagnostic on stderr. Every other error keeps
    // the default anyhow exit (1) with its diagnostic.
    // Search the whole anyhow chain, not only the top level, so a future
    // `.context(...)` wrapping a marker cannot silently degrade 130 to 1.
    // Arms are ordered signal, measurement, config: config errors cannot
    // co-occur with either marker, and the earlier arms keep precedence.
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
        Err(e)
            if e.chain().any(|cause| {
                cause.downcast_ref::<RunnerError>().is_some_and(|err| {
                    // Static input syntax (config validation, plus header
                    // and method syntax rejected when the request plan is
                    // built) is an invalid-flags failure: exit 2, never 1.
                    matches!(
                        err,
                        RunnerError::Config(_)
                            | RunnerError::InvalidMethod(_)
                            | RunnerError::InvalidHeaderName { .. }
                            | RunnerError::InvalidHeaderValue { .. }
                    )
                })
            }) =>
        {
            // Print the config cause itself so the diagnostic keeps its
            // `invalid configuration:` text exactly once. The TUI form path
            // never reaches this arm: it reports validation in its status
            // line instead of returning the error.
            match e.chain().find_map(|cause| {
                cause.downcast_ref::<RunnerError>().filter(|err| {
                    matches!(
                        err,
                        RunnerError::Config(_)
                            | RunnerError::InvalidMethod(_)
                            | RunnerError::InvalidHeaderName { .. }
                            | RunnerError::InvalidHeaderValue { .. }
                    )
                })
            }) {
                Some(cause) => eprintln!("{cause}"),
                None => eprintln!("{e}"),
            }
            std::process::exit(2);
        }
        other => other,
    }
}
