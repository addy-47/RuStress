---
description: Calibrated from upstream ai-duct-tape rules/cli-and-tui.md (408e039). Cross-stack invariants for CLIs and TUIs — stream separation, exit codes, config precedence, library decoupling, RAII terminal restoration, CI compatibility. Read before creating or modifying CLI binaries, subcommands, argument parsers, or TUI screens.
---

# RuStress — CLI & Terminal UI Standards

Calibration of the upstream `cli-and-tui` rule against this repo. Check `PRODUCT.md` first (Production tier, Existing Codebase). Generic upstream clauses apply as written unless this file states a RuStress override or a known gap.

## 1. Stream separation

- **stdout = primary output only.** Headless summaries and `--json`-style results go to stdout. Banners, progress bars, and diagnostics go to stderr or are suppressed by `--quiet`/`--no-progress`.
- **TTY-aware output is mandatory.** ANSI colour, the help banner (`src/cli/args.rs`), and spinners must disable when stdout is not a TTY or `NO_COLOR` is set. Headless banner and preamble go to stderr. Stable `--json` summary mode shipped in 0.2.0 — contract in `docs/specs/cli-spec.md` (CL-7). Do not add new coloured stdout output.
- **Never suppress the validity signal.** `--quiet` suppresses chrome, never the final summary or the `MEASUREMENT INVALID` / shed-requests warning.

## 2. Exit codes (target contract)

| Code | Meaning in RuStress |
|---|---|
| `0` | Run completed; measurement valid |
| `1` | Runtime failure, threshold breach, sandbox ceiling breach, **or** `dropped_scheduled > 0` (measurement invalid) — distinct stderr headlines |
| `2` (sandbox) | `--sandbox=strict` unavailable at preflight |
| `2` | Invalid flags, missing required arguments, malformed or unreadable config |
| `130` | SIGINT/SIGTERM after drain |

A shed run exiting `0` is a P1 defect (F-12). `Cli::build_config` returns `Result<_, CliError>`; the parser layer never calls `process::exit` deep inside itself.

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
- TUI controls speak truth (spec TU-5/TU-6 win over this summary): no global digit keys while a text field is focused (digits `1`–`3` type into fields); `Ctrl+B 1/2/3` leader jumps and `Shift+Left/Right` cycle views; `Esc` closes the top dialog first, then quits from a root view; `Ctrl+R` starts/restarts and refreshes dashboard config from the new run; `get_config()` preserves CLI timeout/concurrency/pool values.
- `panic = "abort"` is banned in every profile (skips `Drop`). Headless mode never touches the terminal. The render/input loop must never block on network or worker tasks.
- A process-level kill (sandbox/`rlimit`, ADR-0001) must never be able to skip the guard: enforced limits apply to a child worker, never to the terminal-owning supervisor in the same process.
- **Hidden-field honesty (0.3.0 retro S2):** an active `Config` field that overrides visible form fields (e.g. launch-time `--stage` profiles overriding the ramp/duration inputs) must either be editable in the form or visibly lock/banner the overridden controls — dead controls that silently do nothing are a defect. Post-TUI summary/export must use the *executed* `Config` (post-form-edit), never the launch clone.

## 6. CI / non-interactive compatibility

- Headless mode is the CI mode: no prompts, no TTY requirement, deterministic summary on stdout. A run must never hang waiting for input when stdin is not a TTY.
- Memory regression tests that allocate hundreds of MB stay `#[ignore]`d locally (see `testing-governance.md`); CI runs them explicitly on a disposable runner.


## 7. Visual verification gate (retro, session `b2a4314e`)

A version bump, release claim, or "TUI looks right" sign-off without rendered evidence is fake completion (S1, three recurrences in that session).

- Render the **real binary** (not `TestBackend` alone) to PNG at 80×24, 120×34, and 200×50 before any sign-off. A human/lead eyeballs every frame; text-buffer assertions do not substitute.
- Opaque themes paint every cell: root canvas `bg = theme.bg`, KPI/card cells `bg = theme.surface`. A KPI card showing wallpaper/transparent background is a P1 defect, not polish.
- Every advertised key is exercised in both directions where paired (`Shift+Left` **and** `Shift+Right`, leader `Ctrl+B 1/2/3` from every view); history click/`Enter` inspects in place and never jumps views.
- A user-reported visual defect lands as a failing render/key test or an explicit waiver line in `docs/work_log.md` — never a silent fix (retro S8).
