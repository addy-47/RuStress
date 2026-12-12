# Eval Card — RuStress 0.1.2 (published) vs 0.1.3 (Phase 1 hardening)

- **Status:** Proposed 2026-12-12. Awaiting lead sign-off. No harness code exists yet.
- **Method:** `create-eval` protocol. Deterministic graders only (Tier 1). No LLM judge: every criterion below is code-verifiable.
- **Mode:** Regression + capability A/B comparison. `0.1.3` must not regress any pillar where `0.1.2` was correct, and must close the named defect classes where `0.1.2` was wrong.

## Systems under test

| Side | System | Identification |
|---|---|---|
| A (before) | Published `rustress 0.1.2` from crates.io | `cargo install rustress --version 0.1.2`; verified by `rustress --version` |
| B (after) | Local `0.1.3` release binary | `target/release/rustress` at the eval commit; verified by `--version` |
| Target | One harness-owned HTTP server, identical for both sides | Routes: `/fast`, `/slow100` (fixed 100 ms), `/error-mix`, `/big` (8 MB), `/chunked`, `/infinite` (never-ending stream) |

The target is never the system under test. Both binaries face the same target, the same host, the same sequential run order (A then B, alternating per trial to cancel drift).

## Critical user journeys in scope

CUJ-1 headless open-loop run, CUJ-2 closed-loop user simulation, CUJ-3 host-safe saturation, CUJ-4 self-test rehearsal — as stated in `PRODUCT.md`.

## Anti-goals (must never happen on side B)

- Silent queueing under saturation, or a shed run reported as valid.
- Memory growth with request count at fixed concurrency.
- Terminal left in raw mode after SIGINT/SIGTERM at any point.
- A report whose totals disagree with its own summary counters.
- Panic, hang, or exit 0 on an invalid/failed run.

## Pillars (never blended into one score)

| # | Pillar | Question |
|---|---|---|
| 1 | Measurement accuracy | Do reported counts, bytes, and percentiles match a known oracle? |
| 2 | Saturation honesty | When the generator sheds load, is the run flagged invalid and exits gated? |
| 3 | Throughput ceiling | What sustained RPS can the generator itself support before self-saturation, static vs templated? |
| 4 | Memory bound | Is peak RSS flat in request count at fixed concurrency? How does RSS scale with concurrency? |
| 5 | Safety contracts | Drain cap, signals, exit codes, config rejection — exact contract behaviour |
| 6 | Report contract | Schema-versioned summary, honest CSV, `report` round-trip agreement |

## Error-analysis seed

Stage 1 failure taxonomy is the audited defect list, not invention: `docs/0.1.2-spec-vs-rules-audit.md` (F-01–F-44) plus the five source-review bugs (low-RPS cancellation hang, `random_line` full-file clone, unconditional `ResultLog`, per-request header re-parse, contradictory pool help / dead headless loop). Every task below maps to a named class.

## Statistics

- k = 5 trials per task per side. Sequential execution only; warmup run discarded per task.
- Report per pillar: median, min–max, and `pass^k` (all 5 trials pass). No bare averages. No blended score.
- Dev split (tuning/inspection) vs held-out split (reported once, never tuned against).

## Proposed ship thresholds (for lead approval)

- Pillars 5 and 6 (safety/report contracts): `pass^5` = 5/5 on side B.
- Pillar 1: counts exact; bytes exact; p50/p99 within ±10% of oracle under no-shed conditions.
- Pillar 4: RSS growth from 10k → 200k requests at fixed concurrency within ±10% (noise band).
- Pillar 3: reported as a ceiling curve per side, not pass/fail. Side B must be ≥ side A at matched settings, or the regression is named with numbers.

## Open decisions for sign-off

1. Target fixture: harness-owned server (proposed) vs 0.1.3 dummy for both sides.
2. Load levels and total runtime budget (full matrix at k=5 is tens of minutes sequential).
3. RSS sampling from `/proc/<pid>/status` during runs.
4. Threshold values above, or lead-supplied replacements.
