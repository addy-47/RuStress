//! ============================================================================
//! common/mod.rs — shared real-HTTP-server harness for the integration suite
//! ============================================================================
//! Category     : Integration Test (shared support module)
//! Component    : test harness for `engine -> executor -> HTTP -> metrics`
//! Prerequisites: none (every server binds an OS-assigned ephemeral port)
//! Execution    : cargo test --test <name>
//! Metrics      : per-test; this module records none of its own
//! ============================================================================
//!
//! Zero-mock rule: every target here is a real HTTP server on a real socket.
//! `serve` binds `127.0.0.1:0`, so no test races another for a port and no test
//! can leave a listener behind for the next one.

#![allow(dead_code)]
// Each integration target links this module and uses a subset of it, so every
// helper is dead code in the targets that do not call it.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Uri};
use axum::routing::any;
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use rustress::core::config::Config;
use rustress::core::constants::STATS_CHANNEL_CAPACITY;
use rustress::core::result::ExperimentResult;
use rustress::core::snapshot::StatsSnapshot;
use rustress::runner::LoadEngine;
use rustress::runner::RunController;
use rustress::runner::stats::RunStats;

/// A real HTTP server listening on an OS-assigned ephemeral port.
pub struct TestServer {
    addr: SocketAddr,
    handle: JoinHandle<()>,
}

impl TestServer {
    /// Socket address the OS actually assigned.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Absolute URL for `path` on this server.
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        // `axum::serve` has no graceful shutdown handle here, and a leaked
        // listener would make the next test's ephemeral-port bind ambiguous.
        self.handle.abort();
    }
}

/// Serve `router` on an ephemeral port and return its real address.
pub async fn serve(router: Router) -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let addr = listener.local_addr().expect("read bound address");
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    TestServer { addr, handle }
}

/// Stand up the crate's own reference target on an ephemeral port.
pub async fn dummy_server() -> TestServer {
    serve(rustress::dummy::server::DummyServer::router()).await
}

/// A `LoadEngine` bound to a private snapshot channel, plus its cancel token.
pub struct Harness {
    engine: LoadEngine,
    pub updates: mpsc::Receiver<StatsSnapshot>,
    cancel: CancellationToken,
}

impl Harness {
    /// Build an engine that retains per-request results for `results()`.
    ///
    /// Retention goes through the explicit production seam
    /// (`LoadEngine::new_with_retention(.., true)`), not through a fake
    /// `cfg.out_prefix`: the config under test stays faithful to the scene
    /// (most scenes set no export prefix), and the opt-in is visible at the
    /// harness boundary instead of being encoded in an unrelated field.
    /// Since ticket 11, production `LoadEngine::new` retains only when
    /// `out_prefix` is set, so the legacy harness contract (results are
    /// observable after a run) needs this explicit opt-in.
    ///
    /// Errors propagate rather than panicking so the config-validation tests
    /// can assert on the rejection instead of on a panic message.
    pub fn new(cfg: Config) -> anyhow::Result<Self> {
        Self::new_with_retention(cfg, true)
    }

    /// Build an engine with explicit per-request retention (or none).
    ///
    /// `retain_results: false` is the explicit non-retaining variant: totals
    /// still count, but `results()` stays empty. Errors propagate as in
    /// [`Harness::new`].
    pub fn new_with_retention(cfg: Config, retain_results: bool) -> anyhow::Result<Self> {
        let (tx, updates) = mpsc::channel(STATS_CHANNEL_CAPACITY);
        let engine = LoadEngine::new_with_retention(cfg, tx, retain_results)?;
        Ok(Self {
            engine,
            updates,
            cancel: CancellationToken::new(),
        })
    }

    /// Build an engine through the production-default constructor.
    ///
    /// Retention follows `cfg.out_prefix` exactly as in production
    /// (`LoadEngine::new`): Some retains, None does not. Reserved for tests
    /// that pin that production wiring itself; every other harness user
    /// wants the explicit-retention variants above.
    pub fn new_production_default(cfg: Config) -> anyhow::Result<Self> {
        let (tx, updates) = mpsc::channel(STATS_CHANNEL_CAPACITY);
        let engine = LoadEngine::new(cfg, tx)?;
        Ok(Self {
            engine,
            updates,
            cancel: CancellationToken::new(),
        })
    }

    /// A clone of the token that stops the run.
    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    /// Run to completion or cancellation and return only once drained.
    pub async fn run(&self) {
        self.engine.run(self.cancel.clone()).await;
    }

    /// Run, firing `cancel` after `after`, and return only once drained.
    pub async fn run_cancelling_after(&self, after: Duration) {
        let cancel = self.cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            cancel.cancel();
        });
        self.engine.run(self.cancel.clone()).await;
    }

    /// Live shared metrics for this run.
    pub fn stats(&self) -> &Arc<RunStats> {
        self.engine.stats()
    }

    /// Authoritative counters, read from the engine rather than the channel.
    ///
    /// The channel carries frames produced during the run; the final frame is
    /// published *during* drain, after a reader would normally have stopped.
    pub fn snapshot(&self) -> StatsSnapshot {
        self.engine.stats().snapshot()
    }

    /// Per-request results retained by the bounded ring, oldest first.
    pub fn results(&self) -> Vec<ExperimentResult> {
        self.engine.stats().get_results()
    }
}

/// A config pointed at `url`, sized so a full run stays inside a few seconds.
pub fn cfg_for(url: &str) -> Config {
    Config {
        url: url.to_string(),
        target_rps: 20,
        steady_dur_secs: 1,
        timeout_secs: 5,
        max_concurrency: 32,
        ..Default::default()
    }
}

/// Current resident set size in bytes, read from the kernel.
///
/// `None` off Linux: there is no portable equivalent, and a guessed figure
/// would be worse than an honest absence.
pub fn rss_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

/// Spawn the real `rustress` binary.
pub fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rustress"))
}

/// Bound every subprocess: a hung target must fail the test, not the suite.
pub async fn binary_output(cmd: &mut Command) -> std::process::Output {
    tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .expect("the CLI must finish within 30s")
        .expect("spawn the CLI")
}

/// Completed-request count from the headless summary on stdout.
pub fn summary_requests(stdout: &str) -> u64 {
    stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("Requests:"))
        .expect("the summary must print a Requests: counter")
        .trim()
        .parse()
        .expect("the Requests: counter must be an integer")
}

/// The one file in `dir` whose name ends with `suffix`.
pub fn exported_file(dir: &Path, suffix: &str) -> PathBuf {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read export dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(suffix))
        })
        .collect();
    assert_eq!(
        found.len(),
        1,
        "exactly one exported file must end with {suffix}: {found:?}"
    );
    found.pop().expect("count asserted above")
}

/// Drain the harness snapshot channel and return the newest published frame.
pub fn last_published_frame(harness: &mut Harness) -> StatsSnapshot {
    let mut last = None;
    while let Ok(frame) = harness.updates.try_recv() {
        last = Some(frame);
    }
    last.expect("the engine must publish at least the final snapshot frame")
}

/// Poll the controller until `predicate` holds or the deadline passes.
pub async fn wait_for_controller(
    controller: &mut RunController,
    label: &str,
    predicate: impl Fn(&StatsSnapshot) -> bool,
) -> StatsSnapshot {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    let mut last = StatsSnapshot::default();
    while std::time::Instant::now() < deadline {
        if let Some(snap) = controller.poll() {
            if predicate(&snap) {
                return snap;
            }
            last = snap;
        }
        if let Some(stats) = controller.stats() {
            last = stats.snapshot();
            if predicate(&last) {
                return last;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!(
        "timed out waiting for {label}: requests={} success={} fail={} errors={:?}",
        last.requests, last.success, last.fail, last.error_counts
    );
}

/// One request exactly as a real capture server observed it on the wire.
#[derive(Clone, Debug)]
pub struct CapturedRequest {
    pub method: String,
    pub uri: String,
    pub headers: HeaderMap,
    pub body: String,
}

#[derive(Clone, Default)]
pub struct CaptureSeen(Arc<Mutex<Vec<CapturedRequest>>>);

impl CaptureSeen {
    pub fn requests(&self) -> Vec<CapturedRequest> {
        self.0.lock().expect("capture lock").clone()
    }

    pub fn cookies(&self) -> Vec<String> {
        self.requests()
            .iter()
            .filter_map(|r| r.headers.get(axum::http::header::COOKIE))
            .map(|v| v.to_str().unwrap_or_default().to_string())
            .collect()
    }
}

async fn record_capture(
    State(seen): State<CaptureSeen>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> &'static str {
    seen.0.lock().expect("capture lock").push(CapturedRequest {
        method: method.to_string(),
        uri: uri.to_string(),
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    "ok"
}

/// Serve a real axum capture server on an ephemeral port (any path/method).
pub async fn serve_capture() -> (TestServer, CaptureSeen) {
    let seen = CaptureSeen::default();
    let router = Router::new().fallback(any(record_capture).with_state(seen.clone()));
    (serve(router).await, seen)
}

/// Fail a test that would otherwise pass without exercising the property.
pub fn assert_grew_by_at_least(label: &str, before: u64, after: u64, floor: u64) {
    assert!(
        after.saturating_sub(before) >= floor,
        "{label}: resident memory grew by only {} bytes, but this probe must be \
         able to observe at least {floor} bytes of real growth. A probe that \
         cannot see a known allocation cannot certify an allocation bound.",
        after.saturating_sub(before)
    );
}
