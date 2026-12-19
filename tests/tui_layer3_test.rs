//! tui_layer3_test — TUI foundations: bracketed paste, focus retention,
//! Quick Guide, minimal footer, opaque themes, leader timeout, scroll clamp
//!
//! Category     : Integration Test
//! Component    : `tui::{guard, app, views, theme}` public surface +
//!                structural source checks
//! Prerequisites: none (TestBackend rendering; no TTY needed)
//! Execution    : cargo test --test tui_layer3_test

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

use rustress::tui::ThemeName;
use rustress::tui::app::{App, AppView};
use rustress::tui::commands::DialogKind;

use common::cfg_for;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn char_key(ch: char) -> KeyEvent {
    key(KeyCode::Char(ch))
}

/// Render `app` at `width`x`height` and return the painted buffer.
fn render(app: &mut App, width: u16, height: u16) -> Buffer {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| app.render(frame, frame.area()))
        .expect("frame draws");
    terminal.backend().buffer().clone()
}

/// One rendered row as text.
fn row_text(buffer: &Buffer, y: u16) -> String {
    let width = buffer.area.width;
    let content = buffer.content();
    (0..width)
        .map(|x| content[(y as usize) * (width as usize) + (x as usize)].symbol())
        .collect()
}

/// Every `.rs` file under `dir`, recursively.
fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read source dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

// ---------------------------------------------------------------------------
// Bracketed paste is a terminal-takeover concern: guard.rs only
// ---------------------------------------------------------------------------

// SCENE:   bracketed paste is enabled/disabled somewhere in the TUI
// SEAM:    source tree of src/tui: the takeover calls must live behind
//          TerminalGuard like raw mode and the alternate screen
// ASSERTS: EnableBracketedPaste and DisableBracketedPaste appear only in
//          src/tui/guard.rs (non-import lines), and both appear there
// MUTANT:  enable bracketed paste in the event loop or a view; the
//          offenders assertion goes red; dropping either call in the guard
//          reds the both-appear assertion
#[test]
fn test_bracketed_paste_only_in_guard() {
    let mut files = Vec::new();
    collect_rs_files(Path::new("src"), &mut files);

    let guard = Path::new("src/tui/guard.rs");
    let mut guard_enable = 0usize;
    let mut guard_disable = 0usize;
    let mut offenders = Vec::new();

    for file in &files {
        let text = std::fs::read_to_string(file).expect("read source file");
        for (number, line) in text.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with("use ") {
                continue;
            }
            let enable = line.contains("EnableBracketedPaste");
            let disable = line.contains("DisableBracketedPaste");
            if !enable && !disable {
                continue;
            }
            if file == guard {
                guard_enable += usize::from(enable);
                guard_disable += usize::from(disable);
            } else {
                offenders.push(format!("{}:{}: {}", file.display(), number + 1, trimmed));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "bracketed paste is terminal takeover and belongs only in TerminalGuard: {offenders:#?}"
    );
    assert!(
        guard_enable > 0 && guard_disable > 0,
        "guard.rs must both enable and disable bracketed paste (enable={guard_enable}, \
         disable={guard_disable}); a paste mode left on after exit corrupts the next shell"
    );
}

// ---------------------------------------------------------------------------
// Multi-line paste keeps focus
// ---------------------------------------------------------------------------

// SCENE:   operator pastes a multi-line block while the URL field is focused
// SEAM:    App::handle_event(Event::Paste) -> focus and text state
// ASSERTS: no quit, still on Runner, focus stays on URL, pasted text lands
//          in the URL field
// MUTANT:  treat newlines in the paste as Tab/Enter (jump fields) or as a
//          quit key; the focus or quit assertion goes red
#[test]
fn test_multiline_paste_keeps_focus() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    for ch in "abc".chars() {
        assert!(!app.handle_key(char_key(ch)));
    }
    assert_eq!(app.runner_view.focused_field, 0, "fixture: URL is focused");
    let before = app.runner_view.inputs[0].1.value().to_string();

    let quit = app.handle_event(Event::Paste("x\ny\nz".to_string()));

    assert!(!quit, "a paste must never quit the app");
    assert_eq!(app.view, AppView::Runner, "a paste must not switch views");
    assert_eq!(
        app.runner_view.focused_field, 0,
        "newlines inside a paste must not act as Tab and jump fields"
    );
    let after = app.runner_view.inputs[0].1.value().to_string();
    assert!(
        after.starts_with(&before),
        "the paste must extend the focused field: before={before:?} after={after:?}"
    );
    for ch in ['x', 'y', 'z'] {
        assert!(
            after.contains(ch),
            "pasted character {ch:?} was lost: after={after:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// F1 opens the Quick Guide without eating the focused field's text
// ---------------------------------------------------------------------------

// SCENE:   operator types a URL then presses F1 while the field is focused
// SEAM:    App::handle_key(KeyEvent) -> DialogStack + RunnerView input
// ASSERTS: the Quick Guide dialog opens and the URL text is unchanged
// MUTANT:  let the focused text field swallow F1 as input; no dialog opens
//          and the URL grows, so both assertions go red
#[test]
fn test_f1_opens_quick_guide_while_text_input_focused() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    for ch in "abc".chars() {
        assert!(!app.handle_key(char_key(ch)));
    }
    assert_eq!(app.runner_view.focused_field, 0, "fixture: URL is focused");
    let url_before = app.runner_view.inputs[0].1.value().to_string();

    let quit = app.handle_key(key(KeyCode::F(1)));

    assert!(!quit, "F1 opens a dialog, it does not quit");
    assert_eq!(
        app.dialogs.top_ref().map(|dialog| dialog.kind()),
        Some(DialogKind::Help),
        "F1 must open the Quick Guide even while a text input is focused"
    );
    assert_eq!(
        app.runner_view.inputs[0].1.value(),
        url_before,
        "F1 must not be typed into (or otherwise edit) the focused field"
    );
}

// ---------------------------------------------------------------------------
// The minimal footer fits 80x24
// ---------------------------------------------------------------------------

// SCENE:   operator runs the TUI on the minimum supported terminal, 80x24
// SEAM:    App::render -> status-bar hint line -> TestBackend buffer
// ASSERTS: the hint line carries Ctrl+R Run, Shift+ views and ? Help, each
//          complete inside the 80 columns (no right-edge clipping)
// MUTANT:  render the full registry line (today); the later hints are
//          clipped off the right edge and the assertions go red
#[test]
fn test_minimal_footer_fits_80x24() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    let buffer = render(&mut app, 80, 24);

    let rows: Vec<String> = (21..24).map(|y| row_text(&buffer, y)).collect();
    let hints = rows
        .iter()
        .find(|row| row.contains("Ctrl+R"))
        .expect("the footer must advertise Ctrl+R");
    // The renderer pads each token with spaces; compare on collapsed text.
    let normalized = hints.split_whitespace().collect::<Vec<_>>().join(" ");

    assert!(
        normalized.contains("Ctrl+R Run"),
        "missing Ctrl+R Run in the 80-column footer: {normalized:?}"
    );
    assert!(
        normalized.contains("Shift+←/→ Views") || normalized.contains("Shift+ Views"),
        "missing the Shift view-cycle hint in the 80-column footer: {normalized:?}"
    );
    assert!(
        normalized.contains("? Help"),
        "missing ? Help in the 80-column footer (clipped off the right edge?): {normalized:?}"
    );
}

// ---------------------------------------------------------------------------
// Opaque themes paint every cell
// ---------------------------------------------------------------------------

// SCENE:   operator switches between the dark and light builtin themes on
//          Setup and the Live Dashboard at 80x24
// SEAM:    App::render (opaque canvas) -> TestBackend cell backgrounds
// ASSERTS: no cell in any frame keeps Color::Reset as its background
// MUTANT:  stop painting the root canvas (or leave one card unpainted); a
//          Reset cell appears and the theme/view pair is named in the failure
#[test]
fn test_opaque_themes_paint_no_reset_cells() {
    for name in [ThemeName::Rustress, ThemeName::RustressLight] {
        for view in [AppView::Runner, AppView::Dashboard] {
            let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
            // The process may inherit NO_COLOR; this scene is about painting.
            app.no_color = false;
            app.set_theme(name, false);
            app.view = view;

            let buffer = render(&mut app, 80, 24);
            let width = buffer.area.width;
            for (index, cell) in buffer.content().iter().enumerate() {
                assert_ne!(
                    cell.bg,
                    Color::Reset,
                    "theme {} view {view:?} cell ({},{}) {:?} is transparent",
                    name.as_str(),
                    index as u16 % width,
                    index as u16 / width,
                    cell.symbol()
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// D6 re-verify: the leader chord expires after its deadline
// ---------------------------------------------------------------------------

// SCENE:   operator arms the Ctrl+B leader, then the 2 s deadline passes
//          before the next key
// SEAM:    App::handle_key -> expire_leader -> leader dispatch
// ASSERTS: the stale chord is cleared and the key is processed normally
//          (typed into the focused field), not consumed as a chord
// MUTANT:  drop the expiry check; the next key is consumed as a leader chord
//          and never reaches the field, so the text assertion goes red
//
// Re-verified D6: expiry is evaluated on the next event (there is no timer),
// so the chord cannot fire late; only the armed hint can look stale until
// the next key or redraw.
#[test]
fn test_leader_timeout_expires_before_next_key() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    let before = app.runner_view.inputs[0].1.value().to_string();
    app.leader_until = Some(Instant::now() - Duration::from_millis(1));

    let quit = app.handle_key(char_key('x'));

    assert!(!quit);
    assert!(
        app.leader_until.is_none(),
        "an expired leader chord must be cleared"
    );
    let after = app.runner_view.inputs[0].1.value().to_string();
    assert!(
        after.len() == before.len() + 1 && after.ends_with('x'),
        "an expired chord must not consume the key: before={before:?} after={after:?}"
    );
}

// ---------------------------------------------------------------------------
// D7 re-verify: dashboard over-scroll stays clamped at render
// ---------------------------------------------------------------------------

// SCENE:   operator scrolls the Live Dashboard panel far past its content
// SEAM:    DashboardView::handle_mouse -> App::render (effective offset)
// ASSERTS: the rendered panel still shows its first content line; the
//          effective offset is clamped even when the stored offset is not
// MUTANT:  render with the raw scroll_offset instead of the clamped
//          effective one; the panel goes blank and the test goes red
//
// Re-verified D7: the stored `scroll_offset` can exceed the private
// `max_scroll` (state is unclamped), but rendering clamps it, so no
// user-visible content is lost. The state clamp is tracked as a yellow.
#[test]
fn test_dashboard_overscroll_never_blank() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.view = AppView::Dashboard;
    for _ in 0..50 {
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        });
    }

    let buffer = render(&mut app, 80, 24);
    let text: String = (0..24)
        .map(|y| row_text(&buffer, y))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("waiting for responses"),
        "an over-scrolled empty dashboard must not blank its panel: {text}"
    );
}

#[test]
fn test_all_views_paint_surface_and_padding_without_bg_bleed() {
    use rustress::tui::Theme;
    for name in [ThemeName::Rustress, ThemeName::RustressLight] {
        let theme = Theme::from_name(name);
        for view in [AppView::Runner, AppView::Dashboard, AppView::History] {
            for (w, h) in [(80, 24), (120, 34), (200, 50)] {
                let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
                app.no_color = false;
                app.set_theme(name, false);
                app.view = view;
                let buffer = render(&mut app, w, h);

                // No cell may remain transparent (Color::Reset).
                for (index, cell) in buffer.content().iter().enumerate() {
                    assert_ne!(
                        cell.bg,
                        Color::Reset,
                        "theme {} view {view:?} {w}x{h} cell ({},{}) {:?} is transparent",
                        name.as_str(),
                        index as u16 % w,
                        index as u16 / w,
                        cell.symbol()
                    );
                }

                // Vertical box-drawing border glyphs (`│`) sit on theme.bg (no surface bleed).
                for y in 2..h.saturating_sub(3) {
                    for x in 0..w {
                        let cell = buffer.cell((x, y)).expect("cell");
                        if cell.symbol() == "│" {
                            assert_eq!(
                                cell.bg,
                                theme.bg,
                                "theme {} view {view:?} {w}x{h} border cell ({x},{y}) bled bg {:?}",
                                name.as_str(),
                                cell.bg
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn setup_shows_body_template_hint_and_clickable_run_button() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    let buffer = render(&mut app, 120, 34);
    let text: String = (0..34)
        .map(|y| row_text(&buffer, y))
        .collect::<Vec<_>>()
        .join("\n");

    assert!(text.contains(" REQUEST "), "title must be REQUEST: {text}");
    assert!(
        !text.contains("REQUEST SPEC"),
        "must not contain REQUEST SPEC: {text}"
    );
    assert!(
        !text.contains("Steady (s)"),
        "must not contain Steady (s): {text}"
    );
    assert!(
        text.contains("Duration (s)"),
        "must show Duration (s): {text}"
    );
    assert!(
        text.contains("[▶ Run]"),
        "must show clickable [▶ Run] button: {text}"
    );
    assert!(
        text.contains("{{ uuid() }}") && text.contains("@file.json"),
        "empty Body must show faint template placeholder: {text}"
    );
    // Placeholder must NOT leak into get_config().
    let cfg = app.runner_view.get_config().expect("valid config");
    assert!(
        cfg.body.is_none(),
        "placeholder must never leak into config.body: {:?}",
        cfg.body
    );

    // Clickable Run hit rect exists.
    assert!(
        app.runner_view
            .toolbar_rects
            .iter()
            .any(|(hit, _)| *hit == rustress::tui::views::runner::ToolbarHit::Run),
        "ToolbarHit::Run must be registered during render"
    );
}

#[test]
fn dashboard_export_chip_enabled_with_data() {
    let mut app = App::new(cfg_for("http://127.0.0.1:9/x"));
    app.view = AppView::Dashboard;
    let buf = render(&mut app, 120, 34);
    let text: String = (0..34)
        .map(|y| row_text(&buf, y))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("[Export]"),
        "Dashboard must show [Export] chip: {text}"
    );
    assert!(!app.dash_view.has_exportable_data());
    assert!(
        !app.dash_view
            .export_hit(app.dash_view.export_rect.x, app.dash_view.export_rect.y)
    );

    app.dash_view.stats.requests = 42;
    app.dash_view.stats.success = 42;
    assert!(app.dash_view.has_exportable_data());
    assert!(
        app.dash_view
            .export_hit(app.dash_view.export_rect.x, app.dash_view.export_rect.y)
    );
}
