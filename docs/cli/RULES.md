# CLI RULES — RuStress

Implementer invariants for the headless surface: stream separation, exit codes, config precedence, thin-CLI-over-library, CI compatibility, and the report contract. This is the backend/test/QA read set for CLI work; the matching contract lives in `docs/cli/SPEC.md` (architect and reviewer only).

Folded verbatim from the former CLI/TUI rule file (CLI sections) and the former backend-contracts rule (report section).

## CLI standards

### 1. Stream separation

- **stdout = primary output only.** Headless summaries and `--json`-style results go to stdout. Banners, progress bars, and diagnostics go to stderr or are suppressed by `--quiet`/`--no-progress`.
- **TTY-aware output is mandatory.** ANSI colour, the help banner (`src/cli/args.rs`), and spinners must disable when stdout is not a TTY or `NO_COLOR` is set. Headless banner and preamble go to stderr. Stable `--json` summary mode shipped in 0.2.0 — contract in `docs/cli/SPEC.md` (CL-7). Do not add new coloured stdout output.
- **Never suppress the validity signal.** `--quiet` suppresses chrome, never the final summary or the `MEASUREMENT INVALID` / shed-requests warning.

### 2. Exit codes (target contract)

| Code | Meaning in RuStress |
|---|---|
| `0` | Run completed; measurement valid |
| `1` | Runtime failure, threshold breach, sandbox ceiling breach, **or** `dropped_scheduled > 0` (measurement invalid) — distinct stderr headlines |
| `2` (sandbox) | `--sandbox=strict` unavailable at preflight |
| `2` | Invalid flags, missing required arguments, malformed or unreadable config |
| `130` | SIGINT/SIGTERM after drain |

A shed run exiting `0` is a P1 defect (F-12). `Cli::build_config` returns `Result<_, CliError>`; the parser layer never calls `process::exit` deep inside itself.

### 3. Config precedence

Canonical order: **CLI flags > environment > config file > built-in defaults.**

- An explicitly named `--config <path>` that is missing or unreadable is a hard error (exit `2`), never a silent fallback to defaults.
- CLI flags override only values actually passed — assigning an unset `Option` over a config-file value is a banned defect class (it previously erased `body`/`out_prefix`).
- Validate everything at startup (`Config::validate`, called inside `LoadEngine::new`) before spawning any worker.

### 4. Thin CLI → deep library

- `src/cli/` is a thin shell: clap parsing and dispatch only. All workflows live in the importable library (`src/lib.rs` re-exports). Tests call the library facade, never shell out to the binary per behaviour.
- Errors: typed `thiserror` enums in the library, `anyhow` context only at the CLI boundary. Actionable messages on stderr; no raw panics to end users.

### 6. CI / non-interactive compatibility

- Headless mode is the CI mode: no prompts, no TTY requirement, deterministic summary on stdout. A run must never hang waiting for input when stdin is not a TTY.
- Memory regression tests that allocate hundreds of MB stay `#[ignore]`d locally (see `docs/engine/RULES.md`); CI runs them explicitly on a disposable runner.

## Report contract

### 3. Report contract

- Outputs: `<prefix>_<timestamp>.csv` (sample window from the bounded ring, CSV v2 columns `timestamp_ms, service_ms, origin, response_code, response_message, thread_name, success, failure_message, bytes, latency_ms`; `report` reads v2, v1 10-col, and legacy 17-col by header name), `.json`, and `_summary.json` (authoritative `StatsSnapshot` counters + `task_panics`, `abandoned_at_drain`, `dropped_scheduled`, `results_evicted_from_ring`, `measurement_valid`, `schema_version: 2`, consistent `_ms` units separating `_service_ms` vs `_latency_ms`, run metadata, `thresholds`). `measurement_valid` lives on `StatsSnapshot`; exporters read it, never recompute it.
- Totals come from counters, never from the ring (`docs/engine/RULES.md` §1). Schema changes are versioned and announced; adding fields is compatible, renaming/removing is breaking.
