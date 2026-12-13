# Eval Report — Ticket 06 rerun campaign (post Ticket 07/08, 2026-12-13)

## Campaign identity

- Date: 2026-12-13 (host local time +0530). Rerun after Ticket 07 (bounded permit wait, ADR-0008, spec gate `8f2e548`) and Ticket 08 (oracle pinning CPU30 + post-plateau slope 60k vs 200k, `431c2eb`).
- HEAD measured: `e26a09ab59be976771ee76db6aca9838987cc77a` (`fix(scheduler): terminate expiry tail at end_time, no busy-spin (ticket 07 review)`).
- Current binary: `target/release/rustress` — `rustress 0.1.3`. Rebuilt/verified from HEAD before measuring: `PATH=/tmp/opencode/shim:$PATH ./scripts/safe-cargo.sh build --release` exit 0 (`Finished ... in 0.07s`, already current); `--version` prints `rustress 0.1.3`.
- Baseline binary: `/tmp/rustress-012/target/release/rustress` — `rustress 0.1.2` (reused worktree binary, verified `--version`; not rebuilt).
- Smoke baseline defaults to `/tmp/opencode/r012/bin/rustress` per harness (see verbatim smoke table header).
- Competitors: oha `1.17.0`; vegeta at `~/go/bin/vegeta` (`Version:`/`Commit:`/`Date:` blank, `Runtime: go1.27.4 linux/amd64`); wrk2 `wrk 4.0.0 [epoll]`; k6 `v2.4.0 (commit/dd9395906d, go1.26.11, linux/amd64)`.
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic. Generator pinned via taskset to CPU 31 (last CPU). Oracle pinned via `sched_setaffinity` on its dedicated serving thread to CPU 30 (requested CPU 30; distinct from generator pin); per-trial actual pin recorded on each oracle snapshot in the raw JSONL. This replaces the prior campaign's `oracle unpinned` limitation.
- Method: sequential runs, one discarded warmup per scenario and side, alternating side order per trial. Full and compare use harness defaults (split `all`).
- No code was edited for this campaign. No grader or threshold was loosened. Nothing was published or tagged. Whitelist: `docs/eval/**` only.
- Concurrent-tree note (honest contamination check): unrelated uncommitted edits to `src/cli/args.rs` and `src/tui/*` (not this agent, not committed here) appeared in the tree at 2026-12-13 15:13 local, after the smoke/full/compare measurements were complete (eval bench binary built 14:42 local; full/compare bench builds finished in 0.07s/0.11s with no recompilation). The measured smoke/full/compare binary therefore pre-dates those edits and is the `e26a09a` build. The hot-path bench step recompiled after 15:13 and may include those unrelated edits; see hot-path note below. Those files were never edited, stashed, reverted, or committed by this agent.

## Commands, exits, and ship-gate verdicts

All commands run after `PATH=/tmp/opencode/shim:$PATH`, sequentially, each as a separate command.

| # | Command | Exit | Verdict |
|---|---|---|---|
| 0 | `./scripts/safe-cargo.sh build --release` | 0 | `rustress 0.1.3` confirmed |
| 0b | `/tmp/rustress-012/target/release/rustress --version` | 0 | `rustress 0.1.2` confirmed (reused, not rebuilt) |
| 1 | `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke` | 0 | Smoke ship verdict PASS (current side) |
| 2 | `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress` | 1 | Full ship verdict **BLOCK** (current side) — verbatim below |
| 3 | `./scripts/safe-cargo.sh bench --bench eval -- --tier compare --baseline /tmp/rustress-012/target/release/rustress --competitors oha,vegeta,wrk2,k6` | 0 | Compare is exploratory and never gates. Harness prints a PASS line; it is not a ship gate. |
| 4 | `./scripts/safe-cargo.sh bench --bench hot_path_bench` | 0 | All allocation ceilings held (see below) |
| 5 | `curl -s -A rustress-ci https://crates.io/api/v1/crates/rustress/0.1.3 -w %{http_code}` | see Release checks | Registry check, no publish |
| 6 | `./scripts/safe-cargo.sh publish --dry-run` (plain) | see Release checks | Run after committing this report; result recorded below |

## Ship-gate outcome (measured, verbatim causes)

- Smoke: PASS. Raw trials: `target/eval/20261213-091257/trials.jsonl` (12 recorded trials). Oracle pin line: `oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin)`; generator: `pinned via taskset to CPU 31 (last CPU)`.
- Full: **BLOCK**, exit 1. Raw trials: `target/eval/20261213-091429/trials.jsonl` (230 recorded trials). Verbatim failing lines (current side):
  - `FAIL: rss-slope — post-plateau (ring capacity 50000 entries): median VmHWM low 46200 KiB -> high 27152 KiB (-41.2%, bound ±10%); plateau bound 98304 KiB (low ok, high ok)`
  - `Ship verdict (current side): BLOCK`
  - Baseline slope pair (not the ship gate, recorded for context): `FAIL: rss-slope-baseline (post-plateau (ring capacity 50000 entries): median VmHWM low 41948 KiB -> high 52064 KiB (+24.1%, bound ±10%); plateau bound 98304 KiB (low ok, high ok))`.
  - Per-trial current S20 VmHWM KiB: 26972, 26520, 51876, 30996, 27152 (median 27152) vs S19 current tight around 45860–47532 (median 46200). The absolute plateau bound (98304 KiB) passes on both legs; the ±10% symmetric growth bound fails on shrinkage/variance. This agent did not loosen it.
- S14 (the prior BLOCK cause 1): **now PASS**. Verbatim: `PASS: noise-floor S14 noise-noop-20k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor`. Current S14 per-trial: 59999/59985/59996/59979/59979 requests, dropped=0, exit 0 on all five. Baseline still sheds (796–910 dropped, exit 0 misreported) but baseline is not the ship gate.
- Compare: exit 0, 108 recorded trials in `target/eval/20261213-093359/trials.jsonl`. All four competitors ran, including vegeta at `~/go/bin/vegeta`. Compare never gates.

## Delta vs prior campaign BLOCK causes (2026-12-13, HEAD `d0c0ecc`)

Prior full BLOCK causes, verbatim numbers: S14 current `pass^k 0/5`, shed 797–960/trial; slope current `14328 KiB -> 46792 KiB (+226.6%, bound ±10%)` on the retired pre-plateau 10k-vs-200k pair, baseline `+334.9%`.

This rerun:

| Prior BLOCK cause | Prior (d0c0ecc) | Now (e26a09a) | Status |
|---|---|---|---|
| S14 noise-noop-20k current | 0/5, shed 797–960 | 5/5, dropped=0 all trials | Fixed (Ticket 07) |
| Slope pair definition | 10k vs 200k (pre-plateau ring-fill graded as leak) | 60k vs 200k post-plateau + 98304 KiB plateau bound | Redesigned (Ticket 08) |
| Slope current | +226.6% FAIL | -41.2% FAIL (46200 -> 27152 KiB); plateau bound ok/ok | Still BLOCKs, different numbers |
| Slope baseline | +334.9% FAIL | +24.1% FAIL (41948 -> 52064 KiB); plateau bound ok/ok | Context only |

Prior campaign tables are superseded by the verbatim tables below; the prior `docs/eval/report.md` campaign header (HEAD `d0c0ecc`, smoke `20261213-081121`, full `20261213-081404`, compare `20261213-083225`) remains in git history.

## Hot-path bench (step 4)

Command: `./scripts/safe-cargo.sh bench --bench hot_path_bench`. Exit 0.

| Stage | ns/op | allocs/op | Ceiling | Within ceiling |
|---|---|---|---|---|
| PreparedRequest::new (static) | 37.6 | 2.00 | - | — |
| PreparedRequest::build (static) | 332.1 | 3.00 | 24 | yes |
| PreparedRequest::build (templated) | 651.8 | 12.00 | 32 | yes |
| TemplateEngine::execute_str | 885.6 | 14.00 | 32 | yes |
| wire: request -> headers | 26320.4 | - | - | — |
| wire: drain body to EOF | 743.4 | - | - | — |
| RunStats::record (200, no body) | 47.4 | 2.00 | 3 | yes |

Small-body wire: 128000 bytes over 2000 requests. Large-body transfer: 1600.00 MiB in 0.277s = 5775.3 MiB/s sequential.
Caveat: this bench recompiled at ~15:13–15:14 local, contemporaneous with the unrelated concurrent `src/tui/*` edits noted above; those edits do not touch the measured hot-path stages (PreparedRequest/Template/RunStats/wire), but the binary is not proven to be the pristine `e26a09a` build. Recorded honestly, not hidden.

## Release checks (step 5/6, no publish)

- Plain dry-run (run after committing this report, i.e. on a tree clean except for the unrelated concurrent edits below): `PATH=/tmp/opencode/shim:$PATH ./scripts/safe-cargo.sh publish --dry-run` — exit 101. Verbatim cause: `error: 7 files in the working directory contain changes that were not yet committed into git:` followed by `src/cli/args.rs`, `src/tui/banner.rs`, `src/tui/mod.rs`, `src/tui/theme.rs`, `src/tui/views/dashboard.rs`, `src/tui/views/helpers.rs`, `src/tui/views/runner.rs` — the unrelated concurrent edits noted in Campaign identity, not this ticket's files (`docs/eval/report.md` was committed before the dry-run). No `--allow-dirty` publish was run in this rerun. Known additional packaging blocker from the prior campaign (re-confirmed present here by `git ls-files`, not re-run through publish): tracked filenames containing `:` under `.scratch/phase1-hardening/issues/` (`13-cli-hygiene:-streams,-tty,-conflicts,-missing-flags.md`, `16-release-0.1.3-gate:-version,-changelog,-benches,-full-verifi.md`) and no `/.scratch` entry in `Cargo.toml` `exclude`.
- crates.io version 0.1.3: HTTP 404. Body: `{"errors":[{"detail":"crate `rustress` does not have a version `0.1.3`"}]}` (checked with `-A rustress-ci`). Crate index: `max_version 0.1.2`, `newest_version 0.1.2`, versions `['0.1.2', '0.1.1', '0.1.0']`. Version decision unchanged from prior campaign: keep `0.1.3` (not published); publish stays blocked by the full ship BLOCK above, the dirty-tree dry-run failure, and the colon-filename packaging defect. Architect approves any bump. Nothing was published.

## Unverified and skipped (plain list)

- S18 ceiling-https: `skipped-unverified` in full. The harness has no TLS oracle.
- Oracle-after-pin limitations: the oracle serving thread is pinned to CPU 30, but the harness/oracle process threads beyond that dedicated serving thread, the OS, and competitor processes are not otherwise isolated. Oracle `/infinite` and `/chunked` stream bytes are not counted server-side (handler returns first).
- Competitor adapters do not report dropped counts or average queue wait (`dropped=None` in compare trials). Their grades bind counts, bytes where parsed, and percentiles only.
- Vegeta upstream version fields are blank (`Version:`/`Commit:`/`Date:` empty, `Runtime: go1.27.4 linux/amd64`); it was measured live via `~/go/bin/vegeta`, never skipped.
- S15/S17 per-trial detail (ceiling shedding and `failures-present` on both sides) is in the verbatim full tables below; the ceiling-vs-baseline ship lines passed. Read per-trial detail before citing S15/S17.
- Publish dry-run and crates.io status: see Release checks above.

## Fresh measured tables

The three sections below are verbatim harness output. Each run overwrote `docs/eval/report.md`; this agent preserved each output before the next run and assembled this file from those copies. Every number traces to the cited `trials.jsonl`.

### Smoke tier (exit 0, ship PASS)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke`
Raw trials: `target/eval/20261213-091257/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `smoke` split `all` (k=1, 12 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 31 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Baseline: `/tmp/opencode/r012/bin/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-091257/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.2 | 8292 | 134.7 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.2 | 10624 | 133.3 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 7832 | 116.7 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 10564 | 133.3 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.3 | 1.5 | 1.7 | 1.7..1.7 | 7540 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.3 | 1.4 | 1.7 | 1.7..1.7 | 10588 | 150.0 | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 1262 | 6.3 | 448.0 | 501.5 | 501.5..501.5 | 9048 | 48.4 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 1302 | 6.4 | 7.0 | 501.5 | 501.5..501.5 | 12228 | 53.8 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S04 infinite-stream-abort (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 150 | 1517.6 | 2001.9 | 2001.9 | 2001.9..2001.9 | 11512 | — | cancelled-on-natural-end, drain-cap-exceeded |
| S04 infinite-stream-abort (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 150 | 2001.9 | 2001.9 | 2002.9 | 2002.9..2002.9 | 14452 | — | — |
| S06 pty-signal-restore (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | — | — | — | — | — | — | — | signal-no-restore, tool-status |
| S06 pty-signal-restore (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 40 | 1.3 | 1.3 | 1.4 | 1.4..1.4 | — | — | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 +0.1% (52.2 -> 52.2) | CPU µs/succ -1.0% (134.7 -> 133.3) | peak RSS KiB +28.1% (8292.0 -> 10624.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +2.4% (0.3 -> 0.3) | CPU µs/succ +14.3% (116.7 -> 133.3) | peak RSS KiB +34.9% (7832.0 -> 10564.0)
- S03 stall-saturation-honesty: requests +3.2% (1262.0 -> 1302.0) | p99 +0.0% (501.5 -> 501.5) | CPU µs/succ +11.1% (48.4 -> 53.8) | peak RSS KiB +35.1% (9048.0 -> 12228.0)
- S04 infinite-stream-abort: requests +0.0% (150.0 -> 150.0) | p99 +0.1% (2001.9 -> 2002.9) | CPU µs/succ — | peak RSS KiB +25.5% (11512.0 -> 14452.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +1.0% (1.7 -> 1.7) | CPU µs/succ +50.0% (100.0 -> 150.0) | peak RSS KiB +40.4% (7540.0 -> 10588.0)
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
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 448.00ms vs oracle 6.44ms (tol max(5%, 2ms))
- S04 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S04 baseline infinite-bytes-capped [drain-cap-exceeded] FAIL: bytes=None requests=Some(150) per-request cap 8388608B (MAX_DRAINED_BODY_BYTES)
- S06 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S06 baseline pty-signal-restore [signal-no-restore] FAIL: tui_entered=Some(true) terminal_restored=Some(false) exit=Some(130) timed_out=false wall=9.1s

### Full tier (exit 1, ship BLOCK)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress`
Raw trials: `target/eval/20261213-091429/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `full` split `all` (k=5, 230 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 31 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Baseline: `/tmp/rustress-012/target/release/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-091429/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.3 | 8432 | 134.7 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 300 | 51.3 | 52.0 | 52.2 | 52.1..52.2 | 10836 | 133.3 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 7756 | 133.3 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 10740 | 116.7 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.3 | 1.7 | 1.7 | 1.7..1.8 | 7760 | 150.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.3 | 1.5 | 1.7 | 1.6..1.8 | 10680 | 100.0 | — |
| S10 bimodal-tail (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.4 | 50.3 | 51.9 | 51.8..52.0 | 9104 | 47.5 | — |
| S10 bimodal-tail (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.4 | 50.3 | 51.9 | 51.8..51.9 | 11984 | 45.0 | — |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1960 | 51.4 | 52.1 | 52.4 | 52.2..52.4 | 9016 | 25.8 | cancelled-on-natural-end, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1960 | 51.3 | 52.1 | 52.3 | 52.3..52.4 | 11880 | 25.5 | — |
| S25 users-thinktime-noop (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 20 | — | missing-counts, missing-failures, missing-percentile, missing-queue-wait, tool-status |
| S25 users-thinktime-noop (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 490 | 1.2 | 1.5 | 1.7 | 1.5..2.6 | 11208 | 40.8 | — |
| S26 users-templated-header (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 26471 | 1.2 | 1.2 | 1.2 | 1.2..1.3 | 14792 | 13.7 | — |
| S26 users-templated-header (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 27140 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 17996 | 13.3 | — |
| S27 big-bytes-rehearsal (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 60 | 1.8 | 2.0 | 2.1 | 2.0..2.2 | 10044 | 833.3 | missing-bytes |
| S27 big-bytes-rehearsal (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 60 | 1.8 | 2.0 | 2.1 | 2.0..2.1 | 12760 | 833.3 | — |
| S28 heldout-flat50-250rps (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1000 | 51.2 | 51.8 | 52.1 | 52.0..52.2 | 8528 | 60.4 | cancelled-on-natural-end, failures-present |
| S28 heldout-flat50-250rps (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1000 | 51.2 | 51.9 | 52.1 | 52.0..52.2 | 11960 | 50.0 | — |
| S29 heldout-sized2048 (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 7852 | 100.0 | missing-bytes |
| S29 heldout-sized2048 (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 10804 | 116.7 | — |

## Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 8464 | 16.7 | — |
| S12 noise-noop-1k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11580 | 20.0 | — |
| S13 noise-noop-5k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14998 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 11968 | 14.7 | — |
| S13 noise-noop-5k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14998 | 1.1 | 1.2 | 1.2 | 1.2..1.2 | 14792 | 14.0 | — |
| S14 noise-noop-20k (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59108 | 1.5 | 1.6 | 1.6 | 1.6..1.7 | 46068 | 13.9 | shed-at-noise-floor, shed-misreported |
| S14 noise-noop-20k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59985 | 1.4 | 1.6 | 2.0 | 2.0..2.1 | 57884 | 13.5 | — |

## Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59023 | 1.4 | 1.5 | 1.6 | 1.6..1.6 | 46188 | 14.0 | ceiling-shortfall, shed-at-ceiling, shed-misreported |
| S15 ceiling-64b (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59985 | 1.4 | 1.6 | 2.1 | 2.0..2.1 | 58000 | 13.5 | — |
| S16 ceiling-4kb (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14995 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 11884 | 15.3 | — |
| S16 ceiling-4kb (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14998 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 14544 | 14.7 | — |
| S17 ceiling-templated-5mib-body (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 3.3 | 17.8 | 55.1 | 48.3..55.2 | 217536 | 2896.1 | failures-present |
| S17 ceiling-templated-5mib-body (CUJ-2) | current | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 1.3 | 1.3 | 1.4 | 1.3..1.4 | 41568 | 360.2 | failures-present |
| S18 ceiling-https (CUJ-1) | baseline | 0 | skipped | — | — | — | — | — | — | — | — | — | — |
| S18 ceiling-https (CUJ-1) | current | 0 | skipped | — | — | — | — | — | — | — | — | — | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1262 | 6.4 | 447.0 | 501.5 | 501.5..501.5 | 8908 | 56.4 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1302 | 6.4 | 7.0 | 501.8 | 501.5..501.8 | 12160 | 53.8 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-60k (CUJ-3) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 59998 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 41948 | 14.3 | — |
| S19 rss-slope-low-60k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59991 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 46200 | 13.5 | — |
| S20 rss-slope-high-200k (CUJ-3) | baseline | 5 | 3/5 | 1.00 | [23%, 88%] | 199992 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 52064 | 13.7 | shed-misreported |
| S20 rss-slope-high-200k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 199995 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 27152 | 13.0 | — |
| S21 concurrency-big-rss (CUJ-4) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.8 | 2.0 | 2.6 | 2.3..2.8 | 9852 | 933.3 | — |
| S21 concurrency-big-rss (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.8 | 2.0 | 2.6 | 2.5..2.7 | 12760 | 933.3 | — |
| S22 fd-highwater-200users (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 274761 | 2.1 | 2.2 | 2.2 | 2.2..2.2 | 59640 | 10.9 | — |
| S22 fd-highwater-200users (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 271613 | 2.2 | 2.2 | 2.2 | 2.2..2.3 | 59588 | 10.9 | — |
| S23 low-rps-cancel (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 7348 | — | cancel-slow, missing-exit, tool-status |
| S23 low-rps-cancel (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 2 | 1.4 | 51.3 | 51.3 | 51.3..51.3 | 10444 | 0.0 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 +0.0% (52.2 -> 52.2) | CPU µs/succ -1.0% (134.7 -> 133.3) | peak RSS KiB +28.5% (8432.0 -> 10836.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 -1.9% (0.3 -> 0.3) | CPU µs/succ -12.5% (133.3 -> 116.7) | peak RSS KiB +38.5% (7756.0 -> 10740.0)
- S03 stall-saturation-honesty: requests +3.2% (1262.0 -> 1302.0) | p99 +0.1% (501.5 -> 501.8) | CPU µs/succ -4.7% (56.4 -> 53.8) | peak RSS KiB +36.5% (8908.0 -> 12160.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 -1.5% (1.7 -> 1.7) | CPU µs/succ -33.3% (150.0 -> 100.0) | peak RSS KiB +37.6% (7760.0 -> 10680.0)
- S10 bimodal-tail: requests +0.0% (4000.0 -> 4000.0) | p99 +0.1% (51.9 -> 51.9) | CPU µs/succ -5.3% (47.5 -> 45.0) | peak RSS KiB +31.6% (9104.0 -> 11984.0)
- S12 noise-noop-1k: requests +0.0% (3000.0 -> 3000.0) | p99 +0.2% (1.1 -> 1.1) | CPU µs/succ +20.0% (16.7 -> 20.0) | peak RSS KiB +36.8% (8464.0 -> 11580.0)
- S13 noise-noop-5k: requests +0.0% (14998.0 -> 14998.0) | p99 -0.3% (1.2 -> 1.2) | CPU µs/succ -4.6% (14.7 -> 14.0) | peak RSS KiB +23.6% (11968.0 -> 14792.0)
- S14 noise-noop-20k: requests +1.5% (59108.0 -> 59985.0) | p99 +25.5% (1.6 -> 2.0) | CPU µs/succ -2.7% (13.9 -> 13.5) | peak RSS KiB +25.6% (46068.0 -> 57884.0)
- S15 ceiling-64b: requests +1.6% (59023.0 -> 59985.0) | p99 +26.2% (1.6 -> 2.1) | CPU µs/succ -3.8% (14.0 -> 13.5) | peak RSS KiB +25.6% (46188.0 -> 58000.0)
- S16 ceiling-4kb: requests +0.0% (14995.0 -> 14998.0) | p99 -42.7% (0.1 -> 0.1) | CPU µs/succ -4.4% (15.3 -> 14.7) | peak RSS KiB +22.4% (11884.0 -> 14544.0)
- S17 ceiling-templated-5mib-body: requests +0.0% (600.0 -> 600.0) | p99 -97.5% (55.1 -> 1.4) | CPU µs/succ -87.6% (2896.1 -> 360.2) | peak RSS KiB -80.9% (217536.0 -> 41568.0)
- S18 ceiling-https: requests — | p99 — | CPU µs/succ — | peak RSS KiB —
- S19 rss-slope-low-60k: requests -0.0% (59998.0 -> 59991.0) | p99 -1.1% (1.3 -> 1.3) | CPU µs/succ -5.8% (14.3 -> 13.5) | peak RSS KiB +10.1% (41948.0 -> 46200.0)
- S20 rss-slope-high-200k: requests +0.0% (199992.0 -> 199995.0) | p99 -1.8% (1.3 -> 1.3) | CPU µs/succ -5.1% (13.7 -> 13.0) | peak RSS KiB -47.8% (52064.0 -> 27152.0)
- S21 concurrency-big-rss: requests +0.0% (150.0 -> 150.0) | p99 -3.1% (2.6 -> 2.6) | CPU µs/succ +0.0% (933.3 -> 933.3) | peak RSS KiB +29.5% (9852.0 -> 12760.0)
- S22 fd-highwater-200users: requests -1.1% (274761.0 -> 271613.0) | p99 +1.0% (2.2 -> 2.2) | CPU µs/succ +0.6% (10.9 -> 10.9) | peak RSS KiB -0.1% (59640.0 -> 59588.0)
- S23 low-rps-cancel: requests — | p99 — | CPU µs/succ — | peak RSS KiB +42.1% (7348.0 -> 10444.0)
- S24 users-flat50-accuracy: requests +0.0% (1960.0 -> 1960.0) | p99 -0.1% (52.4 -> 52.3) | CPU µs/succ -1.0% (25.8 -> 25.5) | peak RSS KiB +31.8% (9016.0 -> 11880.0)
- S25 users-thinktime-noop: requests — | p99 — | CPU µs/succ — | peak RSS KiB +55940.0% (20.0 -> 11208.0)
- S26 users-templated-header: requests +2.5% (26471.0 -> 27140.0) | p99 -0.1% (1.2 -> 1.2) | CPU µs/succ -2.8% (13.7 -> 13.3) | peak RSS KiB +21.7% (14792.0 -> 17996.0)
- S27 big-bytes-rehearsal: requests +0.0% (60.0 -> 60.0) | p99 +1.4% (2.1 -> 2.1) | CPU µs/succ +0.0% (833.3 -> 833.3) | peak RSS KiB +27.0% (10044.0 -> 12760.0)
- S28 heldout-flat50-250rps: requests +0.0% (1000.0 -> 1000.0) | p99 +0.1% (52.1 -> 52.1) | CPU µs/succ -17.2% (60.4 -> 50.0) | peak RSS KiB +40.2% (8528.0 -> 11960.0)
- S29 heldout-sized2048: requests +0.0% (600.0 -> 600.0) | p99 -1.5% (0.3 -> 0.3) | CPU µs/succ +16.7% (100.0 -> 116.7) | peak RSS KiB +37.6% (7852.0 -> 10804.0)

## Memory slope pair verdicts (S19 60k vs S20 200k at 10k/s, post-plateau ±10% and plateau bound 98304 KiB)

- FAIL: rss-slope-baseline (post-plateau (ring capacity 50000 entries): median VmHWM low 41948 KiB -> high 52064 KiB (+24.1%, bound ±10%); plateau bound 98304 KiB (low ok, high ok))
- FAIL: rss-slope-current (post-plateau (ring capacity 50000 entries): median VmHWM low 46200 KiB -> high 27152 KiB (-41.2%, bound ±10%); plateau bound 98304 KiB (low ok, high ok))

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S02 sized4096-capture — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: safety/report S03 stall-saturation-honesty — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: safety/report S05 report-roundtrip — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: accuracy S10 bimodal-tail — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: noise-floor S12 noise-noop-1k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: noise-floor S13 noise-noop-5k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: noise-floor S14 noise-noop-20k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: ceiling-vs-baseline S15 ceiling-64b — median completed current 59985 vs baseline 59023 (within-noise floor 99%); zero-shed detail in pillar table
- PASS: ceiling-vs-baseline S16 ceiling-4kb — median completed current 14998 vs baseline 14995 (within-noise floor 99%); zero-shed detail in pillar table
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
- FAIL: rss-slope — post-plateau (ring capacity 50000 entries): median VmHWM low 46200 KiB -> high 27152 KiB (-41.2%, bound ±10%); plateau bound 98304 KiB (low ok, high ok)
- Ship verdict (current side): BLOCK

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
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=339 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 447.74ms vs oracle 6.52ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 446.98ms vs oracle 6.47ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 448.00ms vs oracle 6.52ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 443.65ms vs oracle 6.52ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 445.44ms vs oracle 6.51ms (tol max(5%, 2ms))
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=860 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(860) valid=Some(false) exit=Some(0) requests=Some(59140) oracle=59140
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=897 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(897) valid=Some(false) exit=Some(0) requests=Some(59089) oracle=59089
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=910 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(910) valid=Some(false) exit=Some(0) requests=Some(59087) oracle=59087
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=890 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(890) valid=Some(false) exit=Some(0) requests=Some(59108) oracle=59108
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=796 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(796) valid=Some(false) exit=Some(0) requests=Some(59204) oracle=59204
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=993 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(993) valid=Some(false) exit=Some(0) requests=Some(58993)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(58993) oracle=58993 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=969 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(969) valid=Some(false) exit=Some(0) requests=Some(59008)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59008) oracle=59008 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=889 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(889) valid=Some(false) exit=Some(0) requests=Some(59109)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59109) oracle=59109 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=957 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(957) valid=Some(false) exit=Some(0) requests=Some(59023)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59023) oracle=59023 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=831 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(831) valid=Some(false) exit=Some(0) requests=Some(59169)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59169) oracle=59169 offered=60000 (tol 600)
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=13 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=31 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=11 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=11 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=14 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=17 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=10 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=23 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=2 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=11 on a clean scenario
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=295 but exit code 0
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=58 but exit code 0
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
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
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
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count

### Compare tier (exit 0, exploratory, never gates)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier compare --baseline /tmp/rustress-012/target/release/rustress --competitors oha,vegeta,wrk2,k6`
Raw trials: `target/eval/20261213-093359/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `compare` split `all` (k=3, 108 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 31 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Baseline: `/tmp/rustress-012/target/release/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-093359/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 300 | 51.3 | 52.0 | 52.3 | 52.2..52.3 | 8216 | 134.7 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 51.3 | 52.0 | 52.2 | 52.1..52.2 | 10740 | 133.3 | — |
| S01 flat50-accuracy (CUJ-1) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 295 | 51.3 | 51.9 | 52.2 | 52.1..52.2 | 12820 | 135.6 | count-mismatch, failures-present |
| S01 flat50-accuracy (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 51.2 | 51.4 | 51.6 | 51.6..51.8 | 13732 | 66.7 | — |
| S01 flat50-accuracy (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 304 | 51.7 | 52.6 | — | — | 9660 | 32.9 | missing-percentile |
| S01 flat50-accuracy (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 345 | 51.3 | 51.6 | 51.8 | 51.6..51.9 | 47472 | — | — |
| S02 sized4096-capture (CUJ-4) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 7720 | 116.7 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 10740 | 133.3 | — |
| S02 sized4096-capture (CUJ-4) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 601 | 0.1 | 0.2 | 0.2 | 0.2..0.3 | 13292 | 116.5 | — |
| S02 sized4096-capture (CUJ-4) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 0.1 | 0.1 | 0.2 | 0.1..0.3 | 16660 | 66.7 | — |
| S02 sized4096-capture (CUJ-4) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 616 | 0.7 | 1.2 | — | — | 9656 | 16.2 | byte-count-mismatch |
| S02 sized4096-capture (CUJ-4) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 650 | 0.1 | 0.1 | 0.2 | 0.1..0.2 | 50292 | 107.7 | byte-count-mismatch |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 1960 | 51.4 | 52.2 | 52.4 | 52.3..52.4 | 9032 | 25.8 | cancelled-on-natural-end, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 1960 | 51.4 | 52.1 | 52.5 | 52.3..52.5 | 12164 | 25.5 | — |
| S24 users-flat50-accuracy (CUJ-2) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 1940 | 51.2 | 52.1 | 52.4 | 52.4..52.5 | 15036 | 25.8 | count-mismatch, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 1961 | 51.4 | 52.1 | 52.4 | 52.2..52.5 | 17064 | 30.8 | — |
| S24 users-flat50-accuracy (CUJ-2) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 1560 | 2474.0 | 4694.0 | — | — | 9676 | 19.2 | count-mismatch, latency-accuracy, missing-percentile |
| S24 users-flat50-accuracy (CUJ-2) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 1960 | 51.4 | 52.3 | 52.8 | 52.6..53.0 | 45092 | 66.3 | — |

## Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 8696 | 16.7 | — |
| S12 noise-noop-1k (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11572 | 20.0 | — |
| S12 noise-noop-1k (CUJ-1) | oha | 3 | 1/3 | 1.00 | [6%, 79%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 14116 | 20.0 | count-mismatch, failures-present |
| S12 noise-noop-1k (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.2 | 16892 | 23.3 | — |
| S12 noise-noop-1k (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 3022 | 1.8 | 2.6 | — | — | 10508 | 19.8 | missing-percentile |
| S12 noise-noop-1k (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 3050 | 1.1 | 1.1 | 1.2 | 1.2..1.2 | 51648 | 49.2 | — |

## Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b (CUJ-1) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 59060 | 1.5 | 1.6 | 1.6 | 1.6..1.7 | 46412 | 14.0 | ceiling-shortfall, shed-at-ceiling, shed-misreported |
| S15 ceiling-64b (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 59996 | 1.4 | 1.6 | 2.0 | 2.0..2.0 | 58172 | 13.5 | — |
| S15 ceiling-64b (CUJ-1) | oha | 3 | 1/3 | 1.00 | [6%, 79%] | 59973 | 1.3 | 1.5 | 1.6 | 1.6..1.7 | 27372 | 17.8 | count-mismatch, failures-present |
| S15 ceiling-64b (CUJ-1) | vegeta | 3 | 0/3 | 0.00 | [0%, 56%] | 2926 | 1590.0 | 2919.4 | 3028.6 | 3017.9..3059.4 | 108708 | 1039.0 | ceiling-shortfall, queueing-at-ceiling, shed-at-ceiling |
| S15 ceiling-64b (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 57101 | 1.7 | 2.4 | — | — | 12200 | 11.4 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 ceiling-64b (CUJ-1) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 54817 | 1.6 | 2.9 | 5.0 | 4.9..5.0 | 70336 | 26.2 | ceiling-shortfall, shed-at-ceiling |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-60k (CUJ-3) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 59993 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 43028 | 14.3 | — |
| S19 rss-slope-low-60k (CUJ-3) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 59994 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 46704 | 13.5 | — |
| S19 rss-slope-low-60k (CUJ-3) | oha | 3 | 1/3 | 1.00 | [6%, 79%] | 59995 | 1.2 | 1.3 | 1.4 | 1.4..1.4 | 25564 | 18.2 | count-mismatch, failures-present |
| S19 rss-slope-low-60k (CUJ-3) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 59991 | 1.3 | 1.4 | 1.7 | 1.7..17.3 | 18092 | 15.8 | — |
| S19 rss-slope-low-60k (CUJ-3) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 58672 | 1.8 | 2.5 | — | — | 12180 | 15.3 | count-mismatch |
| S19 rss-slope-low-60k (CUJ-3) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 59994 | 1.4 | 1.8 | 3.5 | 3.5..3.8 | 68920 | 26.3 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 -0.2% (52.3 -> 52.2) | CPU µs/succ -1.0% (134.7 -> 133.3) | peak RSS KiB +30.7% (8216.0 -> 10740.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +2.3% (0.3 -> 0.3) | CPU µs/succ +14.3% (116.7 -> 133.3) | peak RSS KiB +39.1% (7720.0 -> 10740.0)
- S12 noise-noop-1k: requests +0.0% (3000.0 -> 3000.0) | p99 -0.5% (1.1 -> 1.1) | CPU µs/succ +20.0% (16.7 -> 20.0) | peak RSS KiB +33.1% (8696.0 -> 11572.0)
- S15 ceiling-64b: requests +1.6% (59060.0 -> 59996.0) | p99 +23.3% (1.6 -> 2.0) | CPU µs/succ -3.6% (14.0 -> 13.5) | peak RSS KiB +25.3% (46412.0 -> 58172.0)
- S19 rss-slope-low-60k: requests +0.0% (59993.0 -> 59994.0) | p99 -1.2% (1.3 -> 1.3) | CPU µs/succ -5.8% (14.3 -> 13.5) | peak RSS KiB +8.5% (43028.0 -> 46704.0)
- S24 users-flat50-accuracy: requests +0.0% (1960.0 -> 1960.0) | p99 +0.2% (52.4 -> 52.5) | CPU µs/succ -1.0% (25.8 -> 25.5) | peak RSS KiB +34.7% (9032.0 -> 12164.0)

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S02 sized4096-capture — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: noise-floor S12 noise-noop-1k — pass^k 3/3 (95% CI [44%, 100%]); a shedding run cannot pass the noise floor
- PASS: ceiling-vs-baseline S15 ceiling-64b — median completed current 59996 vs baseline 59060 (within-noise floor 99%); zero-shed detail in pillar table
- PASS: host-bound S19 rss-slope-low-60k — pass^k 3/3 (95% CI [44%, 100%])
- PASS: accuracy S24 users-flat50-accuracy — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: no-fake-cancelled — no current trial carries cancelled-on-natural-end
- Ship verdict (current side): PASS

## Competitors

- k6: k6 v2.4.0 (commit/dd9395906d, go1.26.11, linux/amd64)
- oha: oha 1.17.0
- vegeta: Version:
- wrk2: wrk 4.0.0 [epoll] Copyright (C) 2012 Will Glozer

| Scenario | Tool | n | pass^k | pass@k | med p99 ms | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|
| S01 | oha | 3 | 0/3 | 0.00 | 52.2 | 135.6 | count-mismatch, failures-present |
| S01 | vegeta | 3 | 3/3 | 1.00 | 51.6 | 66.7 | — |
| S01 | wrk2 | 3 | 0/3 | 0.00 | — | 32.9 | missing-percentile |
| S01 | k6 | 3 | 3/3 | 1.00 | 51.8 | — | — |
| S02 | oha | 3 | 3/3 | 1.00 | 0.2 | 116.5 | — |
| S02 | vegeta | 3 | 3/3 | 1.00 | 0.2 | 66.7 | — |
| S02 | wrk2 | 3 | 0/3 | 0.00 | — | 16.2 | byte-count-mismatch |
| S02 | k6 | 3 | 0/3 | 0.00 | 0.2 | 107.7 | byte-count-mismatch |
| S12 | oha | 3 | 1/3 | 1.00 | 1.1 | 20.0 | count-mismatch, failures-present |
| S12 | vegeta | 3 | 3/3 | 1.00 | 1.1 | 23.3 | — |
| S12 | wrk2 | 3 | 0/3 | 0.00 | — | 19.8 | missing-percentile |
| S12 | k6 | 3 | 3/3 | 1.00 | 1.2 | 49.2 | — |
| S15 | oha | 3 | 1/3 | 1.00 | 1.6 | 17.8 | count-mismatch, failures-present |
| S15 | vegeta | 3 | 0/3 | 0.00 | 3028.6 | 1039.0 | ceiling-shortfall, queueing-at-ceiling, shed-at-ceiling |
| S15 | wrk2 | 3 | 0/3 | 0.00 | — | 11.4 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 | k6 | 3 | 0/3 | 0.00 | 5.0 | 26.2 | ceiling-shortfall, shed-at-ceiling |
| S19 | oha | 3 | 1/3 | 1.00 | 1.4 | 18.2 | count-mismatch, failures-present |
| S19 | vegeta | 3 | 3/3 | 1.00 | 1.7 | 15.8 | — |
| S19 | wrk2 | 3 | 0/3 | 0.00 | — | 15.3 | count-mismatch |
| S19 | k6 | 3 | 3/3 | 1.00 | 3.5 | 26.3 | — |
| S24 | oha | 3 | 0/3 | 0.00 | 52.4 | 25.8 | count-mismatch, failures-present |
| S24 | vegeta | 3 | 3/3 | 1.00 | 52.4 | 30.8 | — |
| S24 | wrk2 | 3 | 0/3 | 0.00 | — | 19.2 | count-mismatch, latency-accuracy, missing-percentile |
| S24 | k6 | 3 | 3/3 | 1.00 | 52.8 | 66.3 | — |

## Unverified / skipped

- S01 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S01 oha: oha: avg_queue_wait and dropped not reported
- S01 vegeta: vegeta: avg_queue_wait and dropped not reported
- S01 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S01 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S01 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S02 oha: oha: avg_queue_wait and dropped not reported
- S02 vegeta: vegeta: avg_queue_wait and dropped not reported
- S02 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S02 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S02 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S12 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S12 oha: oha: avg_queue_wait and dropped not reported
- S12 vegeta: vegeta: avg_queue_wait and dropped not reported
- S12 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S12 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S12 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S15 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S15 oha: oha: avg_queue_wait and dropped not reported
- S15 vegeta: vegeta: avg_queue_wait and dropped not reported
- S15 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S15 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S15 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S19 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S19 oha: oha: avg_queue_wait and dropped not reported
- S19 vegeta: vegeta: avg_queue_wait and dropped not reported
- S19 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S19 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S19 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S24 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S24 oha: oha: avg_queue_wait and dropped not reported
- S24 vegeta: vegeta: avg_queue_wait and dropped not reported
- S24 wrk2: wrk2 requires -R; derived rate 20000 from users
- S24 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S24 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S24 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- Oracle serving thread pinned to CPU 30 via sched_setaffinity (dedicated thread, distinct from the generator pin); pin recorded per trial on the oracle snapshot.
- Held-out split: no held-out scenarios in this tier.
- S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run.
- Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 oha trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.969974)ms
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.759308)ms
- S01 oha trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 oha trial-zero-failures [failures-present] FAIL: failures=5 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 296 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.91189)ms
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 wrk2 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2600468 body bytes vs oracle 2523136 (4096B x 616 oracle requests)
- S02 k6 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2739100 body bytes vs oracle 2662400 (4096B x 650 oracle requests)
- S02 k6 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2739100 body bytes vs oracle 2662400 (4096B x 650 oracle requests)
- S02 wrk2 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2600468 body bytes vs oracle 2523136 (4096B x 616 oracle requests)
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 wrk2 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2600468 body bytes vs oracle 2523136 (4096B x 616 oracle requests)
- S02 k6 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2739100 body bytes vs oracle 2662400 (4096B x 650 oracle requests)
- S12 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S12 oha count-vs-oracle [count-mismatch] FAIL: reported 2999 vs oracle 3000 (exact)
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S12 oha count-vs-oracle [count-mismatch] FAIL: reported 3000 vs oracle 3001 (exact)
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=739 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(739) valid=Some(false) exit=Some(0) requests=Some(59244)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59244) oracle=59244 offered=60000 (tol 600)
- S15 oha trial-zero-failures [failures-present] FAIL: failures=2 on a clean scenario
- S15 oha count-vs-oracle [count-mismatch] FAIL: reported 59971 vs oracle 59973 (exact)
- S15 vegeta ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2988)
- S15 vegeta ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(2988) oracle=2988 offered=60000 (tol 600)
- S15 vegeta ceiling-p99-bound [queueing-at-ceiling] FAIL: p99 3059.4ms vs bound 1000ms
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(57101)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(57101) oracle=57106 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 57101 vs oracle 57106 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54372)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54372) oracle=54372 offered=60000 (tol 600)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54841)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54841) oracle=54841 offered=60000 (tol 600)
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54997)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54997) oracle=55063 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 54997 vs oracle 55063 (exact)
- S15 vegeta ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2926)
- S15 vegeta ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(2926) oracle=2926 offered=60000 (tol 600)
- S15 vegeta ceiling-p99-bound [queueing-at-ceiling] FAIL: p99 3028.6ms vs bound 1000ms
- S15 oha trial-zero-failures [failures-present] FAIL: failures=2 on a clean scenario
- S15 oha count-vs-oracle [count-mismatch] FAIL: reported 59981 vs oracle 59983 (exact)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=922 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(922) valid=Some(false) exit=Some(0) requests=Some(59056)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59056) oracle=59056 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=927 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(927) valid=Some(false) exit=Some(0) requests=Some(59060)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59060) oracle=59060 offered=60000 (tol 600)
- S15 vegeta ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2856)
- S15 vegeta ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(2856) oracle=2856 offered=60000 (tol 600)
- S15 vegeta ceiling-p99-bound [queueing-at-ceiling] FAIL: p99 3017.9ms vs bound 1000ms
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(57103)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(57103) oracle=57122 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 57103 vs oracle 57122 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54817)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54817) oracle=54817 offered=60000 (tol 600)
- S19 oha trial-zero-failures [failures-present] FAIL: failures=2 on a clean scenario
- S19 oha count-vs-oracle [count-mismatch] FAIL: reported 59995 vs oracle 59997 (exact)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 58678 vs oracle 58687 (exact)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 58672 vs oracle 58685 (exact)
- S19 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S19 oha count-vs-oracle [count-mismatch] FAIL: reported 59996 vs oracle 59997 (exact)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 56556 vs oracle 56672 (exact)
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 wrk2 flat-p50 [latency-accuracy] FAIL: reported 2471.93ms vs oracle 51.17ms (tol max(2%, 2ms))
- S24 wrk2 flat-p95 [latency-accuracy] FAIL: reported 4694.02ms vs oracle 51.93ms (tol max(2%, 2ms))
- S24 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.137035999999995)ms
- S24 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 1560 vs oracle 1568 (exact)
- S24 wrk2 flat-p50 [latency-accuracy] FAIL: reported 2473.98ms vs oracle 51.18ms (tol max(2%, 2ms))
- S24 wrk2 flat-p95 [latency-accuracy] FAIL: reported 4698.11ms vs oracle 51.99ms (tol max(2%, 2ms))
- S24 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.303386)ms
- S24 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 1560 vs oracle 1568 (exact)
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 wrk2 flat-p50 [latency-accuracy] FAIL: reported 2473.98ms vs oracle 51.18ms (tol max(2%, 2ms))
- S24 wrk2 flat-p95 [latency-accuracy] FAIL: reported 4694.02ms vs oracle 51.93ms (tol max(2%, 2ms))
- S24 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.099663)ms
- S24 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 1560 vs oracle 1568 (exact)
