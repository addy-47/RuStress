//! binary_cli_test — the real `rustress` binary process seam
//!
//! Category     : Integration Test (real binary process)
//! Component    : clap parse -> config resolution -> headless dispatch,
//!                `report`/`dummy` subcommands, process signals
//! Prerequisites: real axum/dummy targets on ephemeral ports; `kill` and
//!                `script` (util-linux PTY) from the host where a scene
//!                needs them
//! Execution    : cargo test --test binary_cli_test

mod common;

use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use axum::Router;
use axum::routing::get;

use common::{
    binary, binary_output, dummy_server, exported_file, serve, serve_capture, summary_requests,
};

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

/// Kill-on-drop wrapper so a panicking assertion cannot leak a dummy server.
struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The help segment for one flag: from its flag name to the next flag (or a
/// bounded window), so assertions bind to the right flag's text.
fn help_segment<'a>(help: &'a str, flag: &str, next_flag: Option<&str>) -> &'a str {
    let start = help
        .find(flag)
        .unwrap_or_else(|| panic!("--help must document {flag}:\n{help}"));
    let rest = &help[start..];
    let end = next_flag
        .and_then(|next| rest[flag.len()..].find(next))
        .map(|offset| flag.len() + offset)
        .unwrap_or_else(|| rest.len().min(600));
    &rest[..end]
}

/// Run `--help` under a real PTY (`script`) so the child sees a TTY on
/// stdout, and return its raw output. `script` is the host mechanism the
/// existing suite already relies on for real processes (`kill`); a pty
/// dev-dependency would be the portable expand step (see baseline report).
async fn help_under_pty(no_color: Option<&str>) -> Vec<u8> {
    let bin = env!("CARGO_BIN_EXE_rustress");
    let mut cmd = tokio::process::Command::new("script");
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

/// Write a load profile to a real file in `dir` and return its path.
fn write_load_profile(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("load.toml");
    std::fs::write(
        &path,
        r#"
url = "http://127.0.0.1:9/profile"
method = "POST"
body = "{\"id\":\"{{ uuid() }}\"}"
target_rps = 250
steady_dur_secs = 15
max_concurrency = 64
out_prefix = "profile-run"

[headers]
Authorization = "Bearer from-file"
"#,
    )
    .expect("write load profile");
    path
}

// SCENE:   operator passes --config plus explicit --url/--body/--out/-r/-d
// SEAM:    real binary with those flags + config file -> capture server on
//          the wire, the no-quiet preamble, and the exported artifacts
// ASSERTS: the wire shows the CLI url path, body and the file's POST
//          method; the preamble shows rate 7 and duration 3s; an artifact
//          named with the cli-run prefix exists. Same expected values as
//          the pre-ticket-12 in-process pin (url/body/out/rate/duration/
//          method), observed at the binary seam ticket 12 leaves.
// MUTANT:  apply file values after CLI flags (or never apply flags); the
//          wire path/body or the preamble rate/duration stay at the
//          file's values and this test goes red
/// An explicit flag still wins over the file.
///
/// The precedence fix must not have been a blanket "never override".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_explicit_flag_overrides_the_config_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_load_profile(dir.path());
    let out_dir = dir.path().join("out");
    std::fs::create_dir(&out_dir).expect("create out dir");

    let (server, seen) = serve_capture().await;
    let override_url = server.url("/x");

    let mut cmd = binary();
    let out = binary_output(
        cmd.args([
            "--config",
            path.to_str().unwrap(),
            "--url",
            &override_url,
            "--body",
            "from-cli",
            "--out",
            "cli-run",
            "-r",
            "7",
            "-d",
            "3",
        ])
        .current_dir(&out_dir),
    )
    .await;
    assert!(
        out.status.success(),
        "the override run must complete: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Combined streams: the preamble lives on stdout today and ticket 13
    // moves it to stderr; either stream must carry these exact values.
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        combined.contains(&format!("URL:          {override_url}")),
        "the CLI --url must win over the file url: {combined}"
    );
    assert!(
        combined.contains("Method:       POST"),
        "a field not passed on the command line must still come from the file: {combined}"
    );
    assert!(
        combined.contains("Target RPS:   7"),
        "the CLI -r 7 must win over the file rate 250: {combined}"
    );
    assert!(
        combined.contains("Duration:     3s"),
        "the CLI -d 3 must win over the file duration 15: {combined}"
    );

    let wire = seen.requests();
    assert!(!wire.is_empty(), "the override run must reach the target");
    for req in &wire {
        assert_eq!(req.method, "POST", "the file's method must reach the wire");
        assert_eq!(req.uri, "/x", "the CLI --url path must reach the wire");
        assert_eq!(req.body, "from-cli", "the CLI --body must reach the wire");
    }

    let exported_cli_run = std::fs::read_dir(&out_dir)
        .expect("read out dir")
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().starts_with("cli-run_"));
    assert!(
        exported_cli_run,
        "the CLI --out cli-run prefix must name the exported artifacts"
    );
}

// SCENE:   operator's config file sets url/body/out_prefix/method/rate/
//          duration and the CLI passes --config <file> with NEITHER --body
//          NOR --out (nor --url)
// SEAM:    real binary `--config load.toml` -> capture server on the wire
//          and the exported artifacts in the working directory
// ASSERTS: every wire request is POST /x carrying exactly the file's body,
//          and artifacts named with the file's out_prefix (`file-run_*.csv`,
//          `file-run_*_summary.json`) are written — the file's url, body and
//          out_prefix all survive the CLI layer end to end
// MUTANT:  in Cli::build_config assign cfg.body = self.body (and
//          cfg.out_prefix = self.out) unconditionally — the CLI-layer
//          erasure defect: absent flags overwrite the file's body/out_prefix
//          with None, the wire body is empty and no file-run artifacts
//          appear (reviewer P1-2, Batch 1D)
/// Config-file values reach the wire and disk when the CLI names neither.
///
/// The serde pin above proves the file deserializes; this pins the layer
/// that actually erased the fields after deserialization.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn config_file_values_reach_the_wire_and_disk_at_the_binary_seam() {
    let dir = tempfile::tempdir().expect("temp dir");
    let work = dir.path().join("work");
    std::fs::create_dir(&work).expect("create work dir");

    let (server, seen) = serve_capture().await;
    let file_url = server.url("/x");

    let config_path = dir.path().join("load.toml");
    std::fs::write(
        &config_path,
        format!(
            "url = \"{file_url}\"\n\
             method = \"POST\"\n\
             body = \"from-file-body\"\n\
             target_rps = 20\n\
             steady_dur_secs = 1\n\
             out_prefix = \"file-run\"\n"
        ),
    )
    .expect("write config file");

    let out = binary_output(
        binary()
            .args(["--config", config_path.to_str().unwrap(), "--quiet"])
            .current_dir(&work),
    )
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "the config-file run must complete: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let wire = seen.requests();
    assert!(
        !wire.is_empty(),
        "the config-file run must reach the target"
    );
    for req in &wire {
        assert_eq!(req.method, "POST", "the file's method must reach the wire");
        assert_eq!(req.uri, "/x", "the file's url path must reach the wire");
        assert_eq!(
            req.body, "from-file-body",
            "the file's body must reach the wire when --body is absent"
        );
    }

    let names: Vec<String> = std::fs::read_dir(&work)
        .expect("read work dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("file-run_") && name.ends_with(".csv")),
        "the file's out_prefix must name the exported CSV: {names:?}"
    );
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("file-run_") && name.ends_with("_summary.json")),
        "the file's out_prefix must name the exported summary: {names:?}"
    );
}

// SCENE:   operator passes -u <url> -n 12
// SEAM:    real binary -> no-quiet preamble (Mode/Users lines)
// ASSERTS: mode is Users and num_users is 12, the same expected values as
//          the pre-ticket-12 in-process pin; --duration 1 only bounds the
//          binary run so the test does not wait out the 30s default
// MUTANT:  drop the -n -> Mode::Users switch in build_config; the preamble
//          reports Rps/Target RPS and this test goes red
/// `--users` switches the mode, and a config file's mode is not lost otherwise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_flag_selects_closed_loop() {
    let out =
        binary_output(binary().args(["-u", "http://127.0.0.1:9/x", "-n", "12", "--duration", "1"]))
            .await;
    assert!(
        out.status.success(),
        "the closed-loop run must complete: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Combined streams tolerate ticket 13 moving the preamble to stderr.
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        combined.contains("Mode:         Users"),
        "-n 12 must select Users mode: {combined}"
    );
    assert!(
        combined.contains("Users:        12"),
        "-n 12 must set num_users to 12: {combined}"
    );
}

// SCENE:   operator passes two -H headers, one value padded with spaces
// SEAM:    real binary -> capture server headers on the wire
// ASSERTS: X-Trace is exactly "abc123" and X-Other is exactly "spaced"
//          (trimmed), the same expected values as the pre-ticket-12 pin
// MUTANT:  skip -H parsing/trimming in build_config; the headers are
//          absent (or padded) on the wire and this test goes red
/// A header given on the command line reaches the resolved config in the form
/// the executor will validate.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_line_headers_reach_the_wire_trimmed() {
    let (server, seen) = serve_capture().await;

    let out = binary_output(binary().args([
        "-u",
        &server.url("/x"),
        "-H",
        "X-Trace: abc123",
        "-H",
        "X-Other:  spaced  ",
        "--duration",
        "1",
        "--quiet",
    ]))
    .await;
    assert!(
        out.status.success(),
        "the header run must complete: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let wire = seen.requests();
    assert!(!wire.is_empty(), "the header run must reach the target");
    for req in &wire {
        assert_eq!(
            req.headers.get("x-trace").and_then(|v| v.to_str().ok()),
            Some("abc123")
        );
        assert_eq!(
            req.headers.get("x-other").and_then(|v| v.to_str().ok()),
            Some("spaced"),
            "header values must be trimmed on both sides"
        );
    }
}

// SCENE:   operator passes two --cookie arguments (one multi-pair, one
//          carrying base64 padding)
// SEAM:    real binary -> capture server Cookie header on the wire
// ASSERTS: exactly one Cookie header, exactly
//          "sid=abc; theme=dark; csrf=abc==" — same expected value as the
//          pre-ticket-12 pin
// MUTANT:  join pairs with the wrong separator/order or split on '='
//          (truncating "abc=="); the wire Cookie differs and this goes red
/// `--cookie` pairs, including multiple pairs in one argument, become one
/// canonical Cookie header in the order the user wrote them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cookie_arguments_reach_the_wire_in_order() {
    let (server, seen) = serve_capture().await;

    let out = binary_output(binary().args([
        "-u",
        &server.url("/x"),
        "--cookie",
        "sid=abc; theme=dark",
        "--cookie",
        "csrf=abc==",
        "--duration",
        "1",
        "--quiet",
    ]))
    .await;
    assert!(
        out.status.success(),
        "the cookie run must complete: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let wire = seen.requests();
    assert!(!wire.is_empty(), "the cookie run must reach the target");
    for req in &wire {
        let cookies: Vec<_> = req.headers.get_all("cookie").iter().collect();
        assert_eq!(cookies.len(), 1, "exactly one Cookie header");
        assert_eq!(
            cookies[0].to_str().ok(),
            Some("sid=abc; theme=dark; csrf=abc=="),
            "base64 padding must survive parsing and pair order is significant"
        );
    }
}

// SCENE:   operator supplies a Cookie via -H and then overrides with --cookie
// SEAM:    real binary -> capture server Cookie header(s) on the wire
// ASSERTS: exactly one Cookie header on the wire and it is "new=2" — same
//          expected values as the pre-ticket-12 pin (one Cookie key)
// MUTANT:  apply --cookie without retaining away case-variant Cookie keys;
//          the wire carries both old=1 and new=2 and this test goes red
/// A Cookie supplied by -H is replaced, not duplicated, by --cookie.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_explicit_cookie_replaces_every_case_variant_of_a_cookie_header() {
    let (server, seen) = serve_capture().await;

    let out = binary_output(binary().args([
        "-u",
        &server.url("/x"),
        "-H",
        "cookie: old=1",
        "--cookie",
        "new=2",
        "--duration",
        "1",
        "--quiet",
    ]))
    .await;
    assert!(
        out.status.success(),
        "the cookie-override run must complete: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );

    let wire = seen.requests();
    assert!(
        !wire.is_empty(),
        "the cookie-override run must reach the target"
    );
    for req in &wire {
        let cookies: Vec<_> = req.headers.get_all("cookie").iter().collect();
        assert_eq!(cookies.len(), 1, "exactly one Cookie header");
        assert_eq!(cookies[0].to_str().ok(), Some("new=2"));
    }
}

// SCENE:   operator passes -H with no colon (a bare header name)
// SEAM:    real binary `-H X-Bare` -> CLI parse -> process exit and stderr
//          (the binary is the seam that survives ticket 12 moving `cli`
//          out of the library; `cli` is now binary-only)
// ASSERTS: the malformed header is a hard usage error: exit exactly 2,
//          no run starts, and the diagnostic names the header problem.
//          This replaces the 0.1.2 pin that characterised the silent
//          empty-value behaviour ticket 13 overturns.
// MUTANT:  keep split_once(':').unwrap_or((h, "")) in build_config; the
//          bare header silently becomes X-Bare: "", the run starts and
//          exits 0 against the dead target (F-14)
#[test]
fn a_header_without_a_colon_is_rejected_with_exit_2() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            "http://127.0.0.1:9/x",
            "-H",
            "X-Bare",
            "--duration",
            "1",
            "--quiet",
        ])
        .output()
        .expect("spawn the CLI");

    assert_eq!(
        out.status.code(),
        Some(2),
        "a header without a colon must exit 2 before any run: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("header") || stderr.contains("x-bare"),
        "the diagnostic must name the malformed header: {stderr}"
    );
}

// SCENE:   operator passes --rate 0 with a url (RPS mode, zero rate)
// SEAM:    real binary -> process exit code, stderr diagnostic, stdout
// ASSERTS: the run exits exactly 2, stderr carries the validation message
//          ("invalid configuration:" naming target_rps), and stdout carries
//          no summary — the rejected run measured nothing and must not
//          present results. The valid-run exit 0 control is already pinned
//          in cli_output_test.rs (`quiet_emits_the_summary_without_preamble_or_ansi`)
// MUTANT:  delete the RunnerError::Config arm in main; the rejection falls
//          through to the default anyhow exit 1 and this test goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_zero_rate_exits_2_with_the_validation_message_and_no_summary() {
    let out =
        binary_output(binary().args(["--url", "http://127.0.0.1:9/x", "--rate", "0", "--quiet"]))
            .await;

    assert_eq!(
        out.status.code(),
        Some(2),
        "an invalid configuration must exit 2: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("invalid configuration:"),
        "stderr must carry the config diagnostic: {stderr}"
    );
    assert!(
        stderr.contains("target_rps must be greater than 0 in RPS mode"),
        "stderr must name the violated bound: {stderr}"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("RESULTS"),
        "a rejected run must print no summary on stdout: {stdout}"
    );
}

// SCENE:   operator passes each quiet spelling (--quiet, -q, --no-progress)
//          and, as control, none of them
// SEAM:    real binary -> exit code and presence/absence of the preamble
// ASSERTS: each spelling suppresses the preamble (combined stdout+stderr
//          carries no "URL:") and exits 0; with no flag the preamble is
//          present — same intent/expected values as the pre-ticket-12 pin
//          (quiet true for all three spellings, false by default),
//          observed through the flag's production effect
// MUTANT:  drop `visible_alias = "no-progress"` (or the -q short) from the
//          arg definition; clap rejects that spelling with exit 2 and
//          this test goes red
/// Both spellings of the quiet flag are accepted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quiet_and_no_progress_are_the_same_flag() {
    let (server, _seen) = serve_capture().await;

    for flag in ["--quiet", "-q", "--no-progress"] {
        let out =
            binary_output(binary().args(["-u", &server.url("/x"), "--duration", "1", flag])).await;
        assert_eq!(
            out.status.code(),
            Some(0),
            "{flag} must be accepted and complete: stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !combined.contains("URL:"),
            "{flag} must enable quiet mode (no preamble): {combined}"
        );
    }

    let out = binary_output(binary().args(["-u", &server.url("/x"), "--duration", "1"])).await;
    assert_eq!(out.status.code(), Some(0), "the no-flag run must complete");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        combined.contains("URL:"),
        "quiet is opt-in: without a flag the preamble must be present: {combined}"
    );
}

// SCENE:   operator typos a key in the TOML config file
// SEAM:    real binary `--config` load -> process exit code and stderr
// ASSERTS: an unknown key (`targt_rps`) is a hard parse failure at load:
//          exit 2 naming the config file, no run started. In-process
//          config building cannot be used: on parse failure it exits the
//          process, so the binary is the only honest seam.
// MUTANT:  drop #[serde(deny_unknown_fields)] from Config; the typo key is
//          silently ignored, the run starts and exits 0 (F-05, ticket 05)
#[test]
fn an_unknown_toml_key_is_rejected_at_config_load() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("typo.toml");
    std::fs::write(
        &path,
        "url = \"http://127.0.0.1:9/x\"\ntarget_rps = 10\nsteady_dur_secs = 1\ntargt_rps = 10\n",
    )
    .expect("write typo config");

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args(["--config", path.to_str().unwrap(), "--quiet"])
        .output()
        .expect("spawn the CLI");

    assert_eq!(
        out.status.code(),
        Some(2),
        "an unknown TOML key must be a config-load failure (exit 2), \
         not a silently ignored typo: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("failed to parse config file"),
        "the diagnostic must name the config parse failure: {stderr}"
    );
}

// SCENE:   operator passes both open-loop and closed-loop selectors
// SEAM:    real binary -> clap validation -> exit code and stderr
// ASSERTS: `--rate` with `--users` is a usage error: exit exactly 2, no run
//          starts, and the diagnostic names both conflicting flags
// MUTANT:  drop the clap `conflicts_with` between rate and users; both
//          values are accepted, users wins silently, exit is 0 (F-14)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rate_and_users_together_are_a_conflict_exit_2() {
    let out = binary_output(binary().args([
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

    let out = binary_output(binary().args([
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

    let out = binary_output(binary().args([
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
    let out = binary_output(binary().args([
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

// SCENE:   CI operator runs a valid headless load test under --quiet
// SEAM:    real binary -> exit code and stdout summary
// ASSERTS: a valid run (no shed requests) exits exactly 0 and the summary
//          survives quiet mode without preamble or ANSI escapes
// MUTANT:  map every completed headless run to exit 1; the exact-code
//          assertion goes red (ticket 09)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quiet_emits_the_summary_without_preamble_or_ansi() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;

    let out = binary_output(binary().args([
        "--url",
        &server.url("/fast"),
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
        "a valid headless run must exit 0: stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains("URL:"), "preamble leaked: {stdout}");
    assert!(!stdout.contains('\u{1b}'), "ANSI escape leaked: {stdout:?}");
    assert!(
        stdout.contains("RESULTS"),
        "the summary must survive: {stdout}"
    );
    assert!(
        stdout.contains("Requests:"),
        "counters must survive: {stdout}"
    );
}

// SCENE:   CI operator gates a pipeline on a saturated headless run
// SEAM:    real binary -> exit code and stdout summary
// ASSERTS: a shed run (!measurement_valid) exits exactly 1, and the
//          MEASUREMENT INVALID warning still survives --quiet
// MUTANT:  return Ok(()) unconditionally from the headless path (the 0.1.2
//          behaviour mirrored by the previous success() assertion); the
//          run exits 0 and this test goes red (F-12, ticket 09)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_shed_warning_survives_quiet_mode() {
    let server = serve(rustress::dummy::server::DummyServer::router()).await;

    let out = binary_output(binary().args([
        "--url",
        &server.url("/slow"),
        "--rate",
        "10000",
        "--max-concurrency",
        "1",
        "--duration",
        "1",
        "--quiet",
    ]))
    .await;
    assert_eq!(
        out.status.code(),
        Some(1),
        "a shed run is measurement-invalid and must exit 1 so a pipeline \
         cannot gate on numbers the generator voided: stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("MEASUREMENT INVALID"),
        "shedding must invalidate the run even under --quiet: {stdout}"
    );
}

// SCENE:   operator passes a --cookie value with no '=' pair
// SEAM:    real binary -> CLI cookie parse -> exit code and stderr
// ASSERTS: the run is a hard error (non-success exit) and stderr names
//          "invalid --cookie"; no run starts against the dead target
// MUTANT:  accept a bare cookie word as a name with an empty value; the
//          run starts and this test goes red
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_malformed_cookie_is_a_hard_error() {
    let out = binary_output(binary().args([
        "--url",
        "http://127.0.0.1:9/x",
        "--cookie",
        "session",
        "--quiet",
    ]))
    .await;

    assert!(
        !out.status.success(),
        "a broken cookie must not start a run"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("invalid --cookie"),
        "the diagnostic must name the flag: {stderr}"
    );
}

// SCENE:   CI operator pipes headless stdout to a log without --quiet
// SEAM:    real binary -> stdout/stderr separation on a pipe
// ASSERTS: a piped run carries no ANSI escape and no preamble on stdout;
//          the plain-text preamble survives on stderr. Rewritten from the
//          0.1.2 control that pinned "URL:" on stdout (ticket 13 moves
//          the preamble to stderr; see test-baseline-1d.md).
// MUTANT:  keep the preamble on println!; "URL:" stays on stdout and no
//          preamble reaches stderr, so a log consumer cannot separate
//          results from diagnostics (F-16)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pipe_suppresses_the_ansi_banner_even_without_quiet() {
    let server = serve(Router::new().route("/fast", get(|| async { "ok" }))).await;

    let out = binary_output(binary().args([
        "--url",
        &server.url("/fast"),
        "--rate",
        "20",
        "--duration",
        "1",
    ]))
    .await;
    assert!(
        out.status.success(),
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
        !stdout.contains('\u{1b}'),
        "ANSI escapes must not enter a piped log: {stdout:?}"
    );
    assert!(
        stdout.contains("RESULTS"),
        "the summary is primary output and stays on stdout: {stdout}"
    );
}

// SCENE:   operator reads --help to choose a memory bound
// SEAM:    real binary `--help` output
// ASSERTS: --max-concurrency states default (128), maximum (100000) and a
//          memory consequence; --pool-max-idle-per-host states its maximum
//          (2000) and no longer claims to be the knob that caps memory
// MUTANT:  restore the old pool help ("the knob that caps resident memory")
//          or strip the numbers from max-concurrency; the matching
//          assertion goes red (F-17)
#[test]
fn bound_flag_help_states_default_maximum_and_memory_consequence() {
    let output = Command::new(env!("CARGO_BIN_EXE_rustress"))
        .arg("--help")
        .output()
        .expect("run --help");
    assert!(output.status.success(), "--help must exit successfully");
    let help = String::from_utf8_lossy(&output.stdout).into_owned();

    let concurrency = help_segment(&help, "--max-concurrency", Some("--pool-max-idle-per-host"));
    assert!(
        concurrency.contains("128"),
        "--max-concurrency help must state its default 128: {concurrency}"
    );
    assert!(
        concurrency.contains("100000") || concurrency.contains("100_000"),
        "--max-concurrency help must state its maximum 100000: {concurrency}"
    );
    assert!(
        concurrency.to_lowercase().contains("memory"),
        "--max-concurrency help must state its memory consequence: {concurrency}"
    );

    let pool = help_segment(
        &help,
        "--pool-max-idle-per-host",
        Some("--pool-idle-timeout"),
    );
    assert!(
        pool.contains("2000") || pool.contains("2_000"),
        "--pool-max-idle-per-host help must state its maximum 2000: {pool}"
    );
    assert!(
        !pool.contains("caps resident memory"),
        "pool help must not claim the idle pool caps resident memory; \
         max_concurrency is the dominant term: {pool}"
    );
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

    let (code, stdout, _stderr) = signalled_headless_run("-TERM", &server.url("/fast")).await;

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

    let (code, stdout, _stderr) = signalled_headless_run("-INT", &server.url("/fast")).await;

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

// SCENE:   developer starts `rustress dummy` for a local rehearsal
// SEAM:    real binary `dummy` subcommand -> bound socket
// ASSERTS: the default bind is loopback-only: the server answers on
//          127.0.0.1 (upstream guard: the dummy really started) and a
//          connection to this host's non-loopback address is refused.
//          (After the backend adds a bound-address accessor such as
//          `DummyServer::local_addr()`, QA pins the accessor directly;
//          today `run()` binds and reports nothing, so the socket is
//          the only honest seam.)
// MUTANT:  keep binding 0.0.0.0:{port} in DummyServer::run; the
//          non-loopback probe connects successfully and the dummy is
//          exposed on every interface by default (F-38 dummy half)
#[test]
fn the_dummy_subcommand_binds_loopback_by_default() {
    // A host-local non-loopback address via the default-route trick (UDP
    // connect sends no traffic; it only selects the egress interface).
    let probe = UdpSocket::bind("0.0.0.0:0").expect("bind a UDP probe socket");
    probe
        .connect("8.8.8.8:80")
        .expect("select the default route");
    let external_ip: IpAddr = probe.local_addr().expect("read the probe address").ip();
    assert!(
        !external_ip.is_loopback(),
        "test environment has no non-loopback address to probe with: {external_ip}"
    );

    // Reserve a free port, then hand it to the dummy subcommand.
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("reserve a free port");
        listener
            .local_addr()
            .expect("read the reserved port")
            .port()
    };
    let child = Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args(["dummy", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn the dummy subcommand");
    let _guard = ChildGuard(child);

    // Upstream guard: the dummy must actually come up on loopback first.
    let loopback = SocketAddr::from(([127, 0, 0, 1], port));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut up = false;
    while std::time::Instant::now() < deadline {
        if TcpStream::connect(loopback).is_ok() {
            up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(up, "the dummy subcommand never came up on loopback:{port}");

    let external = SocketAddr::new(external_ip, port);
    assert!(
        TcpStream::connect_timeout(&external, Duration::from_secs(2)).is_err(),
        "the dummy must not answer on the non-loopback address {external_ip}; \
         its default bind must be loopback, not 0.0.0.0"
    );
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

    let out = binary_output(binary().args([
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

// SCENE:   operator sends SIGINT to a headless run whose first request is
//          blocked forever in a synchronous template render (a FIFO read
//          with a writer that never sends EOF), so the normal drain
//          cannot complete, then sends a second SIGINT during the drain
// SEAM:    real binary process -> template render blocks one dispatch ->
//          SIGINT -> token cancel cannot unblock the render or the
//          30 s drain grace -> second SIGINT -> headless drain select
//          force-quit -> exit 130 with no summary
// ASSERTS: after the first SIGINT the child is provably still running
//          (normal drain is blocked, not merely slow to notice), the
//          second SIGINT exits 130 within 10 s of the first, stderr
//          carries the force-quit notice, and stdout carries NO summary
//          — that signature is reachable only through the force-quit
//          branch, which returns before printing partial results
// MUTANT:  delete the second-signal arm of the headless drain select;
//          the first SIGINT's drain waits out the blocked render to the
//          30 s grace, the 10 s deadline expires, and this test goes
//          red. The previous stall-target version passed on the first
//          signal alone because the executor is cancellation-aware
//          (false green, ticket 03).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_sigint_during_drain_exits_130_promptly() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = tempfile::tempdir().expect("temp dir");
    let fifo = dir.path().join("blocking-redirect");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(made.success(), "mkfifo must create the FIFO fixture");

    // Real writer: rendezvous with the render's open, then hold the FIFO
    // open without writing or EOF, so the synchronous read never returns.
    let opened = std::sync::Arc::new(AtomicBool::new(false));
    let writer_opened = std::sync::Arc::clone(&opened);
    let writer_path = fifo.clone();
    std::thread::spawn(move || {
        let _held = std::fs::OpenOptions::new()
            .write(true)
            .open(&writer_path)
            .expect("open FIFO for writing");
        writer_opened.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_secs(20));
    });

    // A concatenated (non-literal) read_file argument: construction does
    // not preload it, so the block happens per request at render time,
    // after the first signal handler is registered.
    let fifo_prefix = dir.path().join("blocking");
    let url = format!(
        "http://127.0.0.1:9/x/{{{{ read_file('{}' ~ '-redirect') }}}}",
        fifo_prefix.display()
    );
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            &url,
            "--rate",
            "1",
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

    // Positive proof the render is genuinely blocked: the writer's open
    // only returns once the render has opened the FIFO for reading.
    let open_deadline = Instant::now() + Duration::from_secs(10);
    while !opened.load(Ordering::SeqCst) && Instant::now() < open_deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let render_blocked = opened.load(Ordering::SeqCst);
    if !render_blocked {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(
        render_blocked,
        "control: the first request must be blocked inside the FIFO render"
    );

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

    // Quiescence proof for the blocked drain: with the render parked, the
    // first signal alone cannot finish the run, so the child must still
    // be alive when the second signal is sent. (The old test sent the
    // second signal only "if still there" and passed without it.)
    tokio::time::sleep(Duration::from_millis(500)).await;
    let still_blocked = child.try_wait().expect("poll child").is_none();
    assert!(
        still_blocked,
        "normal drain must be blocked by the parked render after the first          SIGINT; the child exited without the force-quit branch"
    );

    let killed = std::process::Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .output()
        .expect("run second kill");
    assert!(
        killed.status.success(),
        "second SIGINT must reach the child: {}",
        String::from_utf8_lossy(&killed.stderr)
    );

    let deadline = first + Duration::from_secs(10);
    while child.try_wait().expect("poll child").is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "the binary did not exit within 10s of the first SIGINT;                  the second-signal force-quit did not fire (30s drain                  grace would fire first)"
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let elapsed = first.elapsed();
    let output = child.wait_with_output().expect("collect binary output");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

    assert!(
        elapsed < Duration::from_secs(10),
        "force-quit must land well before the 30s drain grace, took {elapsed:?}"
    );
    assert_eq!(
        output.status.code(),
        Some(130),
        "the second SIGINT must become a force-quit exit 130: stdout={stdout} stderr={stderr}"
    );
    assert!(
        stderr.contains("second shutdown signal"),
        "the force-quit branch must announce itself on stderr: {stderr}"
    );
    assert!(
        !stdout.contains("RESULTS"),
        "force-quit returns before the partial summary; a summary here          means the run drained normally and never took the branch: {stdout}"
    );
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

    let out = binary_output(binary().args([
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

    let out = binary_output(binary().args(["report", "-i", csv_path.to_str().unwrap()])).await;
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

// SCENE:   operator passes a bad -H whose whole text is a synthetic secret
// SEAM:    real binary -> CliError::InvalidHeader -> stderr + exit code
// ASSERTS: exit exactly 2, stderr names the header problem, and the raw
//          secret token never reaches stderr (flag name + reason only)
// MUTANT:  format the raw -H argument into InvalidHeader (today); the
//          synthetic secret is printed to stderr and this test goes red
//          (ticket 02)
#[test]
fn a_bad_header_argument_never_prints_its_raw_value_to_stderr() {
    const SECRET: &str = "SYNTHETICSECRET9f3b7cHEADER";

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args(["--url", "http://127.0.0.1:9/x", "-H", SECRET, "--quiet"])
        .output()
        .expect("spawn the CLI");

    assert_eq!(
        out.status.code(),
        Some(2),
        "a header without a colon is a usage error: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("header"),
        "the diagnostic must name the header flag problem: {stderr}"
    );
    assert!(
        !stderr.contains(&SECRET.to_lowercase()),
        "the raw -H value must never reach stderr: {stderr}"
    );
}

// SCENE:   operator passes a --cookie pair whose value is a synthetic
//          secret, alongside a bare pair with no '='
// SEAM:    real binary -> CliError::InvalidCookie -> stderr + exit code
// ASSERTS: exit exactly 2, stderr names the cookie problem, and the
//          synthetic secret value never reaches stderr
// MUTANT:  format the raw --cookie argument into InvalidCookie (today);
//          the synthetic secret is printed to stderr and this test goes
//          red (ticket 02)
#[test]
fn a_bad_cookie_argument_never_prints_its_raw_value_to_stderr() {
    const SECRET: &str = "SYNTHETICSECRET9f3b7cCOOKIE";

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            "http://127.0.0.1:9/x",
            "--cookie",
            &format!("session={SECRET};barepair"),
            "--quiet",
        ])
        .output()
        .expect("spawn the CLI");

    assert_eq!(
        out.status.code(),
        Some(2),
        "a malformed cookie is a usage error: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("cookie"),
        "the diagnostic must name the cookie flag problem: {stderr}"
    );
    assert!(
        !stderr.contains(&SECRET.to_lowercase()),
        "the raw --cookie value must never reach stderr: {stderr}"
    );
}

// SCENE:   operator passes -H with a header name that is not a valid
//          HTTP token (a space in the name)
// SEAM:    real binary -> static header validation -> exit code + stderr
// ASSERTS: exit exactly 2 before any run, stderr names the header
//          problem; a valid header run exits 0 (existing wire tests)
// MUTANT:  let InvalidHeaderName fall through to the default anyhow
//          exit 1 (today); the exact-code assertion goes red (ticket 02)
#[test]
fn a_bad_header_name_exits_2_before_any_run() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            "http://127.0.0.1:9/x",
            "-H",
            "Bad Name: value",
            "--duration",
            "1",
            "--quiet",
        ])
        .output()
        .expect("spawn the CLI");

    assert_eq!(
        out.status.code(),
        Some(2),
        "an invalid static header name is a usage error (exit 2), not a \
         run failure (exit 1): stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("header"),
        "the diagnostic must name the header problem: {stderr}"
    );
}

// SCENE:   operator passes -H whose value carries a control byte
// SEAM:    real binary -> static header-value validation -> exit + stderr
// ASSERTS: exit exactly 2 before any run, stderr names the header
//          problem
// MUTANT:  let InvalidHeaderValue fall through to the default anyhow
//          exit 1 (today) or drop the malformed header silently; the
//          exact-code assertion goes red (ticket 02)
#[test]
fn a_header_value_with_control_bytes_exits_2_before_any_run() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            "http://127.0.0.1:9/x",
            "-H",
            "X-Test: bad\u{1}value",
            "--duration",
            "1",
            "--quiet",
        ])
        .output()
        .expect("spawn the CLI");

    assert_eq!(
        out.status.code(),
        Some(2),
        "a header value with control bytes is a usage error (exit 2), \
         not a run failure (exit 1): stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).to_lowercase();
    assert!(
        stderr.contains("header"),
        "the diagnostic must name the header problem: {stderr}"
    );
}

#[tokio::test]
async fn json_quiet_emits_single_json_document_with_thresholds() {
    let server = dummy_server().await;
    let out = binary_output(binary().args([
        "--url",
        &server.url("/fast"),
        "--arrival-rate",
        "10",
        "--duration",
        "1s",
        "--threshold",
        "dropped=0",
        "--json",
        "--quiet",
    ]))
    .await;

    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let doc: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("--json --quiet stdout must be valid JSON");
    assert_eq!(doc["schema_version"], 1);
    assert_eq!(doc["measurement_valid"], true);
    assert_eq!(doc["thresholds"][0]["passed"], true);
    assert!(doc["total_requests"].as_u64().unwrap_or(0) > 0);
}

#[tokio::test]
async fn threshold_breach_exits_1_and_names_breach_on_stderr() {
    let server = dummy_server().await;
    let out = binary_output(binary().args([
        "--url",
        &server.url("/fast"),
        "--arrival-rate",
        "10",
        "--duration",
        "1s",
        "--threshold",
        "p50<0ms",
        "--quiet",
    ]))
    .await;

    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("threshold breached") && stderr.contains("p50<0ms"),
        "stderr must name the breached threshold: {stderr}"
    );
}

#[test]
fn malformed_threshold_exits_2_before_spawning() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            "http://127.0.0.1:9/x",
            "--threshold",
            "not-a-threshold",
            "--duration",
            "1s",
            "--quiet",
        ])
        .output()
        .expect("spawn the CLI");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn canonical_and_deprecated_alias_flags_conflict_with_exit_2() {
    for (a, b) in [("--vus", "--users"), ("--arrival-rate", "--rate")] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
            .args([
                "--url",
                "http://127.0.0.1:9/x",
                a,
                "5",
                b,
                "10",
                "--duration",
                "1s",
            ])
            .output()
            .expect("spawn the CLI");
        assert_eq!(out.status.code(), Some(2), "{a} + {b} must exit 2");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(a) && stderr.contains(b),
            "stderr must name both {a} and {b}: {stderr}"
        );
    }
}

#[test]
fn invalid_duration_unit_exits_2_naming_flag() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args([
            "--url",
            "http://127.0.0.1:9/x",
            "--duration",
            "10fortnights",
        ])
        .output()
        .expect("spawn the CLI");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--duration"), "stderr={stderr}");
}

#[tokio::test]
async fn cpus_and_watchdog_positive_control_exit_0() {
    let server = dummy_server().await;
    let out = binary_output(binary().args([
        "--url",
        &server.url("/fast"),
        "--vus",
        "2",
        "--duration",
        "1s",
        "--cpus",
        "1",
        "--max-rss-mb",
        "2048",
        "--sandbox",
        "off",
        "--quiet",
    ]))
    .await;
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn rss_watchdog_cancels_run_and_exits_1_when_limit_exceeded() {
    let server = dummy_server().await;
    // 1 MiB is always below a running rustress binary's RSS, so the
    // in-process watchdog trips deterministically on the first tick.
    let out = binary_output(binary().args([
        "--url",
        &server.url("/fast"),
        "--arrival-rate",
        "5",
        "--duration",
        "10s",
        "--max-rss-mb",
        "1",
        "--sandbox",
        "off",
        "--quiet",
    ]))
    .await;
    assert_eq!(
        out.status.code(),
        Some(1),
        "watchdog breach must exit 1: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("RSS watchdog") || stderr.contains("resource ceiling"),
        "stderr must report ceiling breach: {stderr}"
    );
}

#[test]
fn report_from_json_counts_success_with_error_as_failure() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("results.json");
    let sample = serde_json::json!([
        {
            "timestamp": "2026-01-01T00:00:00Z",
            "latency": 1000,
            "service_time": 1000,
            "queue_wait": 0,
            "status": 200,
            "success": true,
            "bytes": 10,
            "user_id": "u1",
            "query": "custom",
            "error": null,
            "response_body": null
        },
        {
            "timestamp": "2026-01-01T00:00:01Z",
            "latency": 2000,
            "service_time": 2000,
            "queue_wait": 0,
            "status": 200,
            "success": true,
            "bytes": 10,
            "user_id": "u2",
            "query": "custom",
            "error": "mid-body reset",
            "response_body": null
        }
    ]);
    std::fs::write(&path, serde_json::to_string(&sample).unwrap()).unwrap();

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
        .args(["report", "-i", path.to_str().unwrap()])
        .output()
        .expect("spawn rustress report");
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Success:        1"), "stdout={stdout}");
    assert!(stdout.contains("Failed:         1"), "stdout={stdout}");
}
