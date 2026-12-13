<p align="center">
  <img src="public/logo.png" alt="RuStress" width="128">
</p>

<h1 align="center">RuStress</h1>

<p align="center">
  A terminal-native HTTP load-testing tool with honest latency measurement and bounded host memory.
</p>

<p align="center">
  <a href="https://crates.io/crates/rustress"><img alt="crates.io" src="https://img.shields.io/crates/v/rustress.svg"></a>
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-blue.svg"></a>
  <a href="https://docs.rs/rustress"><img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-rustress-blue.svg"></a>
</p>

RuStress drives open-loop (arrival-rate) and closed-loop (virtual-user) HTTP load, reports p50/p90/p95/p99 latency with a live terminal dashboard or a quiet headless summary, and writes CSV/JSON reports. It is built to measure a target without endangering the host running it: memory is bounded by configured concurrency, never by request count, and a run whose generator saturated says so instead of reporting its own queue as server latency.

## Contents

- [Installation](#installation)
- [Quick start](#quick-start)
- [Load models](#load-models)
- [Command-line reference](#command-line-reference)
- [Templating](#templating)
- [Reports](#reports)
- [Memory behaviour](#memory-behaviour)
- [Library usage](#library-usage)
- [Development](#development)
- [License](#license)

## Installation

From crates.io:

```bash
cargo install rustress
```

From source (requires Rust 1.88 or later):

```bash
git clone https://github.com/addy-47/RuStress.git
cd RuStress
cargo build --release
./target/release/rustress --help
```

## Quick start

RuStress ships a built-in dummy target so you can rehearse a run locally before pointing it at a real service.

Terminal 1 — start the dummy target:

```bash
rustress dummy --port 8080
```

Terminal 2 — drive load at it (headless):

```bash
rustress --url http://127.0.0.1:8080/fast \
  --rate 100 --duration 30 --quiet --out rehearsal
```

This schedules 100 requests per second for 30 seconds and writes `rehearsal_<timestamp>.csv`, `.json`, and `_summary.json` reports to the current directory.

Running `rustress` with no URL opens the interactive configurator instead; press `Ctrl+R` there to start a run and watch the dashboard.

## Load models

| Model | Flag | Behaviour |
|---|---|---|
| Open loop (arrival rate) | `--rate N` | Requests start on a wall-clock schedule regardless of completions. If the generator cannot keep up it drops and counts requests (`dropped_scheduled`) rather than queueing them, and the run is flagged measurement-invalid. |
| Closed loop (virtual users) | `--users N` | A fixed pool of workers; each issues a request, waits for the response, pauses for think time, then repeats. Offered load falls as the target slows. |

Common options: `--ramp-up` / `--ramp-down` (seconds) linearly raise and lower the offered load around the steady `--duration` (seconds); `--timeout` bounds a single request (default 30s).

## Command-line reference

| Flag | Description |
|---|---|
| `-u, --url <URL>` | Target URL. Supports templates (see below). |
| `-m, --method <METHOD>` | HTTP method (default `GET`). |
| `-b, --body <BODY>` | Request body, or `@file` to load a file's contents. |
| `-r, --rate <N>` | Target requests per second (open loop). |
| `-n, --users <N>` | Number of virtual users (closed loop). |
| `-d, --duration <SECS>` | Steady-state duration in seconds. |
| `--ramp-up <SECS>` / `--ramp-down <SECS>` | Linear ramp stages around the steady phase. |
| `--timeout <SECS>` | Per-request timeout (default 30s). |
| `-H, --header <K: V>` | Header, repeatable. Values may be templated. A header without `:` (or with an empty name) is a startup error, exit `2` — see [Exit codes](#command-line-reference) below. |
| `--cookie <PAIRS>` | `name=value; name2=value2`, repeatable; replaces any `Cookie` header. A pair without `=` (or with an empty name/value, or control characters) is a startup error, exit `2`. |
| `-q, --quiet` (alias `--no-progress`) | Suppress banner and progress. The final summary and any measurement-invalid warning are always printed. |
| `--max-concurrency <N>` | Maximum in-flight requests in open-loop mode (default 128). This is the dominant memory term; see [Memory behaviour](#memory-behaviour). |
| `--pool-max-idle-per-host <N>` | Idle connections retained per host after requests finish (default 64). Bounds retained sockets, not in-flight requests. |
| `--pool-idle-timeout <SECS>` | Seconds an idle connection is kept warm (default 15, maximum 300). |
| `--config <PATH>` | TOML config file. Explicit CLI flags override file values. Unknown keys are rejected. |
| `--think-time <MS>` | Pause between closed-loop iterations (default 0, maximum 300000). |
| `--command <CMD>` | Run a shell command per iteration instead of an HTTP request. Command takes precedence over `--url`. |
| `--out <PREFIX>` | Report file prefix. |

Subcommands:

- `rustress dummy [--port <N>] [--bind <ADDR>]` — built-in test target (default `127.0.0.1:8080`; non-loopback binds require explicit `--bind`). Routes: `/fast` (10–50 ms jitter), `/medium` (100–300 ms), `/slow` (1–2 s), `/spike` (mostly 20 ms, some 2 s), `/error` (mixed 200/429/500), `/big` and `/big-ok` (8 MB bodies), `/sized?bytes=N` (exactly `N`-byte 500 body).
- `rustress report --input <FILE>` — print a consolidated summary of an existing CSV/JSON report.

Exit codes: `0` run completed and measurement valid; `1` runtime failure or measurement invalid (requests were shed — see `measurement_valid` in the summary); `2` invalid flags or configuration, including static inputs rejected before any worker spawns (malformed `-H`/`--cookie`, invalid HTTP method token); `130` interrupted by SIGINT/SIGTERM after draining in-flight work. Header and cookie errors name the flag and the reason only — the raw value is never echoed, so credentials do not leak into terminal scrollback, CI logs, or bug reports.

### TUI keys, mouse, and themes

- `Ctrl+R` starts/restarts a run, `Ctrl+S` stops an active run, `Ctrl+C` quits (also `Ctrl+Q`; `Esc` closes a dialog first, then quits).
- `Ctrl+P` opens the command palette, including from inside a form field; `?` opens help outside form fields.
- `Ctrl+B` is a leader key on the Dashboard: the next key is a chord (`Ctrl+B t` opens the theme picker, `Ctrl+B q` quits, `Ctrl+B r` starts). In the Config form `Ctrl+B` does nothing, so fields keep their keys.
- The Body field is a multiline editor: `Enter` inserts a newline there (in other fields `Enter` moves to the next field).
- Mouse: click the Config/Dashboard header tabs, form fields, or dialog rows; the wheel scrolls dialogs and the dashboard. Clicking outside a dialog closes it.

Built-in themes: `rustress` (default; ember/teal on a transparent background), `rustress-light`, `terminal` (follows your terminal's ANSI palette), and `mono` (colour-free). Pick one via `Ctrl+B t` or the palette (`Ctrl+P`); the choice persists as `persisted_theme` in `tui.toml`, and `Ctrl+T` cycles themes. Precedence, highest first: `NO_COLOR` set to a non-empty value → `mono` (empty means unset) > picker-persisted `persisted_theme` > `RUSTRESS_THEME` (a theme name; unknown values are ignored) > manual `theme.name` in the same `tui.toml` > `COLORFGBG` background index (`0`–`6` → `rustress`, `7` → `rustress-light`) > default `rustress`. `RUSTRESS_TUI_CONFIG_DIR` (non-empty) overrides the `tui.toml` directory — the file is `<dir>/tui.toml`.

## Templating

URL, body, and header values may contain `{{ ... }}` expressions, evaluated per request:

| Expression | Result |
|---|---|
| `{{ user_id }}` (alias `{{userID}}`) | Virtual-user identifier for this iteration |
| `{{ uuid() }}` (aliases `{{uuid}}`, `{{requestID}}`) | Fresh UUID v4 |
| `{{ random_int(min, max) }}` | Random integer in `[min, max)` |
| `{{ random_choice(["a", "b", "c"]) }}` | Random choice of one value from the list (an empty list is a startup error) |
| `{{ random_line("file.txt") }}` | Random line from a file (file contents are cached) |
| `{{ read_file("file.json") }}` | Entire file contents |

```bash
rustress --url http://127.0.0.1:8080/fast \
  --method POST \
  --body '{"id": "{{ uuid() }}", "n": {{ random_int(1, 100) }}}' \
  --header "Authorization: Bearer {{ random_line('tokens.txt') }}" \
  --rate 50 --duration 60
```

## Reports

With `--out <prefix>`, RuStress writes timestamped files:

- `<prefix>_<timestamp>.csv` — one row per sampled request (timestamp, latency, service time, status, bytes, success), drawn from a bounded retention ring. A run longer than the ring exports its most recent window and reports the eviction count in the summary.
- `<prefix>_<timestamp>.json` — the same samples as JSON.
- `<prefix>_<timestamp>_summary.json` — authoritative totals from the run counters: successes, failures, bytes, status and error breakdowns, dropped/evicted counts, and `measurement_valid`.

Totals always come from counters, never from the sample ring. Each row records both `latency` (scheduled → complete, includes generator queue wait) and `service_time` (start → complete, describes the target); bytes are counted from the response stream, so chunked responses are accounted correctly.

## Memory behaviour

Memory is a function of concurrent in-flight requests, not of request count: a 3-million-request run against a small response costs the same as a 3,000-request run. In-flight requests dominate because each holds a connection read buffer grown to fit the body being read, and the HTTP client exposes no knob to shrink it.

Measured at 500 RPS against the dummy's 8 MB `/big` route, pool settings held constant:

| `--max-concurrency` | Peak RSS |
|---|---|
| 8 | 53 MB |
| 64 | 121 MB |
| 256 | 254 MB |
| 1000 | 750 MB |

The same 1000 in-flight run against a small-body route peaks at about 7 MB — the buffer never grows past what a small response needs. The default `--max-concurrency 128` caps the worst case at roughly 96 MB. Raising it is a genuine trade-off: a slow target needs more in-flight requests to sustain a given rate, and when the ceiling binds, RuStress drops and counts instead of queueing (see [Load models](#load-models)). `--pool-max-idle-per-host` is a separate knob: it bounds sockets retained *after* requests finish, which trades handshake overhead against retained memory.

Explore the trend with `cargo run --release --example bounded_memory` (it walks 8 → 32 → 64 in-flight at 400 RPS with the target in the same process, so its figures read high and stop below the table's top rows).

## Library usage

RuStress is also a library. `LoadEngine::new` validates the configuration before anything is spawned:

```rust
use rustress::core::Config;
use rustress::runner::LoadEngine;
use tokio::sync::mpsc;

# async fn run() -> Result<(), Box<dyn std::error::Error>> {
let cfg = Config {
    url: "http://127.0.0.1:8080/fast".into(),
    target_rps: 200,
    steady_dur_secs: 10,
    ..Default::default()
};
let (tx, _rx) = mpsc::channel(rustress::core::constants::STATS_CHANNEL_CAPACITY);
let engine = LoadEngine::new(cfg, tx)?;
engine.run(tokio_util::sync::CancellationToken::new()).await;
# Ok(())
# }
```

## Development

Contributions are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md) for setup, the verification gates, and testing conventions. The short version: every cargo command goes through `./scripts/safe-cargo.sh` (it caps build memory so a build cannot take the host with it), and the gates are

```bash
./scripts/safe-cargo.sh fmt --check
./scripts/safe-cargo.sh clippy --all-targets -- -D warnings
./scripts/safe-cargo.sh test --all-targets
./scripts/safe-cargo.sh test --doc
```

Tests run against the real dummy server on real sockets; there are no mocks. Behavioural contracts live in [`docs/specs/`](docs/specs/), decisions in [`docs/adr/`](docs/adr/), and the session ledger in [`docs/work_log.md`](docs/work_log.md).

## License

RuStress is distributed under the terms of the [MIT License](LICENSE).
