---
description: Calibrated from upstream ai-duct-tape rules/cli-and-tui.md (408e039). Cross-stack invariants for CLIs and TUIs — stream separation, exit codes, config precedence, library decoupling, RAII terminal restoration, CI compatibility. Read before creating or modifying CLI binaries, subcommands, argument parsers, or TUI screens.
---

# RuStress — CLI & Terminal UI Standards

Calibration of the upstream `cli-and-tui` rule against this repo. Check `PRODUCT.md` first (Production tier, Existing Codebase). Generic upstream clauses apply as written unless this file states a RuStress override or a known gap.

## 1. Stream separation

- **stdout = primary output only.** Headless summaries and `--json`-style results go to stdout. Banners, progress bars, and diagnostics go to stderr or are suppressed by `--quiet`/`--no-progress`.
- **TTY-aware output is mandatory.** ANSI colour, the help banner (`src/cli/args.rs`), and spinners must disable when stdout is not a TTY. **Known gap (0.1.3):** `NO_COLOR` support and a stable `--json` summary mode are not implemented yet — see `docs/future/cli-and-sandbox-spec.md`. Do not add new coloured stdout output until this lands.
- **Never suppress the validity signal.** `--quiet` suppresses chrome, never the final summary or the `MEASUREMENT INVALID` / shed-requests warning.

## 2. Exit codes (target contract)

| Code | Meaning in RuStress |
|---|---|
| `0` | Run completed; measurement valid |
| `1` | Runtime/network/operational failure |
| `2` | Invalid flags, missing required arguments, malformed or unreadable config |
| `130` | User interruption (SIGINT/Ctrl+C) after drain |

Current code exits `2` from `Cli::into_config` for config/cookie errors. **Known gap:** a shed-saturated run and a sandbox-aborted run (ADR-0001) need distinct, documented codes in 0.1.3; do not invent new codes ad hoc.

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
- `panic = "abort"` is banned in every profile (skips `Drop`). Headless mode never touches the terminal. The render/input loop must never block on network or worker tasks.
- A process-level kill (sandbox/`rlimit`, ADR-0001) must never be able to skip the guard: enforced limits apply to a child worker, never to the terminal-owning supervisor in the same process.

## 6. CI / non-interactive compatibility

- Headless mode is the CI mode: no prompts, no TTY requirement, deterministic summary on stdout. A run must never hang waiting for input when stdin is not a TTY.
- Memory regression tests that allocate hundreds of MB stay `#[ignore]`d locally (see `testing-governance.md`); CI runs them explicitly on a disposable runner.
