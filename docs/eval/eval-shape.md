# Eval Shape — implementation plan for the 0.1.2 vs 0.1.3 A/B eval

- **Status:** Proposed 2026-12-12 alongside `eval-card-0.1.2-vs-0.1.3.md`. Implementation starts only after lead sign-off of the card.
- **Card:** `docs/eval/eval-card-0.1.2-vs-0.1.3.md` (pillars, thresholds, statistics).

## Harness shape

```text
eval/
  run_eval.sh            # orchestrator: sequential, isolated, resumable per task
  target/                # harness-owned HTTP target (fixed routes, deterministic)
  tasks/                 # one manifest per task: binary args, oracle, grader
  results/<timestamp>/   # raw per-trial JSON + logs (never committed wholesale)
  report.md              # generated per-pillar A/B tables (committed)
```

Rules:

- One task = one binary invocation shape (side A or B) against an oracle expectation. Trials are isolated: fresh port, fresh temp directory, fresh target state.
- Run order alternates A/B per trial index to cancel host drift. Never run two load processes concurrently.
- Every run records: wall time, exit code, stdout/stderr, summary JSON, peak RSS sample series, offered vs completed counts.
- Release binaries only. Warmup invocation per task is discarded before trials.

## Task matrix (each maps to the card pillars)

| ID | Pillar | Task | Oracle / grader |
|---|---|---|---|
| T1 | Accuracy | Fixed 100 ms target, `--rate 200 -d 10` | p50/p99 service time within ±10% of 100 ms; completed == scheduled (no shed) |
| T2 | Accuracy | Chunked (no content-length) responses with known byte total | Reported bytes == exact streamed total |
| T3 | Accuracy | Error-mix target (known 200/429/500 proportions) | Status counts within binomial tolerance; success+error never double-counted |
| T4 | Accuracy | Templated headers/body (`uuid`, `random_int`, `random_line`) | Target-side capture: every request well-formed, values vary as templated |
| T5 | Saturation | Offered rate above target capacity (slow target) | `dropped_scheduled > 0`, `measurement_valid=false`; exit code recorded per side |
| T6 | Saturation | Closed-loop saturation (users > target capacity) | No queue growth; counts reconcile; validity signal present |
| T7 | Ceiling | Ramp offered RPS in steps until shed begins | Self-saturation ceiling per side, static vs templated request shapes |
| T8 | Memory | Fixed concurrency, 10k vs 200k requests | Peak RSS flat within ±10% |
| T9 | Memory | Concurrency ladder (8 / 64 / 256) against 8 MB bodies | RSS/concurrency curve per side |
| T10 | Safety | Infinite-stream target | Run ends by drain cap with recorded failure, fast; no 30 s pin; socket dropped |
| T11 | Safety | SIGINT then SIGTERM mid-run (headless + pty TUI) | Drain completes, exit 130, terminal restored (pty probe) |
| T12 | Safety | Invalid configs (`--rate 0`, unknown TOML key, blank command, oversize durations) | Exit 2, message names the field, no summary emitted |
| T13 | Report | `--out` run → `report -i` on new CSV and on a legacy 17-column fixture | Report totals == summary counters; both layouts parse by header name |
| T14 | Cancellation | Cancel during low-RPS ramp (0.05 RPS region) | Run returns in well under one schedule period |

## Graders

Tier 1 deterministic only: exit codes, parsed JSON fields, CSV/report agreement, target-side request capture, `/proc` RSS samples, wall-clock bounds. Each task grader emits `PASS`/`FAIL` per trial plus the measured values. Failures are attributed to a named taxonomy class (e.g. `shed-misreported`, `rss-growth`, `signal-no-restore`), never generic failure text.

## Reporting

Per pillar per side: median, min–max, `pass^k` over k=5, and the A/B delta with the raw numbers. Contract differences (exit codes, schema, drain behaviour) are reported as named deltas, not folded into a score. The committed artifact is `eval/report.md` plus a pointer from `docs/work_log.md`; raw trial JSON stays local by default.

## Execution order after sign-off

1. Build harness target + T1/T2/T5 smoke tasks; verify side A reproduces known 0.1.2 behaviour (sanity that the harness measures the right thing).
2. Full matrix at k=5, sequential, alternating sides.
3. Synthesis pass: failure taxonomy from actual traces (open → axial coding), then final report.
4. Held-out tasks (variants not used during harness debugging) run once for the committed numbers.

## Explicit non-goals

- No LLM judge (no criterion needs one).
- No production-code changes from eval findings without a separate ticket per defect.
- No concurrent run pairs, no shared target state between trials, no tuning against held-out tasks.
