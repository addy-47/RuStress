# Eval Card — RuStress vs published baseline and competitors

- **Status:** Approved design (tech-lead review applied). Harness implementation follows `eval-shape.md`.
- **Method:** `create-eval` protocol. Deterministic graders only (Tier 1). No LLM judge: every criterion is code-verifiable.

## Systems under test

| Side | System | Identification |
|---|---|---|
| Baseline | Published `rustress 0.1.2` (crates.io) | `/tmp/opencode/r012/bin/rustress --version` |
| Current | Local `rustress` HEAD release binary | `target/release/rustress --version` |
| Competitors (compare tier, when installed) | `oha`, `vegeta`, `wrk2`, `k6` | `--version` recorded per run |
| Target | Harness-owned oracle server in `benches/eval/` | Server-side counters: accepted TCP connections, requests, arrival timestamps, bytes, statuses |

The target is never a system under test and never the evaluated binary's own dummy server.

## Critical user journeys in scope

CUJ-1 headless open-loop, CUJ-2 closed-loop users, CUJ-3 host-safe saturation, CUJ-4 rehearsal — `PRODUCT.md`.

## Anti-goals (must never happen on the current side)

- Silent queueing under saturation; a shed run reported valid.
- Memory growth with request count at fixed concurrency.
- Terminal left in raw mode after SIGINT/SIGTERM at any point.
- Reports whose totals disagree with their own summary counters.
- Panic, hang, or exit 0 on an invalid/failed run.
- Fake `cancelled` failures on natural duration expiry.

## Pillars (never blended into one score)

| # | Pillar | Core metrics |
|---|---|---|
| 1 | Measurement accuracy | Reported vs oracle p50/p95/p99 (flat ±2% or ±2 ms; bimodal ±5%), exact counts/bytes (incl. chunked), arrival-rate fidelity, TCP reuse ratio |
| 2 | Instrument noise floor | `/noop` 0 ms target at 1k/5k/20k RPS: reported p50/p99/max service time, avg queue wait |
| 3 | Throughput ceiling & CPU efficiency | Max zero-shed RPS across 64 B / 4 KB / templated-5 MiB / HTTPS profiles; CPU µs/request; RPS per core; Layer-1 microbench deltas |
| 4 | Saturation honesty | Periodic-stall target (500 ms every 2 s): true tail or honest drops; validity flag + exit 1 `pass^5` |
| 5 | Host & terminal safety | `VmHWM` leak slope, post-plateau (60k vs 200k; see Memory slope), concurrency RSS curve, FD high-water, infinite-stream abort < 2 s, PTY exit 130 + termios check |

## Error-analysis seed

Failure taxonomy from the Phase 1 audit (F-01–F-44, recorded in `docs/work_log.md`) and the tech-lead blocker review (cache reservation arithmetic, 2 KB capture allocation, natural-expiry cancellation, dashboard wedge, second-signal force-quit, TUI export wiring). Every task maps to a named class.

## Statistics and tiers

- `smoke` (~45 s, k=1): contracts + flat accuracy + 4 KB capture + saturation + infinite stream + PTY signal. Pre-merge gate.
- `full` (~6–10 min, k=5): all pillars, alternating sides, CPU pinning when available. Release/phase gate.
- `compare` (~5 min, k=3): shared subset against installed competitors.
- Report median, min–max, `pass^k`, `pass@k`, and a Wilson 95% CI for the per-trial pass rate per pillar. No bare averages. No blended score.
- Dev scenarios for harness debugging; held-out variants reported once (`--split heldout`; held-out scenarios never enter the smoke tier).

## Ship thresholds

- Safety and report contracts: `pass^5` on current side.
- Accuracy: counts/bytes exact; flat target p50/p99 ±2% or ±2 ms; bimodal ±5%.
- Natural completion: zero fake `cancelled` errors.
- Memory: post-plateau `VmHWM` growth 60k → 200k at most +10% (one-sided, see below), AND both slope medians at or under the absolute plateau bound of 96 MiB (98,304 KiB); FDs bounded by concurrency + pool. See the Memory slope definition below; the plateau bound is additional to the growth bound and never replaces it.

## Memory slope definition (post-plateau)

- Fixed ring cost: `RESULT_RING_CAPACITY = 50,000` entries (`src/core/constants.rs`). The retention ring fills at 50,000 requests, so RSS steps up once as it fills (~37 MB measured fixed step) and then plateaus. A 10k low leg measures below the plateau and grades that one-time fill step as if it were a leak. That pre-plateau pair is retired.
- Slope pair: low leg 60,000 requests (above the 50,000-entry ring capacity) vs high leg 200,000 requests, both at 10,000/s (6 s vs 20 s). Both legs sit post-plateau, so the growth bound grades retention growth with request count, not the fixed ring fill.
- Growth bound is one-sided: high-leg median ≤ low-leg median × 1.10. The percentage is unchanged from the retired symmetric bound; the direction is corrected because the graded invariant is non-growth of RSS with request count. Downward `VmHWM` variation cannot indicate unbounded retention, and measured same-config variance is allocator-dominated (final campaign S20 trials ranged 26,520–51,876 KiB for one binary; medians moved −41% low→high on current and +24% on baseline). A symmetric bound therefore grades allocator noise in both directions. Growth above +10% still fails, and the absolute plateau bound below still caps any early-leak-then-plateau shape.
- Absolute plateau bound: 96 MiB (98,304 KiB) on each leg's median `VmHWM`, and the same value as each leg's per-trial `MemoryRun` bound. Derivation: short-run base RSS (~14 MiB, the old 10k median) + the ~37 MB filled ring + allocator and concurrency headroom at 10k/s rounds to the pre-existing 96 MiB high-leg bound; measured post-fill medians in the ticket-06 campaign report were 46,792 KiB (current) and 50,540 KiB (baseline), about half the bound, so the bound keeps roughly 2x headroom over the measured plateau without loosening it. A run that leaks early and then plateaus within the +10% growth bound still fails this bound. RCA proved the plateau itself flat (200k → 600k requests at equal RSS); this pair checks the same property inside the harness.
- Ceiling/efficiency: reported as curves; current side must be ≥ baseline completed requests (within 1% noise) and CPU µs per *successful* request is the efficiency figure, or the delta is named with numbers. Competitor gaps are reported, not hidden. These thresholds are enforced by the harness ship gate (`benches/eval/report.rs`), which exits nonzero on smoke/full runs when a current-side contract fails.

## Measurement rules

- Peak RSS = kernel `VmHWM` (exact peak), with periodic `VmRSS` for slope; CPU from `/proc/<pid>/stat` utime+stime; open FDs from `/proc/<pid>/fd`.
- Generator pinned via `taskset` to the last CPU when available; otherwise the report states unpinned. Oracle pinned via `sched_setaffinity` on its dedicated serving thread to the second-to-last CPU, a set distinct from the generator pin, when the host has at least 2 CPUs. On a 1-CPU host (or when the affinity call fails) the oracle runs unpinned and the report states that limitation explicitly. The actual oracle pin (and the requested pin) is recorded per trial in the JSONL oracle snapshot and in the report header.
- Sequential runs only. Warmup discarded. Alternating side order per trial.
