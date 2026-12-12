//! ============================================================================
//! signal_shutdown_test — a process signal drains the run and exits 130
//! ============================================================================
//! Category     : Integration Test
//! Component    : `cli` headless monitor + `tui::app::run_tui` signal race
//! Prerequisites: none (real binary process, real dummy target on a socket)
//! Execution    : cargo test --test signal_shutdown_test
//! ============================================================================
//!
//! Ticket 01 / F-01: only a raw-mode Ctrl+C *key event* exits cleanly today.
//! An external SIGINT/SIGTERM kills the process by signal, so the run never
//! drains and the TUI never restores. These tests send real signals to the
//! real binary (the production entry seam) and assert on its exit code and
//! partial summary — the observable terminal exit.

mod common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use axum::Router;
use axum::routing::get;

use rustress::core::config::Config;
use rustress::runner::RunController;

use common::{dummy_server, serve};

/// Spawn the shipped binary headless against `url`, signal it after it has
/// had time to start producing traffic, and collect its exit.
async fn signalled_headless_run(signal: &str, url: &str) -> (Option<i32>, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args(["--url", url, "--rate", "20", "--duration", "60", "--quiet"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the rustress binary");

    tokio::time::sleep(Duration::from_millis(1_200)).await;

    let killed = Command::new("kill")
        .args([signal, &child.id().to_string()])
        .output()
        .expect("run kill");
    assert!(
        killed.status.success(),
        "kill {signal} must reach the child: {}",
        String::from_utf8_lossy(&killed.stderr)
    );

    let deadline = Instant::now() + Duration::from_secs(8);
    while child.try_wait().expect("poll child").is_none() {
        assert!(
            Instant::now() < deadline,
            "the binary did not exit within 8s of {signal}; a signal that \
             neither drains nor exits wedges every scripted pipeline"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let output = child.wait_with_output().expect("collect binary output");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

// SCENE:   operator (or CI) sends SIGTERM to a headless run
// SEAM:    real binary process -> signal -> drain -> partial summary -> exit 130
// ASSERTS: exit code is Some(130) (clean exit after drain, not death by signal)
//          and stdout carries the partial summary counters
// MUTANT:  delete the signal race in the headless monitor; the process then
//          dies by SIGTERM, `code()` is None, and this test goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sigterm_to_a_headless_run_drains_and_exits_130() {
    let server = dummy_server().await;

    let (code, stdout, _stderr) =
        signalled_headless_run("-TERM", &server.url("/fast")).await;

    assert_eq!(
        code,
        Some(130),
        "SIGTERM must become a clean exit 130 after drain, not death by \
         signal (None) or a full-length run: stdout={stdout:?}"
    );
    assert!(
        stdout.contains("RESULTS") && stdout.contains("Requests:"),
        "a signalled headless run must print its partial summary: {stdout:?}"
    );
}

// SCENE:   operator sends SIGINT to a headless run
// SEAM:    real binary process -> signal -> drain -> partial summary -> exit 130
// ASSERTS: exit code is Some(130) and stdout carries the partial summary
// MUTANT:  handle SIGTERM but forget SIGINT in the shared helper; this test
//          goes red while the SIGTERM test stays green
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sigint_to_a_headless_run_drains_and_exits_130() {
    let server = dummy_server().await;

    let (code, stdout, _stderr) =
        signalled_headless_run("-INT", &server.url("/fast")).await;

    assert_eq!(
        code,
        Some(130),
        "SIGINT must become a clean exit 130 after drain, not death by \
         signal (None) or a full-length run: stdout={stdout:?}"
    );
    assert!(
        stdout.contains("RESULTS") && stdout.contains("Requests:"),
        "a signalled headless run must print its partial summary: {stdout:?}"
    );
}

// SCENE:   both interactive and headless loops react to process signals
// SEAM:    one shared `shutdown_signal()` helper -> TUI loop and headless loop
// ASSERTS: `shutdown_signal` is named in both `src/tui/app.rs` and
//          `src/cli/commands/headless.rs` (spec-locked helper name)
// MUTANT:  wire the helper into only one loop; the other loop's assertion
//          goes red, catching the asymmetric-signal defect
#[test]
fn one_shared_shutdown_signal_helper_races_both_loops() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tui_loop = std::fs::read_to_string(root.join("src/tui/app.rs")).expect("read tui app");
    let headless_loop =
        std::fs::read_to_string(root.join("src/cli/commands/headless.rs")).expect("read headless");

    assert!(
        tui_loop.contains("shutdown_signal"),
        "the TUI loop must race a shared shutdown_signal() helper; a Ctrl+C \
         key event alone does not restore the terminal on SIGTERM (F-01)"
    );
    assert!(
        headless_loop.contains("shutdown_signal"),
        "the headless monitor must race the same shutdown_signal() helper, \
         or scripted runs die by signal with no partial summary (F-01)"
    );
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
