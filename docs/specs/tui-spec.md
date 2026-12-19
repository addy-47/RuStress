# TUI Spec — RuStress

## Intent and scope

The TUI is the terminal observation and run-management surface over `RunController`. It never reaches into engine internals, and every control it advertises must do what it says. Visual tokens and copy rules live in `DESIGN.md`; view count, Quick Guide, and history store decisions live in ADR-0009.

0.2.0 contracts below are active and shipped.

## User stories

- **US-TU1** As an operator, I want to configure and start a run without leaving the terminal, so rehearsal needs no command-line archaeology.
- **US-TU2** As an operator, I want the dashboard to show the run I actually started, so all numbers describe current work.
- **US-TU3** As an operator, I want quitting from any state to restore my shell, so a load test can never brick the terminal.
- **US-TU4** As an operator, I want to inspect, compare, export, and re-run past runs without hunting for timestamped files.

## Behaviour rules

### Terminal safety

- **TU-1 (MUST)** All terminal takeover lives behind `TerminalGuard` (`tui/guard.rs`); teardown is in `Drop`. No other module issues raw-mode, alternate-screen, or mouse-capture calls. `panic = "abort"` is banned in every profile.
- **TU-2 (MUST)** Process signals (SIGINT/SIGTERM) and the Ctrl+C key both break the loop, drain the run through controller shutdown, restore the terminal, and exit 130. Signal handlers register eagerly, before terminal takeover.
- **TU-3 (MUST)** A second signal during drain force-quits: OS signal or second Ctrl+C key byte (raw mode delivers a byte, not SIGINT). The input task stays alive during shutdown precisely so that key arm exists; it is cancelled only after drain completes. Force-quit drops the guard explicitly before returning.
- **TU-4 (MUST)** The render/input loop never blocks on network or worker tasks. Input runs on a dedicated thread feeding a bounded channel: a full channel drops one event (input thread survives); a closed channel ends input.

### Views & Quick Guide (ADR-0009)

- **TU-5 (MUST)** Form fields accept all printable input, including digits `1`, `2`, and `3`. There are no global digit view-switch keys while a text input is focused, and no display-only `+`/`-` steering claims. Help bars advertise only keys that work, including quit keys (`Esc`/`Ctrl+C`/`Ctrl+Q`).
- **TU-6 (MUST)** `Esc` closes the top dialog/overlay (including `status_msg`) if one is open; otherwise `Esc` quits from root views. `Ctrl+S` stops the current run. `Ctrl+R` starts/restarts from any view.
- **TU-7 (MUST)** Restart refreshes the dashboard from the new run's config (duration, ramps, target, mode, stats, history): no stale timers, no inherited counters.
- **TU-8 (MUST)** Dashboard initial status is `IDLE`. States progress `IDLE → RUNNING → DRAINING → FINISHED` (or `FAILED` on engine panic, with the failure text shown).
- **TU-9 (MUST)** Completion is checked every loop tick and every render, not only on stats frames: a finished controller always reaches `FINISHED`/`FAILED`. `Resize` marks the frame dirty.
- **TU-10 (MUST)** Natural duration expiry moves the dashboard to `DRAINING` without cancelling: in-flight work completes. Only explicit stop/quit/signal cancels.
- **TU-21 (MUST)** Exactly **3 top-level views**:
  1. **`[1] Setup`** — config form, presets, traffic profile preview, and a working inline help/error box.
  2. **`[2] Live Dashboard`** — live RPS, service-time, and end-to-end latency sparklines, status breakdown, bytes, errors, measurement validity, and progress.
  3. **`[3] History & Reports`** — list, inspect, compare, export, and re-run past runs from the local store or imported `--out` files.
- **TU-22 (MUST)** **Quick Guide modal** is a dialog (TU-16), **not** a 4th view. There is **no auto-popping onboarding tour**. Triggers: `?` (outside text inputs), `F1`, `Ctrl+B h`, and Command Palette (`Ctrl+P`). `Ctrl+?` is intentionally **not** bound by default because standard terminal encoding without the kitty keyboard protocol cannot reliably distinguish it from `Ctrl+_` (`0x1F`).

### Bounded History Store (ADR-0009)

- **TU-23 (MUST)** Local run history lives under `$XDG_DATA_HOME/rustress/runs/` (fallback `~/.local/share/rustress/runs/`), bounded by named constants in `core/constants.rs`: `MAX_HISTORY_ENTRIES = 500` and `MAX_HISTORY_TOTAL_BYTES = 52_428_800` (50 MiB). Oldest entries are pruned automatically on write.
- **TU-24 (MUST)** Every stored run summary persists metadata: `url`, `method`, `mode`, `target`, `duration`, `timestamp`, `measurement_valid`. Operators can also import/inspect external `--out` files in View `[3]`.

### Command Registry, Overlays, Mouse & Themes

- **TU-14 (MUST)** Every advertisable key action is defined once in a command registry (id, title, group, keybind, handler). Help text, status-bar hints, and the palette are generated from the registry.
- **TU-15 (MUST)** `Ctrl+B` is the leader key: next keypress is a command chord (timeout ~2s, `Esc` cancels). Leader chords never fire while a text field has focus.
- **TU-16 (MUST)** Overlays are dialogs on a stack rendered over the current view: focus-trapped, `Esc`/back closes, click-outside closes, mouse wheel scrolls list dialogs. Dialogs never block the loop (TU-4) or delay signal drain (TU-2/TU-3).
- **TU-17 (MUST)** `Ctrl+P` opens a fuzzy command palette over registry commands; `?`/`F1`/`Ctrl+B h` open the filterable Quick Guide/help dialog. Selecting **Quit** via mouse click in the palette must propagate quit cleanly (never swallowed by dialog close).
- **TU-18 (MUST)** Mouse: form fields, view tabs, dialog rows, and palette/help rows are clickable; wheel scrolls dialogs and dashboard panels. Mouse capture stays behind `TerminalGuard` (TU-1).
- **TU-19 (MUST)** Themes per `DESIGN.md` (single token source of truth; this spec carries no copy of the hex values): 11 built-ins — `rustress` (default, opaque charcoal), `rustress-light` (opaque warm cream, no `Color::Reset`), `one-dark`, `monokai`, `everforest`, `tokyo-night`, `nord`, `dracula`, `catppuccin`, `terminal` (transparent ANSI 0–15), `mono` (all `Color::Reset`, bold/reverse only for `NO_COLOR`). Selection precedence: `NO_COLOR` (non-empty) → `mono` > persisted picker choice > `RUSTRESS_THEME` > config `theme.name` > `COLORFGBG` > `rustress`. No raw color literals outside `src/tui/theme.rs`. Header wordmark renders `Ru` (ember) + `S` (cyan) + `tress`; `banner.rs` block art must spell `RUSTRESS`.
- **TU-20 (MUST)** Status bar is always visible and wraps/truncates cleanly at **80×24** without losing quit keys (`Esc`/`Ctrl+C`/`Ctrl+Q`). Displays registry-generated key hints, theme name, and run/validity state (`INVALID` always as text label, never color alone).
- **TU-25 (MUST)** Transient `status_msg` overlay must be dismissible via `Esc` and must never permanently cover live sparklines.

### Configuration honesty

- **TU-11 (MUST)** `get_config()` preserves values the form cannot edit (timeout, max concurrency, pool settings, out_prefix) from the launch config. Invalid numeric input is reported in the status line, never silently replaced.
- **TU-12 (MUST)** A run launched from the TUI with `out_prefix` set exports its reports on exit (including drained-signal partial results), mirroring headless. Force-quit during drain exports nothing — restoration outranks the report.
- **TU-13 (MUST)** The shed notice (`measurement_valid == false`) is visible on the dashboard without painting over the header row.

## Decisions

- Observation-only steering: the dashboard cannot adjust a running load. Real-time steering is future work.
- Pure Unicode/ASCII glyphs only; austere platform-engineer copy (`DESIGN.md`).

## Verification

- Key-seam tests at `App::handle_key` (digits in fields, `Esc` dismiss/quit, palette mouse click quit propagation, `Ctrl+R` refresh, `get_config` preservation).
- PTY tests: signal exit 130 with terminal restored; second-Ctrl+C force-quit; 80×24 status bar retains quit keys; TUI `--out` artifacts on completion and drained signal.
- Structural test: terminal takeover calls exist only in `guard.rs`.
- Contrast test: `rustress` and `rustress-light` tokens meet WCAG AA >= 4.5:1 (`DESIGN.md`).
