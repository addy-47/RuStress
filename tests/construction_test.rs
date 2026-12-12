//! construction_test — Config::validate / LoadEngine::new startup rejects
//!
//! Category     : Integration Test
//! Component    : `core::config::Config::validate`, `LoadEngine::new`,
//!                startup template compilation, crate-root typed errors
//! Prerequisites: none (real tempfile files where a scene needs one)
//! Execution    : cargo test --test construction_test

mod common;

use std::time::Duration;

use indexmap::IndexMap;
use tokio::sync::mpsc;

use rustress::LoadEngine;
use rustress::core::config::Config;
use rustress::core::constants::{
    DEFAULT_MAX_CONCURRENCY, MAX_ALLOWED_CONCURRENCY, MAX_ALLOWED_RPS, MAX_ALLOWED_USERS,
    MAX_REQUEST_TIMEOUT_SECS, MIN_ALLOWED_CONCURRENCY, STATS_CHANNEL_CAPACITY,
};

use common::cfg_for;

/// Assert `LoadEngine::new` rejects `cfg`, and return the combined reason text.
fn rejection_reason(cfg: Config) -> String {
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    match LoadEngine::new(cfg, tx) {
        Ok(_) => panic!("LoadEngine::new accepted a configuration it must reject"),
        Err(e) => e.to_string(),
    }
}

fn base_cfg() -> Config {
    Config {
        url: "http://127.0.0.1:9/x".to_string(),
        steady_dur_secs: 1,
        ..Default::default()
    }
}

/// The construction rejection reason, or a panic naming the accepted case.
fn construction_error(cfg: Config, why: &str) -> String {
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    match LoadEngine::new(cfg, tx) {
        Ok(_) => panic!("{why}: LoadEngine::new accepted a template it must reject at startup"),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                !msg.trim().is_empty(),
                "{why}: the startup rejection must name a reason"
            );
            msg
        }
    }
}

/// Measured marginal cost of one in-flight request against a large body.
const KB_PER_INFLIGHT_REQUEST: u64 = 750;

/// The worst-case resident memory the shipped default can permit, in MB.
const WORST_CASE_BUDGET_MB: u64 = 128;

// SCENE:   operator sets max_concurrency below the minimum (0)
// SEAM:    LoadEngine::new -> Config::validate -> rejection naming max_concurrency
// ASSERTS: construction is rejected naming max_concurrency; a zero-permit semaphore would deadlock the engine
// MUTANT:  drop the minimum-concurrency check from validate(); LoadEngine::new accepts cfg_for with 0 permits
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

// SCENE:   operator sets max_concurrency one past the documented maximum
// SEAM:    LoadEngine::new -> Config::validate -> rejection naming max_concurrency
// ASSERTS: construction is rejected naming max_concurrency
// MUTANT:  drop the maximum-concurrency check; MAX_ALLOWED_CONCURRENCY + 1 is accepted
/// A concurrency ceiling above the allowed maximum would let one run allocate
/// an unbounded number of sockets and tasks.
#[test]
fn concurrency_above_the_ceiling_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.max_concurrency = MAX_ALLOWED_CONCURRENCY + 1;
    let reason = rejection_reason(cfg);
    assert!(reason.contains("max_concurrency"), "{reason}");
}

// SCENE:   operator sets a URL with no scheme
// SEAM:    LoadEngine::new -> Config::validate -> rejection naming url
// ASSERTS: construction is rejected naming url
// MUTANT:  keep the prefix-only scheme check absent; a relative URL validates and fails per request
/// A relative URL reaches the client as a builder error on every request, so
/// the run reports a target failure for a configuration mistake.
#[test]
fn a_relative_url_is_rejected_at_construction() {
    let mut cfg = cfg_for("http://127.0.0.1:1/x");
    cfg.url = "127.0.0.1:8080/fast".into();
    let reason = rejection_reason(cfg);
    assert!(reason.contains("url"), "{reason}");
}

// SCENE:   operator sets url, max_concurrency, timeout_secs, steady_dur_secs and target_rps all invalid at once
// SEAM:    LoadEngine::new -> Config::validate -> combined rejection reason
// ASSERTS: the combined reason names every violated field, not just the first
// MUTANT:  stop at the first violation (early return); later fields go unnamed in the reason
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

// SCENE:   embedder constructs an engine from a well-formed config
// SEAM:    LoadEngine::new -> Ok
// ASSERTS: a well-formed configuration is accepted (control against reject-everything)
// MUTANT:  reject every configuration in validate(); the Ok arm goes red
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

// SCENE:   embedder sets each documented maximum (and the minimum concurrency) exactly
// SEAM:    LoadEngine::new -> Ok at each boundary
// ASSERTS: each documented maximum and the minimum concurrency are themselves accepted
// MUTANT:  make a bound exclusive (>= instead of >); the maximum value is rejected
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

// SCENE:   operator sets timeout_secs one past the documented maximum
// SEAM:    LoadEngine::new -> Config::validate -> rejection naming timeout_secs
// ASSERTS: construction is rejected naming timeout_secs
// MUTANT:  drop the timeout ceiling check; MAX_REQUEST_TIMEOUT_SECS + 1 is accepted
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
fn an_empty_or_invalid_method_is_rejected_by_validate() {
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
fn a_blank_script_command_is_rejected_by_validate() {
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

// SCENE:   operator configures a body drawing random_int with equal bounds
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: `random_int(5, 5)` is rejected at startup, not silently rendered
// MUTANT:  keep the `min >= max` silent fallback (return min); construction
//          succeeds and this test goes red (F-28, ticket 10)
#[test]
fn random_int_with_equal_bounds_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ random_int(5, 5) }}".to_string());
    construction_error(cfg, "random_int(5, 5) has an empty range");
}

// SCENE:   operator configures a body drawing random_int with inverted bounds
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: `random_int(10, 2)` is rejected at startup
// MUTANT:  keep the silent fallback for `min >= max`; construction succeeds
//          and this test goes red (F-28, ticket 10)
#[test]
fn random_int_with_inverted_bounds_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ random_int(10, 2) }}".to_string());
    construction_error(cfg, "random_int(10, 2) has an inverted range");
}

// SCENE:   operator configures a body choosing from an empty list
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: `random_choice([])` is rejected at startup, not rendered as ""
// MUTANT:  keep the empty-list silent fallback (return ""); construction
//          succeeds and this test goes red (F-29, ticket 10)
#[test]
fn random_choice_with_empty_list_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ random_choice([]) }}".to_string());
    construction_error(cfg, "random_choice([]) has nothing to choose from");
}

// SCENE:   operator configures a URL with broken template syntax
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: an unclosed directive in the URL fails construction
// MUTANT:  defer compilation to first render (0.1.2 lazy path); construction
//          succeeds and the error surfaces per request instead (F-30)
#[test]
fn broken_template_syntax_in_url_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.url = "http://127.0.0.1:9/{{ user_id }".to_string();
    construction_error(cfg, "an unclosed directive in the url");
}

// SCENE:   operator configures a body with broken template syntax
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: an unclosed directive in the body fails construction
// MUTANT:  compile bodies lazily at first render; construction succeeds and
//          this test goes red (F-30, ticket 10)
#[test]
fn broken_template_syntax_in_body_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ user_id }".to_string());
    construction_error(cfg, "an unclosed directive in the body");
}

// SCENE:   operator configures a header value with broken template syntax
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: an unclosed directive in a header value fails construction
// MUTANT:  validate only URL/body templates eagerly; construction succeeds
//          and this test goes red (F-30, ticket 10)
#[test]
fn broken_template_syntax_in_header_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    let mut headers = IndexMap::new();
    headers.insert("X-Broken".to_string(), "{{ user_id }".to_string());
    cfg.headers = headers;
    construction_error(cfg, "an unclosed directive in a header value");
}

// SCENE:   embedder sets think time between closed-loop iterations
// SEAM:    Config::validate (the construction-time validation entry)
// ASSERTS: think_time_ms == 300_000 (the spec maximum) validates, and
//          300_001 is rejected with an error naming think_time_ms
// MUTANT:  drop the think_time_ms check from validate(); the over-maximum
//          config validates and this test goes red (F-04)
#[test]
fn think_time_above_the_maximum_is_rejected_by_validate() {
    let base = Config {
        url: "http://127.0.0.1:9/".to_string(),
        mode: rustress::core::config::Mode::Users,
        num_users: 1,
        ..Default::default()
    };

    let at_max = Config {
        think_time_ms: 300_000,
        ..base.clone()
    };
    assert!(
        at_max.validate().is_ok(),
        "think_time_ms at the 300_000 maximum must validate"
    );

    let past_max = Config {
        think_time_ms: 300_001,
        ..base
    };
    let errors = past_max
        .validate()
        .expect_err("think_time_ms one past the maximum must be rejected");
    assert!(
        errors
            .messages()
            .iter()
            .any(|e| e.contains("think_time_ms")),
        "the rejection must name think_time_ms: {errors:?}"
    );
}

// SCENE:   embedder reads the shipped default concurrency ceiling
// SEAM:    core::constants::DEFAULT_MAX_CONCURRENCY arithmetic -> worst-case MB budget
// ASSERTS: the default implies at most 128 MB worst-case resident memory at 750 KB per in-flight request
// MUTANT:  raise DEFAULT_MAX_CONCURRENCY back to 1000; the implied worst case reads ~750 MB
#[test]
fn the_default_ceiling_cannot_burst_to_the_previous_default() {
    let worst_case_mb = (DEFAULT_MAX_CONCURRENCY as u64) * KB_PER_INFLIGHT_REQUEST / 1024;

    assert!(
        worst_case_mb <= WORST_CASE_BUDGET_MB,
        "default max_concurrency of {DEFAULT_MAX_CONCURRENCY} implies a worst case \
         of ~{worst_case_mb} MB on large responses. The previous default of 1000 \
         implied ~750 MB, which is the OOM this project exists to prevent. Raise \
         the default only with an out-of-process memory measurement to back it."
    );
}

// SCENE:   library embedder imports the engine from the crate root
// SEAM:    `rustress::{Config, Mode, ExperimentResult, StatsSnapshot,
//          LoadEngine}` re-exports in src/lib.rs
// ASSERTS: every root re-export resolves and is the same type the
//          subsystems use: a root Config in Users mode constructs a
//          root LoadEngine, and root snapshot/result values carry their
//          documented fields. This pin must keep compiling through
//          ticket 12's facade narrowing (cli leaves lib.rs, typed
//          errors arrive); it is the compile-today half of that ticket
//          — see test-baseline-1d.md for the named expand step.
// MUTANT:  drop a root re-export (or shadow it with a different type)
//          while narrowing lib.rs; this file stops compiling and the
//          embedder facade is broken (F-18, F-21 API half)
#[test]
fn the_crate_root_reexports_the_embedder_facade() {
    use rustress::core::constants::STATS_CHANNEL_CAPACITY;
    use tokio::sync::mpsc;

    let cfg: rustress::Config = rustress::Config {
        url: "http://127.0.0.1:9/x".into(),
        mode: rustress::Mode::Users,
        num_users: 3,
        steady_dur_secs: 1,
        ..Default::default()
    };
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    let engine: rustress::LoadEngine =
        rustress::LoadEngine::new(cfg, tx).expect("a root Config must construct the engine");
    drop(engine);

    let snap: rustress::StatsSnapshot = rustress::StatsSnapshot::default();
    assert!(snap.measurement_valid, "an empty snapshot is valid");
    assert_eq!(snap.requests, 0);

    let result: rustress::ExperimentResult = rustress::ExperimentResult {
        timestamp: chrono::Utc::now(),
        latency: std::time::Duration::from_millis(3),
        service_time: std::time::Duration::from_millis(2),
        queue_wait: std::time::Duration::from_millis(1),
        status: 200,
        success: true,
        bytes: 11,
        user_id: "user-1".into(),
        query: "custom".into(),
        error: None,
        response_body: None,
    };
    assert_eq!(result.status, 200);
    assert!(result.success);
}

// SCENE:   library embedder validates a bad Config and matches the failure
// SEAM:    `Config::validate` -> `ConfigError::Invalid` via crate root
//          and `core::error`; `ConfigError::messages()` accessor
// ASSERTS: root `ConfigError`/`RunnerError`/`TemplateError`/`ExportError`
//          resolve (ticket-12 expand step in test-baseline-1d.md §12);
//          validate() rejects a zero-permit config as
//          `ConfigError::Invalid` whose messages() name max_concurrency;
//          a single-violation config yields exactly one message
// MUTANT:  return RunnerError/other variant (or a String) from validate();
//          the Invalid match goes red (F-18 API half, ticket 12)
#[test]
fn validate_returns_typed_config_error_invalid_with_messages() {
    // Crate-root reachability for every typed error (compile pin) plus a
    // behavioural check that each renders its payload.
    assert_eq!(
        rustress::ConfigError::Invalid(vec!["boom".to_string()])
            .messages()
            .to_vec(),
        vec!["boom".to_string()]
    );
    assert!(
        rustress::TemplateError::Parse("bad".to_string())
            .to_string()
            .contains("bad")
    );
    assert!(
        rustress::ExportError::Csv("nope".to_string())
            .to_string()
            .contains("nope")
    );
    let _: Option<rustress::RunnerError> = None;

    let cfg = Config {
        url: "http://127.0.0.1:9/x".into(),
        max_concurrency: 0,
        steady_dur_secs: 1,
        ..Default::default()
    };
    match cfg.validate() {
        Err(rustress::ConfigError::Invalid(messages)) => {
            assert_eq!(
                messages.len(),
                1,
                "one violation, one message: {messages:?}"
            );
            assert!(
                messages.iter().any(|m| m.contains("max_concurrency")),
                "the message must name max_concurrency: {messages:?}"
            );
        }
        other => panic!("validate must fail as ConfigError::Invalid, got {other:?}"),
    }
}

// SCENE:   library embedder constructs an engine from an invalid Config
// SEAM:    `LoadEngine::new` -> `RunnerError::Config(ConfigError::Invalid)`
// ASSERTS: the rejection is the typed RunnerError::Config variant carrying
//          ConfigError::Invalid messages naming the offending field — not
//          a bare String/anyhow (ticket-12 expand step, §12)
// MUTANT:  flatten the construction error to a String or a different
//          RunnerError variant; the typed match goes red
#[test]
fn load_engine_new_rejection_is_typed_runner_error_config_variant() {
    use rustress::core::constants::STATS_CHANNEL_CAPACITY;
    use tokio::sync::mpsc;

    let cfg = Config {
        url: "not-a-url".into(),
        target_rps: 0,
        steady_dur_secs: 1,
        ..Default::default()
    };
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    match rustress::LoadEngine::new(cfg, tx) {
        Err(rustress::RunnerError::Config(rustress::ConfigError::Invalid(messages))) => {
            assert!(
                messages.iter().any(|m| m.contains("url")),
                "the typed messages must name url: {messages:?}"
            );
            assert!(
                messages.iter().any(|m| m.contains("target_rps")),
                "the typed messages must name target_rps: {messages:?}"
            );
        }
        Err(other) => panic!("expected RunnerError::Config(Invalid(..)), got {other:?}"),
        Ok(_) => panic!("an invalid config must be rejected at construction"),
    }
}

// SCENE:   embedder serializes an ExperimentResult to JSON and back
// SEAM:    public serde on core::result::ExperimentResult
// ASSERTS: status, success, latency decomposition, queue_wait and error survive the round trip
// MUTANT:  drop the duration_serde (de)serializers; durations decode as the wrong unit or fail
#[test]
fn experiment_result_round_trips_through_serde() {
    use chrono::Utc;
    use rustress::core::result::ExperimentResult;
    use std::time::Duration;

    let original = ExperimentResult {
        timestamp: Utc::now(),
        latency: Duration::from_millis(100),
        service_time: Duration::from_millis(90),
        queue_wait: Duration::from_millis(10),
        status: 503,
        success: false,
        bytes: 2048,
        user_id: "user-1".into(),
        query: "test".into(),
        error: Some("upstream unavailable".into()),
        response_body: Some("body".into()),
    };

    let decoded: ExperimentResult =
        serde_json::from_str(&serde_json::to_string(&original).unwrap()).unwrap();

    assert_eq!(decoded.status, 503);
    assert!(!decoded.success);
    assert_eq!(decoded.latency, original.latency);
    assert_eq!(decoded.service_time, original.service_time);
    assert_eq!(decoded.queue_wait, original.queue_wait);
    assert_eq!(decoded.error.as_deref(), Some("upstream unavailable"));
}

// SCENE:   operator writes a load profile as TOML
// SEAM:    public Config TOML deserialization -> validate()
// ASSERTS: url, method, rates, ramp, concurrency and headers survive and validate
// MUTANT:  rename a serde field on Config; the TOML key no longer reaches the field
#[test]
fn config_file_shape_deserializes_from_toml() {
    let toml = r#"
        url = "http://127.0.0.1:8080/fast"
        method = "POST"
        target_rps = 250
        steady_dur_secs = 15
        ramp_up_secs = 5
        mode = "rps"
        max_concurrency = 64

        [headers]
        Authorization = "Bearer token"
    "#;

    let cfg: Config = toml::from_str(toml).unwrap();

    assert_eq!(cfg.url, "http://127.0.0.1:8080/fast");
    assert_eq!(cfg.method, "POST");
    assert_eq!(cfg.target_rps, 250);
    assert_eq!(cfg.ramp_up_secs, 5);
    assert_eq!(cfg.max_concurrency, 64);
    assert_eq!(
        cfg.headers.get("Authorization").map(String::as_str),
        Some("Bearer token")
    );
    assert!(cfg.validate().is_ok(), "a well-formed file must validate");
}

// SCENE:   operator's body reads a literal file that does not exist
// SEAM:    LoadEngine::new (construction) -> Err before any request
// ASSERTS: `{{ read_file('/no/such/file') }}` in the body fails at
//          construction, naming the file — not at first render
// MUTANT:  compile-only validation (today); construction succeeds and the
//          missing file surfaces as per-request failures mid-run (B6b)
#[test]
fn a_missing_literal_read_file_fails_at_construction() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ read_file('/no/such/rustress-literal.txt') }}".to_string());
    let msg = construction_error(cfg, "body read_file of a missing literal file");
    assert!(
        msg.contains("rustress-literal.txt"),
        "the startup rejection must name the missing file: {msg}"
    );
}

// SCENE:   operator's URL draws a random line from a literal missing file
// SEAM:    LoadEngine::new (construction) -> Err before any request
// ASSERTS: `{{ random_line('/no/such/file') }}` in the URL fails at
//          construction, naming the file
// MUTANT:  compile-only validation (today); construction succeeds (B6b)
#[test]
fn a_missing_literal_random_line_fails_at_construction() {
    let mut cfg = base_cfg();
    cfg.url =
        "http://127.0.0.1:9/lines/{{ random_line('/no/such/rustress-lines.txt') }}".to_string();
    let msg = construction_error(cfg, "url random_line of a missing literal file");
    assert!(
        msg.contains("rustress-lines.txt"),
        "the startup rejection must name the missing file: {msg}"
    );
}

// SCENE:   operator's header reads a literal missing file
// SEAM:    LoadEngine::new (construction) -> Err before any request
// ASSERTS: `{{ read_file('/no/such/file') }}` in a header value fails at
//          construction — every templated part is preloaded, not just body
// MUTANT:  preload only URL/body literals; the header literal slips to
//          per-request render failures (B6b)
#[test]
fn a_missing_literal_read_file_in_a_header_fails_at_construction() {
    let mut cfg = base_cfg();
    let mut headers = IndexMap::new();
    headers.insert(
        "X-Data".to_string(),
        "{{ read_file('/no/such/rustress-header.txt') }}".to_string(),
    );
    cfg.headers = headers;
    let msg = construction_error(cfg, "header read_file of a missing literal file");
    assert!(
        msg.contains("rustress-header.txt"),
        "the startup rejection must name the missing file: {msg}"
    );
}
