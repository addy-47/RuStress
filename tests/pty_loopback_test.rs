//! ============================================================================
//! pty_loopback_test — loop-back adversarial pins for 0ca24bf (fixes1 F3)
//! ============================================================================
//! Category     : Integration Test (real binary under a real PTY)
//! Component    : `rustress` binary TUI path — form start (Ctrl+R), quit
//!                keys, process SIGINT, drained-export wiring (B7), and the
//!                raw-mode second-Ctrl+C force-quit during drain (B5b)
//! Prerequisites: `script` (util-linux PTY) and `kill` from the host, the
//!                same mechanism `binary_blockers_test` already relies on
//! Execution    : cargo test --test pty_loopback_test
//! ============================================================================
//!
//! Scene notes (confirmed against the live binary before encoding):
//! - The TUI is entered only with an empty URL (`main.rs` routes a non-empty
//!   URL to headless). Flags still prefill the form: `--rate`, `--duration`,
//!   `--timeout` and `--out` land in the initial `Config`, and
//!   `RunnerView::new` preserves `out_prefix` verbatim. So the reachable
//!   scene is: launch with prefilled flags (no `--url`), type the URL into
//!   the focused first field, Ctrl+R starts the run.
//! - A drained signal exit exports partial reports and exits 130. A
//!   force-quit (second Ctrl+C byte consumed by the drain select in
//!   `tui::run_tui`) returns the marker error directly: exit 130, terminal
//!   restored, and NO summary/export. That absence-after-quiescence is the
//!   observable signature distinguishing the two paths, and it is what the
//!   B5b pin asserts (bounded attempts, because the signature depends on
//!   the second byte being queued before the drain completes).

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::routing::get;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};

use common::serve;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_rustress")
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
}

impl PtySession {
    /// Spawn `script -qec <inner> /dev/null` with piped stdin/stdout.
    fn spawn(inner: &str) -> Self {
        let mut child = Command::new("script")
            .args(["-qec", inner, "/dev/null"])
            .env("TERM", "xterm-256color")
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
        session.wait_for("RUSTRESS", Duration::from_secs(20)).await,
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
        binary().to_string(),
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
