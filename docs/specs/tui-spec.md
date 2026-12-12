# TUI Spec — RuStress

## Intent and scope

The TUI is the observation surface: a configurator form (Runner view) and a live dashboard. It observes and starts/stops runs through `RunController`; it never reaches into engine internals, and every control it advertises must do what it says.

## User stories

- **US-TU1** As an operator, I want to configure and start a run without leaving the terminal, so rehearsal needs no command-line archaeology.
- **US-TU2** As an operator, I want the dashboard to show the run I actually started, so all numbers describe current work.
- **US-TU3** As an operator, I want quitting from any state to restore my shell, so a load test can never brick the terminal.

## Behaviour rules

### Terminal safety

- **TU-1 (MUST)** All terminal takeover lives behind `TerminalGuard` (`tui/guard.rs`); teardown is in `Drop`. No other module issues raw-mode, alternate-screen, or mouse-capture calls. `panic = "abort"` is banned in every profile.
- **TU-2 (MUST)** Process signals (SIGINT/SIGTERM) and the Ctrl+C key both break the loop, drain the run through controller shutdown, restore the terminal, and exit 130. Signal handlers register eagerly, before terminal takeover.
- **TU-3 (MUST)** A second signal during drain force-quits: OS signal or second Ctrl+C key byte (raw mode delivers a byte, not SIGINT). The input task stays alive during shutdown precisely so that key arm exists; it is cancelled only after drain completes. Force-quit drops the guard explicitly before returning.
- **TU-4 (MUST)** The render/input loop never blocks on network or worker tasks. Input runs on a dedicated thread feeding a bounded channel: a full channel drops one event (input thread survives); a closed channel ends input.

### Views and keys

- **TU-5 (MUST)** Form fields accept all printable input, including digits `1` and `2`. There are no global digit view-switch keys, and no display-only `+`/`-` steering claims. Help bars advertise only keys that work, including quit keys (`Esc`/`Ctrl+C`/`Ctrl+Q`).
- **TU-6 (MUST)** `Esc` quits from both views. `Ctrl+S` stops the current run. `Ctrl+R` starts/restarts from either view.
- **TU-7 (MUST)** Restart refreshes the dashboard from the new run's config (duration, ramps, target, mode, stats, history): no stale timers, no inherited counters.
- **TU-8 (MUST)** Dashboard initial status is `IDLE`. States progress `IDLE → RUNNING → DRAINING → FINISHED` (or `FAILED` on engine panic, with the failure text shown).
- **TU-9 (MUST)** Completion is checked every loop tick and every render, not only on stats frames: a finished controller always reaches `FINISHED`/`FAILED`. `Resize` marks the frame dirty.
- **TU-10 (MUST)** Natural duration expiry moves the dashboard to `DRAINING` without cancelling: in-flight work completes. Only explicit stop/quit/signal cancels.

### Configuration honesty

- **TU-11 (MUST)** `get_config()` preserves values the form cannot edit (timeout, max concurrency, pool settings, out_prefix) from the configuration the TUI was launched with. Form-editable fields come from the form; invalid numeric input is reported in the status line, never silently replaced.
- **TU-12 (MUST)** A run launched from the TUI with `out_prefix` set exports its reports on exit (including drained-signal partial results), mirroring headless. Force-quit during drain exports nothing — restoration outranks the report.
- **TU-13 (MUST)** The shed notice (measurement invalid) is visible on the dashboard without painting over the header row.

## Decisions

- Observation-only steering: the dashboard cannot adjust a running load. Rejected: display-only `+/-` that implied steering. Real steering is future work, not a labelled control.

## Verification

- Key-seam tests at `App::handle_key` (digits in fields, Esc, Ctrl+R refresh, get_config preservation).
- PTY tests: signal exit 130 with terminal restored; second-Ctrl+C force-quit; TUI `--out` artifacts on completion and on drained signal.
- Structural test: terminal takeover calls exist only in `guard.rs`.

## Open questions

- Real-time steering of a running load.
- Visual redesign (Phase 2; Phase 1 changed mechanics and honesty only).
