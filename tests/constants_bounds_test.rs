//! ============================================================================
//! constants_bounds_test — every named bound exists, is wired, and is truthful
//! ============================================================================
//! Category     : Integration Test (behavioural + structural)
//! Component    : `core::constants`, `core::config::validate`, `cli --help`
//! Prerequisites: none (reads crate sources; runs the real binary for --help)
//! Execution    : cargo test --test constants_bounds_test
//! ============================================================================
//!
//! Ticket 06 / F-04, F-17, F-22: dead constants (`MAX_IDLE_CONNS`,
//! `MAX_CONNS_PER_HOST`, `DEFAULT_THINK_TIME_MS`) invite operators and
//! embedders to reason from bounds that do nothing; `think_time_ms` has no
//! maximum at all; and `--help` credits the idle pool with the memory bound
//! that `max_concurrency` actually sets. Bound values asserted here come
//! from the Phase 1 spec blocks (independent oracle), not from the code.

use std::path::Path;
use std::process::Command;

use rustress::core::config::Config;

fn constants_source() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core/constants.rs"))
        .expect("read constants")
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

// SCENE:   embedder reads core::constants for the bounds that protect memory
// SEAM:    src/core/constants.rs source (structural: a deleted constant has
//          no runtime behaviour to observe)
// ASSERTS: none of the three dead constants remains defined
// MUTANT:  re-add any dead constant definition; its presence assertion goes
//          red (F-22)
#[test]
fn dead_pool_and_think_time_constants_are_deleted() {
    let source = constants_source();
    for dead in [
        "MAX_IDLE_CONNS:",
        "MAX_CONNS_PER_HOST:",
        "DEFAULT_THINK_TIME_MS:",
    ] {
        assert!(
            !source.contains(&format!("pub const {dead}")),
            "{dead} is a declared-but-unwired bound; it must be deleted, \
             not kept for readers to reason from (F-22, F-04)"
        );
    }
}

// SCENE:   embedder needs a named bound for every memory-relevant ceiling
// SEAM:    src/core/constants.rs source (structural, as above)
// ASSERTS: MAX_THINK_TIME_MS, MAX_COMPILED_TEMPLATES,
//          MAX_TEMPLATE_CACHE_TOTAL_BYTES and MAX_SAMPLE_CHARS are defined
// MUTANT:  delete any one definition; its presence assertion goes red
#[test]
fn every_phase1_bound_has_a_named_constant() {
    let source = constants_source();
    for bound in [
        "MAX_THINK_TIME_MS:",
        "MAX_COMPILED_TEMPLATES:",
        "MAX_TEMPLATE_CACHE_TOTAL_BYTES:",
        "MAX_SAMPLE_CHARS:",
    ] {
        assert!(
            source.contains(&format!("pub const {bound}")),
            "{bound} must exist as a named constant in core/constants.rs, \
             or the bound it limits cannot be found, tested, or justified"
        );
    }
}

// SCENE:   embedder sets think time between closed-loop iterations
// SEAM:    Config::validate (the construction-time validation entry)
// ASSERTS: think_time_ms == 300_000 (the spec maximum) validates, and
//          300_001 is rejected with an error naming think_time_ms
// MUTANT:  drop the think_time_ms check from validate(); the over-maximum
//          config validates and this test goes red (F-04)
#[test]
fn think_time_above_the_maximum_is_rejected_at_validation() {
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
