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
- [Screenshots](#screenshots)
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

## Screenshots

| Setup (Open-Loop, Charcoal Dark) | Setup (Closed-Loop, Cream Light) |
|---|---|
| ![Setup Open-Loop Dark](public/screenshots/setup-dark.png) | ![Setup Closed-Loop Light](public/screenshots/setup-light.png) |

| Live Dashboard (Real `/fast` Run) | History & Reports (Real `/error` Run) |
|---|---|
| ![Live Dashboard](public/screenshots/live-dashboard.png) | ![History & Reports](public/screenshots/history.png) |

![Tokyo Night Theme](public/screenshots/theme-tokyo-night.png)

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
| Open loop (arrival rate) | `--arrival-rate N` (alias `--rate`, `-r`) | Requests start on a wall-clock schedule regardless of completions. If the generator cannot keep up it drops and counts requests (`dropped_scheduled`) rather than queueing them, and the run is flagged measurement-invalid. Supports `--ramp-up`, `--ramp-down`, and multi-stage `--stage <dur>:<target>`. |
| Closed loop (virtual users) | `--vus N` (alias `--users`, `-n`) | A fixed pool of workers; each issues a request, waits for the response, pauses for `--think-time`, then repeats. Offered load falls as the target slows. |

Duration flags accept Go-style durations (`30s`, `2m`, `1h30m`, `500ms`) as well as bare numbers for backwards compatibility. Passing both a canonical flag and its deprecated alias, or mixing open-loop and closed-loop flags, exits `2`.

## Command-line reference

| Flag | Description |
|---|---|
| `-u, --url <URL>` | Target URL. Supports templates (see below). |
| `-m, --method <METHOD>` | HTTP method (default `GET`). |
| `-b, --body <BODY>` | Request body, or `@file` to load a file's contents. |
| `--arrival-rate <N>` | Target requests per second (open loop; deprecated aliases `-r, --rate`). |
| `--vus <N>` | Number of virtual users (closed loop; deprecated aliases `-n, --users`). |
| `-d, --duration <DUR>` | Steady-state duration (e.g. `30s`, `2m`, `1h30m`, or bare seconds). |
| `--ramp-up <DUR>` / `--ramp-down <DUR>` | Linear ramp stages around the steady phase (open loop). |
| `--stage <DUR:TARGET>` | Repeatable multi-stage open-loop profile (e.g. `--stage 10s:50 --stage 30s:250`). Conflicts with `--duration`/`--ramp-up`/`--ramp-down` and `--vus`. |
| `--timeout <DUR>` | Per-request timeout (default `30s`, max `300s`). |
| `--threshold <EXPR>` | Repeatable SLO gate (e.g. `p95<500ms`, `errors<1%`, `dropped=0`). Breach exits `1`; malformed exits `2`. |
| `--json` | Emit final summary as a single JSON document on stdout (`--quiet --json` prints JSON only). |
| `--insecure` / `--cacert <PATH>` / `--http2` | TLS verifies certificates by default; `--insecure` opts out, `--cacert` loads a PEM CA bundle, `--http2` enables adaptive HTTP/2. |
| `--max-rss-mb <N>` / `--max-cpu-secs <N>` / `--cpus <N>` / `--sandbox <MODE>` | Native resource ceiling (`auto` default, `strict` hard-fail without cgroup v2, `off`). Linux uses `systemd-run --user --scope` (`MemoryMax`/`CPUQuota`) + `RLIMIT_CPU`; fallback uses RSS watchdog + Tokio worker cap. |
| `-H, --header <K: V>` | Header, repeatable. Values may be templated. A header without `:` (or with an empty name) is a startup error, exit `2`. |
| `--cookie <PAIRS>` | `name=value; name2=value2`, repeatable; replaces any `Cookie` header. |
| `-q, --quiet` (alias `--no-progress`) | Suppress banner and progress. The final summary and any measurement-invalid warning are always printed. |
| `--max-concurrency <N>` | Maximum in-flight requests in open-loop mode (default `128`, max `100000`). This is the dominant memory term; see [Memory behaviour](#memory-behaviour). |
| `--pool-max-idle-per-host <N>` | Idle connections retained per host after requests finish (default `64`, max `2000`). |
| `--pool-idle-timeout <DUR>` | Idle connection keep-alive timeout (default `15s`, max `300s`). |
| `--config <PATH>` | TOML config file. Precedence: `CLI > RUSTRESS_* env > file > defaults`. Unknown keys are rejected. |
| `--think-time <DUR>` | Pause between closed-loop iterations (default `0`, max `300s`; bare ms accepted). |
| `--command <CMD>` | Run a shell command per iteration instead of an HTTP request. |
| `--out <PREFIX>` | Report file prefix. |

Subcommands:

- `rustress dummy [--port <N>] [--bind <ADDR>]` — built-in test target (default `127.0.0.1:8080`; non-loopback binds require explicit `--bind`). Routes: `/fast` (10–50 ms jitter), `/medium` (100–300 ms), `/slow` (1–2 s), `/spike` (mostly 20 ms, some 2 s), `/error` (mixed 200/429/500), `/big` and `/big-ok` (8 MB bodies), `/sized?bytes=N` (exactly `N`-byte 500 body).
- `rustress report --input <FILE>` — print a consolidated summary of an existing CSV/JSON report.

Exit codes: `0` run completed and measurement valid; `1` runtime failure or measurement invalid (requests were shed — see `measurement_valid` in the summary); `2` invalid flags or configuration, including static inputs rejected before any worker spawns (malformed `-H`/`--cookie`, invalid HTTP method token); `130` interrupted by SIGINT/SIGTERM after draining in-flight work. Header and cookie errors name the flag and the reason only — the raw value is never echoed, so credentials do not leak into terminal scrollback, CI logs, or bug reports.

### TUI views, keys, mouse, and themes

The TUI has 3 views — **`[1] Setup`**, **`[2] Live Dashboard`**, and **`[3] History`** — plus a 3-column **Quick Guide** modal (`?` outside text inputs or `F1`):

- `Ctrl+R` starts/restarts a run, `Ctrl+S` stops an active run, `Ctrl+C` / `Ctrl+Q` quits (`Esc` closes dialogs/notices first, then quits).
- `Shift+Left` / `Shift+Right` cycle views backward and forward; `Ctrl+B` leader jumps directly (`Ctrl+B 1/2/3`, `Ctrl+B t` theme picker, `Ctrl+B h` Quick Guide, `Ctrl+B q` quit).
- `Ctrl+P` opens the fuzzy Command Palette from anywhere.
- In **`[1] Setup`**, Open-Loop (RPS) and Closed-Loop (VUs) show only the knobs that affect the active model, with clickable presets and a live profile preview.
- In **`[3] History`**, past runs are stored in a bounded local store (`$XDG_DATA_HOME/rustress/runs/`, max 500 entries / 50 MiB, overridable via `RUSTRESS_DATA_DIR`). Click or press `Enter` to inspect in place; `r` loads config back into Setup; `e` exports JSON; `d` deletes.
- Mouse: click header tabs, method pills, presets, form fields, history rows, or dialog rows; wheel scrolls lists and dialogs.

Built-in themes (all opaque WCAG AA checked except transparent `terminal` and `NO_COLOR` `mono`): `rustress` (default), `rustress-light`, `one-dark`, `monokai`, `everforest`, `tokyo-night`, `nord`, `dracula`, `catppuccin`, `terminal`, and `mono`. Pick one via `Ctrl+B t` or `Ctrl+P`, or cycle with `Ctrl+T`. Precedence: `NO_COLOR` > picker-persisted `persisted_theme` > `RUSTRESS_THEME` > `theme.name` in `tui.toml` > `COLORFGBG` > `rustress`. Recommended terminal font: JetBrains Mono or Cascadia Mono (no Nerd Font required).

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
