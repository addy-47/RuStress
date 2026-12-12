//! ============================================================================
//! config_test — validation is enforced, and the config file is not erased
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::engine::LoadEngine::new`, `core::config::Config::validate`,
//!                `cli::args::Cli::into_config`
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

use clap::Parser;
use indexmap::IndexMap;
use std::path::Path;
use std::time::Duration;

use rustress::cli::args::Cli;
use rustress::core::config::{Config, Mode};
use rustress::core::constants::{
    MAX_ALLOWED_CONCURRENCY, MAX_ALLOWED_RPS, MAX_ALLOWED_USERS, MAX_REQUEST_TIMEOUT_SECS,
    MIN_ALLOWED_CONCURRENCY, STATS_CHANNEL_CAPACITY,
};
use rustress::runner::LoadEngine;
use tokio::sync::mpsc;

use common::cfg_for;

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

/// A config file's body and output prefix survive a CLI run that names neither.
///
/// Regression guard for the silent-erasure bug: `--config load.toml` used to
/// send bodyless requests and export nothing while reporting a clean run.
#[test]
fn config_file_body_and_out_prefix_survive_a_cli_run_that_passes_neither() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_load_profile(dir.path());

    let cli = Cli::parse_from(["rustress", "--config", path.to_str().unwrap()]);
    let cfg = cli.into_config();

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

/// An explicit flag still wins over the file.
///
/// The precedence fix must not have been a blanket "never override".
#[test]
fn an_explicit_flag_overrides_the_config_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = write_load_profile(dir.path());

    let cli = Cli::parse_from([
        "rustress",
        "--config",
        path.to_str().unwrap(),
        "--url",
        "http://127.0.0.1:9/override",
        "--body",
        "from-cli",
        "--out",
        "cli-run",
        "-r",
        "7",
        "-d",
        "3",
    ]);
    let cfg = cli.into_config();

    assert_eq!(cfg.url, "http://127.0.0.1:9/override");
    assert_eq!(cfg.body.as_deref(), Some("from-cli"));
    assert_eq!(cfg.out_prefix.as_deref(), Some("cli-run"));
    assert_eq!(cfg.target_rps, 7);
    assert_eq!(cfg.steady_dur_secs, 3);
    assert_eq!(
        cfg.method, "POST",
        "a field not passed on the command line must still come from the file"
    );
}

/// `--users` switches the mode, and a config file's mode is not lost otherwise.
#[test]
fn the_users_flag_selects_closed_loop() {
    let cli = Cli::parse_from(["rustress", "-u", "http://127.0.0.1:9/x", "-n", "12"]);
    let cfg = cli.into_config();
    assert_eq!(cfg.mode, Mode::Users);
    assert_eq!(cfg.num_users, 12);
}

/// A header given on the command line reaches the resolved config in the form
/// the executor will validate.
#[test]
fn command_line_headers_reach_the_resolved_config() {
    let cli = Cli::parse_from([
        "rustress",
        "-u",
        "http://127.0.0.1:9/x",
        "-H",
        "X-Trace: abc123",
        "-H",
        "X-Other:  spaced  ",
    ]);
    let cfg = cli.into_config();
    assert_eq!(
        cfg.headers.get("X-Trace").map(String::as_str),
        Some("abc123")
    );
    assert_eq!(
        cfg.headers.get("X-Other").map(String::as_str),
        Some("spaced"),
        "header values must be trimmed on both sides"
    );
}

/// `--cookie` pairs, including multiple pairs in one argument, become one
/// canonical Cookie header in the order the user wrote them.
#[test]
fn cookie_arguments_reach_the_resolved_config_in_order() {
    let cli = Cli::parse_from([
        "rustress",
        "-u",
        "http://127.0.0.1:9/x",
        "--cookie",
        "sid=abc; theme=dark",
        "--cookie",
        "csrf=abc==",
    ]);
    let cfg = cli.into_config();
    assert_eq!(
        cfg.headers.get("Cookie").map(String::as_str),
        Some("sid=abc; theme=dark; csrf=abc=="),
        "base64 padding must survive parsing and pair order is significant"
    );
}

/// A Cookie supplied by -H is replaced, not duplicated, by --cookie.
#[test]
fn an_explicit_cookie_replaces_every_case_variant_of_a_cookie_header() {
    let cli = Cli::parse_from([
        "rustress",
        "-u",
        "http://127.0.0.1:9/x",
        "-H",
        "cookie: old=1",
        "--cookie",
        "new=2",
    ]);
    let cfg = cli.into_config();
    let cookie_keys: Vec<_> = cfg
        .headers
        .keys()
        .filter(|name| name.eq_ignore_ascii_case("cookie"))
        .collect();
    assert_eq!(cookie_keys, vec!["Cookie"], "exactly one Cookie header");
    assert_eq!(cfg.headers["Cookie"], "new=2");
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
//          out of the library; once into_config returns Result<_, CliError>
//          an in-process Err assertion belongs beside this pin — see the
//          1D baseline expand steps)
// ASSERTS: the malformed header is a hard usage error: exit exactly 2,
//          no run starts, and the diagnostic names the header problem.
//          This replaces the 0.1.2 pin that characterised the silent
//          empty-value behaviour ticket 13 overturns.
// MUTANT:  keep split_once(':').unwrap_or((h, "")) in into_config; the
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

/// Both spellings of the quiet flag are accepted.
#[test]
fn quiet_and_no_progress_are_the_same_flag() {
    for flag in ["--quiet", "-q", "--no-progress"] {
        let cli = Cli::parse_from(["rustress", "-u", "http://127.0.0.1:9/x", flag]);
        assert!(cli.quiet, "{flag} must enable quiet mode");
    }
    let cli = Cli::parse_from(["rustress", "-u", "http://127.0.0.1:9/x"]);
    assert!(!cli.quiet, "quiet is opt-in");
}

// SCENE:   operator typos a key in the TOML config file
// SEAM:    real binary `--config` load -> process exit code and stderr
// ASSERTS: an unknown key (`targt_rps`) is a hard parse failure at load:
//          exit 2 naming the config file, no run started. In-process
//          Cli::into_config cannot be used: on parse failure it exits the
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
            errors.iter().any(|e| e.contains("method")),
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
            errors.iter().any(|e| e.contains("command")),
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
