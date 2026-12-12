---
name: rustress
description: Load-test HTTP endpoints with the RuStress CLI. Use when asked to benchmark a URL, generate RPS or virtual-user traffic, compare p50/p90/p95/p99 latency, use the built-in dummy target, or read a RuStress summary/CSV/JSON report. Covers install, both load models, cookies, templates, CI-safe output, measurement validity, and memory caps.
---

# RuStress

RuStress is a terminal-native load generator written in Rust. It ships as one
crate with a library and a binary (`rustress`), currently **0.1.2**. It drives
HTTP traffic with `tokio`, shows live percentiles in a `ratatui` dashboard or a
plain-text headless summary, and exports bounded CSV/JSON reports.

Two constraints shape every decision: peak memory must stay bounded, and the
terminal must be restored on every exit path. Treat a run that violates either
as invalid, not merely slow.

## Step 0 — Fix the model and the target

Choose one load model before starting:

- **RPS (open loop)** — `--rate N`. The generator schedules against wall-clock
  time. Use for throughput, breaking points, and queueing behaviour.
- **Users (closed loop)** — `--users N`. Each worker sends, waits, thinks, and
  repeats. Use for concurrency limits, sessions, and realistic user behaviour.

Confirm the URL, duration, and whether the target is one you control. For a
local rehearsal, start the built-in target: `rustress dummy --port 9090`.

Completion: model, URL, and duration are stated before any run starts.

## Step 1 — Install or upgrade

```bash
cargo install rustress --version 0.1.2 --locked --force
rustress --version          # must print rustress 0.1.2
```

`cargo install` writes to `~/.cargo/bin`. If that directory is not on `PATH`,
either add `export PATH="$HOME/.cargo/bin:$PATH"` to the shell profile or link
the binary into a directory that already is on `PATH`:

```bash
ln -sf ~/.cargo/bin/rustress ~/.local/bin/rustress
```

Building from source requires Rust **1.88 or newer**. On a memory-constrained
host, build through the repo's memory-capped wrapper
(`./scripts/safe-cargo.sh build --release`); plain parallel codegen has
OOM-killed a 15 GB machine.

Completion: `command -v rustress` resolves and reports 0.1.2.

## Step 2 — Run

Headless example with an authenticated cookie and a report:

```bash
rustress -u https://api.example.com/profile -r 100 -d 60 \
  --cookie "session=abc123; theme=dark" --quiet \
  --out profile_run
```

`--quiet` (alias `--no-progress`) removes the banner, config preamble, and
spinner. The ANSI banner is also suppressed automatically when stdout is not a
TTY. The final summary and the `MEASUREMENT INVALID` warning are always printed;
use `--quiet` in CI and scripts.

Completion: a run finished and its summary lines were captured, not just an
exit code.

## Step 3 — Read the result

Read the summary in this order:

1. `MEASUREMENT INVALID` — if present, the generator saturated. The latency
   numbers do not describe the target. Lower `--rate` or raise
   `--max-concurrency`, then re-run.
2. Success / Failed counts and the status-code table.
3. P50, P90, P95, P99, and Max. Percentiles rise in that order on a real
   distribution.
4. Error counts and the retention-ring eviction line.

Completion: a decision is stated — "valid result", or "re-run with different
generator settings" with the specific knob named.

## Reference — flags that change decisions

`rustress --help` is the full flag list. The ones that change interpretation:

| Flag | Effect |
|---|---|
| `--max-concurrency N` | Ceiling on in-flight requests. Default 128. Lower it for large response bodies. |
| `--pool-max-idle-per-host N` | Idle sockets retained after a request. Default 64. Separate from in-flight count. |
| `--timeout N` | Whole-request timeout, 1–300s. Cancellation is prompt; hung work is killed. |
| `--ramp-up`, `--ramp-down` | Linear build-up and cool-down around the steady phase. |
| `-H "Key: Value"` | Repeatable header. A value containing `{{ }}` renders per request. |
| `--cookie "a=1; b=2"` | Repeatable `Cookie` header. Pairs are validated at startup; `abc==` padding survives. It replaces any `Cookie` from `-H` or the config file. |
| `-b "@file.json"` | Loads the body once at construction, not per request. |
| `--config file.toml` | TOML config. CLI flags override it; a named but unreadable file is a hard error. |
| `--out prefix` | Writes `prefix_<timestamp>.csv`, `.json`, and `_summary.json`. |

Config fields include `url`, `method`, `body`, `mode`, `target_rps`,
`num_users`, `steady_dur_secs`, `think_time_ms`, `timeout_secs`, and a
`[headers]` table. `think_time_ms` is config-only, not a CLI flag.

## Reference — templates

Templates render per request with `{{ }}`:

| Directive | Result |
|---|---|
| `{{ userID }}` | Current virtual-user ID |
| `{{ uuid() }}` | Fresh UUID v4 |
| `{{ random_int(min, max) }}` | Random integer in `[min, max)` |
| `{{ random_choice(["a","b"]) }}` | One value from the list |
| `{{ random_line("tokens.txt") }}` | Random non-empty line from a file |
| `{{ read_file("body.json") }}` | Full file contents |

Templates compile once into a shared environment. File paths are cached under
a 256-file / 64 MB ceiling, and a missing or oversized file fails the request
visibly rather than sending an empty value.

## Reference — built-in target

`rustress dummy --port 9090` serves real routes on a real socket:

- `/fast`, `/medium`, `/slow`, `/spike`, `/error`
- `/big`, `/big-ok` — large-body fixtures for memory tests
- `/sized?bytes=N` — exactly sized body; the size is a **query** parameter

Use this target to rehearse templates and flags before touching a real service.

## Reference — reports

`rustress report -i <file>` prints a consolidated summary from an existing CSV.
CSV and JSON files are written from a bounded 50,000-result retention ring, so
long runs produce a window, not the full history. `_summary.json` carries the
authoritative counters plus `dropped_scheduled`, `results_evicted_from_ring`,
and `measurement_valid`. Read the summary for totals; read CSV/JSON for samples.

## Pitfalls and guardrails

- **Saturation voids latency.** An open loop drops and counts requests when
  saturated; it never queues them. `dropped_scheduled > 0` marks the run
  invalid. Queueing would disguise generator limits as server latency.
- **Service time and latency differ.** Service time is request start to
  response; latency includes queue wait. Report them by their own names.
- **Memory tracks concurrency, not request count.** Each in-flight request
  holds a hyper read buffer sized for its body. Against 8 MB responses,
  8 in-flight cost about 53 MB RSS and 1000 cost about 750 MB. Small-body runs
  stay near 7 MB. Start at the default 128 and lower it for large bodies.
- **Idle sockets are a second knob.** A larger idle pool reduces handshakes but
  retains buffers. Tune it only after in-flight concurrency is set.
- **Response data is untrusted.** Captured bodies stop at 2 KB and carry a
  truncation marker; error keys are capped at 64 with an overflow bucket.
- **Terminal safety is structural.** All terminal takeover lives in
  `tui::TerminalGuard` with teardown in `Drop`. `panic = "abort"` is banned.
  A hung request cannot hold raw mode past `shutdown()`.
- **Form inputs are reported, not coerced.** The TUI parses headers and numeric
  fields on start; malformed values appear in the status line instead of
  silently becoming defaults.
- **Header syntax matters.** Use `Key: Value` for `-H`; a value without `:`
  becomes an empty header value. Cookies are validated at startup, so fix the
  flag rather than expecting a partial run.
- **Help output still carries ANSI colour.** Piping `rustress --help` into a
  log records escape codes; strip them in CI if that matters.

## Examples

Baseline throughput:

```bash
rustress -u http://127.0.0.1:9090/fast -r 200 -d 30 --quiet
```

Ramp profile with a report:

```bash
rustress -u http://api.internal/search -r 1000 \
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
  -r 50 -d 60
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
| Every request 401s | Inspect the rendered header or cookie; malformed `-H` now sends an empty value. |
| TUI shows RUNNING with zero requests | A single-thread runtime starves the run loop; use the shipped binary's multi-thread runtime. |
| Terminal left in raw mode | Report as a P0 defect; teardown must happen in `TerminalGuard::drop`. |
| Local `{param}` axum routes 404 | The cached `matchit-0.7.3` on this host uses `:name` syntax; use the query-parameter route. |
