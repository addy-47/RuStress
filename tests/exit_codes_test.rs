//! ============================================================================
//! exit_codes_test — deterministic headless exit behaviour (ticket 09)
//! ============================================================================
//! Category     : Integration Test (structural for the monitor break)
//! Component    : `cli::commands::headless::run_headless` monitor loop
//! Prerequisites: none (reads the headless command source)
//! Execution    : cargo test --test exit_codes_test
//! ============================================================================
//!
//! The behavioural half of ticket 09 (shed run exits 1, valid run exits 0)
//! is pinned at the binary seam in cli_output_test.rs, where the mirrored
//! 0.1.2 success() assertion lived. This file pins the one behaviour with
//! no binary seam: a monitor that must notice the engine finishing early.
//! No production input makes the engine finish before its configured
//! duration without cancelling it first, so an early finish cannot be
//! forced through the binary today; the break is therefore pinned
//! structurally on the ticket's locked call shape, as ticket 01 pinned
//! its signal helper. See test-baseline-1b.md for the blocker record.

use std::path::Path;

fn headless_source() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli/commands/headless.rs"),
    )
    .expect("read headless command source")
}

// SCENE:   the load engine finishes before the configured duration elapses
// SEAM:    src/cli/commands/headless.rs monitor loop (structural: no
//          production trigger finishes the engine early through a public
//          seam, so the break has no observable binary behaviour today)
// ASSERTS: the monitor loop checks engine_handle.is_finished() and breaks,
//          instead of waiting out the full timer before cancelling an
//          already-finished engine
// MUTANT:  delete the is_finished() break from the monitor loop; the loop
//          again only exits on elapsed >= total_dur and this test goes
//          red (F-25, ticket 09)
#[test]
fn the_headless_monitor_breaks_when_the_engine_handle_finishes() {
    let source = headless_source();
    assert!(
        source.contains("engine_handle.is_finished()"),
        "the headless monitor must break when the engine handle finishes; \
         waiting out the timer for a finished engine reports a stale \
         progress bar and delays the summary/exit code (F-25)"
    );
}
