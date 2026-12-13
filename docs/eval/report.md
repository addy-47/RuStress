# Eval Report — Final pre-publish campaign (2026-12-13, HEAD `03a83f8`)

## Campaign identity

- Date: 2026-12-13 (host local time +0530). Final pre-publish campaign. Grader slope bound is one-sided per `docs/eval/eval-card.md` as amended in `cd3407a` and implemented in `e87fe73`. Nothing was loosened by this campaign: the +10% growth bound and the 98,304 KiB plateau bound are unchanged; only the direction of the growth comparison is one-sided (high-leg median ≤ low-leg median × 1.10).
- HEAD measured: `03a83f85e18bc77de8cd7ab4b53bb16bbed58c9a` (`docs: RUSTRESS_THEME + NO_COLOR theme precedence (ticket 09 follow-up)`). Product binary code at this HEAD = `8fc7f72` (TUI theme) + `e87fe73` (one-sided grader); `cd3407a` and HEAD itself are docs-only.
- Current binary: `target/release/rustress` — `rustress 0.1.3`. Rebuild before measuring: `PATH=/tmp/opencode/shim:$PATH ./scripts/safe-cargo.sh build --release` exit 0 (`Finished ... in 0.07s`, already current); binary mtime `2026-12-13 15:16:18 +0530` (fresh, ~1 min before the campaign commands); `--version` prints `rustress 0.1.3`, exit 0.
- Baseline binary: `/tmp/rustress-012/target/release/rustress` — `rustress 0.1.2`, verified `--version` exit 0; reused, not rebuilt (present).
- Smoke baseline defaults to `/tmp/opencode/r012/bin/rustress` per harness (see verbatim smoke table header).
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic. Generator pinned via taskset to CPU 31 (last CPU). Oracle pinned via `sched_setaffinity` on its dedicated serving thread to CPU 30 (requested CPU 30; distinct from generator pin); per-trial actual pin recorded on each oracle snapshot in the raw JSONL.
- Method: sequential runs, one discarded warmup per scenario and side, alternating side order per trial. Full uses harness defaults (split `all`).
- No code was edited for this campaign. No grader or threshold was loosened. Nothing was published or tagged. Whitelist: `docs/eval/**` only.
- Concurrent-tree note (honest contamination check): a concurrent agent's TUI revamp landed in this shared tree during the campaign: commits `420392d`…`98d8ba8` (2026-12-13 15:30:42–15:36:52 +0530, phases 2–5 + docs) during the full window, plus still-uncommitted edits to `src/tui/app.rs`, `src/tui/commands.rs`, `src/tui/dialogs.rs`, `src/tui/theme.rs` (mtimes 15:39–15:40 +0530, still being written at report commit time). The measured release binary was built at 15:16 +0530 from `03a83f8` before any of that, and the eval harness does not rebuild `target/release/rustress` during a tier, so the smoke/full measurements are the `03a83f8` build (product code `8fc7f72` + `e87fe73`). The hot-path bench recompiled at ~15:39–15:40 +0530 and may include concurrent edits; the measured hot-path stages (PreparedRequest/Template/RunStats/wire) are not in those files. Those files/commits are not this campaign's and were never edited, stashed, reverted, or committed by this agent — except that this report commit necessarily sits on top of `98d8ba8` in the shared tree. Consequence: HEAD at dry-run time is no longer `03a83f8`, and the tree was not clean; see Release checks. The full PASS below is decisive for the measured `03a83f8` binary, not for the later concurrent TUI commits, which this campaign did not measure.

## Commands, exits, and ship-gate verdicts

All cargo commands run after `PATH=/tmp/opencode/shim:$PATH`, sequentially, each as a separate command.

| # | Command | Exit | Verdict |
|---|---|---|---|
| 0 | `./scripts/safe-cargo.sh build --release` | 0 | `rustress 0.1.3` confirmed |
| 0b | `/tmp/rustress-012/target/release/rustress --version` | 0 | `rustress 0.1.2` confirmed (reused, not rebuilt) |
| 1 | `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke` | 0 | Smoke ship verdict PASS (current side) |
| 2 | `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress` | 0 | Full ship verdict **PASS** (current side) — verbatim below |
| 3 | compare tier | — | Not rerun per campaign instruction (see Unverified) |
| 4 | `./scripts/safe-cargo.sh bench --bench hot_path_bench` | 0 | All allocation ceilings held (see below) |
| 5 | `curl -s -A rustress-ci https://crates.io/api/v1/crates/rustress/0.1.3 -w %{http_code}` | see Release checks | HTTP 404, no publish |
| 6 | `./scripts/safe-cargo.sh publish --dry-run` (plain) | see Release checks | Run after committing this report; result recorded below |

## Ship-gate outcome (measured, verbatim causes)

- Smoke: PASS, exit 0. Raw trials: `target/eval/20261213-094759/trials.jsonl` (12 recorded trials). Verbatim: `Ship verdict (current side): PASS`.
- Full: **PASS**, exit 0. Raw trials: `target/eval/20261213-094931/trials.jsonl` (230 recorded trials). Verbatim ship lines:
  - `PASS: rss-slope — post-plateau (ring capacity 50000 entries): median VmHWM low 47412 KiB -> high 36732 KiB (-22.5%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok)`
  - `Ship verdict (current side): PASS`
- Slope pair verdicts verbatim (both sides):
  - Current: `PASS: rss-slope-current (post-plateau (ring capacity 50000 entries): median VmHWM low 47412 KiB -> high 36732 KiB (-22.5%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))`
  - Baseline (not the ship gate, recorded for context): `FAIL: rss-slope-baseline (post-plateau (ring capacity 50000 entries): median VmHWM low 43636 KiB -> high 51900 KiB (+18.9%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))`
  - The one-sided bound still fails real growth: the baseline pair at +18.9% FAILs it. The absolute plateau bound (98,304 KiB) passes on both current legs and both baseline legs. Per-trial current VmHWM KiB (peak RSS): S19 low 48904, 49484, 47092, 46196, 47412 (median 47412) vs S20 high 36732, 37560, 32456, 56712, 27268 (median 36732). Per-trial baseline: S19 low 47788, 43248, 43636, 44028, 40644 (median 43636) vs S20 high 51840, 52216, 52756, 51708, 51900 (median 51900).
- S14 (noise-noop-20k): **PASS 5/5, zero-shed**. Verbatim: `PASS: noise-floor S14 noise-noop-20k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor`. Current S14 per-trial: 59999/59997/59998/59979/59986 requests, dropped=0, exit 0 on all five (median 59997). Baseline still sheds (794/810/970/923/998 dropped, exit 0 misreported) but baseline is not the ship gate.
- Plateau pair: `PASS: host-bound S19 rss-slope-low-60k — pass^k 5/5 (95% CI [57%, 100%])` and `PASS: host-bound S20 rss-slope-high-200k — pass^k 5/5 (95% CI [57%, 100%])`.

## Delta vs prior campaign BLOCK (HEAD `e26a09a`, report `720c505`)

Prior full BLOCK causes, verbatim numbers: slope current `46200 KiB -> 27152 KiB (-41.2%, bound ±10%)` FAIL on the symmetric bound (plateau bound ok/ok); slope baseline `41948 KiB -> 52064 KiB (+24.1%, bound ±10%)` FAIL. S14 already PASS 5/5 zero-shed in that campaign (current per-trial 59999/59985/59996/59979/59979, dropped=0). The campaign before that (`d0c0ecc`) had S14 0/5 shedding 797–960/trial and retired pre-plateau slope `14328 KiB -> 46792 KiB (+226.6%, bound ±10%)`.

| Prior BLOCK cause | Prior (e26a09a) | Now (03a83f8) | Status |
|---|---|---|---|
| S14 noise-noop-20k current | 5/5, dropped=0 all trials | 5/5, dropped=0 all trials | Still PASS |
| Slope bound direction | symmetric ±10% (shrinkage -41.2% FAIL) | one-sided +10% growth per card (`cd3407a`/`e87fe73`); plateau bound unchanged | Card amendment, not a campaign loosening |
| Slope current | 46200 -> 27152 KiB (-41.2%) FAIL | 47412 -> 36732 KiB (-22.5%) PASS; plateau ok/ok | Decisive gate PASS |
| Slope baseline | +24.1% FAIL (symmetric) | +18.9% FAIL (one-sided growth) | Context only; growth still fails |

## Hot-path bench (step 5)

Command: `./scripts/safe-cargo.sh bench --bench hot_path_bench`. Exit 0.

| Stage | ns/op | allocs/op | Ceiling | Within ceiling |
|---|---|---|---|---|
| PreparedRequest::new (static) | 37.3 | 2.00 | - | — |
| PreparedRequest::build (static) | 319.2 | 3.00 | 24 | yes |
| PreparedRequest::build (templated) | 650.8 | 12.00 | 32 | yes |
| TemplateEngine::execute_str | 858.7 | 14.00 | 32 | yes |
| wire: request -> headers | 22100.6 | - | - | — |
| wire: drain body to EOF | 204.2 | - | - | — |
| RunStats::record (200, no body) | 47.8 | 2.00 | 3 | yes |

Small-body wire: 128000 bytes over 2000 requests. Large-body transfer: 1600.00 MiB in 0.291s = 5489.5 MiB/s sequential.
Caveat: this bench recompiled at ~15:39–15:40 local, contemporaneous with the unrelated concurrent `src/tui/*` edits noted above; those edits do not touch the measured hot-path stages (PreparedRequest/Template/RunStats/wire), but the bench binary is not proven to be the pristine `03a83f8` build. Recorded honestly, not hidden.

## Release checks (no publish)

- crates.io version 0.1.3: HTTP 404. Body: `{"errors":[{"detail":"crate `rustress` does not have a version `0.1.3`"}]}` (checked with `-A rustress-ci`). Version decision unchanged: keep `0.1.3` (not published). Nothing was published or tagged.
- Packaging note vs prior campaign: `Cargo.toml` `exclude` now includes `/.scratch` (verified by grep this campaign), so the tracked colon filenames under `.scratch/phase1-hardening/issues/` are excluded from the package. This campaign did not verify that fix beyond the grep; the dry-run below is the packaging evidence.
- Plain dry-run (run after committing this report, report commit `2b5ab62` on parent `98d8ba8`): `PATH=/tmp/opencode/shim:$PATH ./scripts/safe-cargo.sh publish --dry-run` — exit **101**. Verbatim cause: `error: 5 files in the working directory contain changes that were not yet committed into git:` followed by `src/tui/app.rs`, `src/tui/commands.rs`, `src/tui/dialogs.rs`, `src/tui/theme.rs`, `src/tui/views/runner.rs` — the concurrent agent's uncommitted TUI files (see Campaign identity), not this ticket's files (`docs/eval/report.md` was committed before the dry-run). No `--allow-dirty` publish was run. So the tree was not clean at dry-run time despite the report commit, and HEAD at dry-run time (`98d8ba8` + this report) is past the measured `03a83f8`. Packaging otherwise unproven by this dry-run: it stopped at the dirty-tree check before packaging. Publish remains blocked until the concurrent TUI work is committed/finished and the current HEAD is re-measured (release rebuild + smoke/full) — this campaign's PASS covers the measured `03a83f8` binary only.

## Unverified and skipped (plain list)

- No compare rerun: per campaign instruction, no compare tier was run. The prior compare on the same scheduler/product code (`target/eval/20261213-093359/trials.jsonl`, HEAD `e26a09a`, exit 0, exploratory never-gating) stands as the competitor record. Between `e26a09a` and `03a83f8` the product-path change is the TUI theme (`8fc7f72`, not a headless hot-path stage), the grader change `e87fe73`, and docs; competitor scenarios were not re-measured against the themed TUI.
- S18 ceiling-https: `skipped-unverified` in full (both sides). The harness has no TLS oracle.
- S23/S25 baseline trials record `parse-failed` statuses in the raw JSONL (baseline side, not the ship gate; current side passes). Read per-trial detail before citing S23/S25 baseline.
- Oracle limitations: the oracle serving thread is pinned to CPU 30, but harness/oracle process threads beyond that dedicated serving thread, the OS, and competitor processes are not otherwise isolated. Oracle `/infinite` and `/chunked` stream bytes are not counted server-side (handler returns first) — as stated in the harness tables below.
- Concurrent TUI revamp commits `420392d`…`98d8ba8` and uncommitted `src/tui/*` edits (see Campaign identity): their content, correctness, and measured behaviour are unverified by this campaign; they are not this campaign's work. They moved HEAD past `03a83f8` during the campaign and affect tree cleanliness/code identity for the dry-run. A publish decision on HEAD after `03a83f8` needs a measurement of that code (at minimum a release rebuild + smoke/full rerun) by the owning agent/orchestrator.
- Publish dry-run and crates.io status: see Release checks above.

## Superseded prior campaign summary

The prior campaign report (HEAD `e26a09a`, committed `720c505`; smoke `20261213-091257` PASS, full `20261213-091429` BLOCK exit 1 on slope -41.2% under the then-symmetric ±10% bound with S14 PASS 5/5 zero-shed, compare `20261213-093359` exit 0 exploratory, hot-path ceilings held, plain dry-run exit 101 on then-dirty concurrent `src/cli/args.rs`+`src/tui/*` edits, crates.io 0.1.3 HTTP 404) is superseded by the verbatim tables below and remains in git history. Its full verbatim tables are not repeated here; the delta table above carries its decisive numbers.

## Fresh measured tables

The two sections below are verbatim harness output. Each run overwrote `docs/eval/report.md`; this agent preserved each output before the next run and assembled this file from those copies. Every number traces to the cited `trials.jsonl`.

### Smoke tier (exit 0, ship PASS)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke`
Raw trials: `target/eval/20261213-094759/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `smoke` split `all` (k=1, 12 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 31 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Baseline: `/tmp/opencode/r012/bin/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-094759/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 300 | 51.3 | 52.0 | 52.1 | 52.1..52.1 | 8176 | 101.0 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 300 | 51.2 | 52.0 | 52.2 | 52.2..52.2 | 10996 | 100.0 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 7676 | 66.7 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 10920 | 83.3 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.2 | 1.4 | 1.6 | 1.6..1.6 | 7676 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.2 | 1.4 | 1.6 | 1.6..1.6 | 10796 | 100.0 | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 1263 | 6.4 | 444.2 | 501.5 | 501.5..501.5 | 9232 | 40.3 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 1302 | 6.3 | 6.8 | 501.8 | 501.8..501.8 | 12116 | 46.1 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S04 infinite-stream-abort (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 150 | 1516.5 | 2001.9 | 2001.9 | 2001.9..2001.9 | 11408 | — | cancelled-on-natural-end, drain-cap-exceeded |
| S04 infinite-stream-abort (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 150 | 2001.9 | 2001.9 | 2001.9 | 2001.9..2001.9 | 15176 | — | — |
| S06 pty-signal-restore (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | — | — | — | — | — | — | — | signal-no-restore, tool-status |
| S06 pty-signal-restore (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 40 | 1.3 | 1.4 | 1.5 | 1.5..1.5 | — | — | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 +0.2% (52.1 -> 52.2) | CPU µs/succ -1.0% (101.0 -> 100.0) | peak RSS KiB +34.5% (8176.0 -> 10996.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +0.0% (0.3 -> 0.3) | CPU µs/succ +25.0% (66.7 -> 83.3) | peak RSS KiB +42.3% (7676.0 -> 10920.0)
- S03 stall-saturation-honesty: requests +3.1% (1263.0 -> 1302.0) | p99 +0.1% (501.5 -> 501.8) | CPU µs/succ +14.3% (40.3 -> 46.1) | peak RSS KiB +31.2% (9232.0 -> 12116.0)
- S04 infinite-stream-abort: requests +0.0% (150.0 -> 150.0) | p99 +0.0% (2001.9 -> 2001.9) | CPU µs/succ — | peak RSS KiB +33.0% (11408.0 -> 15176.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +0.6% (1.6 -> 1.6) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +40.6% (7676.0 -> 10796.0)
- S06 pty-signal-restore: requests — | p99 — | CPU µs/succ — | peak RSS KiB —

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 1/1 (95% CI [21%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S02 sized4096-capture — pass^k 1/1 (95% CI [21%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: safety/report S03 stall-saturation-honesty — pass^k 1/1 (95% CI [21%, 100%]); contract requires every current trial to pass
- PASS: safety/report S04 infinite-stream-abort — pass^k 1/1 (95% CI [21%, 100%]); contract requires every current trial to pass
- PASS: safety/report S05 report-roundtrip — pass^k 1/1 (95% CI [21%, 100%]); contract requires every current trial to pass
- PASS: safety/report S06 pty-signal-restore — pass^k 1/1 (95% CI [21%, 100%]); contract requires every current trial to pass
- PASS: no-fake-cancelled — no current trial carries cancelled-on-natural-end
- Ship verdict (current side): PASS

## Competitors

- None requested in this tier.

## Unverified / skipped

- S06 PTY probe runs the real TUI (no --quiet) under script(1) with SIGINT to the binary pid; grader requires alternate-screen entry, exit 130, and termios restore
- Oracle serving thread pinned to CPU 30 via sched_setaffinity (dedicated thread, distinct from the generator pin); pin recorded per trial on the oracle snapshot.
- Held-out split: no held-out scenarios in this tier.
- S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run.
- Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 444.16ms vs oracle 6.44ms (tol max(5%, 2ms))
- S04 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S04 baseline infinite-bytes-capped [drain-cap-exceeded] FAIL: bytes=None requests=Some(150) per-request cap 8388608B (MAX_DRAINED_BODY_BYTES)
- S06 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S06 baseline pty-signal-restore [signal-no-restore] FAIL: tui_entered=Some(true) terminal_restored=Some(false) exit=Some(130) timed_out=false wall=9.1s

### Full tier (exit 0, ship PASS)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress`
Raw trials: `target/eval/20261213-094931/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `full` split `all` (k=5, 230 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 31 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Baseline: `/tmp/rustress-012/target/release/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-094931/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 300 | 51.2 | 51.9 | 52.2 | 52.1..52.2 | 8224 | 101.0 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 300 | 51.2 | 51.9 | 52.1 | 52.0..52.2 | 11012 | 100.0 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 7820 | 100.0 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 10868 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.2 | 1.4 | 1.5 | 1.4..1.8 | 7652 | 50.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.2 | 1.4 | 1.5 | 1.4..1.7 | 10712 | 100.0 | — |
| S10 bimodal-tail (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.4 | 50.3 | 51.9 | 51.9..52.0 | 9056 | 42.5 | — |
| S10 bimodal-tail (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.4 | 50.2 | 51.9 | 51.8..51.9 | 12036 | 42.5 | — |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 5 | 1/5 | 1.00 | [4%, 62%] | 1960 | 51.3 | 52.0 | 52.3 | 52.2..52.3 | 9144 | 20.6 | cancelled-on-natural-end, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1960 | 51.3 | 52.1 | 52.4 | 52.3..54.1 | 11976 | 25.5 | — |
| S25 users-thinktime-noop (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 20 | — | missing-counts, missing-failures, missing-percentile, missing-queue-wait, tool-status |
| S25 users-thinktime-noop (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 490 | 1.2 | 1.4 | 1.6 | 1.5..1.7 | 11208 | 20.4 | — |
| S26 users-templated-header (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 26415 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 14848 | 13.8 | — |
| S26 users-templated-header (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 27805 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 18108 | 13.4 | — |
| S27 big-bytes-rehearsal (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 60 | 1.8 | 2.0 | 2.1 | 2.0..2.1 | 9588 | 833.3 | missing-bytes |
| S27 big-bytes-rehearsal (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 60 | 1.8 | 2.0 | 2.1 | 2.0..2.6 | 12724 | 1000.0 | — |
| S28 heldout-flat50-250rps (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1000 | 51.2 | 51.8 | 52.0 | 52.0..52.1 | 8528 | 50.4 | cancelled-on-natural-end, failures-present |
| S28 heldout-flat50-250rps (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1000 | 51.2 | 51.8 | 52.1 | 52.0..52.1 | 11828 | 50.0 | — |
| S29 heldout-sized2048 (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 7856 | 100.0 | missing-bytes |
| S29 heldout-sized2048 (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 10708 | 100.0 | — |

## Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 8592 | 16.7 | — |
| S12 noise-noop-1k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11636 | 16.7 | — |
| S13 noise-noop-5k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14997 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 12240 | 15.3 | — |
| S13 noise-noop-5k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14998 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 14780 | 14.7 | — |
| S14 noise-noop-20k (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59077 | 1.4 | 1.5 | 1.6 | 1.6..1.6 | 46480 | 14.1 | shed-at-noise-floor, shed-misreported |
| S14 noise-noop-20k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59997 | 1.4 | 1.6 | 2.0 | 2.0..2.6 | 57584 | 13.5 | — |

## Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59121 | 1.5 | 1.6 | 1.7 | 1.6..2.1 | 46660 | 14.0 | ceiling-shortfall, shed-at-ceiling, shed-misreported |
| S15 ceiling-64b (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59986 | 1.5 | 1.6 | 2.1 | 2.0..2.3 | 58320 | 13.5 | — |
| S16 ceiling-4kb (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14996 | 0.0 | 0.1 | 0.2 | 0.1..0.7 | 12272 | 16.7 | — |
| S16 ceiling-4kb (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14997 | 0.0 | 0.1 | 0.2 | 0.1..0.6 | 15100 | 16.0 | — |
| S17 ceiling-templated-5mib-body (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 3.3 | 19.8 | 54.7 | 46.1..57.6 | 217532 | 2931.9 | failures-present |
| S17 ceiling-templated-5mib-body (CUJ-2) | current | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 1.3 | 1.3 | 1.4 | 1.4..1.6 | 41748 | 386.6 | failures-present |
| S18 ceiling-https (CUJ-1) | baseline | 0 | skipped | — | — | — | — | — | — | — | — | — | — |
| S18 ceiling-https (CUJ-1) | current | 0 | skipped | — | — | — | — | — | — | — | — | — | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1262 | 6.4 | 445.2 | 501.5 | 501.2..501.5 | 9120 | 48.4 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1302 | 6.4 | 6.9 | 501.8 | 501.5..501.8 | 12176 | 46.1 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-60k (CUJ-3) | baseline | 5 | 4/5 | 1.00 | [38%, 96%] | 59994 | 1.2 | 1.3 | 1.4 | 1.3..4.1 | 43636 | 14.5 | shed-misreported |
| S19 rss-slope-low-60k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59993 | 1.2 | 1.3 | 1.3 | 1.3..1.4 | 47412 | 13.8 | — |
| S20 rss-slope-high-200k (CUJ-3) | baseline | 5 | 4/5 | 1.00 | [38%, 96%] | 199995 | 1.2 | 1.3 | 1.3 | 1.3..1.4 | 51900 | 13.8 | shed-misreported |
| S20 rss-slope-high-200k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 199993 | 1.2 | 1.3 | 2.2 | 1.3..2.5 | 36732 | 13.8 | — |
| S21 concurrency-big-rss (CUJ-4) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.8 | 2.0 | 2.2 | 2.1..4.0 | 9860 | 866.7 | — |
| S21 concurrency-big-rss (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.8 | 2.0 | 2.3 | 2.1..5.5 | 12532 | 866.7 | — |
| S22 fd-highwater-200users (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 272459 | 2.2 | 2.2 | 2.2 | 2.2..2.2 | 59272 | 11.0 | — |
| S22 fd-highwater-200users (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 273292 | 2.2 | 2.2 | 2.2 | 2.2..2.2 | 59560 | 10.9 | — |
| S23 low-rps-cancel (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 7324 | — | cancel-slow, missing-exit, tool-status |
| S23 low-rps-cancel (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 2 | 1.1 | 51.3 | 51.3 | 51.3..51.3 | 10424 | 0.0 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 -0.1% (52.2 -> 52.1) | CPU µs/succ -1.0% (101.0 -> 100.0) | peak RSS KiB +33.9% (8224.0 -> 11012.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +0.8% (0.3 -> 0.3) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +39.0% (7820.0 -> 10868.0)
- S03 stall-saturation-honesty: requests +3.2% (1262.0 -> 1302.0) | p99 +0.1% (501.5 -> 501.8) | CPU µs/succ -4.8% (48.4 -> 46.1) | peak RSS KiB +33.5% (9120.0 -> 12176.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +6.0% (1.5 -> 1.5) | CPU µs/succ +100.0% (50.0 -> 100.0) | peak RSS KiB +40.0% (7652.0 -> 10712.0)
- S10 bimodal-tail: requests +0.0% (4000.0 -> 4000.0) | p99 -0.1% (51.9 -> 51.9) | CPU µs/succ +0.0% (42.5 -> 42.5) | peak RSS KiB +32.9% (9056.0 -> 12036.0)
- S12 noise-noop-1k: requests +0.0% (3000.0 -> 3000.0) | p99 +0.0% (1.1 -> 1.1) | CPU µs/succ +0.0% (16.7 -> 16.7) | peak RSS KiB +35.4% (8592.0 -> 11636.0)
- S13 noise-noop-5k: requests +0.0% (14997.0 -> 14998.0) | p99 -0.7% (1.2 -> 1.2) | CPU µs/succ -4.3% (15.3 -> 14.7) | peak RSS KiB +20.8% (12240.0 -> 14780.0)
- S14 noise-noop-20k: requests +1.6% (59077.0 -> 59997.0) | p99 +27.0% (1.6 -> 2.0) | CPU µs/succ -4.0% (14.1 -> 13.5) | peak RSS KiB +23.9% (46480.0 -> 57584.0)
- S15 ceiling-64b: requests +1.5% (59121.0 -> 59986.0) | p99 +25.1% (1.7 -> 2.1) | CPU µs/succ -3.7% (14.0 -> 13.5) | peak RSS KiB +25.0% (46660.0 -> 58320.0)
- S16 ceiling-4kb: requests +0.0% (14996.0 -> 14997.0) | p99 -8.5% (0.2 -> 0.2) | CPU µs/succ -4.0% (16.7 -> 16.0) | peak RSS KiB +23.0% (12272.0 -> 15100.0)
- S17 ceiling-templated-5mib-body: requests +0.0% (600.0 -> 600.0) | p99 -97.5% (54.7 -> 1.4) | CPU µs/succ -86.8% (2931.9 -> 386.6) | peak RSS KiB -80.8% (217532.0 -> 41748.0)
- S18 ceiling-https: requests — | p99 — | CPU µs/succ — | peak RSS KiB —
- S19 rss-slope-low-60k: requests -0.0% (59994.0 -> 59993.0) | p99 -6.6% (1.4 -> 1.3) | CPU µs/succ -4.6% (14.5 -> 13.8) | peak RSS KiB +8.7% (43636.0 -> 47412.0)
- S20 rss-slope-high-200k: requests -0.0% (199995.0 -> 199993.0) | p99 +65.8% (1.3 -> 2.2) | CPU µs/succ +0.4% (13.8 -> 13.8) | peak RSS KiB -29.2% (51900.0 -> 36732.0)
- S21 concurrency-big-rss: requests +0.0% (150.0 -> 150.0) | p99 +5.7% (2.2 -> 2.3) | CPU µs/succ +0.0% (866.7 -> 866.7) | peak RSS KiB +27.1% (9860.0 -> 12532.0)
- S22 fd-highwater-200users: requests +0.3% (272459.0 -> 273292.0) | p99 -0.1% (2.2 -> 2.2) | CPU µs/succ -0.5% (11.0 -> 10.9) | peak RSS KiB +0.5% (59272.0 -> 59560.0)
- S23 low-rps-cancel: requests — | p99 — | CPU µs/succ — | peak RSS KiB +42.3% (7324.0 -> 10424.0)
- S24 users-flat50-accuracy: requests +0.0% (1960.0 -> 1960.0) | p99 +0.3% (52.3 -> 52.4) | CPU µs/succ +23.7% (20.6 -> 25.5) | peak RSS KiB +31.0% (9144.0 -> 11976.0)
- S25 users-thinktime-noop: requests — | p99 — | CPU µs/succ — | peak RSS KiB +55940.0% (20.0 -> 11208.0)
- S26 users-templated-header: requests +5.3% (26415.0 -> 27805.0) | p99 -0.2% (1.2 -> 1.2) | CPU µs/succ -2.7% (13.8 -> 13.4) | peak RSS KiB +22.0% (14848.0 -> 18108.0)
- S27 big-bytes-rehearsal: requests +0.0% (60.0 -> 60.0) | p99 +0.2% (2.1 -> 2.1) | CPU µs/succ +20.0% (833.3 -> 1000.0) | peak RSS KiB +32.7% (9588.0 -> 12724.0)
- S28 heldout-flat50-250rps: requests +0.0% (1000.0 -> 1000.0) | p99 +0.1% (52.0 -> 52.1) | CPU µs/succ -0.7% (50.4 -> 50.0) | peak RSS KiB +38.7% (8528.0 -> 11828.0)
- S29 heldout-sized2048: requests +0.0% (600.0 -> 600.0) | p99 -0.4% (0.3 -> 0.3) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +36.3% (7856.0 -> 10708.0)

## Memory slope pair verdicts (S19 60k vs S20 200k at 10k/s, post-plateau one-sided +10% growth (high <= low x1.10) and plateau bound 98304 KiB)

- FAIL: rss-slope-baseline (post-plateau (ring capacity 50000 entries): median VmHWM low 43636 KiB -> high 51900 KiB (+18.9%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))
- PASS: rss-slope-current (post-plateau (ring capacity 50000 entries): median VmHWM low 47412 KiB -> high 36732 KiB (-22.5%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S02 sized4096-capture — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: safety/report S03 stall-saturation-honesty — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: safety/report S05 report-roundtrip — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: accuracy S10 bimodal-tail — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: noise-floor S12 noise-noop-1k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: noise-floor S13 noise-noop-5k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: noise-floor S14 noise-noop-20k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: ceiling-vs-baseline S15 ceiling-64b — median completed current 59986 vs baseline 59121 (within-noise floor 99%); zero-shed detail in pillar table
- PASS: ceiling-vs-baseline S16 ceiling-4kb — median completed current 14997 vs baseline 14996 (within-noise floor 99%); zero-shed detail in pillar table
- PASS: ceiling-vs-baseline S17 ceiling-templated-5mib-body — median completed current 600 vs baseline 600 (within-noise floor 99%); zero-shed detail in pillar table
- NOT-EVALUATED: ceiling-vs-baseline S18 ceiling-https — not evaluated (no baseline+current pair in this tier)
- PASS: host-bound S19 rss-slope-low-60k — pass^k 5/5 (95% CI [57%, 100%])
- PASS: host-bound S20 rss-slope-high-200k — pass^k 5/5 (95% CI [57%, 100%])
- PASS: host-bound S21 concurrency-big-rss — pass^k 5/5 (95% CI [57%, 100%])
- PASS: host-bound S22 fd-highwater-200users — pass^k 5/5 (95% CI [57%, 100%])
- PASS: safety/report S23 low-rps-cancel — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: accuracy S24 users-flat50-accuracy — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S25 users-thinktime-noop — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S26 users-templated-header — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S27 big-bytes-rehearsal — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S28 heldout-flat50-250rps — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S29 heldout-sized2048 — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: no-fake-cancelled — no current trial carries cancelled-on-natural-end
- PASS: rss-slope — post-plateau (ring capacity 50000 entries): median VmHWM low 47412 KiB -> high 36732 KiB (-22.5%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok)
- Ship verdict (current side): PASS

## Competitors

- None requested in this tier.

## Unverified / skipped

- S18 baseline skipped-unverified: no TLS oracle in harness (S18 https ceiling unverified)
- S18 current skipped-unverified: no TLS oracle in harness (S18 https ceiling unverified)
- Oracle serving thread pinned to CPU 30 via sched_setaffinity (dedicated thread, distinct from the generator pin); pin recorded per trial on the oracle snapshot.
- Held-out scenarios in this run: S28, S29 (evaluate once; never tune against them).
- S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run.
- Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 445.18ms vs oracle 6.51ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 444.16ms vs oracle 6.50ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=339 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 445.95ms vs oracle 6.43ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 445.18ms vs oracle 6.51ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 445.44ms vs oracle 6.44ms (tol max(5%, 2ms))
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=794 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(794) valid=Some(false) exit=Some(0) requests=Some(59190) oracle=59190
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=810 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(810) valid=Some(false) exit=Some(0) requests=Some(59189) oracle=59189
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=970 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(970) valid=Some(false) exit=Some(0) requests=Some(59030) oracle=59030
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=923 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(923) valid=Some(false) exit=Some(0) requests=Some(59077) oracle=59077
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=998 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(998) valid=Some(false) exit=Some(0) requests=Some(58997) oracle=58997
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=784 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(784) valid=Some(false) exit=Some(0) requests=Some(59195)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59195) oracle=59195 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=828 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(828) valid=Some(false) exit=Some(0) requests=Some(59171)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59171) oracle=59171 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=1012 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(1012) valid=Some(false) exit=Some(0) requests=Some(58969)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(58969) oracle=58969 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=937 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(937) valid=Some(false) exit=Some(0) requests=Some(59060)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59060) oracle=59060 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=878 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(878) valid=Some(false) exit=Some(0) requests=Some(59121)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59121) oracle=59121 offered=60000 (tol 600)
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=18 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=34 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=4 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=12 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=33 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=16 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=36 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=27 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=19 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=31 on a clean scenario
- S19 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=130 but exit code 0
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=319 but exit code 0
- S23 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S23 baseline trial-exit-present [missing-exit] FAIL: exit=None
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +1s) timed_out=false
- S23 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S23 baseline trial-exit-present [missing-exit] FAIL: exit=None
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +1s) timed_out=false
- S23 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S23 baseline trial-exit-present [missing-exit] FAIL: exit=None
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +1s) timed_out=false
- S23 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S23 baseline trial-exit-present [missing-exit] FAIL: exit=None
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +1s) timed_out=false
- S23 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S23 baseline trial-exit-present [missing-exit] FAIL: exit=None
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +1s) timed_out=false
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=14 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=15 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S25 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S25 baseline trial-zero-failures [missing-failures] FAIL: tool reported no failure count
- S25 baseline flat-p50 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p95 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline count-vs-oracle [missing-counts] FAIL: tool reported no request count
- S25 baseline queue-wait-bound [missing-queue-wait] FAIL: rustress reported no avg queue wait
- S25 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S25 baseline trial-zero-failures [missing-failures] FAIL: tool reported no failure count
- S25 baseline flat-p50 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p95 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline count-vs-oracle [missing-counts] FAIL: tool reported no request count
- S25 baseline queue-wait-bound [missing-queue-wait] FAIL: rustress reported no avg queue wait
- S25 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S25 baseline trial-zero-failures [missing-failures] FAIL: tool reported no failure count
- S25 baseline flat-p50 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p95 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline count-vs-oracle [missing-counts] FAIL: tool reported no request count
- S25 baseline queue-wait-bound [missing-queue-wait] FAIL: rustress reported no avg queue wait
- S25 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S25 baseline trial-zero-failures [missing-failures] FAIL: tool reported no failure count
- S25 baseline flat-p50 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p95 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline count-vs-oracle [missing-counts] FAIL: tool reported no request count
- S25 baseline queue-wait-bound [missing-queue-wait] FAIL: rustress reported no avg queue wait
- S25 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S25 baseline trial-zero-failures [missing-failures] FAIL: tool reported no failure count
- S25 baseline flat-p50 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p95 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Nonems
- S25 baseline count-vs-oracle [missing-counts] FAIL: tool reported no request count
- S25 baseline queue-wait-bound [missing-queue-wait] FAIL: rustress reported no avg queue wait
- S27 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S27 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S27 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S27 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S27 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=8 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=8 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=8 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
