//! ============================================================================
//! tui_controls_test.rs — ticket 14: TUI controls tell the truth
//! ============================================================================
//! Category     : Integration Test
//! Component    : `tui::app::App::handle_key`, `tui::views::RunnerView`
//! Prerequisites: none (real DummyServer for the Ctrl+R run; no TTY needed
//!                because App/RunnerView are driven in-process, the same
//!                seam the src/ unit tests and spec §6 document as public)
//! Execution    : cargo test --test tui_controls_test
//!
//! Scenes are written against the Phase 1 target in `docs/specs/tui-spec.md`.
//! `App` and `RunnerView` fields and handlers are `pub` today, so these
//! tests compile against the current public surface and fail behaviourally.
//! ============================================================================

mod common;

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rustress::tui::app::{App, AppView};
use rustress::tui::views::RunnerView;

use common::{cfg_for, dummy_server};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn char_key(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

// SCENE:   operator types digits 1 and 2 into the URL form field
// SEAM:    App::handle_key (global dispatch) -> RunnerView input handling
// ASSERTS: the digits land in the focused field and the view stays on the
//          form: the typed value is the original URL with "12" appended,
//          and the view is still Runner
// MUTANT:  keep the global '1'/'2' view-switch arms ahead of the form
//          handler in App::handle_key; '1' is discarded and '2' switches
//          to the Dashboard, so neither digit reaches any field (F-32)
#[test]
fn digits_1_and_2_reach_the_url_field() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));

    assert!(!app.handle_key(char_key('1')), "'1' must not quit");
    assert!(!app.handle_key(char_key('2')), "'2' must not quit");

    assert_eq!(
        app.view,
        AppView::Runner,
        "typing digits in a field must not switch views"
    );
    assert_eq!(
        app.runner_view.inputs[0].1.value(),
        "http://127.0.0.1:9/x12",
        "both digits must reach the focused URL field"
    );
}

// SCENE:   operator types digits 1 and 2 into the Duration form field
// SEAM:    App::handle_key (global dispatch) -> RunnerView input handling
// ASSERTS: with Duration focused (visible index 6 in RPS mode), '1' and
//          '2' append to the duration text ("1" -> "112") and the view
//          stays on the form — a port/duration made of 1s and 2s is
//          typable at all
// MUTANT:  keep the global '1'/'2' view-switch arms (F-32); the duration
//          keeps its initial text and '2' leaves the form for Dashboard
#[test]
fn digits_1_and_2_reach_the_duration_field() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.runner_view.focused_field = 6;

    assert!(!app.handle_key(char_key('1')), "'1' must not quit");
    assert!(!app.handle_key(char_key('2')), "'2' must not quit");

    assert_eq!(app.view, AppView::Runner, "the form must keep focus");
    assert_eq!(
        app.runner_view.inputs[6].1.value(),
        "112",
        "both digits must reach the focused Duration field"
    );
}

// SCENE:   operator on the Dashboard presses Esc to leave
// SEAM:    App::handle_key in Dashboard view
// ASSERTS: Esc in the Dashboard returns true (quit), as the dashboard
//          help bar advertises
// MUTANT:  keep the Dashboard handler ignoring every key except +/-;
//          Esc returns false and the operator is trapped (F-33)
#[test]
fn esc_quits_from_the_dashboard() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.view = AppView::Dashboard;

    assert!(
        app.handle_key(key(KeyCode::Esc)),
        "Esc must quit from the Dashboard"
    );
}

// SCENE:   operator on the form presses Esc to leave (control)
// SEAM:    App::handle_key in Runner view -> RunnerView::handle_input
// ASSERTS: Esc in the form still quits — the fix for the Dashboard must
//          not break the one Esc that already works
// MUTANT:  remove the Esc arm in RunnerView::handle_input while adding it
//          to the Dashboard; form Esc stops quitting
#[test]
fn esc_still_quits_from_the_form() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));

    assert!(
        app.handle_key(key(KeyCode::Esc)),
        "Esc must quit from the form"
    );
}

// SCENE:   operator edits Duration to 7 s in the form and presses Ctrl+R
// SEAM:    App::handle_key Ctrl+R in Runner view -> RunController start
//          -> DashboardView state
// ASSERTS: the started run switches to the Dashboard AND the dashboard's
//          duration is the new run's 7 s, not the 30 s the App was
//          constructed with — the drain timer must follow the real run
// MUTANT:  refresh nothing on start (reset only start_time/status); the
//          dashboard keeps draining against the stale construction-time
//          duration (F-34)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ctrl_r_refreshes_the_dashboard_duration_from_the_form() {
    let server = dummy_server().await;
    let mut cfg = cfg_for(&server.url("/fast"));
    cfg.steady_dur_secs = 30;
    let mut app = App::new(cfg);

    // Focus Duration (visible index 6 in RPS mode) and replace "30" with
    // "7" through the real key path. '7' is used (not '1'/'2') so this
    // scene isolates the refresh defect from the digit defect above.
    app.runner_view.focused_field = 6;
    app.handle_key(key(KeyCode::Backspace));
    app.handle_key(key(KeyCode::Backspace));
    app.handle_key(char_key('7'));
    assert_eq!(
        app.runner_view.inputs[6].1.value(),
        "7",
        "the form edit itself must land before Ctrl+R"
    );

    let ctrl_r = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert!(!app.handle_key(ctrl_r), "Ctrl+R starts a run, not a quit");

    assert_eq!(
        app.view,
        AppView::Dashboard,
        "a successful Ctrl+R must switch to the Dashboard"
    );
    assert_eq!(
        app.dash_view.duration,
        Duration::from_secs(7),
        "the dashboard drain timer must follow the form's new duration"
    );

    app.controller.shutdown().await;
}

// SCENE:   embedder/operator starts the TUI with CLI-supplied bounds, then
//          reads the form back into a Config to start a run
// SEAM:    RunnerView::new(initial) -> RunnerView::get_config()
// ASSERTS: timeout, concurrency ceiling and both pool bounds survive the
//          round trip unchanged (7 s / 33 / 9 / 4 s), instead of being
//          replaced by literals
// MUTANT:  keep the hardcoded timeout 30 / max_concurrency 1000 / pool
//          64 / idle 15 in get_config; every CLI value is silently
//          discarded when a run starts from the form (F-35)
#[test]
fn get_config_preserves_the_initial_timeout_concurrency_and_pool() {
    let mut initial = cfg_for("http://127.0.0.1:9/x");
    initial.timeout_secs = 7;
    initial.max_concurrency = 33;
    initial.pool_max_idle_per_host = 9;
    initial.pool_idle_timeout_secs = 4;

    let view = RunnerView::new(initial);
    let cfg = view.get_config().expect("a valid form resolves");

    assert_eq!(cfg.timeout_secs, 7, "timeout must come from the CLI config");
    assert_eq!(
        cfg.max_concurrency, 33,
        "the concurrency ceiling must come from the CLI config"
    );
    assert_eq!(
        cfg.pool_max_idle_per_host, 9,
        "the pool idle-per-host bound must come from the CLI config"
    );
    assert_eq!(
        cfg.pool_idle_timeout_secs, 4,
        "the pool idle timeout must come from the CLI config"
    );
}
