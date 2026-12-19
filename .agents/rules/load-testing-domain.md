---
description: Domain glossary and flag conventions for a load-testing tool, mapped to industry-standard terminology (k6, Locust, Gatling, wrk, hey, vegeta). Read before adding flags, modes, test types, ramp shapes, or report fields.
---

# RuStress — Load-Testing Domain

RuStress speaks the industry vocabulary below. The canonical 0.2.0 contract follows ADR-0002; never invent a third synonym.

## 1. Ubiquitous Language (Load Models & Timing)

| Term | Meaning | RuStress |
|---|---|---|
| **Open-loop / arrival rate** | Iterations start on a wall-clock schedule, independent of completions. Decouples offered load from target response time. | RPS mode (`--arrival-rate`, alias `--rate`/`-r`, `Config::target_rps`, `Mode::Rps`) |
| **Closed-loop / virtual users (VUs)** | A fixed pool of workers; next iteration starts only after the previous finishes (+ think time). Offered load falls as the target slows. | Users mode (`--vus`, alias `--users`/`-n`, `Config::num_users`, `Mode::Users`) |
| **Iteration** | One execution of the configured request or script command by a VU or arrival slot. | One HTTP request or script execution |
| **Think time** | Pause between consecutive iterations of a closed-loop VU. | `think_time_ms` (default `0`, cap `MAX_THINK_TIME_MS = 300_000`, CLI `--think-time`) |
| **Coordinated omission** | Closed-model bias: when the target stalls, scheduled work is never sent and its long latencies go unsampled, making percentiles look artificially healthy. Named by Gil Tene. | Open mode drops-and-counts on saturation, never queues unboundedly (§3) |
| **Dropped iterations** | Open-model iterations that could not start within the bounded permit wait. | `dropped_scheduled` — surfaced in TUI and headless summary |
| **`service_time`** | Request start → response complete. Describes the target alone. | `service_time` HDR histogram (`*_service_ms`) |
| **`queue_wait`** | Scheduled instant → request start (permit wait / dispatch delay). Describes generator backlog. | `queue_wait` (`avg_queue_wait_ms`; component of `latency`) |
| **`latency` (end-to-end)** | Scheduled instant → response complete (`queue_wait + service_time` from a single clock read). Describes target *plus* generator delay. | `latency` HDR histogram (`*_latency_ms`) |

State the load model in every report — a latency number without its model is not interpretable.

## 2. Test Types (Intent, Not a Flag)

| Type | Intent | Typical RuStress shape |
|---|---|---|
| Smoke | Minimal load; does it run at all? | Dummy target, 10 RPS, `30s` |
| Load | Expected peak production traffic | Steady rate/VUs at expected peak |
| Stress | Beyond peak to find the breaking point | Ramp/stages past peak until errors or saturation |
| Spike | Sudden step change | Ramp-up ≈ 0 to peak |
| Soak / endurance | Sustained load; leaks, drift, exhaustion | Long steady phase, small bodies |
| Breakpoint | Ramp until failure to find max capacity | Slow ramp, abort/fail via thresholds |

Do not add a `--type` enum — intent is expressed through rate/VUs + ramp/stages + duration.

## 3. Ramps, Stages, and Thresholds

- **Single ramp & multi-stage profiles:** `runner/ramp.rs` models ramp-up → steady → ramp-down as pure functions of elapsed time. Multi-stage profiles (repeatable `--stage <dur>:<target>`, open-loop only) extend this while preserving pure-function shape; `--stage` conflicts with `--duration`/`--ramp-up`/`--ramp-down` (exit `2`).
- **Thresholds (k6-style):** repeatable `--threshold <metric><op><value>` (e.g. `p95<500ms`, `errors<1%`, `dropped=0`) evaluated purely on post-drain `StatsSnapshot`. Breach exits `1` naming each breach on stderr; malformed exits `2` before workers spawn.
- **Saturation honesty:** open mode drops and counts past the bounded permit wait (ADR-0008); closed mode is bounded by `num_users` alone (`max_concurrency` does not apply in Users mode — validated but inert, no warning today; 0.3.0 work must warn or enforce consistently, never silently ignore). Users-mode shutdown awaits VU handles with **no** drain-grace backstop (runner spec RN-23); RPS mode has the 30 s `DRAIN_GRACE_SECS` backstop.
- **End-time bound:** every wait clamps to `start + total_duration()` (`end_time`). `sleep_until` deadlines are `min(next_deadline, end_time)`.
- **Ramp sleep slicing:** during ramps the scheduler re-evaluates `current_rps` at least every 50 ms (sleep slices ≤50 ms); steady state uses a single deadline-bounded sleep.
- **O(1) missed-slot drop:** missed slots are dropped by arithmetic (`record_scheduled_drops`), never by iterating slot-by-slot.

## 4. Flag Conventions (ADR-0002)

Cross-tool norm (k6, wrk, hey, vegeta): **Go-style durations (`30s`, `2m`, `1h30m`, `500ms`)**, bare-number seconds accepted for back-compat.

1. **Canonical names & aliases:** `--vus` (alias `--users`/`-n`), `--arrival-rate` (alias `--rate`/`-r`), `--think-time` (duration-parsed). Deprecated aliases remain visible in `--help` for at least one minor release with deprecation notes; config keys keep `#[serde(alias)]`.
2. **Conflict rule:** passing both a canonical flag and its alias, or mixing open and closed model flags, exits `2` naming both. Last-one-wins is banned.
3. **Full CLI exposure:** every `Config` field is CLI-exposed. `-H` without `:` exits `2`. Bound flags state default, maximum, and memory consequence in `--help`.
4. **Precedence (0.2.0):** `CLI > env > file > defaults`.
5. **TLS & protocol (0.2.0):** verify TLS by default; opt-in `--insecure`, `--cacert <PATH>`, `--http2`.

## 5. Measurement Vocabulary (Never Conflate)

- `service_time`: request start → response complete (target).
- `queue_wait`: scheduled → request start (generator wait).
- `latency`: scheduled → response complete (`queue_wait + service_time`).
- `dropped_scheduled > 0` ⇒ `measurement_valid = false`; latency figures describe the generator, not the target, and MUST be flagged in TUI and summary.
- Bytes are counted from the response stream, never from `content_length()`.

Full rules: `telemetry-seams.md`.
