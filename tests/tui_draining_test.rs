//! ============================================================================
//! tui_draining_test — tech-lead blocker B4 (DRAINING wedge) + B5b control
//! ============================================================================
//! Category     : Integration Test
//! Component    : `tui::app::App` frame path (`render`), `handle_stats`,
//!                `handle_key`
//! Prerequisites: none (App driven in-process; ratatui TestBackend frame)
//! Execution    : cargo test --test tui_draining_test
//! ============================================================================
//!
//! B4: `run_tui` drives the FINISHED transition only from
//! `App::handle_stats`, which it calls only when `controller.poll()` yields
//! a snapshot. When the run task finishes between snapshot ticks, no
//! further snapshot is ever produced, so every later tick polls `None` and
//! the dashboard wedges in DRAINING forever. The frame path is the only
//! per-tick App entry reachable from an integration seam today (`render`
//! is pub; `run_tui` itself needs a TTY), so this file pins the transition
//! on repeated frames — see the baseline report for the expand step if the
//! backend prefers a dedicated tick method called from the loop.

mod common;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;

use rustress::StatsSnapshot;
use rustress::tui::app::{App, AppView};

use common::cfg_for;

/// An App parked in the wedged state: run finished underneath it, draining
/// flag and DRAINING badge set, controller no longer running, and no
/// further snapshot will ever arrive.
fn draining_app() -> App {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.view = AppView::Dashboard;
    app.run_active = true;
    app.draining = true;
    app.dash_view.status = "DRAINING".to_string();
    assert!(
        !app.controller.is_running(),
        "fixture: the controller must already be finished (no run started)"
    );
    app
}

// SCENE:   a run reaches its duration, draining begins, then the run task
//          finishes without another stats snapshot arriving
// SEAM:    App frame path: ratatui Terminal::draw -> App::render (the
//          per-tick path the event loop drives), repeated frames with no
//          intervening handle_stats call
// ASSERTS: after a frame, the dashboard has left DRAINING: status is
//          FINISHED, draining and run_active are false
// MUTANT:  keep the FINISHED transition only inside handle_stats (today);
//          frames never re-check controller liveness, so the status
//          stays DRAINING after every frame and this test goes red (B4)
#[test]
fn frames_after_the_run_ends_transition_draining_to_finished() {
    let mut app = draining_app();
    let backend = TestBackend::new(100, 30);
    let mut terminal = Terminal::new(backend).expect("test terminal");

    terminal
        .draw(|frame| app.render(frame, frame.area()))
        .expect("frame draws");
    // Header/footer areas are part of App::render; also drive one direct
    // render at a dashboard-sized rect in case the backend path differs.
    let area = Rect::new(0, 0, 100, 30);
    terminal
        .draw(|frame| app.render(frame, area))
        .expect("second frame draws");

    assert_eq!(
        app.dash_view.status, "FINISHED",
        "the frame/tick path must notice the finished run and finish the dashboard"
    );
    assert!(!app.draining, "draining must clear once finished");
    assert!(
        !app.run_active,
        "the run must no longer be active once finished"
    );
}

// SCENE:   same wedged state, but the final snapshot does arrive
// SEAM:    App::handle_stats (control)
// ASSERTS: handle_stats still performs the DRAINING -> FINISHED
//          transition its current code implements. Positive control
//          proving the frame-path test above measures the missing tick
//          re-check, not a broken FINISHED transition in general.
// MUTANT:  delete the FINISHED arm in handle_stats; this control goes red
//          along with the feature (B4 control)
#[test]
fn a_late_snapshot_still_transitions_draining_to_finished() {
    let mut app = draining_app();

    app.handle_stats(StatsSnapshot::default());

    assert_eq!(app.dash_view.status, "FINISHED");
    assert!(!app.draining);
    assert!(!app.run_active);
}

// SCENE:   operator presses Ctrl+C while the dashboard is draining
// SEAM:    App::handle_key Ctrl+C (control for B5b)
// ASSERTS: Ctrl+C still reports quit (returns true) while draining — the
//          key path is not swallowed by the draining state.
//          NOTE: this pins only the App key seam. Inside run_tui the
//          shutdown phase cancels the event task and polls only process
//          signals, so a second Ctrl+C *byte* during drain force-quits
//          nothing today and is unreachable without a TTY (see baseline
//          report, B5b blocker).
// MUTANT:  swallow Ctrl+C while draining; quit never registers and this
//          control goes red (B5b control)
#[test]
fn ctrl_c_still_quits_while_draining() {
    let mut app = draining_app();

    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(
        app.handle_key(ctrl_c),
        "Ctrl+C must quit even while the dashboard is draining"
    );
}
