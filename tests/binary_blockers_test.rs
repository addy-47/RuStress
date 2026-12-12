//! ============================================================================
//! binary_blockers_test — tech-lead blockers B3, B5a and B10 (binary seam)
//! ============================================================================
//! Category     : Integration Test (real binary process seam)
//! Component    : `rustress` binary headless path, `report` subcommand,
//!                CLI colour handling; B10c via the retention harness
//! Prerequisites: real in-test axum targets on ephemeral ports; `kill` and
//!                `script` (util-linux PTY) from the host for B5a/B10a
//! Execution    : cargo test --test binary_blockers_test
//! ============================================================================

mod common;

use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use axum::Router;
use axum::routing::get;
use tokio::process::Command;

use rustress::core::config::{Config, Mode};
use rustress::export::export_csv;

use common::{Harness, serve};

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

/// The one file in `dir` whose name ends with `suffix`.
fn exported_file(dir: &Path, suffix: &str) -> std::path::PathBuf {
    let mut found: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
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

// SCENE:   CI operator runs headless for exactly 2 s at 50 rps against a
//          target with a fixed 100 ms delay, exporting reports
// SEAM:    real binary headless run -> exit code, stdout summary,
//          exported CSV + summary.json
// ASSERTS: natural expiry is clean: exit 0, total_fail == 0, and no
//          "cancelled" error anywhere (stdout summary, CSV rows). The
//          in-flight requests at expiry (~5) must complete, not be
//          cancelled by the monitor's post-loop token cancel.
// MUTANT:  cancel the shared token unconditionally after the monitor loop
//          (today); the last period's in-flight requests record
//          "cancelled" failures and this test goes red (B3)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn natural_expiry_completes_in_flight_without_cancelling() {
    let server = serve(Router::new().route(
        "/fixed100",
        get(|| async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            "ok"
        }),
    ))
    .await;
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix = dir.path().join("expiry");

    let out = output_of(binary().args([
        "--url",
        &server.url("/fixed100"),
        "--rate",
        "50",
        "--duration",
        "2",
        "--timeout",
        "10",
        "--quiet",
        "--out",
        prefix.to_str().unwrap(),
    ]))
    .await;

    assert_eq!(
        out.status.code(),
        Some(0),
        "a clean natural expiry must exit 0: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("cancelled"),
        "natural expiry must not cancel in-flight requests: {stdout}"
    );

    let summary_path = exported_file(dir.path(), "_summary.json");
    let summary: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(summary_path).expect("read summary"))
            .expect("summary must be valid JSON");
    let total = summary["total_requests"]
        .as_u64()
        .expect("total_requests must be an integer");
    assert!(
        total >= 40,
        "2 s at 50 rps must execute a substantial run, got {total}: {summary}"
    );
    assert_eq!(
        summary["total_fail"], 0,
        "clean completions must not fail at natural expiry: {summary}"
    );

    let csv_path = exported_file(dir.path(), ".csv");
    let csv = std::fs::read_to_string(csv_path).expect("read csv back");
    assert!(
        !csv.contains("cancelled"),
        "no retained row may carry a cancellation error: {csv}"
    );
}

// SCENE:   operator sends SIGINT to a headless run stalled on a 60 s
//          target, then a second SIGINT during the drain
// SEAM:    real binary process -> SIGINT -> drain -> second SIGINT ->
//          exit 130
// ASSERTS: exit code is Some(130) and the wall clock from the first
//          signal to exit is bounded (< 10 s, well before the 30 s drain
//          grace). Because the executor is cancellation-aware, the first
//          signal already prompts the drain in current code; this pins
//          the bounded-exit contract the second-signal force-quit must
//          preserve if drain ever blocks (see baseline report, B5a).
// MUTANT:  ignore signals after the first and wait out the full drain
//          grace against cancelled-blind work; the process lingers past
//          the bound and this test goes red (B5a)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_sigint_during_drain_exits_130_promptly() {
    let server = serve(Router::new().route(
        "/stall60",
        get(|| async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            "ok"
        }),
    ))
    .await;

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            &server.url("/stall60"),
            "--rate",
            "20",
            "--duration",
            "60",
            "--timeout",
            "120",
            "--quiet",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the rustress binary");

    tokio::time::sleep(Duration::from_millis(1_500)).await;

    let first = Instant::now();
    let killed = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .output()
        .expect("run kill");
    assert!(
        killed.status.success(),
        "first SIGINT must reach the child: {}",
        String::from_utf8_lossy(&killed.stderr)
    );

    // Second SIGINT during drain, if the child is still there to take it.
    tokio::time::sleep(Duration::from_millis(300)).await;
    if child.try_wait().expect("poll child").is_none() {
        let _ = std::process::Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .output()
            .expect("run second kill");
    }

    let deadline = first + Duration::from_secs(10);
    while child.try_wait().expect("poll child").is_none() {
        assert!(
            Instant::now() < deadline,
            "the binary did not exit within 10s of the first SIGINT \
             (30s drain grace would fire first); stdout/stderr follow"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let elapsed = first.elapsed();
    let output = child.wait_with_output().expect("collect binary output");

    assert!(
        elapsed < Duration::from_secs(10),
        "exit must land well before the 30s drain grace, took {elapsed:?}"
    );
    assert_eq!(
        output.status.code(),
        Some(130),
        "both SIGINTs must become a clean exit 130 after drain: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Run `--help` under a real PTY (`script`) so the child sees a TTY on
/// stdout, and return its raw output. `script` is the host mechanism the
/// existing suite already relies on for real processes (`kill`); a pty
/// dev-dependency would be the portable expand step (see baseline report).
async fn help_under_pty(no_color: Option<&str>) -> Vec<u8> {
    let bin = env!("CARGO_BIN_EXE_rustress");
    let mut cmd = Command::new("script");
    cmd.args(["-qec", &format!("{bin} --help"), "/dev/null"])
        .stdin(Stdio::null());
    match no_color {
        Some(value) => {
            cmd.env("NO_COLOR", value);
        }
        None => {
            cmd.env_remove("NO_COLOR");
        }
    }
    let out = tokio::time::timeout(Duration::from_secs(15), cmd.output())
        .await
        .expect("script --help must finish within 15s")
        .expect("spawn script");
    assert!(
        out.status.success(),
        "scripted --help must exit 0: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

// SCENE:   operator's shell exports NO_COLOR with different values
// SEAM:    real binary --help under a PTY with NO_COLOR unset / "" / "1"
// ASSERTS: unset keeps ANSI (control: the PTY path really emits colour),
//          NO_COLOR=1 strips every ESC byte, and NO_COLOR="" (empty)
//          also keeps ANSI — empty means unset, not disabled
// MUTANT:  treat presence of NO_COLOR (var_os().is_none() check, today)
//          as disabling colour regardless of value; the empty case
//          strips ANSI and this test goes red (B10a)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_color_empty_keeps_ansi_but_nonempty_strips_it() {
    let unset = help_under_pty(None).await;
    assert!(
        unset.contains(&0x1b),
        "control: --help on a TTY without NO_COLOR must carry ANSI escapes"
    );

    let nonempty = help_under_pty(Some("1")).await;
    assert!(
        !nonempty.contains(&0x1b),
        "NO_COLOR=1 must strip ANSI from --help"
    );
    assert!(
        String::from_utf8_lossy(&nonempty).contains("Usage"),
        "control: stripped --help must still be readable help text"
    );

    let empty = help_under_pty(Some("")).await;
    assert!(
        empty.contains(&0x1b),
        "NO_COLOR=\"\" (empty) must NOT strip ANSI: empty means unset"
    );
}

// SCENE:   CI operator runs headless with --out, capturing streams apart
// SEAM:    real binary headless run -> stdout vs stderr
// ASSERTS: "Exported:" notices are diagnostics on stderr, never stdout
//          (stdout carries only the summary); the exported files really
//          exist as the positive control
// MUTANT:  keep println! for the export notices (today); "Exported:"
//          pollutes stdout and this test goes red (B10b)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exported_notices_go_to_stderr_not_stdout() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;
    let dir = tempfile::tempdir().expect("temp dir");
    let prefix = dir.path().join("streams");

    let out = output_of(binary().args([
        "--url",
        &server.url("/fast"),
        "--rate",
        "20",
        "--duration",
        "1",
        "--quiet",
        "--out",
        prefix.to_str().unwrap(),
    ]))
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "the run must succeed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Positive control: the export really happened (CSV + JSON + summary).
    let _ = exported_file(dir.path(), ".csv");
    let _ = exported_file(dir.path(), "_summary.json");
    let exported_names: Vec<String> = std::fs::read_dir(dir.path())
        .expect("read export dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        exported_names.len(),
        3,
        "the run must export exactly csv+json+summary: {exported_names:?}"
    );
    assert!(
        exported_names
            .iter()
            .any(|name| name.ends_with(".json") && !name.ends_with("_summary.json")),
        "a plain .json export must exist: {exported_names:?}"
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stdout.contains("RESULTS"),
        "control: the summary stays on stdout: {stdout}"
    );
    assert!(
        !stdout.contains("Exported:"),
        "export notices must not pollute the stdout summary stream: {stdout}"
    );
    assert!(
        stderr.contains("Exported:"),
        "export notices belong on stderr: {stderr}"
    );
}

// SCENE:   operator runs closed-loop Users mode against a static URL and
//          exports the retained rows to CSV
// SEAM:    LoadEngine (Users mode, retention harness) -> export_csv ->
//          CSV threadName column
// ASSERTS: every retained row's threadName is non-empty; users are real
//          threads of the run and must be named in the report
// MUTANT:  skip the user-id allocation for static requests (today: empty
//          ctx user_id) and copy it into threadName verbatim; every row's
//          threadName is "" and this test goes red (B10c)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn users_mode_csv_rows_have_a_non_empty_thread_name() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;
    let cfg = Config {
        url: server.url("/fast"),
        mode: Mode::Users,
        num_users: 2,
        think_time_ms: 10,
        steady_dur_secs: 1,
        timeout_secs: 5,
        ..Default::default()
    };
    let harness = Harness::new(cfg).expect("engine");
    harness.run().await;

    let snapshot = harness.snapshot();
    assert!(
        snapshot.requests > 0,
        "control: the users run must have executed requests"
    );
    let results = harness.results();
    assert!(
        !results.is_empty(),
        "control: retained rows must exist for the CSV to mean anything"
    );

    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("users.csv");
    export_csv(&results, csv_path.to_str().unwrap()).expect("csv export");
    let csv = std::fs::read_to_string(csv_path).expect("read csv back");
    let mut reader = csv::Reader::from_reader(csv.as_bytes());
    let headers = reader.headers().expect("csv header").clone();
    let thread_idx = headers
        .iter()
        .position(|h| h == "threadName")
        .expect("csv must carry a threadName column");
    let rows: Vec<csv::StringRecord> = reader
        .records()
        .collect::<Result<_, _>>()
        .expect("every csv row must parse");
    assert_eq!(rows.len(), results.len());
    for row in &rows {
        assert!(
            !row[thread_idx].trim().is_empty(),
            "every Users-mode row must name its thread: {row:?}"
        );
    }
}

// SCENE:   operator summarises a CSV with `report -i`
// SEAM:    real binary `report -i <csv>` -> printed summary
// ASSERTS: the elapsed-derived percentiles are labelled Service Time
//          (the column is service_time; "Latency" is a different field),
//          and the printed P50 is the median of the elapsed column
// MUTANT:  keep the "Latencies (µs):" heading (today); no Service Time
//          label appears and elapsed is presented as latency (B10d)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn report_labels_elapsed_as_service_time() {
    let dir = tempfile::tempdir().expect("temp dir");
    let csv_path = dir.path().join("known.csv");
    std::fs::write(
        &csv_path,
        concat!(
            "timeStamp,elapsed,label,responseCode,responseMessage,threadName,success,failureMessage,bytes,Latency\n",
            "1700000000000,1000,alpha,200,,user-1,true,,512,1100\n",
            "1700000001000,2000,beta,200,,user-2,true,,256,2100\n",
            "1700000002000,3000,gamma,200,,user-3,true,,128,3100\n",
        ),
    )
    .expect("write csv fixture");

    let out = output_of(binary().args(["report", "-i", csv_path.to_str().unwrap()])).await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "the report run must complete: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Service Time"),
        "the report must label elapsed percentiles as Service Time: {stdout}"
    );
    assert!(
        stdout.contains("2000"),
        "control: P50 must be the elapsed median (2000): {stdout}"
    );
}
