//! ============================================================================
//! controller.rs — load-run lifecycle, independent of any terminal
//! ============================================================================
//! Component    : runner::LoadEngine lifecycle for the interactive dashboard
//! Prerequisites: none
//!
//! # Why this exists
//!
//! The interactive TUI built a `LoadEngine` and never started it, so `Ctrl+R`
//! showed "RUNNING" over a dashboard that no traffic could reach. The fix is
//! not to sprinkle `tokio::spawn` through the event loop: a TUI cannot be
//! integration-tested in CI because there is no TTY, so orchestration placed
//! there would be untestable orchestration.
//!
//! `RunController` owns the engine's whole lifecycle — build, spawn, cancel,
//! drain, join — and knows nothing about terminals, frames or key events. That
//! makes "does starting a run actually generate traffic?" an ordinary
//! assertion in an ordinary test, against the real `DummyServer`.
//!
//! The TUI drives it; it does not implement it.
//! ============================================================================

use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::core::config::Config;
use crate::core::constants::STATS_CHANNEL_CAPACITY;
use crate::core::snapshot::StatsSnapshot;
use crate::runner::LoadEngine;
use crate::runner::stats::RunStats;

/// Marker that a run ended from a process shutdown signal, not a failure.
///
/// The binary entry point maps this to exit code 130 after the run has
/// drained; library callers recover it with `downcast_ref` and decide for
/// themselves. It carries no data by design: the partial results are already
/// on `RunStats` (TUI) or printed before this is returned (headless).
#[derive(Debug)]
pub struct SignalShutdown;

impl std::fmt::Display for SignalShutdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("shutdown requested by SIGINT/SIGTERM")
    }
}

impl std::error::Error for SignalShutdown {}

/// Marker that a completed run's measurement is invalid.
///
/// Set when the final snapshot reports `measurement_valid == false` (the
/// generator shed scheduled work, so the percentiles do not describe the
/// target). The headless path prints its summary first, then returns this
/// marker so the binary entry point exits `1` without printing an `Error:`
/// line after the summary. Library callers recover it with `downcast_ref`.
#[derive(Debug)]
pub struct MeasurementInvalid;

impl std::fmt::Display for MeasurementInvalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("measurement invalid: generator shed scheduled requests")
    }
}

impl std::error::Error for MeasurementInvalid {}

/// Process-signal registration, created eagerly and synchronously.
///
/// One shared owner for the TUI loop and the headless monitor loop: a
/// raw-mode Ctrl+C key event never reaches the signal handler, and a process
/// signal never reaches the key handler, so racing this alongside the loop's
/// own events is the only path that covers both.
///
/// Construction is synchronous on purpose. On Unix, `signal()` for both
/// SIGINT and SIGTERM registers the handler the moment the stream is created,
/// so building this value *before* the terminal is taken over (TUI) or the
/// engine is spawned (headless) closes the window in which a signal arrives
/// before any handler exists and kills the process by signal. Non-Unix falls
/// back to a single `ctrl_c` future, also created eagerly here.
///
/// A registration failure is logged and leaves that stream absent; if no
/// stream could be created at all, `wait` parks forever — it must never
/// return a spurious shutdown, matching the non-Unix error path.
pub struct ShutdownSignals {
    #[cfg(unix)]
    terminate: Option<tokio::signal::unix::Signal>,
    #[cfg(unix)]
    interrupt: Option<tokio::signal::unix::Signal>,
    #[cfg(not(unix))]
    ctrl_c: std::pin::Pin<Box<dyn std::future::Future<Output = std::io::Result<()>> + Send>>,
}

impl ShutdownSignals {
    /// Register the SIGINT/SIGTERM streams now, not on first poll.
    pub fn new() -> Self {
        #[cfg(unix)]
        {
            let terminate =
                match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                    Ok(stream) => Some(stream),
                    Err(e) => {
                        tracing::error!("SIGTERM handler registration failed: {e}");
                        None
                    }
                };
            let interrupt =
                match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt()) {
                    Ok(stream) => Some(stream),
                    Err(e) => {
                        tracing::error!("SIGINT handler registration failed: {e}");
                        None
                    }
                };
            Self {
                terminate,
                interrupt,
            }
        }
        #[cfg(not(unix))]
        {
            Self {
                ctrl_c: Box::pin(tokio::signal::ctrl_c()),
            }
        }
    }

    /// Resolve when the process receives SIGINT or SIGTERM.
    ///
    /// Parks forever if no signal stream could be registered, so a handler
    /// failure can never shut a run down spuriously.
    pub async fn wait(&mut self) {
        #[cfg(unix)]
        {
            match (&mut self.terminate, &mut self.interrupt) {
                (Some(terminate), Some(interrupt)) => {
                    tokio::select! {
                        _ = terminate.recv() => {}
                        _ = interrupt.recv() => {}
                    }
                }
                (Some(terminate), None) => {
                    terminate.recv().await;
                }
                (None, Some(interrupt)) => {
                    interrupt.recv().await;
                }
                (None, None) => {
                    std::future::pending::<()>().await;
                }
            }
        }
        #[cfg(not(unix))]
        {
            match self.ctrl_c.as_mut().await {
                Ok(()) => {}
                Err(e) => {
                    tracing::error!("SIGINT handler failed: {e}");
                    // Replace the completed future with a parking one, so a
                    // later wait cannot poll a finished future.
                    self.ctrl_c =
                        Box::pin(async { std::future::pending::<std::io::Result<()>>().await });
                    std::future::pending::<()>().await;
                }
            }
        }
    }

    /// Non-blocking check: has a signal arrived since creation (or since the
    /// last consuming `wait`)?
    ///
    /// For the headless drain path, where a signal landing during the final
    /// drain must still decide the exit code. Polls with a no-op waker: the
    /// streams retain readiness, and a later `wait` re-registers a real one.
    pub fn is_signalled(&mut self) -> bool {
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        #[cfg(unix)]
        {
            use std::task::Poll;
            if let Some(terminate) = self.terminate.as_mut()
                && matches!(terminate.poll_recv(&mut cx), Poll::Ready(_))
            {
                return true;
            }
            if let Some(interrupt) = self.interrupt.as_mut()
                && matches!(interrupt.poll_recv(&mut cx), Poll::Ready(_))
            {
                return true;
            }
            false
        }
        #[cfg(not(unix))]
        {
            use std::future::Future as _;
            use std::task::Poll;
            match self.ctrl_c.as_mut().poll(&mut cx) {
                Poll::Ready(Ok(())) => true,
                Poll::Ready(Err(e)) => {
                    tracing::error!("SIGINT handler failed: {e}");
                    self.ctrl_c =
                        Box::pin(async { std::future::pending::<std::io::Result<()>>().await });
                    false
                }
                Poll::Pending => false,
            }
        }
    }
}

impl Default for ShutdownSignals {
    fn default() -> Self {
        Self::new()
    }
}

/// Owns at most one in-flight load run.
#[derive(Default)]
pub struct RunController {
    handle: Option<JoinHandle<()>>,
    cancel: Option<CancellationToken>,
    stats_rx: Option<mpsc::Receiver<StatsSnapshot>>,
    stats: Option<Arc<RunStats>>,
}

impl RunController {
    /// A controller with no run in flight.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build an engine from `cfg` and start generating load.
    ///
    /// Returns the configuration error rather than aborting, so a bad value
    /// entered in the dashboard surfaces in the status line instead of killing
    /// the process.
    pub fn start(&mut self, cfg: Config) -> Result<(), Vec<String>> {
        if self.is_running() {
            return Err(vec!["a run is already in progress".to_string()]);
        }

        let (tx, rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
        let engine = LoadEngine::new(cfg, tx).map_err(|e| vec![e.to_string()])?;
        let stats = Arc::clone(engine.stats());
        let cancel = CancellationToken::new();

        let handle = tokio::spawn({
            let cancel = cancel.clone();
            async move {
                engine.run(cancel).await;
            }
        });

        // The engine itself moves into the task; only the shared counters are
        // retained, because a final summary must read them after the task ends.
        self.stats = Some(stats);
        self.handle = Some(handle);
        self.cancel = Some(cancel);
        self.stats_rx = Some(rx);
        Ok(())
    }

    /// Take the newest pending snapshot, if any.
    ///
    /// Drains rather than peeks: the producer ticks faster than the display
    /// refreshes, so a single-frame read would report stale counters — the same
    /// bug that made the headless summary under-report by half.
    pub fn poll(&mut self) -> Option<StatsSnapshot> {
        let rx = self.stats_rx.as_mut()?;
        let mut newest = None;
        while let Ok(snap) = rx.try_recv() {
            newest = Some(snap);
        }
        newest
    }

    /// Signal the run to stop. The drain barrier still applies: in-flight
    /// requests complete before the run reports.
    pub fn stop(&mut self) {
        if let Some(cancel) = self.cancel.as_ref() {
            cancel.cancel();
        }
    }

    /// Cancel and wait for the run to finish draining.
    ///
    /// Must be awaited before the terminal is torn down, so that a `Drop` on
    /// the engine cannot race the `TerminalGuard`.
    pub async fn shutdown(&mut self) {
        self.stop();
        if let Some(handle) = self.handle.take()
            && let Err(e) = handle.await
        {
            tracing::error!("load run task failed during shutdown: {e}");
        }
        self.cancel = None;
        self.stats_rx = None;
    }

    /// Whether a run task is still in flight.
    pub fn is_running(&self) -> bool {
        self.handle.as_ref().is_some_and(|h| !h.is_finished())
    }

    /// The live counters, for a final summary read after shutdown.
    pub fn stats(&self) -> Option<&Arc<RunStats>> {
        self.stats.as_ref()
    }
}

impl Drop for RunController {
    fn drop(&mut self) {
        // A `?` or panic in the TUI loop must not detach a live load run: the
        // engine task would keep hammering the target with no observer and no
        // way to stop it. Cancelling here is idempotent with `shutdown`.
        self.stop();
    }
}
