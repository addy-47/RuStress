//! ============================================================================
//! cli_hygiene_test.rs — ticket 13: streams, TTY, conflicts, missing flags
//! ============================================================================
//! Category     : Integration Test (real binary seam)
//! Component    : `rustress` binary (clap parse -> into_config -> dispatch)
//! Prerequisites: none (real dummy/axum targets on ephemeral ports)
//! Execution    : cargo test --test cli_hygiene_test
//!
//! Every test drives the shipped binary through `CARGO_BIN_EXE_rustress`
//! with piped streams, so the binary seam survives ticket 12 moving `cli`
//! out of the library. Scenes are written against the Phase 1 target in
//! `docs/specs/cli-spec.md`; most are red on 0.1.2 by design (see
//! `.scratch/phase1-hardening/test-baseline-1d.md`).
//! ============================================================================

mod common;

use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use axum::Router;
use axum::routing::get;
use common::{dummy_server, serve};

fn binary() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rustress"))
}

/// Bound every subprocess: a hung target must fail the test, not the suite.
async fn output_of(cmd: &mut Command) -> std::process::Output {
    tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .expect("the CLI must finish within 30s")
        .expect("spawn the CLI")
}

/// Completed-request count from the headless summary on stdout.
fn summary_requests(stdout: &str) -> u64 {
    stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("Requests:"))
        .expect("the summary must print a Requests: counter")
        .trim()
        .parse()
        .expect("the Requests: counter must be an integer")
}

// SCENE:   operator passes both open-loop and closed-loop selectors
// SEAM:    real binary -> clap validation -> exit code and stderr
// ASSERTS: `--rate` with `--users` is a usage error: exit exactly 2, no run
//          starts, and the diagnostic names both conflicting flags
// MUTANT:  drop the clap `conflicts_with` between rate and users; both
//          values are accepted, users wins silently, exit is 0 (F-14)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rate_and_users_together_are_a_conflict_exit_2() {
    let out = output_of(binary().args([
        "--url",
        "http://127.0.0.1:9/x",
        "--rate",
        "20",
        "--users",
        "5",
        "--duration",
        "1",
        "--quiet",
    ]))
    .await;

    assert_eq!(
        out.status.code(),
        Some(2),
        "rate+users must exit 2 before any run: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("rate") && stderr.contains("users"),
        "the diagnostic must name both conflicting flags: {stderr}"
    );
}

// SCENE:   config file selects closed-loop mode, operator passes --rate
// SEAM:    real binary `--config` + `--rate` -> preamble on stderr
// ASSERTS: `--rate` alone forces open-loop mode: exit 0 against the dummy
//          target and the preamble reports RPS mode, not the file's users
// MUTANT:  keep the asymmetric into_config mapping (only --users sets the
//          mode); the file's Users mode survives --rate and the preamble
//          still says Users (F-15)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rate_alone_forces_rps_mode_over_a_users_config_file() {
    let server = dummy_server().await;
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("users-mode.toml");
    std::fs::write(
        &path,
        format!(
            "url = \"{}\"\nmode = \"users\"\nnum_users = 1\nsteady_dur_secs = 1\n",
            server.url("/fast")
        ),
    )
    .expect("write users-mode config");

    let out = output_of(binary().args([
        "--config",
        path.to_str().unwrap(),
        "--rate",
        "20",
        "--duration",
        "1",
    ]))
    .await;

    assert_eq!(
        out.status.code(),
        Some(0),
        "the run against the dummy target must succeed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("Rps"),
        "--rate must force open-loop mode in the preamble on stderr: {stderr}"
    );
}

// SCENE:   CI operator runs headless without --quiet, piping stdout to a log
// SEAM:    real binary -> stdout/stderr separation of the preamble
// ASSERTS: the configuration preamble (URL:/Mode:) is diagnostics, so it
//          lands on stderr and never pollutes stdout; the summary stays
//          on stdout. A piped run carries no ANSI escape on stdout.
// MUTANT:  keep println! for the preamble in run_headless; "URL:" appears
//          on stdout and stderr stays empty for the preamble (F-16)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_preamble_goes_to_stderr_not_stdout() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;

    let out = output_of(binary().args([
        "--url",
        &server.url("/fast"),
        "--rate",
        "20",
        "--duration",
        "1",
    ]))
    .await;

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stdout.contains("URL:"),
        "the preamble must not enter the piped stdout log: {stdout}"
    );
    assert!(
        stderr.contains("URL:"),
        "the preamble belongs on stderr: {stderr}"
    );
    assert!(
        stdout.contains("RESULTS"),
        "the summary is primary output and stays on stdout: {stdout}"
    );
    assert!(
        !stdout.contains('\u{1b}'),
        "no ANSI escape may enter a piped log: {stdout:?}"
    );
}

// SCENE:   operator launches the binary with no URL and no command, in a
//          non-TTY harness (piped stdin/stdout, as in CI)
// SEAM:    real binary -> TUI dispatch guard -> exit code and stderr
// ASSERTS: TUI launch requires a TTY: exit exactly 2 with a usage hint on
//          stderr, promptly — never a raw-mode failure (exit 1) or a hang
// MUTANT:  drop the is_terminal guard at TUI dispatch; enable_raw_mode
//          fails on the pipe and the process exits 1 with a bare error,
//          or the event loop waits on a terminal that is not there (F-17)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_non_tty_tui_launch_exits_2_with_usage_on_stderr() {
    let mut cmd = binary();
    cmd.stdin(Stdio::null());
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .expect("a non-TTY TUI launch must fail fast, not hang")
        .expect("spawn the CLI");

    assert_eq!(
        out.status.code(),
        Some(2),
        "non-TTY TUI launch must exit 2: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("tty") || stderr.contains("--url"),
        "the usage hint must say a TTY is required or point at --url: {stderr}"
    );
}

// SCENE:   operator sets a 500 ms think time for a single closed-loop user
// SEAM:    real binary `--think-time` -> engine pacing -> summary counters
// ASSERTS: the flag exists (value in milliseconds, matching
//          Config.think_time_ms and the TUI form field) and paces the
//          loop: 1 user at /fast (10-50 ms) over 3 s with 500 ms think
//          time completes a handful of iterations, not ~100 unpaced ones;
//          at least 2 complete so a silent no-run cannot pass
// MUTANT:  leave --think-time unmapped in into_config; the flag is either
//          unknown (exit 2 today) or accepted and ignored, and the count
//          explodes past the pacing bound (F-15)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn think_time_flag_paces_the_closed_loop() {
    let server = dummy_server().await;

    let out = output_of(binary().args([
        "--url",
        &server.url("/fast"),
        "--users",
        "1",
        "--think-time",
        "500",
        "--duration",
        "3",
        "--quiet",
    ]))
    .await;

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let requests = summary_requests(&String::from_utf8_lossy(&out.stdout));
    assert!(
        (2..=12).contains(&requests),
        "500ms think time at 1 user over 3s must pace iterations to a \
         handful (expected roughly 5), got {requests}"
    );
}

// SCENE:   operator runs script mode from the CLI with no URL
// SEAM:    real binary `--command` -> script dispatch (sh -c) -> counters
// ASSERTS: the flag exists and reaches the engine: a true-exit shell
//          command at 20 rps for 1 s completes a nonzero run of script
//          iterations and exits 0
// MUTANT:  never map --command into Config.command; the run falls into
//          the TUI branch (empty url) or the flag is unknown (exit 2
//          today), and no script iteration is ever counted (F-15)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_flag_runs_a_script_without_a_url() {
    let out = output_of(binary().args([
        "--command",
        "true",
        "--rate",
        "20",
        "--duration",
        "1",
        "--quiet",
    ]))
    .await;

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let requests = summary_requests(&String::from_utf8_lossy(&out.stdout));
    assert!(
        requests >= 5,
        "20 rps of a trivial true-exit command for 1s must complete \
         several script iterations, got {requests}"
    );
}
