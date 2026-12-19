mod cli;

use std::io::IsTerminal;

use anyhow::Result;
use clap::Parser;
use rustress::RunnerError;
use rustress::runner::controller::{MeasurementInvalid, SignalShutdown};

use cli::commands;
use cli::commands::headless::ThresholdBreached;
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

fn main() -> Result<()> {
    let cli = parse_cli();

    // Subcommands do not need the sandbox supervisor or custom worker caps.
    if let Some(cmd) = cli.command {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let result = rt.block_on(async move {
            match cmd {
                Commands::Dummy { port, bind } => commands::dummy::run(port, bind).await,
                Commands::Report { input } => commands::report::run(&input),
            }
        });
        return handle_exit(result);
    }

    let quiet = cli.quiet;
    let json_output = cli.json;
    let cfg = match cli.build_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };
    let thresholds = match cli.parse_thresholds() {
        Ok(ts) => ts,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };

    let is_tui_launch = cfg.url.is_empty() && cfg.command.is_none();
    if is_tui_launch {
        if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
            eprintln!(
                "error: the interactive TUI requires a TTY on both stdin and stdout.\n\
                 usage: rustress --url <URL> [--arrival-rate N | --vus N] [--duration 30s]\n\
                 Run `rustress --help` for all flags."
            );
            std::process::exit(2);
        }
    } else if let Err(err) = cfg.validate() {
        eprintln!("{err}");
        std::process::exit(2);
    }

    // Native OS sandbox supervisor (ADR-0001). Never re-execs inside the
    // worker child, nor when disabled or unnecessary in auto mode.
    if let Some(exit_code) = cli::sandbox::maybe_supervise(&cfg) {
        std::process::exit(exit_code);
    }

    // Build Tokio runtime after config resolution so `--cpus` caps worker
    // threads on every platform (including watchdog fallback).
    let mut rt_builder = tokio::runtime::Builder::new_multi_thread();
    rt_builder.enable_all();
    if cfg.cpus > 0 {
        rt_builder.worker_threads(cfg.cpus as usize);
    }
    let rt = rt_builder.build()?;

    let result = rt.block_on(async move {
        if is_tui_launch {
            commands::tui_mode::run_tui(cfg).await
        } else {
            commands::headless::run_headless(cfg, quiet, json_output, &thresholds).await
        }
    });

    handle_exit(result)
}

fn handle_exit(result: Result<()>) -> Result<()> {
    // Exit 130 is reserved for a run that a process signal ended after its
    // drain completed. The marker arrives only on that path, and by then the
    // terminal is restored and any partial summary is flushed, so exiting
    // here cannot skip a Drop guard.
    //
    // A completed run whose measurement is invalid (the generator shed
    // scheduled work) or whose threshold breached exits 1 by the same marker
    // mechanism, so no redundant `Error:` line is printed after the summary.
    // A valid run returns `Ok` and exits 0. A configuration rejected when the
    // engine was constructed exits 2. Every other error keeps the default
    // anyhow exit (1) with its diagnostic.
    // Search the whole anyhow chain, not only the top level, so a future
    // `.context(...)` wrapping a marker cannot silently degrade 130 to 1.
    // Arms are ordered signal, measurement, threshold, config.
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
            if e.chain().any(|cause| {
                cause.downcast_ref::<MeasurementInvalid>().is_some()
                    || cause.downcast_ref::<ThresholdBreached>().is_some()
            }) =>
        {
            std::process::exit(1);
        }
        Err(e)
            if e.chain().any(|cause| {
                cause.downcast_ref::<RunnerError>().is_some_and(|err| {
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
