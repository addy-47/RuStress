# Changelog

All notable changes to RuStress are recorded here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.3.0]

Major interactive workbench, unified config, schema v2, terminal-safety, and
eval-parity release (supersedes unpublished local `0.2.0`; shipped baseline on
crates.io is `0.1.3`).

### Added

- **TUI Setup Workbench (`ADR-0011`):**
  - Direct **cURL paste import** (`shlex`, zero `pest` dep): `-X`, `-H`, `-d`/`--data*`, `-b`, `-u`, `-k`, `--http2`, auto-triggered on paste outside Body and via `Ctrl+P → Import cURL`.
  - **Structured Headers KV editor** (`[x] Key: Value`, add/edit/toggle/delete) + 5-preset **Header Quick Picker**.
  - **Collapsible left Collections & Folders sidebar** (`▾`/`▸` dropdowns, CRUD, method badges, responsive auto-collapse below 130 cols, embedded-credential warning).
  - **Toggleable right Traffic Schedule drawer** (1-line summary bar when collapsed, auto-collapsed below 100 cols, interactive multi-stage `--stage <dur>:<target>` editor replacing dead ramp inputs).
  - Clickable `LOAD MODEL` radio rows with non-clipping copy across `80×24`, `120×34`, and `200×50`.
- **Bounded Collections store (`rustress::collections`, `ADR-0011`):**
  - Global XDG-only TOML store (`$XDG_DATA_HOME/rustress/collections/`), `0o600` files / `0o700` dir, atomic temp+rename writes, strict ID validation, FIFO/non-regular file guard, named entry/byte/total bounds.
- **Unified user config (`ADR-0010`):**
  - Auto-loads `~/.config/rustress/config.toml` (`CLI > RUSTRESS_* > --config > user config.toml > defaults`); absorbs `tui.toml` theme keys under `[tui]` (read-only legacy fallback).
  - Shared atomic persistence helper (`src/core/persist.rs`) with Unix `0o600`/`0o700` support.
  - Recoverable TUI config validation (headless keeps exit `2`).
- **Schema v2 & CSV v2 (`EX-1a`, `EX-3`, `CC-17`):**
  - `_summary.json` bumps to `schema_version: 2` with consistent `_ms` units separating `*_service_ms` vs `*_latency_ms`, `task_panics`, `abandoned_at_drain`, `results_evicted_from_ring`, run metadata, thresholds, and URL userinfo redaction.
  - CSV v2 columns (`timestamp_ms,service_ms,origin,response_code,response_message,thread_name,success,failure_message,bytes,latency_ms`); `report` accepts v2, v1 10-col, and legacy 17-col by header name.
  - `ExperimentResult` serializes `origin` (keeping `#[serde(alias = "query")]`).
- **Engine & Eval hardening:**
  - `TaskPanicGuard` (`task_panics`), drain-grace `finalize()` freeze + `abandoned_at_drain`, `spawn_blocking` offload for dynamic template cache misses, `run_users` `DRAIN_GRACE_SECS` backstop + linear `ramp_down_secs` thinning + non-default `max_concurrency` warning.
  - Eval harness parity (`ADR-0012`): `k6` `constant-arrival-rate`, explicit Compare caps/timeouts, dual e2e/service columns, `S17` body drain on all oracle routes, `S18` local TLS oracle (`TempDir` + `socat` process-group cleanup + `--http2`), `S03`/`S21` in Compare, `wait4` rusage, `0.1.3` baseline default, `+15%` CPU/RSS regression gates with explicit waivers, `UNVERIFIED` exit-1 on empty evidence.
  - Retro lint gates `18–22` in `scripts/lint-gates.sh`.

### Fixed

- **Review hardening (2026-12-20):** static URL parsed once at construction; `ResultLog::drain_vec` moves the deque buffer (no second export allocation); `ExperimentResult` labels are `Cow<'static, str>`; script pipe readers drain inline and honour `retains_results`; template cache charges every chunk (RULES §6.7); Bruno YAML anchor/alias import is rejected before parsing; private temp files are created `0600`; `systemd-run` OOM diagnostics are mapped from the unit's `Result=oom-kill`; eval pool parity, `wait4` `EINTR` retry, and a PTY output cap; cURL toast and CLI URL errors redact credentials. Lint gates `24-26`.
- **Sandbox × TUI `SIGKILL` terminal restoration (`ADR-0001`):** supervisor captures `stty -g` in a `Drop` guard and emits `\x1b[?2004l\x1b[?1006l\x1b[?1000l\x1b[?1049l\x1b[?25h` on child death (verified by real PTY `SIGKILL` test).
- **Bracketed paste & locked minimal footer (`ADR-0006`, `ADR-0009`):** `EnableBracketedPaste` owned solely by `TerminalGuard`; `Event::Paste` keeps focus; bottom-left `Ctrl+R Run` / `Shift+←/→ Views`, bottom-right clickable `? Help`, `F1` always active.
- **`--command` + `--url` conflict:** now exits `2` across ALL merged config tiers (prevents `config.toml` `command` hijacking CLI `--url`).
- **Post-TUI executed `Config` export:** summary/export uses the edited form `Config`, never the stale launch clone.
- **Non-blocking History store:** mtime/size/name signature cache avoids full-dir JSON reparsing on tab switch.
- **Visual & focus polish (Gate G-V + Reviews Pass 1–3):** fixed inline `Esc` cancel-before-quit, HeaderEditor paste routing + dynamic value hit rect + cursor bounds check, `focus_prev` landing on hidden controls, resize focus clearing, hidden ramp blocking `Ctrl+R`, cURL `-k`/`--http2` reset, synthetic `"Unfiled"` refusal, mouse-load credential warning, secret-safe header error messages, and visual clipping/padding/flat-chart defects.

### Known Issues (Honest Eval Findings vs `0.1.3`)

- **Peak RSS delta (+23% to +48% vs `0.1.3`):** systematic ~+3.5 MiB small-body overhead (19/19 scenarios trip the new `+15%` regression gate; e.g. `S01` `11,556 → 15,028 KiB`). Likely from the second sharded `latency` HDR histogram added alongside `service_time` in `0.2.0`.
- **Closed-loop Users-mode CPU deltas:** `S23 +47.9%`, `S24 +16.5%`, `S25 +15.2%` vs `0.1.3` (`S17` is `-0.3%`).
- **`S32` (`infinite-bytes-capped`):** fails `0/5` on **both** `0.1.3` and `0.3.0` (~8.45 MB drained vs 8 MiB cap — drain cap + one chunk overshoot, pre-existing).
- **`F3` GCP chaos VM:** not run (`compute.googleapis.com` API is disabled on project `vox-agent-001`).

## [0.2.0]

Major pre-1.0 platform release consolidating 0.1.4–0.1.9: industry-standard
CLI/glossary, native OS sandbox & RSS watchdog, 3-view austere TUI revamp with
bounded run history, hot-path/telemetry optimizations, multi-stage ramps, and
eval harness fixes.

### Added

- **Industry-standard CLI & config (ADR-0002):**
  - Canonical `--vus` (visible deprecated alias `--users`/`-n`) and
    `--arrival-rate` (visible deprecated alias `--rate`/`-r`). Passing both
    canonical + alias or mixing open/closed models exits `2`.
  - Go-style duration parser (`30s`, `2m`, `1h30m`, `500ms`) with bare-number
    back-compat.
  - `RUSTRESS_*` environment-variable precedence tier (`CLI > env > file > defaults`).
  - Repeatable `--threshold <metric><op><value>` SLO gates evaluated purely on
    post-drain `StatsSnapshot` (exit `1` on breach, `2` on malformed).
  - `--json` stdout summary mode (`--quiet --json` prints JSON only) with
    threshold results and `rss_breach_mb`/`invalid_reason`.
  - Opt-in `--insecure`, `--cacert <PATH>`, and `--http2` (TLS now verifies
    certificates by default).
  - Multi-stage open-loop ramps via repeatable `--stage <dur>:<target>`
    (`MAX_RAMP_STAGES = 64`, pure interpolation, ≤50 ms ramp slicing).
- **Native OS sandbox & resource ceilings (ADR-0001):**
  - `--max-rss-mb`, `--max-cpu-secs`, `--cpus`, and `--sandbox=auto|strict|off`.
  - Linux supervisor runs child worker via `systemd-run --user --scope`
    (`MemoryMax`/`CPUQuota`) + `ulimit -t` (`RLIMIT_CPU`); `RLIMIT_AS` and
    `RLIMIT_RSS` are never used. Falls back to in-process RSS watchdog + Tokio
    `worker_threads` cap under `auto`; exits `2` under `strict`.
- **3-view TUI revamp & bounded history store (ADR-0009, `DESIGN.md`):**
  - `[1] Setup` (request spec, load model, presets, ASCII ramp curve, working
    help/error box, full `base_config` preservation, cursor-aware edits).
  - `[2] Live Dashboard` (instantaneous RPS, `Service Time (P99 ms)` chart,
    resizable Response Codes/Errors panel, reserved shed-notice row, paused
    elapsed timer when idle/finished/failed, clamped scrolling, bytes/queue-wait
    visibility).
  - `[3] History & Reports` backed by bounded local store under
    `$XDG_DATA_HOME/rustress/runs/` (`MAX_HISTORY_ENTRIES = 500`,
    `MAX_HISTORY_TOTAL_BYTES = 50 MiB`, `MAX_HISTORY_ENTRY_BYTES = 1 MiB`,
    strict `validate_id`, regular-file checks, atomic rename writes).
  - Quick Guide modal triggered by `?` (outside text inputs), `F1`, `Ctrl+B h`,
    or Command Palette (`Ctrl+P`). No auto-popping tour, zero emojis.
  - Opaque WCAG AA-checked `rustress` dark slate and `rustress-light` themes,
    transparent ANSI `terminal`, and `REVERSED`/`BOLD` `mono` (`NO_COLOR`).
- **Telemetry & performance:**
  - Sharded end-to-end `latency` histogram (`queue_wait + service_time`) plus
    `min`/`p99.9` alongside `service_time` percentiles in `StatsSnapshot`.
  - `Notify`-based drain barrier (with `.enable()` before condition check),
    lazy error-body capture on `< 400`, retention-off fast path, streaming
    CSV/JSON export, zero-clone `ResultLog::drain_vec()`, `.zstd(true)` aligned
    with `Cargo.toml`, and compact `CachedLines` (`Arc<str>` + offset table).
- **Eval harness & lint gates:**
  - Fixed `CeilingValid` ship gate (blocks on failed `overall_pass`), oracle
    `observed_arrival_rate` ring calculation, added `S30` (`/chunked`), `S31`
    (`/error-mix`), `S32` (`/infinite-fast`), connection-reuse grading,
    competitor adapter parity notes/flags, and A/B delta filtering.
  - Added mechanical lint gates 13–17 in `scripts/lint-gates.sh`.

### Fixed

- Banner ASCII art typo `RUSTRES` → `RUSTRESS`.
- Single-owner `measurement_valid` (moved `rss_breach_mb` onto `StatsCollector`).
- Unified headless and TUI `print_summary`.
- `report_from_json` and `report_from_csv` now require `success && error.is_none()`.
- `duration_serde` symmetric `u64` serialization/deserialization.
- Command Palette mouse click now propagates quit; `Esc` dismisses `status_msg`
  before quitting; error overlays use `theme.error`.
- `DashboardView::max_scroll` updates on render; `RunnerView::toggle_load_mode`
  preserves focus and horizontal scroll cursor offset.

### Known Issues

- Eval `S17` (`ceiling-templated-5mib-body`) sends 5 MiB POST to `route_noop`,
  which never drains the request body; hyper closes keep-alive connections
  mid-upload causing broken-pipe failures on both baseline and current.
- Competitor binaries (`oha`, `vegeta`, `wrk2`, `k6`) are not installed in this
  local host environment, so live competitor compare runs remain pending.

## [0.1.3]

Phase 1 hardening release: the 0.1.2 codebase audited against its own rules
(44 findings, F-01–F-44) and hardened before new features. No new load
models; behaviour that was defective is now contracted, tested at the real
seams, and documented in `docs/specs/` (now the source of truth).

### Added

- `--think-time <MS>` and `--command <CMD>` CLI flags (config keys existed).
- `dummy --bind <ADDR>` explicit non-loopback bind; the dummy target now
  binds `127.0.0.1` by default.
- `schema_version: 1` plus bytes, mean service time, average queue wait,
  status-code and error breakdowns in `summary.json`.
- Typed library errors (`ConfigError`, `TemplateError`, `RunnerError`,
  `ExportError`); `RunController` re-exported from the crate root.
- `LICENSE` and `CONTRIBUTING.md` at the repository root.

### Changed (breaking, per 0.x policy)

- **Exit codes:** `0` valid run, `1` runtime failure **or** measurement
  invalid (`dropped_scheduled > 0`), `2` CLI/config error, `130`
  SIGINT/SIGTERM after drain. A shed run previously exited `0`.
- **Library API:** `cli` is binary-only (no longer `rustress::cli`);
  library functions return typed `thiserror` errors instead of
  `anyhow`/`String`/`Vec<String>`; `StatsCollector` is crate-private.
- **Config files:** unknown TOML keys are now rejected
  (`deny_unknown_fields`); durations are capped (`MAX_DURATION_SECS`,
  7 days) with saturating totals; `think_time_ms` capped at 300000.
- **CSV reports:** placeholder columns (`dataType`, `sentBytes`,
  `grpThreads`, `allThreads`, `URL`, `IdleTime`, `Connect`) removed; the
  `report` subcommand reads columns by header name and accepts both the
  new 10-column and legacy 17-column layouts.
- **Headless output:** banner and preamble move to stderr with ANSI
  stripped off-TTY/`NO_COLOR`; service-time percentiles are labelled
  `Service Time`, not `Latency`.
- `summary.json` `measurement_valid` is now a `StatsSnapshot` field read
  by exporters, not recomputed.

### Fixed

- **Terminal safety (P0):** SIGINT/SIGTERM now break the TUI/headless loops,
  drain, and restore the terminal (previously only the Ctrl+C key event
  exited cleanly); a second signal during drain force-quits.
- **Bounded memory (P0):** template file cache has one shared entry cap
  (256) and one 64 MiB aggregate byte cap across both maps, with honest
  per-line accounting and reserve-before-read; compiled-template
  registries capped at 256; `random_line` no longer clones the whole file
  per request. Response draining stops at 8 MiB instead of draining to
  EOF. Dead constants removed; every bound is wired.
- **Hot path:** templates compile eagerly at construction (bad templates
  and degenerate directives fail startup), the engine holds
  `Arc<PreparedRequest>` with `Bytes` bodies and pre-parsed headers, the
  retention ring exists only when exporting, status codes use an atomic
  array, and histograms are sharded (16) and merged at snapshot.
- **Correctness:** low-RPS cancellation no longer parks in long sleeps;
  script path has no `expect()` panics and one truncation (marker
  preserved); task panics propagate instead of being swallowed; snapshot
  counters have a single owner and can no longer be zeroed by a direct
  collector call; TUI keys tell the truth (no display-only `+/-`, form
  fields accept digits, dashboard config refreshes on restart).

## [0.1.2]

Script-safe output, cookie support, and fixes from a full-repository review.

### Added

- `-q, --quiet` (alias `--no-progress`) suppresses the banner, configuration
  preamble and progress bar in headless mode. The final summary and the
  `MEASUREMENT INVALID` warning are never suppressed. The ANSI banner is also
  suppressed automatically when stdout is not a TTY.
- `--cookie "name=value; name2=value2"`, repeatable. Pairs are validated at the
  CLI boundary (no CR/LF, no empty names or values) and merged into one
  `Cookie` header, replacing any `Cookie` from `-H` or the config file.

### Fixed

- **Terminal safety:** a hanging script or a black-hole target could hold the
  drain barrier — and the TUI's raw terminal — forever. Scripts now have a
  whole-request timeout and `kill_on_drop`; in-flight requests observe
  cancellation; the drain barrier has a grace backstop; `--timeout` has a 300s
  ceiling; a draw error or controller drop no longer detaches a live run.
- **Bounded memory:** the template file cache was an unbounded map keyed by a
  path that can vary per request. It is capped at 256 files and 64 MB per file,
  and file-template errors are reported instead of silently becoming empty.
- **Measurement validity:** Users mode now publishes a final snapshot after
  drain; a failed template render no longer runs the unrendered text as a shell
  command; the histogram quantile contract states the required 0.0–1.0
  fraction.
- **Silent inputs:** malformed `-H` values and headers typed into the TUI form
  are no longer dropped; invalid numeric fields in the form are reported
  instead of replaced with defaults. Blocking crossterm reads now run on a
  dedicated thread so the load task cannot be starved.
- **Test falsifiability:** the render allocation ceiling was 4000 allocs/op
  (a reintroduced per-request `Environment::new()` would still pass). It is now
  32, measured from the fixed path, and CI evaluates the bench ceilings.
- **Declared MSRV corrected from 1.85 to 1.88.** The committed lockfile already
  contained transitive crates requiring 1.88, so the old value could not build
  and the 1.85 CI leg could never pass. No dependency was changed.

## [0.1.1]

> Post-release note: the memory assertion in `concurrency_memory_test` as
> tagged could not hold in CI, and three successive attempts to make it hold
> exposed why it never should have been written that way. It tried to measure
> peak RSS from inside the test process, where the zero-mock rule requires the
> 8 MB-serving target to run too — so on CI the *higher* in-flight ceiling
> measured *lower* (101820 KB vs 93284 KB), the server swamping the generator.
> Earlier drafts read `VmRSS` at one instant, and read the monotonic `VmHWM` with
> a `clear_refs` reset whose error was discarded. All passed locally, all failed
> on CI. The relationship is real but only observable out-of-process.
>
> Fixed on `master` by dropping the relationship assertion and keeping the
> deterministic part — the shipped default must imply a worst case inside a sane
> budget — which allocates nothing and is mutation-validated. The measured table
> is reproduced by `cargo run --release --example bounded_memory`. The 0.1.1
> crate is unaffected: the defect was in the test's measurement, not the
> product.

Memory, hot path, and the interactive dashboard.

### Fixed

- **Peak memory was ~750 MB on large responses, and the ceiling was
  `max_concurrency`.** Each in-flight request holds a hyper HTTP/1 read buffer
  grown to service the body it is reading, and reqwest 0.12 exposes no
  `http1_max_buf_size` knob, so the in-flight count was the only lever. Measured
  at 500 RPS against 8 MB bodies, with the connection pool held constant:

  | `max_concurrency` | peak RSS |
  |---|---|
  | 8 | 53 MB |
  | 64 | 121 MB |
  | 256 | 254 MB |
  | 1000 | 750 MB |

  The default of 1000 therefore permitted three quarters of a gigabyte of
  resident memory with no warning. The default is now 128, which caps the worst
  case near 96 MB. The same 1000 in-flight run against a *small*-body route
  peaks at 7.3 MB — the cost appears exactly when a load generator is doing its
  job.

- **The interactive TUI never generated any load.** It constructed a
  `LoadEngine` and never called `run`, so `Ctrl+R` displayed "RUNNING" over a
  dashboard whose counters stayed at zero. Run lifecycle now lives in
  `runner::RunController`, which is testable without a TTY, and the TUI drives
  it.

- **A script's output was buffered without bound.** `Command::output()` collects
  both streams to EOF, so a script printing without limit exhausted host memory.
  stdout is now streamed and counted but never retained; stderr is capped at the
  same 2 KB limit as a response body and marked when truncated.

- **The stats channel was unbounded.** A stalled consumer turned every 10 Hz
  frame into retained memory. It is now bounded, with `try_send`: a dropped
  frame is a display hint and costs no measurement, because the final summary
  reads the counters directly.

- **Templates were re-parsed on every request.** `TemplateEngine::execute_str`
  built a `minijinja::Environment`, registered six functions and re-parsed the
  template per call — on the path the executor takes for every templated URL,
  header and body. One environment is now built once and each distinct template
  is compiled into it exactly once. The old `templates` cache was write-only and
  was never read.

### Added

- `--max-concurrency`, `--pool-max-idle-per-host` and `--pool-idle-timeout`.
  `max_concurrency` was configurable only through a TOML file while every other
  bound in `Config` had a flag.
- `pool_max_idle_per_host` and `pool_idle_timeout_secs` in `Config`, with
  validation. `pool_max_idle_per_host` is no longer derived from
  `max_concurrency`; the two bound different things (requests executing vs
  sockets retained) and conflating them is what made the original diagnosis of
  the memory ceiling wrong. The idle timeout drops from 90 s to 15 s so a burst's
  sockets are not retained long past the burst.
- `runner::RunController`: build, spawn, cancel, drain and join for a load run,
  independent of any terminal.
- `tests/tui_run_test.rs` — proves starting a run produces real traffic, that a
  stop drains and releases every in-flight request, and that a second start is
  refused rather than orphaning the first run's task.
- `tests/concurrency_memory_test.rs` — pins that peak memory tracks the
  in-flight ceiling, and that the shipped default cannot burst back toward the
  old 750 MB worst case. Mutation-validated.
- `examples/` — six runnable programs over the public API: `minimal_rps`,
  `closed_loop_users`, `templated_payload`, `file_body`, `custom_endpoint`,
  `bounded_memory`. CI builds them; an example that no longer compiles is dead
  documentation.
- The dummy target answers POST as well as GET. A GET-only fixture answers a
  question about a target's write path with a 405, which measures the method
  check rather than the handler.
- `CHANGELOG.md`, and `cargo build --examples` in CI.
- The memory regression tests are now `#[ignore]`d, with CI running them
  explicitly. They allocate hundreds of MB against an 8 MB route, and an
  ordinary `cargo test` had become a memory hazard on the machine they were
  written on — it has taken down a desktop session twice. Opt-in locally, always
  run in CI:
  `cargo test --test memory_bound_test -- --ignored`

### Changed

- The `max_concurrency` documentation now states that it is an open-loop (RPS)
  bound. Closed-loop mode is bounded by `num_users` alone, deliberately: a
  virtual user *is* the unit of concurrency there, and a second independent
  control would make the mode's throughput unexplainable. The previous wording
  ("prevents OOM/Task explosion") implied it applied to both modes, and it did
  not.
- `EventLoop` no longer carries the stats channel. That responsibility belongs
  to `RunController`, and routing every measurement through the TUI event loop
  made it untestable.
- The banner version is derived from `CARGO_PKG_VERSION` instead of a literal,
  so it cannot drift from the manifest.

### Known limitations

- Peak memory is still a function of `max_concurrency` and the target's response
  size, and cannot be reduced further through reqwest. Roughly 750 KB per
  in-flight request on large bodies; negligible on small ones. Raise the ceiling
  deliberately and watch the figure.
- `danger_accept_invalid_certs(true)` remains unconditional. It is deliberate for
  a staging target with a self-signed certificate, and it means the tool cannot
  measure TLS handshake rejection. It is not yet a flag.
- A run that sheds requests reports `dropped_scheduled` and marks its latency
  figures invalid rather than queueing, but the ceiling that causes the shedding
  is not surfaced as a recommendation.

## [0.1.0]

First published release.

- Single-crate layout publishing a library (`rustress`) and a binary.
- Bounded result retention, capped response-body capture, bounded error key
  space, and permits acquired before spawning.
- `tui::TerminalGuard` for terminal restoration; `panic = "abort"` removed from
  every profile.
- Corrected latency percentiles, which had all been reporting the maximum
  observed latency.
- Headless and TUI summaries derived from authoritative counters.
- CI, and `scripts/safe-cargo.sh` for memory-capped local builds.
