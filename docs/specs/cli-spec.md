# CLI Spec — RuStress

## Intent and scope

The binary is a thin clap shell over the library: parse, merge config, dispatch, map outcomes to exit codes. Headless mode is the scripting/CI surface; the TUI is the observation surface. This spec covers flags, precedence, streams, dispatch, and exit codes.

Sections marked **[0.2.0 planned]** lock the upcoming 0.1.5–0.1.9 contracts (see ADR-0001, ADR-0002, and `docs/cli-and-sandbox-spec.md`).

## User stories

- **US-CL1** As a CI operator, I want deterministic exit codes, so pipelines can gate on saturation and errors.
- **US-CL2** As a CI operator, I want stdout reserved for the summary, so machine consumers never parse banners.
- **US-CL3** As an operator, I want every config field reachable from the CLI, so no setting hides in a file only.

## Behaviour rules

### Flags and precedence

- **CL-1 (MUST)** Precedence: `CLI > env > file > defaults` (`env` tier **[0.2.0 planned]**; 0.1.3 baseline is `CLI > file > defaults`). A flag overrides only values actually passed; an unset flag never erases a lower-tier value (body and `out_prefix` included). An explicitly named `--config` that is missing/unreadable is exit `2`, never silent defaults.
- **CL-2 (MUST)** Canonical 0.2.0 flags (ADR-0002): `--arrival-rate` (visible alias `--rate`/`-r`) forces open-loop mode; `--vus` (visible alias `--users`/`-n`) forces closed-loop mode. Open- and closed-model flags conflict (exit `2`). Passing both a canonical flag and its deprecated alias is also a **conflict error (exit `2`)** naming both — never last-one-wins. **[0.2.0 planned]**
- **CL-3 (MUST)** Every `Config` field is CLI-exposed, including `--think-time` (duration-parsed in 0.2.0; bare-ms/seconds back-compat per plan, default 0, max 300000 ms) and `--command <CMD>`. `--command` takes precedence over `--url` when both are present.
- **CL-13 (MUST) [0.2.0 planned]** Go-style durations (`30s`, `2m`, `1h30m`, `500ms`) are accepted on all duration flags with bare-number seconds retained for back-compat. Invalid unit ⇒ exit `2` naming the flag and expected forms.
- **CL-14 (MUST) [0.2.0 planned]** Threshold gates: repeatable `--threshold <metric><op><value>` (e.g. `p95<500ms`, `errors<1%`, `dropped=0`). Evaluated purely on post-drain `StatsSnapshot`. Breach ⇒ exit `1` naming each breach on stderr. Malformed ⇒ exit `2` before workers spawn.
- **CL-15 (MUST) [0.2.0 planned]** TLS & HTTP/2 flags: default client verifies TLS certificates (unconditional `danger_accept_invalid_certs(true)` removed from default contract). Opt-in flags: `--insecure`, `--cacert <PATH>`, `--http2`.
- **CL-16 (MUST) [0.2.0 planned]** Multi-stage ramp profile: `--stages <spec>` (pure-function schedule in `runner/ramp.rs`, planned 0.1.8). Conflicts with incompatible single-stage ramp flags (exit `2`).
- **CL-17 (MUST) [0.2.0 planned]** Native OS sandbox flags (ADR-0001): `--max-rss-mb <N>`, `--max-cpu-secs <N>`, `--cpus <N>`, `--sandbox=auto|strict|off` (default `auto`). `--sandbox=strict` fails fast if hard OS isolation is unavailable (exit `2` at preflight, exit `1` on scope setup failure).
- **CL-4 (MUST)** `-H` without a colon (or with an empty key) is exit 2; a header is never silently dropped. `--cookie` pairs are validated (no CR/LF, non-empty name/value) and replace any `Cookie` header.
- **CL-5 (MUST)** Bound flags state default, maximum, and memory consequence in `--help`. In particular, pool idle is documented as retained sockets, not the resident-memory knob; `max_concurrency` is the dominant term.
- **CL-6 (MUST)** Config building returns `Result<_, CliError>`; the parser layer never calls `process::exit`.

### Streams

- **CL-7 (MUST)** stdout carries the final summary (and clap help/version). With `--json` **[0.2.0 planned]**, stdout carries a single JSON document (`_summary.json` schema v2 fields + `thresholds` results); `--quiet --json` emits only that JSON. Banner, preamble, progress, export notices, and diagnostics go to stderr.
- **CL-8 (MUST)** ANSI is emitted only when the destination stream is a TTY and `NO_COLOR` is unset or empty (`NO_COLOR=""` means unset). Clap errors go to stderr with exit 2; help goes to stdout with exit 0, ANSI stripped when piped.
- **Theme precedence (MUST)** TUI theme: `NO_COLOR` set to a non-empty value → `mono` (empty `NO_COLOR=""` means unset) > picker-persisted `persisted_theme` in `tui.toml` > `RUSTRESS_THEME` (a theme name; unknown values ignored) > manual `theme.name` in the same `tui.toml` > `COLORFGBG` background index (0–6 → `rustress`, 7 → `rustress-light`) > default `rustress`.
- **CL-9 (MUST)** `--quiet`/`--no-progress` suppress banner, preamble, and progress only. The summary and the measurement-invalid warning are never suppressed.

### Dispatch and guard

- **CL-10 (MUST)** TUI launch requires stdin and stdout to be TTYs; otherwise a usage hint goes to stderr and the process exits 2. Headless with a URL or `--command` never requires a TTY.
- **CL-11 (MUST)** Subcommands: `dummy [--port] [--bind]` (loopback by default) and `report -i <file>` (reads CSV columns by header name, both current and legacy layouts).

### Exit codes

| Code | Meaning |
|---|---|
| 0 | Run completed; measurement valid; all thresholds passed |
| 1 | Runtime failure (including engine panic), measurement invalid (`dropped_scheduled > 0`), sandbox ceiling breach **[0.2.0]**, or threshold breach **[0.2.0]** (distinct stderr headlines) |
| 2 | Invalid flags, alias/model conflict, malformed/unreadable config or threshold, validation failure before start, or unavailable `--sandbox=strict` **[0.2.0]** |
| 130 | SIGINT/SIGTERM after drain |

- **CL-12 (MUST)** Precedence: signal (130) > measurement invalid / panic (1) > success (0). Config validation failures at launch are exit 2, with the diagnostic printed once on stderr and no summary.

## Vocabulary

- **Preamble** — the stderr configuration echo printed at headless start.
- **Measurement invalid** — see metrics spec (`measurement_valid == false`).

## Decisions

- Machine-readable `--json`, env tier, thresholds, TLS flags, `--stages`, and native OS sandbox ceilings are locked for 0.1.5–0.1.9 → 0.2.0 (`docs/cli-and-sandbox-spec.md`). `--quiet` headless output is the 0.1.3 baseline scripting surface.

## Verification

- Binary-seam tests: exit-code matrix (valid, shed, `--rate 0`, conflicts, `-H` malformed, non-TTY TUI), stream separation, wire capture of headers/cookies/body, artifact naming from `--out`.
- PTY tests for TTY-gated behaviour (ANSI, signal exit).

## Open questions

- `--command` + `--url` together: command wins silently today; a conflict error is a possible tightening.
