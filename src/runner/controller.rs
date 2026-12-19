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

use parking_lot::Mutex;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::{JoinError, JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::core::config::Config;
use crate::core::constants::STATS_CHANNEL_CAPACITY;
use crate::core::error::RunnerError;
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
        f.write_str("measurement invalid: generator shed work or exceeded a resource ceiling")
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
    /// Finished-with-error outcome of the run task, recorded before the
    /// outer handle completes so a finished run's failure is already
    /// visible when `is_running()` first reads false. `None` while
    /// running or after a clean finish; taken by `take_failure`.
    run_failure: Option<Arc<Mutex<Option<String>>>>,
}

/// Text for a failed run task, including the panic payload when present.
fn join_error_text(err: JoinError) -> String {
    if err.is_panic() {
        let payload = err.into_panic();
        if let Some(text) = payload.downcast_ref::<&str>() {
            return format!("load run task panicked: {text}");
        }
        if let Some(text) = payload.downcast_ref::<String>() {
            return format!("load run task panicked: {text}");
        }
        "load run task panicked".to_string()
    } else {
        format!("load run task failed: {err}")
    }
}

/// Store a joined run task's failure, if any, in `slot`.
fn record_join_outcome(slot: &Mutex<Option<String>>, outcome: Result<(), JoinError>) {
    if let Err(err) = outcome {
        *slot.lock() = Some(join_error_text(err));
    }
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
    pub fn start(&mut self, cfg: Config) -> Result<(), RunnerError> {
        if self.is_running() {
            return Err(RunnerError::AlreadyRunning);
        }

        let (tx, rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
        let engine = LoadEngine::new(cfg, tx)?;
        let stats = Arc::clone(engine.stats());
        let cancel = CancellationToken::new();

        // The engine runs in an inner task joined by the outer one, so a
        // panic in the run is recorded in `failure_slot` (before the
        // outer handle completes) instead of surfacing only as a
        // swallowed JoinError at shutdown.
        let failure_slot = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&failure_slot);
        let handle = tokio::spawn({
            let cancel = cancel.clone();
            async move {
                let inner = tokio::spawn(async move {
                    engine.run(cancel).await;
                });
                record_join_outcome(&slot, inner.await);
            }
        });

        // The engine itself moves into the task; only the shared counters are
        // retained, because a final summary must read them after the task ends.
        self.stats = Some(stats);
        self.handle = Some(handle);
        self.cancel = Some(cancel);
        self.stats_rx = Some(rx);
        self.run_failure = Some(failure_slot);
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

    /// Take the finished-with-error outcome of the run task, if it failed.
    ///
    /// `None` while running, after a clean finish, or once taken. The
    /// failure is recorded before the run handle completes, so a caller
    /// that observes `!is_running()` can take it immediately.
    pub fn take_failure(&mut self) -> Option<String> {
        self.run_failure
            .as_ref()
            .and_then(|slot| slot.lock().take())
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The seam `start` uses: an inner panicking run task joined by the
    /// outer task must leave its panic payload in the failure slot.
    #[tokio::test]
    async fn a_panicked_run_task_records_its_failure() {
        let slot = Mutex::new(None);
        let inner = tokio::spawn(async {
            panic!("engine exploded");
        });
        record_join_outcome(&slot, inner.await);
        let recorded = slot.lock().clone().expect("panic must be recorded");
        assert!(
            recorded.contains("engine exploded"),
            "the JoinError text must carry the panic payload: {recorded}"
        );
    }

    #[tokio::test]
    async fn a_clean_run_task_records_no_failure() {
        let slot = Mutex::new(None);
        let inner = tokio::spawn(async {});
        record_join_outcome(&slot, inner.await);
        assert!(slot.lock().is_none(), "a clean finish records nothing");
    }
}
