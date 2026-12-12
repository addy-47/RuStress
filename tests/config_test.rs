//! ============================================================================
//! config_test — validation is enforced, and the config file is not erased
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::engine::LoadEngine::new`, `core::config::Config::validate`,
//!                the real `rustress` binary (ticket 12 removed `pub mod cli`
//!                from the library, so CLI parsing is exercised at the binary
//!                seam, as in `cli_output_test.rs`)
//! Prerequisites: none (real `tempfile` files on disk)
//! Execution    : cargo test --test config_test
//! Metrics      : accept/reject decision, rejection reasons, resolved field values
//! ============================================================================
//!
//! Two separate regressions live here.
//!
//! `Config::validate` once had no production caller, so every bound it enforced
//! was inert: `--users 100000000` reached `run_users` unbounded. Validation now
//! runs inside `LoadEngine::new`, and these tests assert the rejection happens
//! there — which also means a library embedder cannot bypass it.
//!
//! `body` and `out_prefix` were assigned unconditionally from `Option`s, so
//! `--config load.toml` sent bodyless requests and exported nothing while
//! reporting a clean run.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Uri};
use axum::routing::any;
use indexmap::IndexMap;

use rustress::core::config::{Config, Mode};
use rustress::core::constants::{
    MAX_ALLOWED_CONCURRENCY, MAX_ALLOWED_RPS, MAX_ALLOWED_USERS, MAX_REQUEST_TIMEOUT_SECS,
    MIN_ALLOWED_CONCURRENCY, STATS_CHANNEL_CAPACITY,
};
use rustress::runner::LoadEngine;
use tokio::sync::mpsc;

use common::{cfg_for, serve};

/// Assert `LoadEngine::new` rejects `cfg`, and return the combined reason text.
///
/// The check is on the constructor's return value, not on a later run: a bound
/// enforced anywhere other than construction can be bypassed by an embedder.
fn rejection_reason(cfg: Config) -> String {
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    match LoadEngine::new(cfg, tx) {
        Ok(_) => panic!("LoadEngine::new accepted a configuration it must reject"),
        Err(e) => e.to_string(),
    }
}

/// Spawn the real binary (the `cli_output_test.rs` harness pattern).
fn binary() -> tokio::process::Command {
    tokio::process::Command::new(env!("CARGO_BIN_EXE_rustress"))
}

/// Bound every subprocess: a hung target must fail the test, not the suite.
async fn binary_output(cmd: &mut tokio::process::Command) -> std::process::Output {
    tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .expect("the CLI must finish within 30s")
        .expect("spawn the CLI")
}

/// One request exactly as a real capture server observed it on the wire.
struct WireRequest {
    method: String,
    uri: String,
    headers: HeaderMap,
    body: String,
}

#[derive(Clone, Default)]
struct WireSeen(Arc<Mutex<Vec<WireRequest>>>);

async fn record_wire(
    State(seen): State<WireSeen>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> &'static str {
    seen.0.lock().expect("wire lock").push(WireRequest {
        method: method.to_string(),
        uri: uri.to_string(),
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    });
    "ok"
}

async fn wire_server(seen: WireSeen) -> common::TestServer {
    serve(Router::new().route("/x", any(record_wire).with_state(seen))).await
}

fn wire_seen(seen: &WireSeen) -> Vec<(String, String, HeaderMap, String)> {
    seen.0
        .lock()
        .expect("wire lock")
        .iter()
        .map(|r| {
            (
                r.method.clone(),
                r.uri.clone(),
                r.headers.clone(),
                r.body.clone(),
            )
        })
        .collect()
}

/// A zero-permit semaphore deadlocks the engine: every request blocks forever
/// and the run never terminates.
#[test]
fn zero_concurrency_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.max_concurrency = MIN_ALLOWED_CONCURRENCY - 1;
    let reason = rejection_reason(cfg);
    assert!(
        reason.contains("max_concurrency"),
        "the reason must name the offending field: {reason}"
    );
}

/// A concurrency ceiling above the allowed maximum would let one run allocate
/// an unbounded number of sockets and tasks.
#[test]
fn concurrency_above_the_ceiling_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.max_concurrency = MAX_ALLOWED_CONCURRENCY + 1;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("max_concurrency"), "{reason}");
}

/// Open loop with a zero rate never dispatches, so the run reports a clean
/// pass having measured nothing.
#[test]
fn zero_target_rps_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.target_rps = 0;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("target_rps"), "{reason}");
}

/// The rate ceiling exists because the schedule is a per-request slot; above it
/// the period underflows the timer and the run degenerates.
#[test]
fn target_rps_above_the_ceiling_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.target_rps = MAX_ALLOWED_RPS + 1;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("target_rps"), "{reason}");
}

/// Closed loop with zero users spawns nothing and reports a clean pass.
#[test]
fn zero_users_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.mode = Mode::Users;
    cfg.num_users = 0;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("num_users"), "{reason}");
}

/// The user ceiling is the only bound on closed-loop task count.
#[test]
fn users_above_the_ceiling_are_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.mode = Mode::Users;
    cfg.num_users = MAX_ALLOWED_USERS + 1;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("num_users"), "{reason}");
}

/// A zero timeout is applied as a request timeout of zero, which fails every
/// request instantly and reports the fastest possible target.
#[test]
fn zero_timeout_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.timeout_secs = 0;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("timeout_secs"), "{reason}");
}

/// A zero steady phase makes the schedule empty, so the run measures nothing
/// and reports success.
#[test]
fn zero_duration_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.steady_dur_secs = 0;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("steady_dur_secs"), "{reason}");
}

/// A relative URL reaches the client as a builder error on every request, so
/// the run reports a target failure for a configuration mistake.
#[test]
fn a_relative_url_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.url = "127.0.0.1:8080/fast".into();
    let reason = rejection_reason(cfg);
    assert!(reason.contains("url"), "{reason}");
}

/// A validation error must be actionable, not just present.
///
/// A report naming one field at a time sends the user on a round trip per
/// attempt; the bounds are all known up front.
#[test]
fn every_violation_is_reported_not_just_the_first() {
    let cfg = Config {
        url: "not-a-url".into(),
        max_concurrency: 0,
        timeout_secs: 0,
        steady_dur_secs: 0,
        target_rps: 0,
        ..Default::default()
    };
    let reason = rejection_reason(cfg);

    for field in [
        "url",
        "max_concurrency",
        "timeout_secs",
        "steady_dur_secs",
        "target_rps",
    ] {
        assert!(
            reason.contains(field),
            "the reason must name {field} as well: {reason}"
        );
    }
}

/// A runnable configuration must be accepted.
///
/// Without this, every rejection above would also pass against a constructor
/// that rejects everything.
#[test]
fn a_valid_configuration_is_accepted() {
    let cfg = Config {
        url: "http://127.0.0.1:1/x".into(),
        target_rps: 25,
        steady_dur_secs: 1,
        timeout_secs: 5,
        max_concurrency: 8,
        headers: IndexMap::new(),
        ..Default::default()
    };
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    assert!(
        LoadEngine::new(cfg, tx).is_ok(),
        "a well-formed configuration must be accepted"
    );
}

/// The exact boundary values are accepted, not just values comfortably inside.
///
/// A ceiling that rejects its own maximum is a bound off by one, and an
/// operator who reads `MAX_ALLOWED_USERS` as "the most I may set" is misled.
#[test]
fn the_boundary_values_of_every_bound_are_accepted() {
    let cfg = Config {
        url: "http://127.0.0.1:1/x".into(),
        target_rps: MAX_ALLOWED_RPS,
        num_users: MAX_ALLOWED_USERS,
        max_concurrency: MAX_ALLOWED_CONCURRENCY,
        steady_dur_secs: 1,
        timeout_secs: 1,
        ..Default::default()
    };
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    assert!(
        LoadEngine::new(cfg, tx).is_ok(),
        "each documented maximum must itself be accepted"
    );

    let cfg = Config {
        url: "http://127.0.0.1:1/x".into(),
        max_concurrency: MIN_ALLOWED_CONCURRENCY,
        steady_dur_secs: 1,
        timeout_secs: 1,
        ..Default::default()
    };
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    assert!(
        LoadEngine::new(cfg, tx).is_ok(),
        "the documented minimum concurrency must be accepted"
    );
}

// SCENE:   operator's config file declares body/out_prefix/url/rate and the
//          CLI names none of them
// SEAM:    public Config TOML deserialization of the real file on disk
//          (serde pin only: this proves the file's fields deserialize; it
//          cannot prove the CLI layer keeps them, which is pinned at the
//          binary seam by
//          `config_file_values_reach_the_wire_and_disk_at_the_binary_seam`)
// ASSERTS: every file-declared field below survives unchanged and validates
// MUTANT:  default body/out_prefix to None on load (0.1.2 erasure); both
//          read back None and this test goes red
/// Serde pin: a config file's fields survive TOML deserialization.
///
/// Regression guard for the silent-erasure bug at the serde seam:
/// `--config load.toml` used to send bodyless requests and export nothing
/// while reporting a clean run. The binary seam that actually erased them
/// (`Cli::build_config`) is pinned separately, at the binary seam, below.
#[test]
fn config_file_fields_survive_toml_deserialization() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_load_profile(dir.path());

    // Ticket 12: `cli` is binary-only. With no flags passed, the behaviour
    // under test is config-file semantics, so the faithful seam is public
    // `Config` TOML deserialization of the real file (the binary's own
    // `--config` load uses the same `toml::from_str::<Config>`).
    let text = std::fs::read_to_string(&path).expect("read load profile");
    let cfg: Config = toml::from_str(&text).expect("load profile must parse");

    assert_eq!(
        cfg.body.as_deref(),
        Some(r#"{"id":"{{ uuid() }}"}"#),
        "a body declared only in the config file must reach the engine"
    );
    assert_eq!(
        cfg.out_prefix.as_deref(),
        Some("profile-run"),
        "an output prefix declared only in the config file must reach the engine"
    );
    assert_eq!(
        cfg.url, "http://127.0.0.1:9/profile",
        "the file's url must be kept when no --url is passed"
    );
    assert_eq!(cfg.target_rps, 250, "the file's rate must be kept");
    assert_eq!(cfg.steady_dur_secs, 15, "the file's duration must be kept");
    assert_eq!(cfg.max_concurrency, 64, "the file's ceiling must be kept");
    assert_eq!(cfg.method, "POST", "the file's method must be kept");
    assert_eq!(
        cfg.headers.get("Authorization").map(String::as_str),
        Some("Bearer from-file"),
        "the file's headers must be kept"
    );
    assert!(
        cfg.validate().is_ok(),
        "the resolved config must be runnable: {:?}",
        cfg.validate()
    );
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

    let seen = WireSeen::default();
    let server = wire_server(seen.clone()).await;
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

    let wire = wire_seen(&seen);
    assert!(!wire.is_empty(), "the override run must reach the target");
    for (method, uri, _headers, body) in &wire {
        assert_eq!(method, "POST", "the file's method must reach the wire");
        assert_eq!(uri, "/x", "the CLI --url path must reach the wire");
        assert_eq!(body, "from-cli", "the CLI --body must reach the wire");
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

    let seen = WireSeen::default();
    let server = wire_server(seen.clone()).await;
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

    let wire = wire_seen(&seen);
    assert!(
        !wire.is_empty(),
        "the config-file run must reach the target"
    );
    for (method, uri, _headers, body) in &wire {
        assert_eq!(method, "POST", "the file's method must reach the wire");
        assert_eq!(uri, "/x", "the file's url path must reach the wire");
        assert_eq!(
            body, "from-file-body",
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
async fn command_line_headers_reach_the_resolved_config() {
    let seen = WireSeen::default();
    let server = wire_server(seen.clone()).await;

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

    let wire = wire_seen(&seen);
    assert!(!wire.is_empty(), "the header run must reach the target");
    for (_method, _uri, headers, _body) in &wire {
        assert_eq!(
            headers.get("x-trace").and_then(|v| v.to_str().ok()),
            Some("abc123")
        );
        assert_eq!(
            headers.get("x-other").and_then(|v| v.to_str().ok()),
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
async fn cookie_arguments_reach_the_resolved_config_in_order() {
    let seen = WireSeen::default();
    let server = wire_server(seen.clone()).await;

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

    let wire = wire_seen(&seen);
    assert!(!wire.is_empty(), "the cookie run must reach the target");
    for (_method, _uri, headers, _body) in &wire {
        let cookies: Vec<_> = headers.get_all("cookie").iter().collect();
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
    let seen = WireSeen::default();
    let server = wire_server(seen.clone()).await;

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

    let wire = wire_seen(&seen);
    assert!(
        !wire.is_empty(),
        "the cookie-override run must reach the target"
    );
    for (_method, _uri, headers, _body) in &wire {
        let cookies: Vec<_> = headers.get_all("cookie").iter().collect();
        assert_eq!(cookies.len(), 1, "exactly one Cookie header");
        assert_eq!(cookies[0].to_str().ok(), Some("new=2"));
    }
}

/// An unbounded timeout would let a black-hole target hold the TUI in raw mode.
#[test]
fn a_timeout_above_the_ceiling_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:9/x");
    cfg.timeout_secs = MAX_REQUEST_TIMEOUT_SECS + 1;
    let reason = rejection_reason(cfg);
    assert!(
        reason.contains("timeout_secs"),
        "the reason must name the field: {reason}"
    );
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
    let seen = WireSeen::default();
    let server = wire_server(seen.clone()).await;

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

// SCENE:   operator sets a run-stage duration past the one-week maximum
// SEAM:    LoadEngine::new (production construction entry, calls validate())
// ASSERTS: steady, ramp-up and ramp-down each reject 604_801 s (spec value,
//          independent oracle) naming the offending field; the maximum
//          itself (steady = 604_800) is accepted
// MUTANT:  drop the per-stage MAX_DURATION_SECS check from validate(); a
//          604_801 s stage is accepted and this test goes red (F-19, ticket 05)
#[test]
fn a_duration_stage_above_the_maximum_is_rejected_at_construction() {
    let at_max = {
        let mut cfg = cfg_for("http://127.0.0.1:9/x");
        cfg.steady_dur_secs = 604_800;
        cfg
    };
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    assert!(
        LoadEngine::new(at_max, tx).is_ok(),
        "steady_dur_secs at the 604_800 maximum must itself be accepted"
    );

    let cases = [
        ("steady_dur_secs", {
            let mut cfg = cfg_for("http://127.0.0.1:9/x");
            cfg.steady_dur_secs = 604_801;
            cfg
        }),
        ("ramp_up_secs", {
            let mut cfg = cfg_for("http://127.0.0.1:9/x");
            cfg.ramp_up_secs = 604_801;
            cfg
        }),
        ("ramp_down_secs", {
            let mut cfg = cfg_for("http://127.0.0.1:9/x");
            cfg.ramp_down_secs = 604_801;
            cfg
        }),
    ];
    for (field, cfg) in cases {
        let reason = rejection_reason(cfg);
        assert!(
            reason.contains(field),
            "the rejection must name {field}: {reason}"
        );
    }
}

// SCENE:   each stage is under the maximum but the whole run is not
// SEAM:    LoadEngine::new (production construction entry)
// ASSERTS: a total above 604_800 s is rejected even when every stage is
//          individually within the maximum, naming a duration field
// MUTANT:  check only per-stage bounds and never the total; 400_000 + 400_000
//          validates and this test goes red (F-19, ticket 05)
#[test]
fn a_total_duration_above_the_maximum_is_rejected_even_when_each_stage_is_within_it() {
    let mut cfg = cfg_for("http://127.0.0.1:9/x");
    cfg.steady_dur_secs = 400_000;
    cfg.ramp_up_secs = 400_000;
    let reason = rejection_reason(cfg);
    assert!(
        reason.contains("duration") || reason.contains("secs"),
        "the rejection must name a duration bound: {reason}"
    );
}

// SCENE:   embedder reads total_duration() for configs at u64 extremes
// SEAM:    Config::total_duration (public API consumed by the headless
//          monitor and the scheduler)
// ASSERTS: the sum saturates at u64::MAX seconds: no wrap to a small
//          duration, no panic, for all-max and mixed-extreme stage values
// MUTANT:  keep the unchecked `a + b + c` addition; at u64::MAX the sum
//          wraps (release) or panics (debug) and this test goes red
//          (F-20, ticket 05)
#[test]
fn total_duration_saturates_at_u64_extremes_without_wrapping_or_panicking() {
    let all_max = Config {
        ramp_up_secs: u64::MAX,
        steady_dur_secs: u64::MAX,
        ramp_down_secs: u64::MAX,
        ..Default::default()
    };
    assert_eq!(all_max.total_duration(), Duration::from_secs(u64::MAX));

    let mixed = Config {
        ramp_up_secs: u64::MAX,
        steady_dur_secs: 1,
        ramp_down_secs: 0,
        ..Default::default()
    };
    assert_eq!(mixed.total_duration(), Duration::from_secs(u64::MAX));

    let mixed = Config {
        ramp_up_secs: 0,
        steady_dur_secs: u64::MAX,
        ramp_down_secs: 1,
        ..Default::default()
    };
    assert_eq!(mixed.total_duration(), Duration::from_secs(u64::MAX));
}

// SCENE:   operator sends more headers than the request ceiling allows
// SEAM:    LoadEngine::new (production construction entry)
// ASSERTS: 129 headers are rejected naming headers; exactly 128 headers
//          (the spec maximum, literal oracle: no MAX_REQUEST_HEADERS
//          constant exists yet) are accepted
// MUTANT:  drop the headers.len() check from validate(); 129 headers are
//          accepted and retained per request without bound (ticket 05)
#[test]
fn more_than_128_headers_are_rejected_at_construction() {
    let headers_with = |count: usize| {
        let mut cfg = cfg_for("http://127.0.0.1:9/x");
        for i in 0..count {
            cfg.headers.insert(format!("X-Extra-{i}"), "v".to_string());
        }
        cfg
    };

    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    assert!(
        LoadEngine::new(headers_with(128), tx).is_ok(),
        "exactly 128 headers (the maximum) must be accepted"
    );

    let reason = rejection_reason(headers_with(129));
    assert!(
        reason.contains("header"),
        "the rejection must name headers: {reason}"
    );
}

// SCENE:   operator sets an empty or syntactically invalid HTTP method
// SEAM:    Config::validate (the construction-time validation entry the
//          engine gates on)
// ASSERTS: "" and "GE T" are rejected naming method; the valid token
//          "POST" still validates (control against reject-everything)
// MUTANT:  drop the method check from validate(); "" and "GE T" validate
//          and fail later per-request instead of at construction (ticket 05)
#[test]
fn an_empty_or_invalid_method_is_rejected_at_validation() {
    for method in ["", "GE T"] {
        let mut cfg = cfg_for("http://127.0.0.1:9/x");
        cfg.method = method.to_string();
        let errors = cfg
            .validate()
            .expect_err("an empty/invalid method must be rejected at validation");
        assert!(
            errors.messages().iter().any(|e| e.contains("method")),
            "the rejection must name method for {method:?}: {errors:?}"
        );
    }

    let mut valid = cfg_for("http://127.0.0.1:9/x");
    valid.method = "POST".to_string();
    assert!(
        valid.validate().is_ok(),
        "a valid method token must still validate: {:?}",
        valid.validate()
    );
}

// SCENE:   operator selects script mode with an empty or blank command
// SEAM:    Config::validate (the construction-time validation entry)
// ASSERTS: Some("") and Some("   ") are rejected naming command, even
//          though script mode legitimately needs no URL; a real command
//          still validates (control)
// MUTANT:  restore the is_none()-only presence test; Some("") counts as
//          script mode, validates, and runs an empty shell command per
//          request (F-21, ticket 05)
#[test]
fn a_blank_script_command_is_rejected_at_validation() {
    for command in ["", "   "] {
        let cfg = Config {
            url: String::new(),
            command: Some(command.to_string()),
            steady_dur_secs: 1,
            ..Default::default()
        };
        let errors = cfg
            .validate()
            .expect_err("a blank command must be rejected at validation");
        assert!(
            errors.messages().iter().any(|e| e.contains("command")),
            "the rejection must name command for {command:?}: {errors:?}"
        );
    }

    let valid = Config {
        url: String::new(),
        command: Some("echo hello".to_string()),
        steady_dur_secs: 1,
        ..Default::default()
    };
    assert!(
        valid.validate().is_ok(),
        "a real script command with no URL must still validate: {:?}",
        valid.validate()
    );
}

// SCENE:   operator sets a bare scheme with no host as the target URL
// SEAM:    LoadEngine::new (production construction entry)
// ASSERTS: "http://" and "https://" (empty host after the scheme) are
//          rejected naming url at construction, not per-request
// MUTANT:  keep the prefix-only scheme check; a bare scheme passes
//          has_http_scheme, validates, and fails in the client on every
//          request (F-21, ticket 05)
#[test]
fn a_bare_scheme_url_with_no_host_is_rejected_at_construction() {
    for url in ["http://", "https://"] {
        let mut cfg = cfg_for("http://127.0.0.1:9/x");
        cfg.url = url.to_string();
        let reason = rejection_reason(cfg);
        assert!(
            reason.contains("url"),
            "the rejection must name url for {url:?}: {reason}"
        );
    }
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
