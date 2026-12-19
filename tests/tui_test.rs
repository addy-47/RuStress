//! tui_test — App key handling, RunController lifecycle, PTY loop-back
//!
//! Category     : Integration Test
//! Component    : `tui::app::App`, `runner::RunController`, real binary TUI
//!                under a `script(1)` PTY
//! Prerequisites: real DummyServer/axum targets on ephemeral ports; `script`
//!                and `kill` from the host for the PTY pins
//! Execution    : cargo test --test tui_test

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};

use rustress::StatsSnapshot;
use rustress::core::config::{Config, Mode};
use rustress::runner::RunController;
use rustress::tui::app::{App, AppView};
use rustress::tui::views::RunnerView;

use common::{cfg_for, dummy_server, serve, wait_for_controller};

fn binary_path() -> &'static str {
    env!("CARGO_BIN_EXE_rustress")
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn char_key(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

/// An App parked in the wedged state: run finished underneath it, draining
/// flag and DRAINING badge set, controller no longer running, and no
/// further snapshot will ever arrive.
fn draining_app() -> App {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.view = AppView::Dashboard;
    app.run_active = true;
    app.draining = true;
    app.dash_view.status = "DRAINING".to_string();
    assert!(
        !app.controller.is_running(),
        "fixture: the controller must already be finished (no run started)"
    );
    app
}

/// Single-quote one shell word for the `sh -c` string `script` runs.
fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// Join a binary path plus arguments into one shell command string.
fn shell_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| shell_quote(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A real binary session under a `script(1)` PTY.
///
/// `script` owns the PTY master: its stdin pipe is our key channel, its
/// stdout carries every byte the binary (and the wrapping shell) writes to
/// the terminal. A reader task accumulates that output so tests wait on
/// observable terminal content ("RUSTRESS", "RUNNING", "FINISHED") with a
/// deadline — a positive wait, never a sleep-then-negative-poll.
struct PtySession {
    child: Child,
    stdin: Option<ChildStdin>,
    screen: Arc<std::sync::Mutex<Vec<u8>>>,
    reader: Option<tokio::task::JoinHandle<()>>,
    _data_dir: tempfile::TempDir,
}

impl PtySession {
    /// Spawn `script -qec <inner> /dev/null` with piped stdin/stdout.
    fn spawn(inner: &str) -> Self {
        let data_dir = tempfile::tempdir().expect("temp data dir for PTY isolation");
        let mut child = Command::new("script")
            .args(["-qec", inner, "/dev/null"])
            .env("TERM", "xterm-256color")
            .env("RUSTRESS_DATA_DIR", data_dir.path())
            .env_remove("NO_COLOR")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn script(1) PTY session");
        let stdin = child.stdin.take();
        let screen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut stdout = child.stdout.take().expect("script stdout piped");
        let screen_out = Arc::clone(&screen);
        let reader = tokio::spawn(async move {
            let mut chunk = [0u8; 8192];
            loop {
                match stdout.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => screen_out
                        .lock()
                        .expect("screen lock")
                        .extend_from_slice(&chunk[..n]),
                }
            }
        });
        // Drain script's own stderr so it can never block on a full pipe;
        // the terminal byte stream is the evidence surface.
        let mut stderr = child.stderr.take().expect("script stderr piped");
        tokio::spawn(async move {
            let mut chunk = [0u8; 4096];
            while stderr.read(&mut chunk).await.is_ok_and(|n| n > 0) {}
        });
        Self {
            child,
            stdin,
            screen,
            reader: Some(reader),
            _data_dir: data_dir,
        }
    }

    /// Everything the PTY has emitted so far, lossily decoded with CSI
    /// escape sequences removed. Ratatui diff-renders as cursor moves
    /// plus single cells, so a typed string is present in this stripped
    /// form but never contiguous in the raw byte stream; all needle
    /// checks (and failure diagnostics) read this form.
    fn text(&self) -> String {
        strip_csi(&String::from_utf8_lossy(
            &self.screen.lock().expect("screen lock"),
        ))
    }

    /// Positive wait: true once `needle` appears on screen or the deadline
    /// passes. The caller asserts on the result with the screen attached.
    /// Matching ignores whitespace on both sides: ratatui pads diff cells
    /// with spaces, so a typed URL appears as `h t t p : / / …` in the
    /// stripped stream and only becomes contiguous once spaces are gone.
    async fn wait_for(&self, needle: &str, within: Duration) -> bool {
        let needle_flat: String = needle.chars().filter(|c| !c.is_whitespace()).collect();
        let contains = |session: &Self| {
            let flat: String = session
                .text()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            flat.contains(&needle_flat)
        };
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            if contains(self) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        contains(self)
    }

    /// Send raw key bytes into the PTY (the binary is in raw mode by the
    /// time any test sends, so 0x03 arrives as a key event, not SIGINT).
    async fn send(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("stdin held until exit");
        stdin.write_all(bytes).await.expect("write keys to PTY");
        stdin.flush().await.expect("flush keys to PTY");
    }

    /// Wait for the `script` process to exit, bounded. Returns its status
    /// (with the `exec` wrapper forms used below, that is the binary's).
    async fn wait_exit(&mut self, within: Duration) -> std::process::ExitStatus {
        match tokio::time::timeout(within, self.child.wait()).await {
            Ok(joined) => joined.expect("collect script exit status"),
            Err(_) => {
                let _ = self.child.kill().await;
                panic!(
                    "PTY session did not exit within {within:?}; screen tail: {}",
                    tail(&self.text(), 1500)
                );
            }
        }
    }

    /// Join the screen reader (bounded) so final assertions see every byte.
    async fn finish_reading(&mut self) {
        if let Some(reader) = self.reader.take() {
            let _ = tokio::time::timeout(Duration::from_secs(3), reader).await;
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
    }
}

/// Remove CSI sequences (`ESC [ params final`) and lone control escapes
/// from captured terminal output. Harness parsing only — it mirrors no
/// production logic.
fn strip_csi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            out.push(ch);
            continue;
        }
        if let Some('[') = chars.next() {
            for next in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&next) {
                    break;
                }
            }
        }
    }
    out
}

fn tail(text: &str, chars: usize) -> String {
    let start = text.len().saturating_sub(chars);
    let start = (start..text.len())
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(text.len());
    text[start..].to_string()
}

/// Positive wait on a real server-side counter: the stall/fast handler has
/// actually been entered at least `hits` times.
async fn wait_for_hits(counter: &Arc<AtomicUsize>, hits: usize, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if counter.load(Ordering::SeqCst) >= hits {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    counter.load(Ordering::SeqCst) >= hits
}

/// The exported files for one `--out` prefix inside `dir`: exactly the
/// csv/json/summary triple, or whatever partial set is actually there.
fn exported_files(dir: &Path, prefix_name: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read export dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(prefix_name))
        })
        .collect();
    found.sort();
    found
}

/// Assert the B7 triple exists for `prefix_name` and return the summary.
fn assert_export_triple(dir: &Path, prefix_name: &str, screen: &str) -> serde_json::Value {
    let files = exported_files(dir, prefix_name);
    let names: Vec<String> = files
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    let has_suffix = |suffix: &str| names.iter().any(|name| name.ends_with(suffix));
    assert!(
        files.len() == 3
            && has_suffix(".csv")
            && has_suffix(".json")
            && has_suffix("_summary.json"),
        "a TUI run with --out must export exactly csv+json+summary for prefix \
         {prefix_name}: {names:?}; screen tail: {}",
        tail(screen, 1200)
    );
    let summary_path = files
        .iter()
        .find(|path| path.to_string_lossy().ends_with("_summary.json"))
        .expect("summary among the triple");
    serde_json::from_str(&std::fs::read_to_string(summary_path).expect("read summary"))
        .expect("summary must be valid JSON")
}

/// Drive the form: wait for the first frame (raw mode is on by then), type
/// the URL into the focused first field, Ctrl+R starts the run.
async fn start_run_from_form(session: &mut PtySession, url: &str) {
    assert!(
        session.wait_for("ruSTRESS", Duration::from_secs(20)).await,
        "the TUI form must render its first frame; screen tail: {}",
        tail(&session.text(), 1200)
    );
    // The PTY is a FIFO and raw mode is already on (first frame drawn), so
    // the URL bytes and Ctrl+R are consumed in stream order; the RUNNING
    // wait below is the positive proof the form accepted the typed URL
    // and started a run. (The typed URL itself is not matchable in the
    // diff-rendered byte stream: redraws interleave between cells.)
    session.send(url.as_bytes()).await;
    session.send(&[0x12]).await; // Ctrl+R
    assert!(
        session.wait_for("RUNNING", Duration::from_secs(20)).await,
        "Ctrl+R must start a real run (dashboard RUNNING); screen tail: {}",
        tail(&session.text(), 1200)
    );
}

/// The prefilled-flag TUI launch line: no `--url` (that routes headless),
/// `--out` plus rate/duration/timeout prefill the form and its config.
fn tui_args(rate: &str, duration: &str, timeout: &str, prefix: &Path) -> Vec<String> {
    vec![
        binary_path().to_string(),
        "--rate".to_string(),
        rate.to_string(),
        "--duration".to_string(),
        duration.to_string(),
        "--timeout".to_string(),
        timeout.to_string(),
        "--out".to_string(),
        prefix.to_str().unwrap().to_string(),
    ]
}

async fn counting_fast_router(counter: Arc<AtomicUsize>) -> Router {
    Router::new().route(
        "/fast",
        get(move |State(hits): State<Arc<AtomicUsize>>| async move {
            hits.fetch_add(1, Ordering::SeqCst);
            "ok"
        })
        .with_state(counter),
    )
}

// SCENE:   operator types digits 1 and 2 into the URL form field
// SEAM:    App::handle_key (global dispatch) -> RunnerView input handling
// ASSERTS: the digits land in the focused field and the view stays on the
//          form: the typed value is the original URL with "12" appended,
//          and the view is still Runner
// MUTANT:  keep the global '1'/'2' view-switch arms ahead of the form
//          handler in App::handle_key; '1' is discarded and '2' switches
//          to the Dashboard, so neither digit reaches any field (F-32)
#[test]
fn digits_1_and_2_reach_the_url_field() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));

    assert!(!app.handle_key(char_key('1')), "'1' must not quit");
    assert!(!app.handle_key(char_key('2')), "'2' must not quit");

    assert_eq!(
        app.view,
        AppView::Runner,
        "typing digits in a field must not switch views"
    );
    assert_eq!(
        app.runner_view.inputs[0].1.value(),
        "http://127.0.0.1:9/x12",
        "both digits must reach the focused URL field"
    );
}

// SCENE:   operator types digits 1 and 2 into the Duration form field
// SEAM:    App::handle_key (global dispatch) -> RunnerView input handling
// ASSERTS: with Duration focused (visible index 6 in RPS mode), '1' and
//          '2' append to the duration text ("1" -> "112") and the view
//          stays on the form — a port/duration made of 1s and 2s is
//          typable at all
// MUTANT:  keep the global '1'/'2' view-switch arms (F-32); the duration
//          keeps its initial text and '2' leaves the form for Dashboard
#[test]
fn digits_1_and_2_reach_the_duration_field() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.runner_view.focused_field = 6;

    assert!(!app.handle_key(char_key('1')), "'1' must not quit");
    assert!(!app.handle_key(char_key('2')), "'2' must not quit");

    assert_eq!(app.view, AppView::Runner, "the form must keep focus");
    assert_eq!(
        app.runner_view.inputs[6].1.value(),
        "112",
        "both digits must reach the focused Duration field"
    );
}

// SCENE:   operator on the Dashboard presses Esc to leave
// SEAM:    App::handle_key in Dashboard view
// ASSERTS: Esc in the Dashboard returns true (quit), as the dashboard
//          help bar advertises
// MUTANT:  keep the Dashboard handler ignoring every key except +/-;
//          Esc returns false and the operator is trapped (F-33)
#[test]
fn esc_quits_from_the_dashboard() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.view = AppView::Dashboard;

    assert!(
        app.handle_key(key(KeyCode::Esc)),
        "Esc must quit from the Dashboard"
    );
}

// SCENE:   operator on the form presses Esc to leave (control)
// SEAM:    App::handle_key in Runner view -> RunnerView::handle_input
// ASSERTS: Esc in the form still quits — the fix for the Dashboard must
//          not break the one Esc that already works
// MUTANT:  remove the Esc arm in RunnerView::handle_input while adding it
//          to the Dashboard; form Esc stops quitting
#[test]
fn esc_still_quits_from_the_form() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));

    assert!(
        app.handle_key(key(KeyCode::Esc)),
        "Esc must quit from the form"
    );
}

// SCENE:   operator edits Duration to 7 s in the form and presses Ctrl+R
// SEAM:    App::handle_key Ctrl+R in Runner view -> RunController start
//          -> DashboardView state
// ASSERTS: the started run switches to the Dashboard AND the dashboard's
//          duration is the new run's 7 s, not the 30 s the App was
//          constructed with — the drain timer must follow the real run
// MUTANT:  refresh nothing on start (reset only start_time/status); the
//          dashboard keeps draining against the stale construction-time
//          duration (F-34)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_r_refreshes_the_dashboard_duration_from_the_form() {
    let server = dummy_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.steady_dur_secs = 30;
    let mut app = App::new(cfg);

    // Focus Duration (visible index 6 in RPS mode) and replace "30" with
    // "7" through the real key path. '7' is used (not '1'/'2') so this
    // scene isolates the refresh defect from the digit defect above.
    app.runner_view.focused_field = 6;
    app.handle_key(key(KeyCode::Backspace));
    app.handle_key(key(KeyCode::Backspace));
    app.handle_key(char_key('7'));
    assert_eq!(
        app.runner_view.inputs[6].1.value(),
        "7",
        "the form edit itself must land before Ctrl+R"
    );

    let ctrl_r = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert!(!app.handle_key(ctrl_r), "Ctrl+R starts a run, not a quit");

    assert_eq!(
        app.view,
        AppView::Dashboard,
        "a successful Ctrl+R must switch to the Dashboard"
    );
    assert_eq!(
        app.dash_view.duration,
        Duration::from_secs(7),
        "the dashboard drain timer must follow the form's new duration"
    );

    app.controller.shutdown().await;
}

// SCENE:   embedder/operator starts the TUI with CLI-supplied bounds, then
//          reads the form back into a Config to start a run
// SEAM:    RunnerView::new(initial) -> RunnerView::get_config()
// ASSERTS: timeout, concurrency ceiling and both pool bounds survive the
//          round trip unchanged (7 s / 33 / 9 / 4 s), instead of being
//          replaced by literals
// MUTANT:  keep the hardcoded timeout 30 / max_concurrency 1000 / pool
//          64 / idle 15 in get_config; every CLI value is silently
//          discarded when a run starts from the form (F-35)
#[test]
fn get_config_preserves_the_initial_timeout_concurrency_and_pool() {
    let mut initial = cfg_for("http://127.0.0.1:9/x");
    initial.timeout_secs = 7;
    initial.max_concurrency = 33;
    initial.pool_max_idle_per_host = 9;
    initial.pool_idle_timeout_secs = 4;

    let view = RunnerView::new(initial);
    let cfg = view.get_config().expect("a valid form resolves");

    assert_eq!(cfg.timeout_secs, 7, "timeout must come from the CLI config");
    assert_eq!(
        cfg.max_concurrency, 33,
        "the concurrency ceiling must come from the CLI config"
    );
    assert_eq!(
        cfg.pool_max_idle_per_host, 9,
        "the pool idle-per-host bound must come from the CLI config"
    );
    assert_eq!(
        cfg.pool_idle_timeout_secs, 4,
        "the pool idle timeout must come from the CLI config"
    );
}

// SCENE:   operator starts a run from the dashboard against the dummy /fast target
// SEAM:    RunController::start -> engine traffic -> controller.stats()/poll() snapshot
// ASSERTS: requests and successes accumulate, fail == 0, and shutdown leaves nothing running
// MUTANT:  never call engine.run() from RunController::start; requests stay at zero
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn starting_a_run_generates_real_traffic() {
    let server = dummy_server().await;
    let cfg = Config {
        url: server.url("/fast"),
        mode: Mode::Rps,
        target_rps: 200,
        steady_dur_secs: 3,
        timeout_secs: 10,
        ..Config::default()
    };

    let mut controller = RunController::new();
    controller.start(cfg).expect("run starts");

    assert!(
        controller.is_running(),
        "a started run must report itself in flight"
    );

    let snap = wait_for_controller(&mut controller, "requests to accumulate", |s| {
        s.requests > 0 && s.success > 0
    })
    .await;

    assert!(
        snap.requests > 0,
        "the dashboard's whole purpose is traffic; zero requests means the \\
         engine was never started"
    );
    assert_eq!(
        snap.success, snap.requests,
        "every request to a healthy route must succeed, got {} of {}",
        snap.success, snap.requests
    );
    assert_eq!(
        snap.fail, 0,
        "no failures expected against the dummy server"
    );

    controller.stop();
    controller.shutdown().await;

    assert!(
        !controller.is_running(),
        "shutdown must leave nothing in flight"
    );
}

// SCENE:   operator starts a long run and stops it explicitly
// SEAM:    RunController::stop + shutdown() -> drained snapshot counters
// ASSERTS: counters do not go backwards, inflight == 0, and the run task is joined
// MUTANT:  make shutdown() cancel without joining or draining; inflight or is_running stays non-zero
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_run_drains_and_keeps_its_counters() {
    let server = dummy_server().await;
    let cfg = Config {
        url: server.url("/fast"),
        mode: Mode::Rps,
        target_rps: 100,
        // Long enough that only the explicit stop can end it, so this exercises
        // cancellation rather than the natural end of the schedule.
        steady_dur_secs: 600,
        timeout_secs: 10,
        ..Config::default()
    };

    let mut controller = RunController::new();
    controller.start(cfg).expect("run starts");

    let before = wait_for_controller(&mut controller, "traffic to start", |s| s.requests > 0).await;

    controller.stop();
    controller.shutdown().await;

    let after = controller
        .stats()
        .expect("counters survive shutdown so the summary can report them")
        .snapshot();

    assert!(
        after.requests >= before.requests,
        "counters must not go backwards across a stop: {} -> {}",
        before.requests,
        after.requests
    );
    assert!(
        after.inflight == 0,
        "the drain barrier must release every in-flight request, got {}",
        after.inflight
    );
    assert!(
        !controller.is_running(),
        "the run task must be joined, not abandoned"
    );
}

// SCENE:   operator starts a second run while one is already in flight
// SEAM:    RunController::start (second call) -> error, first run untouched
// ASSERTS: the second start returns Err
// MUTANT:  silently replace the in-flight run on a second start; the second start returns Ok and orphans the first task
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_start_is_refused_rather_than_silently_replacing_the_run() {
    let server = dummy_server().await;
    let cfg = Config {
        url: server.url("/fast"),
        steady_dur_secs: 600,
        ..Config::default()
    };

    let mut controller = RunController::new();
    controller.start(cfg.clone()).expect("first run starts");

    let second = controller.start(cfg);
    assert!(
        second.is_err(),
        "starting a second run while one is in flight must be refused, not \
         silently orphan the first run's task and its counters"
    );

    controller.stop();
    controller.shutdown().await;
}

// SCENE:   the TUI loop unwinds (controller dropped) while a run is in flight
// SEAM:    RunController Drop -> engine cancellation -> stats handle at quiescence
// ASSERTS: after drop, inflight reaches 0 and the request count freezes
// MUTANT:  delete the Drop impl in RunController; the detached engine keeps generating traffic
/// Dropping a controller without `shutdown` still cancels its run.
///
/// A draw error or panic in the TUI loop unwinds past the normal shutdown call.
/// Without a `Drop` impl the engine task is detached and keeps generating load
/// with no observer and no way to stop it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropping_the_controller_cancels_an_in_flight_run() {
    let server = dummy_server().await;
    let cfg = Config {
        url: server.url("/fast"),
        target_rps: 100,
        steady_dur_secs: 600,
        ..Config::default()
    };

    let mut controller = RunController::new();
    controller.start(cfg).expect("run starts");
    let stats = controller.stats().cloned().expect("stats handle");

    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while stats.snapshot().requests == 0 && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(stats.snapshot().requests > 0, "the run must have started");

    drop(controller);

    // Quiescence proof: poll with a deadline until inflight == 0 and the
    // request count is unchanged across consecutive polls, then read again.
    // A detached run at 100 rps adds requests between polls, so it cannot
    // satisfy the consecutive-poll equality.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut previous = stats.snapshot();
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "the dropped run never reached quiescence: requests={} inflight={}",
            previous.requests,
            previous.inflight
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        let current = stats.snapshot();
        if current.inflight == 0 && current.requests == previous.requests {
            assert_eq!(
                stats.snapshot().requests,
                current.requests,
                "the detached run kept generating traffic after the controller was dropped"
            );
            break;
        }
        previous = current;
    }
}

// SCENE:   the signal handler's drain half, exercised through its proxy seam
// SEAM:    RunController::start -> traffic -> shutdown() -> drained counters
// ASSERTS: shutdown() returns only after in-flight work drains (inflight 0),
//          the run task is joined, and counters survive for the summary
// MUTANT:  make shutdown() cancel without joining; inflight or is_running
//          would still be non-zero when it returns and this test goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn controller_shutdown_drains_in_flight_work_before_returning() {
    let server = serve(Router::new().route(
        "/stalled",
        get(|| async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            "ok"
        }),
    ))
    .await;
    let cfg = Config {
        url: server.url("/stalled"),
        target_rps: 100,
        steady_dur_secs: 600,
        timeout_secs: 10,
        ..Default::default()
    };

    let mut controller = RunController::new();
    controller.start(cfg).expect("run starts");

    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.stats().expect("stats").snapshot().requests == 0 {
        assert!(
            Instant::now() < deadline,
            "the proxy run never produced traffic, so the drain assertion \
             below would be vacuous"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    tokio::time::timeout(Duration::from_secs(5), controller.shutdown())
        .await
        .expect("shutdown must return once drained, not hang on in-flight work");

    let snapshot = controller
        .stats()
        .expect("counters survive shutdown")
        .snapshot();
    assert!(
        snapshot.requests > 0,
        "the proxy run must have executed requests: {snapshot:?}"
    );
    assert_eq!(
        snapshot.inflight, 0,
        "shutdown must not return while admitted work is still in flight"
    );
    assert!(
        !controller.is_running(),
        "shutdown must join the run task, not merely cancel it"
    );
}

// SCENE:   a run reaches its duration, draining begins, then the run task
//          finishes without another stats snapshot arriving
// SEAM:    App frame path: ratatui Terminal::draw -> App::render (the
//          per-tick path the event loop drives), repeated frames with no
//          intervening handle_stats call
// ASSERTS: after a frame, the dashboard has left DRAINING: status is
//          FINISHED, draining and run_active are false
// MUTANT:  keep the FINISHED transition only inside handle_stats (today);
//          frames never re-check controller liveness, so the status
//          stays DRAINING after every frame and this test goes red (B4)
#[test]
fn frames_after_the_run_ends_transition_draining_to_finished() {
    let mut app = draining_app();
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).expect("test terminal");

    terminal
        .draw(|frame| app.render(frame, frame.area()))
        .expect("frame draws");
    // Header/footer areas are part of App::render; also drive one direct
    // render at a dashboard-sized rect in case the backend path differs.
    let area = Rect::new(0, 0, 100, 30);
    terminal
        .draw(|frame| app.render(frame, area))
        .expect("second frame draws");

    assert_eq!(
        app.dash_view.status, "FINISHED",
        "the frame/tick path must notice the finished run and finish the dashboard"
    );
    assert!(!app.draining, "draining must clear once finished");
    assert!(
        !app.run_active,
        "the run must no longer be active once finished"
    );
}

// SCENE:   same wedged state, but the final snapshot does arrive
// SEAM:    App::handle_stats (control)
// ASSERTS: handle_stats still performs the DRAINING -> FINISHED
//          transition its current code implements. Positive control
//          proving the frame-path test above measures the missing tick
//          re-check, not a broken FINISHED transition in general.
// MUTANT:  delete the FINISHED arm in handle_stats; this control goes red
//          along with the feature (B4 control)
#[test]
fn a_late_snapshot_still_transitions_draining_to_finished() {
    let mut app = draining_app();

    app.handle_stats(StatsSnapshot::default());

    assert_eq!(app.dash_view.status, "FINISHED");
    assert!(!app.draining);
    assert!(!app.run_active);
}

// SCENE:   operator presses Ctrl+C while the dashboard is draining
// SEAM:    App::handle_key Ctrl+C (control for B5b)
// ASSERTS: Ctrl+C still reports quit (returns true) while draining — the
//          key path is not swallowed by the draining state.
//          NOTE: this pins only the App key seam. Inside run_tui the
//          shutdown phase cancels the event task and polls only process
//          signals, so a second Ctrl+C *byte* during drain force-quits
//          nothing today and is unreachable without a TTY (see baseline
//          report, B5b blocker).
// MUTANT:  swallow Ctrl+C while draining; quit never registers and this
//          control goes red (B5b control)
#[test]
fn ctrl_c_still_quits_while_draining() {
    let mut app = draining_app();

    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(
        app.handle_key(ctrl_c),
        "Ctrl+C must quit even while the dashboard is draining"
    );
}

// SCENE:   operator launches the TUI with --out prefilled, types the target
//          URL into the form, presses Ctrl+R, the run finishes naturally,
//          Esc quits the dashboard
// SEAM:    real binary under PTY -> form (typed URL + Ctrl+R) -> RUNNING ->
//          FINISHED -> Esc -> cli tui_mode export via run_tui outcome ->
//          csv+json+summary files on disk
// ASSERTS: exit 0; exactly three artifacts exist for the prefix; the
//          summary reports a real run (total_requests > 0, total_fail == 0)
//          and the screen shows all three positional "Exported:" notices
// MUTANT:  drop the out_prefix export in `commands::tui_mode::run_tui`
//          (or stop preserving out_prefix in RunnerView::new); the run
//          still completes and quits cleanly but no files appear (B7)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tui_run_with_out_prefix_exports_csv_json_and_summary() {
    let hits = Arc::new(AtomicUsize::new(0));
    let server = serve(counting_fast_router(Arc::clone(&hits)).await).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix = dir.path().join("tui-export");

    let inner = format!(
        "stty rows 40 cols 120; exec {}",
        shell_line(&tui_args("20", "2", "5", &prefix))
    );
    let mut session = PtySession::spawn(&inner);
    start_run_from_form(&mut session, &server.url("/fast")).await;

    assert!(
        session.wait_for("FINISHED", Duration::from_secs(20)).await,
        "the 2 s run must reach FINISHED on the dashboard; screen tail: {}",
        tail(&session.text(), 1200)
    );
    assert!(
        hits.load(Ordering::SeqCst) > 0,
        "control: the target must have served real requests before FINISHED"
    );

    session.send(&[0x1b]).await; // Esc quits the dashboard
    let status = session.wait_exit(Duration::from_secs(20)).await;
    session.finish_reading().await;
    let screen = session.text();

    assert_eq!(
        status.code(),
        Some(0),
        "a natural finish plus Esc quit must exit 0; screen tail: {}",
        tail(&screen, 1500)
    );
    let summary = assert_export_triple(dir.path(), "tui-export", &screen);
    let total = summary["total_requests"]
        .as_u64()
        .expect("total_requests must be an integer");
    assert!(
        total > 0,
        "the exported summary must describe a real run, got total_requests={total}: {summary}"
    );
    assert_eq!(
        summary["total_fail"], 0,
        "the fast target must not fail a single request: {summary}"
    );
    let exported_notices = screen.matches("Exported:").count();
    assert_eq!(
        exported_notices,
        3,
        "all three export notices must be printed (csv, json, summary): {screen:?}",
        screen = tail(&screen, 1200)
    );
}

// SCENE:   operator starts a TUI run against a target stalled for 60 s,
//          presses Ctrl+C to quit (shutdown/drain begins), and presses
//          Ctrl+C again as a raw byte while the drain is in flight
// SEAM:    real binary under PTY (raw mode) -> Ctrl+C key -> run_tui drain
//          select -> second 0x03 -> force-quit -> TerminalGuard::drop ->
//          shell `stty -a` probe on the same PTY
// ASSERTS: every attempt exits 130 promptly (< 10 s from the double byte)
//          with canonical+echo terminal mode restored; at least one of at
//          most three attempts shows the force-quit signature — exit 130
//          with NO exported reports and no post-run summary, which only
//          the drain-select key arm can produce (a completed drain
//          exports partials and prints the summary, see the SIGINT pin)
// MUTANT:  delete the Ctrl+C key arm from the drain select in
//          `tui::run_tui` (keep the process-signal arm); every attempt
//          then drains, exports partials, and prints a summary, so the
//          force-quit signature never appears and this test goes red (B5b)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_ctrl_c_byte_during_drain_force_quits_130_and_restores_terminal() {
    let hits = Arc::new(AtomicUsize::new(0));
    let stall_hits = Arc::clone(&hits);
    let server = serve(
        Router::new().route(
            "/stall",
            get(move |State(seen): State<Arc<AtomicUsize>>| async move {
                seen.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_secs(60)).await;
                "ok"
            })
            .with_state(stall_hits),
        ),
    )
    .await;
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix = dir.path().join("force-quit");

    let mut force_quit_seen = false;
    let mut attempts_report: Vec<String> = Vec::new();
    for attempt in 0..3 {
        for stale in exported_files(dir.path(), "force-quit") {
            let _ = std::fs::remove_file(stale);
        }
        let inner = format!(
            "stty rows 40 cols 120; {line}; ec=$?; echo RUSTRESS_EXIT=$ec; stty -a",
            line = shell_line(&tui_args("20", "60", "120", &prefix))
        );
        let mut session = PtySession::spawn(&inner);
        start_run_from_form(&mut session, &server.url("/stall")).await;

        let baseline = hits.load(Ordering::SeqCst);
        assert!(
            wait_for_hits(&hits, baseline + 5, Duration::from_secs(15)).await,
            "control: stalled requests must be genuinely in flight before quitting \
             (attempt {attempt}); screen tail: {}",
            tail(&session.text(), 1200)
        );

        // Both Ctrl+C bytes in one write: the first breaks the event loop
        // into the drain; the second is already queued in the PTY when the
        // drain select starts polling, exactly as a fast double-press
        // under a real terminal arrives.
        let sent_at = Instant::now();
        session.send(&[0x03, 0x03]).await;
        let _status = session.wait_exit(Duration::from_secs(20)).await;
        let elapsed = sent_at.elapsed();
        session.finish_reading().await;
        let screen = session.text();
        drop(session);

        assert!(
            elapsed < Duration::from_secs(10),
            "force-quit must land well inside the budget, took {elapsed:?} \
             (attempt {attempt}); screen tail: {}",
            tail(&screen, 1500)
        );
        assert!(
            screen.contains("RUSTRESS_EXIT=130"),
            "the binary must exit 130 after the double Ctrl+C (attempt {attempt}); \
             screen tail: {}",
            tail(&screen, 1500)
        );

        // Terminal restoration, probed by `stty -a` on the same PTY after
        // the binary exits: canonical mode and echo back ON (raw mode
        // would show as the negative tokens -icanon / -echo).
        let stty_tail = screen
            .rsplit("RUSTRESS_EXIT=")
            .next()
            .expect("exit marker present (asserted above)");
        let tokens: Vec<&str> = stty_tail.split_whitespace().collect();
        assert!(
            tokens.contains(&"icanon") && !tokens.contains(&"-icanon"),
            "canonical mode must be restored after force-quit (attempt {attempt}); \
             stty tail: {}",
            tail(stty_tail, 600)
        );
        assert!(
            tokens.contains(&"echo") && !tokens.contains(&"-echo"),
            "echo must be restored after force-quit (attempt {attempt}); \
             stty tail: {}",
            tail(stty_tail, 600)
        );

        let files = exported_files(dir.path(), "force-quit");
        let summary_printed = screen.contains("SUMMARY");
        attempts_report.push(format!(
            "attempt {attempt}: exit130 in {elapsed:?}, files={}, summary_printed={summary_printed}",
            files.len()
        ));
        if files.is_empty() && !summary_printed {
            force_quit_seen = true;
            break;
        }
    }
    assert!(
        force_quit_seen,
        "at least one attempt must take the force-quit path (130, no exports, \
         no summary) — that signature is only reachable through the second \
         Ctrl+C key arm of the drain select; attempts: {attempts_report:?}"
    );
}

// SCENE:   operator sends SIGINT to a TUI run against a fast target with
//          --out set; the run has already served real requests
// SEAM:    real binary under PTY -> kill -INT <binary pid> -> ShutdownSignals
//          breaks the loop -> drain completes -> TuiRunOutcome{signalled}
//          -> cli shell exports partials -> exit 130
// ASSERTS: exit code 130 within a bounded wait; the csv+json+summary
//          triple exists for the prefix; the exported summary describes
//          the partial run (total_requests > 0 — the same requests the
//          target counted before the signal), and the screen shows the
//          post-run SUMMARY plus the export notices
// MUTANT:  skip the export when `signalled` is set in
//          `commands::tui_mode::run_tui`, or report the outcome without
//          the signalled flag; the process then exits 0 and/or writes no
//          files, and this test goes red (F3 drained-export choice)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sigint_during_tui_run_exits_130_and_exports_partial_reports() {
    let hits = Arc::new(AtomicUsize::new(0));
    let server = serve(counting_fast_router(Arc::clone(&hits)).await).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix = dir.path().join("sigint-export");
    let pidfile = dir.path().join("binary.pid");

    // `echo $$` before `exec`: the shell records its pid, then exec keeps
    // that pid for the binary, so the test can signal the binary itself —
    // not `script` or the shell — exactly as an operator's terminal would
    // deliver SIGINT to the foreground process.
    let inner = format!(
        "stty rows 40 cols 120; echo $$ > {}; exec {}",
        shell_quote(pidfile.to_str().unwrap()),
        shell_line(&tui_args("20", "60", "5", &prefix))
    );
    let mut session = PtySession::spawn(&inner);
    start_run_from_form(&mut session, &server.url("/fast")).await;

    assert!(
        wait_for_hits(&hits, 5, Duration::from_secs(15)).await,
        "control: the run must have served real requests before SIGINT; \
         screen tail: {}",
        tail(&session.text(), 1200)
    );
    let served_before_signal = hits.load(Ordering::SeqCst);

    // Positive wait for the pidfile the wrapper shell wrote before exec.
    let pid_deadline = Instant::now() + Duration::from_secs(10);
    let pid_text = loop {
        if let Ok(text) = std::fs::read_to_string(&pidfile) {
            break text;
        }
        assert!(
            Instant::now() < pid_deadline,
            "the wrapper shell must record the binary pid before exec"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let pid: u32 = pid_text.trim().parse().expect("pidfile holds a pid");

    let sent_at = Instant::now();
    let killed = std::process::Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .output()
        .expect("run kill");
    assert!(
        killed.status.success(),
        "SIGINT must reach the binary pid {pid}: {}",
        String::from_utf8_lossy(&killed.stderr)
    );

    let status = session.wait_exit(Duration::from_secs(20)).await;
    let elapsed = sent_at.elapsed();
    session.finish_reading().await;
    let screen = session.text();

    assert!(
        elapsed < Duration::from_secs(10),
        "the drained SIGINT exit must be prompt, took {elapsed:?}; screen tail: {}",
        tail(&screen, 1500)
    );
    assert_eq!(
        status.code(),
        Some(130),
        "a SIGINT-drained TUI run must exit 130; screen tail: {}",
        tail(&screen, 1500)
    );
    assert!(
        screen.contains("SUMMARY"),
        "the drained exit must print the post-run summary; screen tail: {}",
        tail(&screen, 1500)
    );

    let summary = assert_export_triple(dir.path(), "sigint-export", &screen);
    let total = summary["total_requests"]
        .as_u64()
        .expect("total_requests must be an integer");
    assert!(
        total > 0 && (total as usize) <= served_before_signal + 64,
        "the partial export must describe the pre-signal run: summary \
         total_requests={total}, target counted {served_before_signal} hits \
         before SIGINT (small in-flight allowance for the drain window): {summary}"
    );
}

/// Render `app` into an 80x24 TestBackend and return the buffer text.
fn rendered_text_at_80x24(app: &mut App) -> String {
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| app.render(frame, frame.area()))
        .expect("frame draws at 80x24");
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

// SCENE:   a start failure longer than the terminal is wide (over 100
//          chars) is reported while the operator is on an 80x24 screen
// SEAM:    App::render -> render_status_overlay -> TestBackend buffer
// ASSERTS: a short status message is visible at 80x24 (control: the seam
//          can see the overlay at all), and the >=100-char message's
//          opening marker is visible too — the overlay must clamp to
//          the screen instead of refusing to draw past its own width
// MUTANT:  guard visibility on the unclamped block width
//          (`area.width < msg.len()+6 -> return`); at 80x24 with a
//          100+ char error the overlay never draws and the marker
//          assertion goes red (ticket 02)
#[test]
fn a_long_status_overlay_is_visible_at_80x24() {
    let mut control = App::new(cfg_for("http://127.0.0.1:9/x"));
    control.status_msg = Some("cannot start: ZZSHORTMARKER".to_string());
    let control_text = rendered_text_at_80x24(&mut control);
    assert!(
        control_text.contains("ZZSHORTMARKER"),
        "control: a short status message must render at 80x24: {control_text:?}"
    );

    let long_msg = format!("cannot start: ZZOVERLAYSTART {}", "x".repeat(120));
    assert!(
        long_msg.len() >= 100,
        "fixture error must be at least 100 chars, got {}: {long_msg}",
        long_msg.len()
    );
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.status_msg = Some(long_msg);
    let text = rendered_text_at_80x24(&mut app);
    assert!(
        text.contains("ZZOVERLAYSTART"),
        "a >=100-char error overlay must be visible at 80x24, not skipped \
         for exceeding the width: {text:?}"
    );
}

// SCENE:   operator runs the TUI against a stalled target at a rate the
//          generator cannot sustain (the run sheds and is measurement-
//          invalid), then sends SIGINT mid-run
// SEAM:    real binary under PTY -> shed run -> kill -INT <binary pid> ->
//          drain -> TuiRunOutcome{signalled} + invalid measurement ->
//          cli shell precedence -> exit 130 + partial exports
// ASSERTS: exit exactly 130 (signal outranks the invalid-measurement
//          exit 1), the export triple exists, and the exported summary
//          proves the run really shed (dropped_scheduled > 0) and ran
//          (total_requests > 0) before the signal
// MUTANT:  check measurement_invalid before signalled in
//          `commands::tui_mode::run_tui`; a shed, signalled run exits 1
//          and this test goes red (ticket 02 shell precedence).
//          NOTE: the deeper `run_tui` tail precedence (signalled over a
//          recorded run_failure) has no reachable black-box trigger —
//          run_failure is set only by a panicked run task, and no
//          production input was found that panics the engine task —
//          so that branch is a documented blocker, not white-box faked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sigint_during_a_shed_tui_run_exits_130_not_1_and_exports() {
    let hits = Arc::new(AtomicUsize::new(0));
    let stall_hits = Arc::clone(&hits);
    let server = serve(
        Router::new().route(
            "/stalled",
            get(move |State(seen): State<Arc<AtomicUsize>>| async move {
                seen.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(300)).await;
                "ok"
            })
            .with_state(stall_hits),
        ),
    )
    .await;
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix = dir.path().join("shed-sigint");
    let pidfile = dir.path().join("binary.pid");

    let inner = format!(
        "stty rows 40 cols 120; echo $$ > {}; exec {}",
        shell_quote(pidfile.to_str().unwrap()),
        shell_line(&tui_args("2000", "60", "5", &prefix))
    );
    let mut session = PtySession::spawn(&inner);
    start_run_from_form(&mut session, &server.url("/stalled")).await;

    // 128 form-default permits against 300 ms stalls at 2000 rps shed
    // within the first burst; >128 handler entries prove saturation.
    assert!(
        wait_for_hits(&hits, 140, Duration::from_secs(15)).await,
        "control: the stalled target must be saturated before SIGINT \
         (hits={}); screen tail: {}",
        hits.load(Ordering::SeqCst),
        tail(&session.text(), 1200)
    );

    let pid_deadline = Instant::now() + Duration::from_secs(10);
    let pid_text = loop {
        if let Ok(text) = std::fs::read_to_string(&pidfile) {
            break text;
        }
        assert!(
            Instant::now() < pid_deadline,
            "the wrapper shell must record the binary pid before exec"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let pid: u32 = pid_text.trim().parse().expect("pidfile holds a pid");

    let killed = std::process::Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .output()
        .expect("run kill");
    assert!(
        killed.status.success(),
        "SIGINT must reach the binary pid {pid}: {}",
        String::from_utf8_lossy(&killed.stderr)
    );

    let status = session.wait_exit(Duration::from_secs(20)).await;
    session.finish_reading().await;
    let screen = session.text();

    assert_eq!(
        status.code(),
        Some(130),
        "signalled must outrank the shed run's measurement-invalid exit 1; \
         screen tail: {}",
        tail(&screen, 1500)
    );
    assert!(
        screen.contains("SUMMARY"),
        "the drained signal exit must print the partial summary; \
         screen tail: {}",
        tail(&screen, 1500)
    );

    let summary = assert_export_triple(dir.path(), "shed-sigint", &screen);
    let dropped = summary["dropped_scheduled"]
        .as_u64()
        .expect("dropped_scheduled must be an integer");
    assert!(
        dropped > 0,
        "control: the run must really have shed before the signal, \
         otherwise the precedence assertion above is vacuous: {summary}"
    );
    let total = summary["total_requests"]
        .as_u64()
        .expect("total_requests must be an integer");
    assert!(
        total > 0,
        "the partial export must describe the pre-signal run: {summary}"
    );
}

#[test]
fn default_theme_paints_every_cell_opaque() {
    use ratatui::style::Color;
    use rustress::tui::ThemeName;

    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.set_theme(ThemeName::Rustress, false);
    for view in [AppView::Runner, AppView::Dashboard, AppView::History] {
        app.view = view;
        let backend = TestBackend::new(120, 32);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| app.render(frame, frame.area()))
            .expect("frame draws");
        let buf = terminal.backend().buffer();
        for (idx, cell) in buf.content().iter().enumerate() {
            let x = idx as u16 % buf.area.width;
            let y = idx as u16 / buf.area.width;
            assert_ne!(
                cell.bg,
                Color::Reset,
                "view {view:?} cell ({x},{y}) {:?} leaked transparent Color::Reset",
                cell.symbol()
            );
        }
    }
}

#[test]
fn shift_left_and_shift_right_cycle_views_both_directions() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    let shift_left = KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT);
    let shift_right = KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT);

    assert_eq!(app.view, AppView::Runner);
    assert!(!app.handle_key(shift_right));
    assert_eq!(app.view, AppView::Dashboard);
    assert!(!app.handle_key(shift_right));
    assert_eq!(app.view, AppView::History);
    assert!(!app.handle_key(shift_right));
    assert_eq!(app.view, AppView::Runner);

    assert!(!app.handle_key(shift_left));
    assert_eq!(app.view, AppView::History);
    assert!(!app.handle_key(shift_left));
    assert_eq!(app.view, AppView::Dashboard);
    assert!(!app.handle_key(shift_left));
    assert_eq!(app.view, AppView::Runner);
}

#[test]
fn history_click_and_enter_inspect_in_place_only_r_loads_setup() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    use rustress::history::{HistoryEntry, HistoryStore};

    let dir = tempfile::tempdir().expect("temp history dir");
    let store = HistoryStore::new(dir.path().join("runs"));
    let cfg = cfg_for("http://127.0.0.1:8080/one");
    let snap = StatsSnapshot {
        requests: 100,
        success: 100,
        ..StatsSnapshot::default()
    };
    let mut e1 = HistoryEntry::from_run(&cfg, &snap);
    e1.id = "1000-000000001".to_string();
    e1.timestamp = 1000;
    let mut e2 = HistoryEntry::from_run(&cfg_for("http://127.0.0.1:8080/two"), &snap);
    e2.id = "2000-000000001".to_string();
    e2.timestamp = 2000;
    store.save(&e1).expect("save e1");
    store.save(&e2).expect("save e2");

    let mut app = App::new(cfg);
    app.history_view = rustress::tui::views::HistoryView::new(Some(store));
    app.view = AppView::History;

    let backend = TestBackend::new(120, 32);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| app.render(frame, frame.area()))
        .expect("draw history");

    // Click second entry row: must select index 1 and stay in History view.
    let second_row = app.history_view.row_rects[1];
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: second_row.x + 1,
        row: second_row.y,
        modifiers: KeyModifiers::NONE,
    });
    assert_eq!(app.view, AppView::History);
    assert_eq!(app.history_view.selected, 1);

    // Pressing Enter stays in History view (inspect only).
    assert!(!app.handle_key(key(KeyCode::Enter)));
    assert_eq!(app.view, AppView::History);

    // Pressing 'r' loads that entry's config into Setup.
    assert!(!app.handle_key(char_key('r')));
    assert_eq!(app.view, AppView::Runner);
    assert_eq!(
        app.runner_view.inputs[0].1.value(),
        "http://127.0.0.1:8080/one"
    );
}
