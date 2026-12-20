---
name: rustress
description: Load-test HTTP endpoints with the RuStress CLI. Use when asked to benchmark a URL, generate RPS or virtual-user traffic, compare p50/p90/p95/p99 latency, use the built-in dummy target, or read a RuStress summary/CSV/JSON report. Covers install, both load models, cookies, templates, CI-safe output, measurement validity, and memory caps.
---

# RuStress

RuStress is a terminal-native load generator written in Rust. It ships as
one crate with a library and a binary (`rustress`), version **0.3.0**
(the released version on crates.io; this skill describes released
binaries only, never an unreleased source tree).
It drives HTTP traffic with `tokio`, shows live percentiles in a `ratatui`
dashboard or a plain-text headless summary, and exports bounded CSV/JSON
reports.

Two constraints shape every decision: peak memory must stay bounded, and
the terminal must be restored on every exit path. Treat a run that
violates either as invalid, not merely slow.

## Step 0 — Fix the model and the target

Choose one load model before starting:

- **RPS (open loop)** — `--arrival-rate N` (deprecated alias `--rate`). The generator schedules against
  wall-clock time. Use for throughput, breaking points, and queueing
  behaviour.
- **Users (closed loop)** — `--vus N` (deprecated alias `--users`). Each worker sends, waits, thinks,
  and repeats. Use for concurrency limits, sessions, and realistic user
  behaviour.

`--arrival-rate` and `--vus` conflict; passing both is a parser error (exit 2).

Confirm the URL, duration, and whether the target is one you control. For
a local rehearsal, start the built-in target: `rustress dummy --port 9090`.

Completion: model, URL, and duration are stated before any run starts.

## Step 1 — Install the released version

This skill describes the **released** version only (0.3.0, on crates.io).
Install that binary; do not build from any source checkout.

```bash
cargo install rustress --locked --force
rustress --version                        # must print rustress 0.3.0
```

If `--version` prints anything else, you are running the wrong binary —
fix the install before trusting any result below.

`cargo install` writes to `~/.cargo/bin`. If that directory is not on
`PATH`, add `export PATH="$HOME/.cargo/bin:$PATH"` to the shell profile
or link the binary into a directory that already is on `PATH`:

```bash
ln -sf ~/.cargo/bin/rustress ~/.local/bin/rustress
```

Completion: `command -v rustress` resolves and reports 0.3.0.

## Step 2 — Run

Headless example with an authenticated cookie and a report:

```bash
rustress -u https://api.example.com/profile -r 100 -d 60 \
  --cookie "session=abc123; theme=dark" --quiet \
  --out profile_run
```

`--quiet` (short `-q`, alias `--no-progress`) removes the banner, config
preamble, and spinner. The ANSI banner is also suppressed automatically
when stdout is not a TTY. The final summary and the `MEASUREMENT INVALID`
warning are always printed; use `--quiet` in CI and scripts.

Completion: a run finished and its summary lines were captured, not just
an exit code.

## Step 3 — Read the result

Read the summary in this order:

1. `MEASUREMENT INVALID` — if present, the generator saturated. The
   latency numbers do not describe the target. Lower `--rate` or raise
   `--max-concurrency`, then re-run.
2. Success / Failed counts and the status-code table.
3. P50, P90, P95, P99, and Max. Percentiles rise in that order on a real
   distribution.
4. Error counts and the retention-ring eviction line.

Completion: a decision is stated — "valid result", or "re-run with
different generator settings" with the specific knob named.

## Reference — flags that change decisions

`rustress --help` is the full flag list. The ones that change
interpretation (defaults and maximums from `src/cli/args.rs` help text):

| Flag | Effect |
|---|---|
| `--arrival-rate N` (alias `-r, --rate`) | Target RPS, open loop. Default 100, maximum 1,000,000. Conflicts with `--vus`. |
| `--vus N` (alias `-n, --users`) | Virtual users, closed loop. Default 10, maximum 100,000. Conflicts with `--arrival-rate`. |
| `-d, --duration S` | Steady-phase seconds. Default 30, maximum 604,800. |
| `--ramp-up S` / `--ramp-down S` | Linear ramp seconds around the steady phase. Default 0, maximum 604,800 each. |
| `--stage DUR:TARGET` | Repeatable multi-stage open-loop profile; conflicts with `--duration`/`--ramp-up`/`--ramp-down` and `--vus`. |
| `--threshold EXPR` | Repeatable SLO gate (`p95<500ms`, `errors<1%`, `dropped=0`); breach exits 1, malformed exits 2. |
| `--json` | Emit the final summary as one JSON document on stdout (`--quiet --json` = JSON only). |
| `--http2` | Enable HTTP/2 negotiation and adaptive flow control. |
| `--think-time MS` | Pause between closed-loop iterations. Default 0, maximum 300,000. This is a real CLI flag, not config-only. |
| `--timeout S` | Whole-request timeout, 1–300s, default 30s. Cancellation is prompt. |
| `--max-concurrency N` | Ceiling on in-flight requests, open-loop mode only. Default 128, maximum 100,000. The dominant memory term; lower it for large bodies. |
| `--pool-max-idle-per-host N` | Idle sockets retained after a request. Default 64, maximum 2,000. Separate from in-flight count. |
| `--pool-idle-timeout S` | Seconds an idle connection is kept warm. Default 15, maximum 300. |
| `-H "Key: Value"` | Repeatable header (`-H` / `--header`). A value containing `{{ }}` renders per request. A header without `:` or with an empty name exits 2 before any request is sent; the error names the flag and reason only, never the value. |
| `--cookie "a=1; b=2"` | Repeatable `Cookie` header. Pairs are validated at startup: a pair without `=`, an empty name/value, or control characters exits 2; `abc==` base64 padding survives. It replaces any `Cookie` from `-H` or the config file. Errors never echo the raw value. |
| `-u, --url URL` | Target URL. May contain templates. |
| `-m, --method METHOD` | HTTP method, default `GET`. An invalid method token exits 2. |
| `-b, --body BODY` | Request body, or `@file` to load the file once at construction, not per request. |
| `-q, --quiet` | Suppress banner, progress, and preamble. Alias `--no-progress`. Summary and validity warning still print. |
| `--command CMD` | Run a shell command per iteration instead of an HTTP request (script mode). Takes precedence over `--url`. |
| `--config file.toml` | TOML config. CLI flags override it; unknown keys are rejected; a named but unreadable file is a hard error (exit 2). |
| `--out prefix` | Writes `prefix_<timestamp>.csv`, `.json`, and `_summary.json`. |

Config fields include `url`, `method`, `body`, `mode`, `target_rps`,
`num_users`, `steady_dur_secs`, `ramp_up_secs`, `ramp_down_secs`,
`think_time_ms`, `timeout_secs`, `max_concurrency`,
`pool_max_idle_per_host`, `pool_idle_timeout_secs`, and a `[headers]`
table. Every config field above is also exposed as a CLI flag.

TUI keys: `Ctrl+R` start/restart, `Ctrl+S` stop an active run,
`Ctrl+C` quit (also `Ctrl+Q`; `Esc` closes a dialog first, then
quits). `Ctrl+P` opens the command palette, including from inside a
form field; `?` opens help outside form fields. `Ctrl+B` is a leader
key on the Dashboard (the next key is a chord); in the Config form
`Ctrl+B` does nothing, so fields keep their keys. The Body field is
multiline: `Enter` inserts a newline there (elsewhere `Enter` moves
to the next field). Mouse: click header tabs (Config/Dashboard),
form fields, or dialog rows; wheel scrolls dialogs and the
dashboard; click outside a dialog closes it.

TUI themes (builtins): `rustress` (default; ember/teal, transparent
background), `rustress-light`, `terminal` (follows your terminal's
ANSI palette), `mono` (colour-free). Open the picker with the exact
chord `Ctrl+B t` or via the palette (`Ctrl+P`); `Ctrl+T` cycles
themes. Picker choices persist as `persisted_theme` in `tui.toml`.
Precedence, highest first: `NO_COLOR` set to a non-empty value →
`mono` (empty `NO_COLOR=""` means unset) > picker-persisted
`persisted_theme` > `RUSTRESS_THEME` (a theme name; unknown values
ignored) > manual `theme.name` in the same `tui.toml` > `COLORFGBG`
background index (0–6 → `rustress`, 7 → `rustress-light`) > default
`rustress`. `RUSTRESS_TUI_CONFIG_DIR` (non-empty) overrides the
`tui.toml` directory (the file is `<dir>/tui.toml`).

## Reference — exit codes

| Code | Meaning |
|---|---|
| `0` | Run completed; measurement valid. |
| `1` | Runtime failure, or measurement invalid (`dropped_scheduled > 0`). |
| `2` | Invalid flags or configuration, including static inputs rejected before spawn: malformed `-H`/`--cookie`, invalid method token, unreadable named config file. |
| `130` | SIGINT/SIGTERM after in-flight work drained. Precedence: `130 > 1 > 0`. |

## Reference — templates

Templates render per request with `{{ }}` in the URL, body, and header
values:

| Directive | Result |
|---|---|
| `{{ user_id }}` | Current virtual-user ID (alias `{{ userID }}`) |
| `{{ uuid() }}` | Fresh UUID v4 (aliases `{{ uuid }}`, `{{ requestID }}`) |
| `{{ random_int(min, max) }}` | Random integer in `[min, max)`; `min >= max` is an error, never a silent fallback |
| `{{ random_choice(["a", "b"]) }}` | One value from the list; an empty list is a startup error |
| `{{ random_line("tokens.txt") }}` | Random non-empty line from a file |
| `{{ read_file("body.json") }}` | Full file contents |

Templates compile once into a shared environment. File paths are cached
under a shared 256-entry / 64 MiB aggregate ceiling (charged per chunk as
files stream in), and a missing or oversized file fails the request
visibly rather than sending an empty value.

## Reference — built-in target

`rustress dummy --port 9090` serves real routes on a real socket:

- `/fast`, `/medium`, `/slow`, `/spike`, `/error`
- `/big`, `/big-ok` — large-body (8 MB) fixtures for memory tests
- `/sized?bytes=N` — exactly sized body; the size is a **query**
  parameter, never a path segment

Use this target to rehearse templates and flags before touching a real
service.

## Reference — reports

`rustress report -i <file>` (also `--input <file>`) prints a consolidated
summary from an existing CSV or JSON report. CSV and JSON files are
written from a bounded 50,000-result retention ring, so long runs produce
a window, not the full history. `_summary.json` carries the authoritative
counters plus `dropped_scheduled`, `results_evicted_from_ring`, and
`measurement_valid`. Read the summary for totals; read CSV/JSON for
samples. Bytes in each row are counted from the response stream, never
from `content_length()`, so chunked responses are accounted correctly.

## Pitfalls and guardrails

- **Saturation voids latency.** An open loop drops and counts requests
  when saturated; it never queues them. `dropped_scheduled > 0` marks the
  run invalid. Queueing would disguise generator limits as server latency.
- **Service time and latency differ.** Service time is request start to
  response complete, and describes the target; latency includes generator
  queue wait. Report them by their own names.
- **Memory tracks concurrency, not request count.** Each in-flight request
  holds a hyper read buffer sized for its body. Measured at 500 RPS
  against 8 MB bodies: 8 in-flight ≈ 53 MB RSS, 64 ≈ 121 MB, 256 ≈
  254 MB, 1000 ≈ 750 MB. The same 1000 in-flight against small bodies
  peaks near 7 MB. Start at the default 128 and lower it for large
  bodies.
- **Idle sockets are a second knob.** A larger idle pool reduces
  handshakes but retains buffers. Tune it only after in-flight
  concurrency is set.
- **Response data is untrusted.** Captured bodies stop at 2 KB and carry a
  truncation marker; error keys are capped at 64 with an overflow bucket.
- **Terminal safety is structural.** All terminal takeover lives in
  `tui::TerminalGuard` with teardown in `Drop`. `panic = "abort"` is
  banned. A hung request cannot hold raw mode past `shutdown()`.
- **Form inputs are reported, not coerced.** The TUI parses headers and
  numeric fields on start; malformed values appear in the status line
  instead of silently becoming defaults.
- **Header and cookie errors never echo the value.** `-H` without `:`
  and malformed `--cookie` pairs exit 2 with the flag name and reason
  only. Fix the flag; do not expect a partial run, and do not paste the
  raw value into bug reports.
- **Help output is ANSI-stripped off-TTY.** When stdout/stderr is not a
  terminal or `NO_COLOR` is set (non-empty), `--help` and clap errors are
  rendered without escape codes, so piped output is log-safe. `NO_COLOR`
  set to an empty string counts as unset.

## Examples

Baseline throughput:

```bash
rustress -u http://127.0.0.1:9090/fast --arrival-rate 200 -d 30 --quiet
```

Ramp profile with a report:

```bash
rustress -u http://api.internal/search --arrival-rate 1000 \
  --ramp-up 120 --duration 300 --ramp-down 60 --out spike
```

Authenticated closed loop with a templated token:

```bash
rustress -u https://api.example.com/profile --users 100 -d 300 \
  -H "Authorization: Bearer {{ random_line('tokens.txt') }}"
```

Dynamic POST body:

```bash
rustress -u http://api.example.com/update -m POST \
  -b '{"id":"{{ uuid() }}","group":{{ random_int(1,5) }}}' \
  --arrival-rate 50 -d 60
```

Interactive dashboard:

```bash
rustress                 # no URL opens the configurator
# Tab / arrows: move   Space: toggle mode   Ctrl+R: start   Ctrl+S: stop
```

## Troubleshooting

| Symptom | Action |
|---|---|
| `MEASUREMENT INVALID` in summary | Lower `--rate` or raise `--max-concurrency`; re-run. |
| High RSS on large bodies | Lower `--max-concurrency`; check `--pool-max-idle-per-host`. |
| Exit 2 before any request | A static input is malformed: `-H` without `:`, a `--cookie` pair without `=`, an invalid method, or an unreadable named config. The error names the flag and reason; fix the flag. |
| Every request 401s | Inspect the rendered header or cookie; templated values render per request, so check the template and its file. |
| TUI shows RUNNING with zero requests | A single-thread runtime starves the run loop; use the shipped binary's multi-thread runtime. |
| Terminal left in raw mode | Report as a P0 defect; teardown must happen in `TerminalGuard::drop`. |
| Local `{param}` axum routes 404 | The cached `matchit-0.7.3` on this host uses `:name` syntax; use the query-parameter route. |
