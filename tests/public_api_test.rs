//! ============================================================================
//! public_api_test — public crate surface contracts
//! ============================================================================
//! Category     : Integration Test
//! Component    : crate root (`rustress::*`)
//! Prerequisites: none (no network, no fixtures)
//! Execution    : cargo test --test public_api_test
//! Metrics      : pass/fail over the published public API surface
//! ============================================================================

use rustress::core::config::{Config, Mode};

#[test]
fn version_is_a_semver_string() {
    let version = rustress::core::constants::VERSION;
    assert!(!version.is_empty());
    assert!(
        version.split('.').count() >= 2,
        "version must be semver-shaped, got {version}"
    );
}

#[test]
fn config_round_trips_through_serde() {
    let cfg = Config {
        url: "http://test".into(),
        mode: Mode::Users,
        num_users: 50,
        steady_dur_secs: 10,
        ..Default::default()
    };

    let json = serde_json::to_string(&cfg).unwrap();
    let parsed: Config = serde_json::from_str(&json).unwrap();

    assert_eq!(parsed.mode, Mode::Users);
    assert_eq!(parsed.num_users, 50);
    assert_eq!(parsed.url, "http://test");
}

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

#[test]
fn default_config_is_valid_enough_to_run() {
    let cfg = Config {
        url: "http://127.0.0.1:8080".into(),
        ..Default::default()
    };
    cfg.validate()
        .expect("default config with a url must validate");

    assert!(
        cfg.total_duration().as_secs() > 0,
        "a run must have a duration"
    );
}
