---
description: Domain glossary and flag conventions for a load-testing tool, mapped to industry-standard terminology (k6, Locust, Gatling, wrk, hey, vegeta). Read before adding flags, modes, test types, ramp shapes, or report fields.
---

# RuStress — Load-Testing Domain

RuStress speaks the industry vocabulary below. Where a RuStress name differs from the standard name, the table in §4 is the migration map for 0.1.3 (see ADR-0002). Never invent a third synonym.

## 1. Load models (the core distinction)

| Term | Meaning | RuStress |
|---|---|---|
| **Open model / arrival rate** | Iterations start on a wall-clock schedule, independent of completions. Decouples offered load from target response time. | RPS mode (`--rate`, `Config::target_rps`, `Mode::Rps`) |
| **Closed model / virtual users (VUs)** | A fixed pool of workers; next iteration starts only after the previous finishes (+ think time). Offered load falls as the target slows. | Users mode (`--users`/`-n`, `num_users`, `Mode::Users`) |
| **Iteration** | One execution of the script/request by a VU (k6). | One HTTP request execution |
| **Think time** | Pause between a VU's iterations. | `think_time_ms`, default `0`, cap `MAX_THINK_TIME_MS` (300 000), exposed as `--think-time` (Phase 1 closes the CLI gap) |
| **Coordinated omission** | Closed-model bias: when the target stalls, scheduled work is never sent and its long latencies never sampled, so percentiles look healthy while users queue. Named by Gil Tene. | Open mode must drop-and-count on saturation, never queue (§3) |
| **Dropped iterations** | Open-model iterations that could not start (k6). | `dropped_scheduled` — must be surfaced in TUI and headless summary |

k6 reference semantics: arrival-rate executors are open; VU executors are closed and subject to coordinated omission. State the model in every report — a number without its model is not interpretable.

## 2. Test types (intent, not just shape)

| Type | Intent | Typical RuStress shape |
|---|---|---|
| Smoke | Minimal load; does it run at all? | Dummy target, 10 RPS, 30s |
| Load | Expected peak production traffic | Steady rate/VUs at expected peak |
| Stress | Beyond expected peak to find the breaking point | Ramp past peak until errors/saturation |
| Spike | Sudden step change | Ramp-up ≈ 0 to peak |
| Soak / endurance | Sustained load; leaks, drift, exhaustion | Long steady phase, small bodies |
| Breakpoint | Ramp until failure to find max capacity | Slow indefinite ramp, abort on error budget |

RuStress has no test-type flag today and does not need one — type is intent expressed through rate/VU + ramp + duration (§3). Do not add a `--type` enum that duplicates those knobs.

## 3. Ramp, stages, and thresholds

- **Stages:** ramp-up → steady → ramp-down. RuStress models one linear ramp each way (`runner/ramp.rs`, pure functions of elapsed time). Multi-stage profiles (k6 `stages[]`) are a 0.1.3+ candidate — pure-function shape must be preserved.
- **Thresholds (k6):** pass/fail assertions on metrics (e.g. `p(95) < 500ms`, `errors < 1%`) driving the exit code. RuStress has none today. **0.1.3 candidate, spec required** (`docs/cli-and-sandbox-spec.md`): thresholds are additive, evaluated from `StatsSnapshot`, and a breached threshold exits `1` with the breach named on stderr.
- **Saturation honesty:** open mode drops and counts; closed mode is bounded by `num_users` alone (no second hidden concurrency control — see `Config::max_concurrency` docs).
- **End-time bound (0.1.3 retro):** every wait is clamped to `start + total_duration()` (`end_time`). Dispatch stops at `end_time`; `sleep_until` deadlines are `min(next_deadline, end_time)`, never the raw next slot. A ramped natural expiry must end the run within one sleep slice of the deadline — ending seconds late means the sleep outlived the schedule.
- **Ramp sleep slicing (0.1.3 retro):** during ramp-up/ramp-down the scheduler re-evaluates `current_rps` at least every 50 ms (sleep slices ≤50 ms); during steady state a single deadline-bounded sleep to the next slot is correct. A long un-sliced sleep during a ramp silently applies a stale rate for the whole sleep.
- **O(1) missed-slot drop (0.1.3 retro):** when the schedule falls behind, missed slots are dropped by arithmetic (skipped count from elapsed ÷ period, counted once via `record_scheduled_drops`), never by iterating slot-by-slot. A per-slot loop after a stall is ~1M synchronous iterations at high RPS and freezes the scheduler it is meant to resync.

## 4. Flag conventions and the 0.1.3 rename map

Industry norms researched for this calibration: k6 (`--vus`, arrival-rate executors, Go-style durations `30s/2m`), wrk (`-t` threads, `-c` connections, `-d` duration), hey (`-n` total requests, `-c` concurrency, `-q` rate), vegeta (`-rate`, `-duration`, `-workers/-max-workers`, `-timeout`). Cross-tool norm: **durations are Go-style (`30s`, `2m`, `1h`)**, not bare seconds.

Decision (your call, ADR-0002): 0.1.3 **may rename**. Rules for the rename:

1. New canonical names use industry terms (`--vus` alongside/then replacing `--users`; `--arrival-rate` documented as the open-model name for `--rate`; duration flags accept `30s`/`2m`).
2. Old names keep working as visible aliases for one minor release with a deprecation note; config-file keys keep serde aliases. Removal happens in a later minor with a changelog entry — never silently.
3. Every flag that exists in `Config` is exposed on the CLI (`think_time_ms` via `--think-time` and script mode via `--command` land in Phase 1). `--rate` and `--users` conflict (clap `conflicts_with`); `--rate` forces `Mode::Rps` exactly as `--users` forces `Mode::Users`. `-H` without `:` exits `2`, never silently drops the header.
4. A flag whose value is a bound (concurrency, pool, timeout, sandbox ceilings) must state its default, its maximum, and its memory consequence in `--help` (see `DEFAULT_MAX_CONCURRENCY` docs).
5. Units in names where ambiguity is possible (`--timeout` seconds today → duration parsing must keep seconds valid).

## 5. Measurement vocabulary (never conflate)

- `service_time`: request start → response complete. Describes the target.
- `latency` (scheduled → response): includes generator queue wait. Describes the system under test *plus* the generator.
- `dropped_scheduled > 0` ⇒ latency figures are invalid as target measurements. Visible in TUI + summary, not only in report files.
- Bytes are counted from the response stream, never from `content_length()` (absent on chunked responses).

Full rules: `telemetry-seams.md`.
