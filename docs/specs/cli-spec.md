# CLI Spec — RuStress

## Intent and scope

The binary is a thin clap shell over the library: parse, merge config, dispatch, map outcomes to exit codes. Headless mode is the scripting/CI surface; the TUI is the observation surface. This spec covers flags, precedence, streams, dispatch, and exit codes.

## User stories

- **US-CL1** As a CI operator, I want deterministic exit codes, so pipelines can gate on saturation and errors.
- **US-CL2** As a CI operator, I want stdout reserved for the summary, so machine consumers never parse banners.
- **US-CL3** As an operator, I want every config field reachable from the CLI, so no setting hides in a file only.

## Behaviour rules

### Flags and precedence

- **CL-1 (MUST)** Precedence: CLI flags > config file > defaults. A flag overrides only values actually passed; an unset flag never erases a file value (body and out_prefix included). An explicitly named `--config` that is missing/unreadable is exit 2, never silent defaults.
- **CL-2 (MUST)** `--rate` forces open-loop mode and conflicts with `--users` (clap `conflicts_with`, exit 2). `--users` forces closed-loop mode.
- **CL-3 (MUST)** Every `Config` field is CLI-exposed, including `--think-time <MS>` (default 0, max 300000) and `--command <CMD>`. `--command` takes precedence over `--url` when both are present.
- **CL-4 (MUST)** `-H` without a colon (or with an empty key) is exit 2; a header is never silently dropped. `--cookie` pairs are validated (no CR/LF, non-empty name/value) and replace any `Cookie` header.
- **CL-5 (MUST)** Bound flags state default, maximum, and memory consequence in `--help`. In particular, pool idle is documented as retained sockets, not the resident-memory knob; `max_concurrency` is the dominant term.
- **CL-6 (MUST)** Config building returns `Result<_, CliError>`; the parser layer never calls `process::exit`.

### Streams

- **CL-7 (MUST)** stdout carries the final summary (and clap help/version). Banner, preamble, progress, export notices, and diagnostics go to stderr.
- **CL-8 (MUST)** ANSI is emitted only when the destination stream is a TTY and `NO_COLOR` is unset or empty (`NO_COLOR=""` means unset). Clap errors go to stderr with exit 2; help goes to stdout with exit 0, ANSI stripped when piped.
- **Theme precedence (MUST)** TUI theme: `NO_COLOR` set to a non-empty value → `mono` (empty `NO_COLOR=""` means unset) > picker-persisted `persisted_theme` in `tui.toml` > `RUSTRESS_THEME` (a theme name; unknown values ignored) > manual `theme.name` in the same `tui.toml` > `COLORFGBG` background index (0–6 → `rustress`, 7 → `rustress-light`) > default `rustress`.
- **CL-9 (MUST)** `--quiet`/`--no-progress` suppress banner, preamble, and progress only. The summary and the measurement-invalid warning are never suppressed.

### Dispatch and guard

- **CL-10 (MUST)** TUI launch requires stdin and stdout to be TTYs; otherwise a usage hint goes to stderr and the process exits 2. Headless with a URL or `--command` never requires a TTY.
- **CL-11 (MUST)** Subcommands: `dummy [--port] [--bind]` (loopback by default) and `report -i <file>` (reads CSV columns by header name, both current and legacy layouts).

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Run completed; measurement valid |
| 1 | Runtime failure (including engine panic), or measurement invalid (`dropped_scheduled > 0`) |
| 2 | Invalid flags, malformed/unreadable config, validation failure before start |
| 130 | SIGINT/SIGTERM after drain |

- **CL-12 (MUST)** Precedence: signal (130) > measurement invalid / panic (1) > success (0). Config validation failures at launch are exit 2, with the diagnostic printed once on stderr and no summary.

## Vocabulary

- **Preamble** — the stderr configuration echo printed at headless start.
- **Measurement invalid** — see metrics spec (`measurement_valid == false`).

## Decisions

- Machine-readable summary mode and environment-variable precedence are deferred to Phase 2 (`docs/cli-and-sandbox-spec.md`); `--quiet` headless output is today's scripting surface.

## Verification

- Binary-seam tests: exit-code matrix (valid, shed, `--rate 0`, conflicts, `-H` malformed, non-TTY TUI), stream separation, wire capture of headers/cookies/body, artifact naming from `--out`.
- PTY tests for TTY-gated behaviour (ANSI, signal exit).

## Open questions

- `--json` summary mode and env tier (Phase 2).
- `--command` + `--url` together: command wins silently today; a conflict error is a possible tightening.
