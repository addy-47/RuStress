---
description: Calibrated from upstream ai-duct-tape rules/cli-and-tui.md (408e039). Cross-stack invariants for CLIs and TUIs — stream separation, exit codes, config precedence, library decoupling, RAII terminal restoration, CI compatibility. Read before creating or modifying CLI binaries, subcommands, argument parsers, or TUI screens.
---

# RuStress — CLI & Terminal UI Standards

Calibration of the upstream `cli-and-tui` rule against this repo. Check `PRODUCT.md` first (Production tier, Existing Codebase). Generic upstream clauses apply as written unless this file states a RuStress override or a known gap.

## 1. Stream separation

- **stdout = primary output only.** Headless summaries and `--json`-style results go to stdout. Banners, progress bars, and diagnostics go to stderr or are suppressed by `--quiet`/`--no-progress`.
- **TTY-aware output is mandatory.** ANSI colour, the help banner (`src/cli/args.rs`), and spinners must disable when stdout is not a TTY or `NO_COLOR` is set. Headless banner and preamble go to stderr. **Deferred (Phase 2, not Phase 1):** stable `--json` summary mode — see `docs/cli-and-sandbox-spec.md`. Do not add new coloured stdout output.
- **Never suppress the validity signal.** `--quiet` suppresses chrome, never the final summary or the `MEASUREMENT INVALID` / shed-requests warning.

## 2. Exit codes (target contract)

| Code | Meaning in RuStress |
|---|---|
| `0` | Run completed; measurement valid |
| `1` | Runtime failure **or** `dropped_scheduled > 0` (measurement invalid) |
| `2` | Invalid flags, missing required arguments, malformed or unreadable config |
| `130` | SIGINT/SIGTERM after drain |

Phase 1 wires this table in code. A shed run exiting `0` is a P1 defect (F-12). `Cli::into_config` returns `Result<_, CliError>`; the parser layer never calls `process::exit` deep inside itself.

## 3. Config precedence

Canonical order: **CLI flags > environment > config file > built-in defaults.**

- An explicitly named `--config <path>` that is missing or unreadable is a hard error (exit `2`), never a silent fallback to defaults.
- CLI flags override only values actually passed — assigning an unset `Option` over a config-file value is a banned defect class (it previously erased `body`/`out_prefix`).
- Validate everything at startup (`Config::validate`, called inside `LoadEngine::new`) before spawning any worker.

## 4. Thin CLI → deep library

- `src/cli/` is a thin shell: clap parsing and dispatch only. All workflows live in the importable library (`src/lib.rs` re-exports). Tests call the library facade, never shell out to the binary per behaviour.
- Errors: typed `thiserror` enums in the library, `anyhow` context only at the CLI boundary. Actionable messages on stderr; no raw panics to end users.

## 5. Terminal safety (P0, this repo)

- All terminal takeover lives behind `tui::TerminalGuard` (`enable_raw_mode`, alternate screen, mouse capture). Teardown is in `Drop` — `?`, panic, early return, and SIGINT must all restore the terminal.
- **Process signals are a P0 path, not a key event (F-01).** One shared async `shutdown_signal()` helper (`ctrl_c` + Unix `SIGTERM`) races the TUI loop and the headless monitor loop. On signal: break loop, join input task, drain via controller shutdown, exit `130`. Review greps for this helper in `tui/app.rs`, `headless.rs`, and `main.rs`. A future `sleep_until` in the scheduler selects against cancellation the same way — no unguarded long sleeps. Scheduler waits are additionally deadline-bounded and ramp-sliced; see `load-testing-domain.md` §3.
- **Exit precedence parity (0.1.3 retro):** `130 > 1 > 0` everywhere. `run_tui` returns the signal marker before the measurement-invalid marker, exactly as headless and `main.rs` do: a signalled run that also shed requests exits `130`, never `1`. Reordering these arms in one path only is a defect class — check all three sites.
- **Overlay fits 80×24 (0.1.3 retro):** clamp the status-overlay width to the frame *before* the visibility guard, so a ≥100-char error still renders at the minimum 80×24 terminal size. Guarding on the unclamped width first makes long errors invisible exactly on small terminals — the terminals where they matter most.
- TUI launch requires both stdin and stdout TTY. Non-TTY with no URL/command prints a usage hint to stderr and exits `2`. Banner text strips ANSI when stdout is not a TTY or `NO_COLOR` is set.
- TUI controls speak truth: global `1`/`2` and display-only `+/-` are removed (F-32, F-35); form fields accept all digits; `Esc` quits from Dashboard; `Ctrl+R` refreshes dashboard config from the new run; `get_config()` preserves CLI timeout/concurrency/pool values.
- `panic = "abort"` is banned in every profile (skips `Drop`). Headless mode never touches the terminal. The render/input loop must never block on network or worker tasks.
- A process-level kill (sandbox/`rlimit`, ADR-0001) must never be able to skip the guard: enforced limits apply to a child worker, never to the terminal-owning supervisor in the same process.

## 6. CI / non-interactive compatibility

- Headless mode is the CI mode: no prompts, no TTY requirement, deterministic summary on stdout. A run must never hang waiting for input when stdin is not a TTY.
- Memory regression tests that allocate hundreds of MB stay `#[ignore]`d locally (see `testing-governance.md`); CI runs them explicitly on a disposable runner.
