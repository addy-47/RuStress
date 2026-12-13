# Eval Shape — `benches/eval/` implementation plan

- **Status:** Approved design (tech-lead review). Implements `eval-card.md`.
- **Supersedes:** the earlier shell-script harness sketch. No bash orchestrator.

## Layout

```text
benches/
├── hot_path_bench.rs        # Layer 1: per-stage ns/op + allocs/op (existing)
├── aggregation_bench.rs     # Layer 1: collector/ring/export deltas (existing)
└── eval/
    ├── main.rs              # CLI: --tier smoke|full|compare [--baseline BIN] [--competitors LIST]
    ├── target.rs            # Oracle server: deterministic routes + server-side counters
    ├── adapters/
    │   ├── mod.rs           # LoadToolAdapter trait -> canonical TrialResult
    │   ├── rustress.rs      # Any rustress binary path (baseline, HEAD, future)
    │   ├── oha.rs
    │   ├── vegeta.rs
    │   ├── wrk2.rs
    │   └── k6.rs
    ├── scenarios.rs         # Scenario registry S01.. tagged by tier
    ├── metrics.rs           # /proc VmHWM/VmRSS/stat/fd sampling, PTY termios probe
    ├── grader.rs            # Deterministic graders + failure taxonomy names
    └── report.rs            # Raw JSONL (local) + docs/eval/report.md summary tables
```

Cargo registration: one `[[bench]]` target `eval` with `harness = false`, modules included from `benches/eval/main.rs`. No new runtime dependencies beyond what benches already use plus already-present crates; PTY probing reuses the `script(1)` pattern proven in the test suite.

## Oracle target (in-harness, never the SUT's dummy)

Routes: `/noop` (0 ms, 64 B), `/flat50` (fixed 50 ms), `/bimodal` (95% 5 ms / 4% 50 ms / 1% 500 ms, seeded), `/stall` (5 ms + 500 ms pause every 2 s), `/sized?bytes=N`, `/chunked`, `/infinite`, `/error-mix` (known proportions), `/big` (8 MB). Counters: accepted TCP connections, requests with arrival timestamps, bytes sent, statuses emitted, per-route processing-time records for oracle percentiles. Binds loopback on an ephemeral port; its dedicated serving thread is pinned via `sched_setaffinity` to the second-to-last CPU (distinct from the generator's last-CPU `taskset` pin) when the host has at least 2 CPUs, and the actual pin is recorded per trial.

## Adapters

One trait: given (binary path, scenario params, target URL, duration, output dir) → run → `TrialResult { exit_code, wall_time, requests, success, failures, dropped, bytes, p50/p95/p99 service, avg_queue_wait, peak_rss_kb, cpu_seconds, max_fds, artifacts[] }` in canonical units. Parsers:

- **rustress:** exit codes + `_summary.json` (current) / stdout summary + CSV (baseline 0.1.2 differences normalised by the adapter; missing fields = `None`, never invented).
- **oha:** JSON-ish stdout/flags per installed version; capture help text into the run log.
- **vegeta:** `vegeta attack` + `vegeta report -type=json` on generated targets file.
- **wrk2:** stdout summary parse (requests, errors, latency percentiles).
- **k6:** JSON summary output (`--summary-export`), threshold-free script generated per scenario.

Missing competitor binary ⇒ scenario recorded `skipped-not-installed` in the report. Never fabricated numbers.

## Scenarios (registry, tier-tagged)

Smoke (k=1): flat accuracy, 4 KB capture regression, saturation validity, infinite-stream abort, PTY signal restore (real TUI form: type URL, Ctrl+R, SIGINT), report round-trip (exported CSV re-read via `rustress report -i`, plus a legacy-layout fixture).
Full (k=5): bimodal tail, periodic stall, noise floor `/noop` at 1k/5k/20k, ceiling ladder (64 B / 4 KB / templated / HTTPS) with CPU µs per successful request, memory leak slope (same-rate pair) + concurrency curve, FD high-water, low-RPS cancellation, CUJ-2 closed-loop users scenarios (flat accuracy, think-time, per-request templated header), CUJ-4 `/big` byte-exact rehearsal, and the held-out split (reported once, never tuned against).
Compare (k=3): shared subset (accuracy, noise floor, ceiling, memory/CPU) per installed competitor. Missing competitor binary ⇒ `skipped-not-installed`, never fabricated numbers.

## Execution rules

- Sequential only. Alternating side order per trial. Warmup trial discarded per scenario.
- `taskset` pinning of the generator (last CPU) when available; the oracle target runs on a dedicated in-process thread pinned via `sched_setaffinity` (second-to-last CPU) when the host has at least 2 CPUs — otherwise it runs unpinned and every report states that limitation and the actual per-trial pin.
- Per-trial isolation: fresh port, fresh temp dir, fresh target counters.
- Timeouts: every trial bounded; a timeout is a recorded failure with taxonomy name, never a hang.

## Reporting

`report.rs` writes raw per-trial JSONL under `target/eval/<timestamp>/` (local) and regenerates `docs/eval/report.md`: per-pillar tables (median, min–max, `pass^k`), baseline-vs-current deltas, competitor comparison where installed, exact binary versions and host facts, and an explicit unverified/skipped list. Failure attribution uses taxonomy names (e.g. `shed-misreported`, `rss-growth`, `signal-no-restore`, `cancelled-on-natural-end`).

## Non-goals

- No production-code changes from eval findings without a separate ticket per defect.
- No LLM judging (all criteria are deterministic).
- No tuning against held-out scenario variants.
