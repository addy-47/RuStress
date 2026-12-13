# Eval Report — Final pre-publish campaign on TUI revamp binary (2026-12-13, HEAD `19eb2d2`, product `3d29ddd`)

## Campaign identity

- Date: 2026-12-13 (host local time +0530). Final pre-publish rerun on the TUI-revamp binary. The prior decisive campaign on the pre-revamp binary (HEAD `03a83f8`, report commit `d5fcd21`) was PASS. This rerun proves the revamp interaction layer did not break measured behaviour. S06 PTY is the critical scenario. Nothing was loosened. Nothing was published or tagged. Whitelist: `docs/eval/**` only.
- HEAD at report time: `19eb2d21c2121787be93ef6e72ed6976feb0e0ef` (`docs: config theme tier + config-dir env (revamp fix round)`, 2026-12-13 15:44:10 +0530). That commit is docs-only (`.agents/skills/rustress/SKILL.md`, `README.md`, `docs/specs/cli-spec.md`); `git diff 3d29ddd..19eb2d2 -- src/ Cargo.toml Cargo.lock` is empty. Measured product code is therefore `3d29ddd` (`fix(tui): review round — precedence, registry execution, dialog honesty, body render`).
- Product delta vs the prior measured binary (`03a83f8`): `git diff --name-only 03a83f8..3d29ddd -- src/` lists only `src/tui/app.rs`, `src/tui/banner.rs`, `src/tui/commands.rs`, `src/tui/dialogs.rs`, `src/tui/fuzzy.rs`, `src/tui/mod.rs`, `src/tui/theme.rs`, `src/tui/views/dashboard.rs`, `src/tui/views/runner.rs`. Outside `src/tui/`, the delta is the `nucleo-matcher` dependency (`Cargo.toml`/`Cargo.lock`, phase 0) and docs. No measuring (scheduler/runner/metrics/report) path changed.
- Current binary: `target/release/rustress` — `rustress 0.1.3`, `--version` exit 0. Not rebuilt before measuring: at campaign start the binary mtime was 2026-12-13 15:43:37 +0530, after the last `src/` commit (15:42:43 +0530), and zero `src/`/`benches/eval/` files were newer than the binary, so it was fresh vs HEAD `3d29ddd` and no rebuild was run. The smoke bench compile relinked it at 15:44:45 +0530 from identical product source. No revamp-fix product commit landed after the build.
- Baseline binary: `/tmp/rustress-012/target/release/rustress` — `rustress 0.1.2`, `--version` exit 0; reused, not rebuilt (present).
- Smoke baseline defaults to `/tmp/opencode/r012/bin/rustress` per harness (see verbatim smoke table header).
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic. Generator pinned via taskset to CPU 31 (last CPU). Oracle pinned via `sched_setaffinity` on its dedicated serving thread to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin recorded on each oracle snapshot in the raw JSONL.
- Method: sequential runs, one discarded warmup per scenario and side, alternating side order per trial. Full uses harness defaults (split `all`).
- Concurrent-tree note: the docs-only commit `19eb2d2` landed during the smoke compile window (15:44:10 +0530). It changes no product code, so the measured binary and code identity are unaffected. At report assembly the only dirty tracked file was this campaign's own `docs/eval/report.md`.

## Commands, exits, and ship-gate verdicts

All cargo commands ran after `PATH=/tmp/opencode/shim:$PATH`, sequentially, each as a separate command.

| # | Command | Exit | Verdict |
|---|---|---|---|
| 0 | `target/release/rustress --version` (freshness checked by mtime vs last `src/` commit; no rebuild) | 0 | `rustress 0.1.3` confirmed |
| 0b | `/tmp/rustress-012/target/release/rustress --version` | 0 | `rustress 0.1.2` confirmed (reused, not rebuilt) |
| 1 | `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke` | 0 | Smoke ship verdict PASS (current side) |
| 2 | `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress` | 0 | Full ship verdict **PASS** (current side) — verbatim below |
| 3 | compare tier | — | Not rerun per campaign instruction (see Unverified) |
| 4 | `./scripts/safe-cargo.sh bench --bench hot_path_bench` | 0 | All allocation ceilings held (see below) |
| 5 | `curl -s -A rustress-ci https://crates.io/api/v1/crates/rustress/0.1.3 -w %{http_code}` | see Release checks | HTTP 404, no publish |
| 6 | `./scripts/safe-cargo.sh publish --dry-run` (plain, after this report's commit) | see Release checks | See Release checks |

## Ship-gate outcome (measured, verbatim causes)

- Smoke: PASS, exit 0. Raw trials: `target/eval/20261213-101445/trials.jsonl` (12 recorded trials). Verbatim: `Ship verdict (current side): PASS`.
- Full: **PASS**, exit 0. Raw trials: `target/eval/20261213-101618/trials.jsonl` (230 recorded trials). Verbatim ship lines:
  - `PASS: rss-slope — post-plateau (ring capacity 50000 entries): median VmHWM low 47572 KiB -> high 52204 KiB (+9.7%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok)`
  - `Ship verdict (current side): PASS`
- Slope pair verdicts verbatim (both sides):
  - Current: `PASS: rss-slope-current (post-plateau (ring capacity 50000 entries): median VmHWM low 47572 KiB -> high 52204 KiB (+9.7%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))`
  - Baseline (not the ship gate, recorded for context): `FAIL: rss-slope-baseline (post-plateau (ring capacity 50000 entries): median VmHWM low 41508 KiB -> high 51444 KiB (+23.9%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))`
  - The slope PASS margin is thin: +9.7% against a +10% bound (0.3 percentage points). Per-trial current VmHWM KiB (peak RSS): S19 low 47572, 45144, 47196, 48524, 47584 (median 47572) vs S20 high 52436, 52412, 27088, 52204, 32072 (median 52204). The S20 spread (27088..52436 KiB) is the allocator-dominated variance the eval card documents. The absolute plateau bound (98,304 KiB) passes on both current legs and both baseline legs with large headroom.
- S14 (noise-noop-20k): **PASS 5/5, zero-shed**. Verbatim: `PASS: noise-floor S14 noise-noop-20k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor`. Current S14 per-trial: 59997/60000/59978/59979/59980 requests, dropped=0, exit 0 on all five (median 59980). Baseline still sheds (981/808/857/925/946 dropped, exit 0 misreported) but baseline is not the ship gate.
- Plateau pair: `PASS: host-bound S19 rss-slope-low-60k — pass^k 5/5 (95% CI [57%, 100%])` and `PASS: host-bound S20 rss-slope-high-200k — pass^k 5/5 (95% CI [57%, 100%])`.

## S06 PTY detail (critical scenario, smoke tier)

S06 runs the real TUI (no `--quiet`) under `script(1)`; the probe sends SIGINT to the binary pid and checks alternate-screen entry, exit 130, and termios restore. Current-side evidence from `target/eval/20261213-101445/trials.jsonl`:

- Console line verbatim: `S06_current_t0: status=ok req=Some(40) p50=Some(1.3) p99=Some(1.4) dropped=Some(0) exit=Some(130) wall=2.1s grades=PPPP`
- JSONL current result: `status=ok`, `exit_code=130`, `tui_entered=true`, `terminal_restored=true`, `timed_out=false`, `wall_secs=2.056`, requests 40 (success 39 + failures 1, the 1 failure is the SIGINT-boundary `cancelled`; count-accounting grade passes).
- Restore grade verbatim: `pty-signal-restore` PASS — `tui_entered=Some(true) terminal_restored=Some(true) exit=Some(130) timed_out=false wall=2.1s`.
- Ship-gate line verbatim: `PASS: safety/report S06 pty-signal-restore — pass^k 1/1 (95% CI [21%, 100%]); contract requires every current trial to pass`.
- Baseline contrast (not the ship gate): `status=parse-failed`, exit 130, `terminal_restored=false` — `FAIL: S06 baseline pty-signal-restore [signal-no-restore] FAIL: tui_entered=Some(true) terminal_restored=Some(false) exit=Some(130) timed_out=false wall=9.1s`.
- S06 is a smoke-tier scenario; the full tier does not include S06. The smoke PASS above is the S06 evidence for this campaign.

## Delta vs prior PASS campaign (HEAD `03a83f8`, report commit `d5fcd21`)

| Item | Prior PASS (03a83f8) | This campaign (3d29ddd product) | Status |
|---|---|---|---|
| Smoke ship verdict | PASS, exit 0 (`20261213-094759`) | PASS, exit 0 (`20261213-101445`) | Identical |
| S06 current | status ok, exit 130, `terminal_restored=true`, wall 2.06 s, req 40 (40 success + 0 failures), p50/p95/p99 1.293/1.373/1.530 ms, grades PPPP | status ok, exit 130, `terminal_restored=true`, wall 2.06 s, req 40 (39 success + 1 SIGINT-boundary cancelled), p50/p95/p99 1.291/1.412/1.449 ms, grades PPPP | **Same outcome; small timing/count diff flagged**: p99 1.4 vs 1.5 ms (rounded), 1 cancelled at the signal boundary vs 0. Restore grade, exit, wall, and status are identical. No revamp interaction regression. |
| Full ship verdict | PASS, exit 0 (`20261213-094931`) | PASS, exit 0 (`20261213-101618`) | Identical |
| S14 current | 5/5 zero-shed, median 59997 req, p99 2.0 ms | 5/5 zero-shed, median 59980 req, p99 2.1 ms | Still PASS 5/5; median -17 req (-0.03%), within run noise |
| Slope current | 47412 -> 36732 KiB (-22.5%) PASS; plateau ok/ok | 47572 -> 52204 KiB (**+9.7%**) PASS; plateau ok/ok | **Positive RSS-timing diff flagged**: same low-leg median (+160 KiB), high-leg median +15,472 KiB vs prior. Still inside the one-sided +10% bound but with 0.3 pp margin (see Ship-gate outcome). Per-trial S20 spread is allocator-dominated (27,088..52,436 KiB). Not hidden; the bound was not loosened. |
| Slope baseline | 43636 -> 51900 KiB (+18.9%) FAIL | 41508 -> 51444 KiB (+23.9%) FAIL | Context only; real growth still fails the one-sided bound |
| Hot-path ceilings | held (3/12/14/2 allocs vs 24/32/32/3) | held (3/12/14/2 allocs vs 24/32/32/3) | Identical allocs/op |

Product-path identity statement: the revamp delta touches only `src/tui/*` (plus the `nucleo-matcher` dependency and docs). Every headless measuring path graded by smoke/full (scheduler, runner, metrics, reporting, eval graders) is byte-identical between `03a83f8` and `3d29ddd`. The two flagged diffs above (S06 cancel boundary count, S20 high-leg RSS median) are timing/allocator variance, not product-path changes; both still satisfy the unchanged gates.

## Hot-path bench (step 4)

Command: `./scripts/safe-cargo.sh bench --bench hot_path_bench`. Exit 0.

| Stage | ns/op | allocs/op | Ceiling | Within ceiling |
|---|---|---|---|---|
| PreparedRequest::new (static) | 37.0 | 2.00 | - | — |
| PreparedRequest::build (static) | 319.0 | 3.00 | 24 | yes |
| PreparedRequest::build (templated) | 655.9 | 12.00 | 32 | yes |
| TemplateEngine::execute_str | 867.7 | 14.00 | 32 | yes |
| wire: request -> headers | 22633.5 | - | - | — |
| wire: drain body to EOF | 243.5 | - | - | — |
| RunStats::record (200, no body) | 47.0 | 2.00 | 3 | yes |

Small-body wire: 128000 bytes over 2000 requests. Large-body transfer: 1600.00 MiB in 0.293s = 5453.1 MiB/s sequential.

## Release checks (no publish)

- crates.io version 0.1.3: HTTP 404. Body: `{"errors":[{"detail":"crate `rustress` does not have a version `0.1.3`"}]}` (checked with `-A rustress-ci`). Version decision unchanged: keep `0.1.3` (not published). Nothing was published or tagged.
- Plain dry-run: `PATH=/tmp/opencode/shim:$PATH ./scripts/safe-cargo.sh publish --dry-run`, run after committing this report on a clean tree — exit **0**. Verbatim tail: `Packaged 123 files, 1.7MiB (447.4KiB compressed)`, `warning: aborting upload due to dry run`. One packaging warning was emitted verbatim: `warning: package 'pin-project-lite v0.2.17' in Cargo.lock is yanked in registry 'crates-io'` with the note `help: consider updating to a version that is not yanked`. The warning did not fail the dry-run. No upload was performed.

## Unverified and skipped (plain list)

- No compare rerun: per campaign instruction, no compare tier was run. The prior compare on the pre-revamp scheduler/product code (`target/eval/20261213-093359/trials.jsonl`, HEAD `e26a09a`, exit 0, exploratory never-gating) stands as the competitor record; this campaign did not re-run it because the revamp changes no measuring path (see Delta).
- S18 ceiling-https: `skipped-unverified` in full (both sides). The harness has no TLS oracle.
- S23/S25 baseline trials record `parse-failed` statuses in the raw JSONL (baseline side, not the ship gate; current side passes). Read per-trial detail before citing S23/S25 baseline.
- Oracle limitations: the oracle serving thread is pinned to CPU 30, but harness/oracle process threads beyond that dedicated serving thread, the OS, and competitor processes are not otherwise isolated. Oracle `/infinite` and `/chunked` stream bytes are not counted server-side (handler returns first) — as stated in the harness tables below.
- S06 covers one form-drive → RUNNING → SIGINT path under `script(1)` (k=1 in smoke). Other revamp interactions (dialogs, palette, mouse, themes) are not driven by the eval harness; their correctness is unverified by this campaign. The claim proven here is narrow: the revamp TUI still enters, runs, takes SIGINT to exit 130, and restores termios.
- Slope margin: the current-side slope PASS at +9.7% has 0.3 pp margin on this run. A rerun could plausibly land on either side of +10% given the documented allocator variance (S20 trials 27,088..52,436 KiB). This run PASSes the unchanged bound; the margin risk is recorded, not smoothed over.
- Publish dry-run and crates.io status: see Release checks above.

## Superseded prior campaign summary

The prior campaign report (HEAD `03a83f8`, committed `d5fcd21`; smoke `20261213-094759` PASS, full `20261213-094931` PASS exit 0 with slope current 47412 -> 36732 KiB (-22.5%, one-sided) and S14 PASS 5/5 zero-shed, hot-path ceilings held, plain dry-run exit 101 on then-dirty concurrent `src/tui/*` edits, crates.io 0.1.3 HTTP 404) measured the pre-revamp binary. It is superseded by this report for the publish decision on the revamp binary and remains in git history. Its full verbatim tables are not repeated here; the delta table above carries its decisive numbers.

## Fresh measured tables

The two sections below are verbatim harness output. Each run overwrote `docs/eval/report.md`; this agent preserved each output before the next run and assembled this file from those copies. Every number traces to the cited `trials.jsonl`.

### Smoke tier (exit 0, ship PASS)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke`
Raw trials: `target/eval/20261213-101445/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `smoke` split `all` (k=1, 12 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 31 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Baseline: `/tmp/opencode/r012/bin/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-101445/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.2 | 8332 | 134.7 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.2 | 11008 | 133.3 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 8016 | 100.0 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 10900 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.2 | 1.4 | 1.5 | 1.5..1.5 | 7620 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.3 | 1.4 | 1.7 | 1.7..1.7 | 10792 | 100.0 | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 1263 | 6.4 | 443.6 | 501.2 | 501.2..501.2 | 9012 | 48.4 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 1302 | 6.4 | 6.9 | 501.5 | 501.5..501.5 | 12336 | 46.1 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S04 infinite-stream-abort (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 150 | 1516.5 | 2001.9 | 2001.9 | 2001.9..2001.9 | 11308 | — | cancelled-on-natural-end, drain-cap-exceeded |
| S04 infinite-stream-abort (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 150 | 2001.9 | 2001.9 | 2002.9 | 2002.9..2002.9 | 14560 | — | — |
| S06 pty-signal-restore (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | — | — | — | — | — | — | — | signal-no-restore, tool-status |
| S06 pty-signal-restore (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 40 | 1.3 | 1.4 | 1.4 | 1.4..1.4 | — | — | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 +0.0% (52.2 -> 52.2) | CPU µs/succ -1.0% (134.7 -> 133.3) | peak RSS KiB +32.1% (8332.0 -> 11008.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 -1.2% (0.3 -> 0.3) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +36.0% (8016.0 -> 10900.0)
- S03 stall-saturation-honesty: requests +3.1% (1263.0 -> 1302.0) | p99 +0.1% (501.2 -> 501.5) | CPU µs/succ -4.8% (48.4 -> 46.1) | peak RSS KiB +36.9% (9012.0 -> 12336.0)
- S04 infinite-stream-abort: requests +0.0% (150.0 -> 150.0) | p99 +0.1% (2001.9 -> 2002.9) | CPU µs/succ — | peak RSS KiB +28.8% (11308.0 -> 14560.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +9.8% (1.5 -> 1.7) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +41.6% (7620.0 -> 10792.0)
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
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 443.65ms vs oracle 6.44ms (tol max(5%, 2ms))
- S04 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S04 baseline infinite-bytes-capped [drain-cap-exceeded] FAIL: bytes=None requests=Some(150) per-request cap 8388608B (MAX_DRAINED_BODY_BYTES)
- S06 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S06 baseline pty-signal-restore [signal-no-restore] FAIL: tui_entered=Some(true) terminal_restored=Some(false) exit=Some(130) timed_out=false wall=9.1s

### Full tier (exit 0, ship PASS)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress`
Raw trials: `target/eval/20261213-101618/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `full` split `all` (k=5, 230 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 31 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 30 (requested CPU 30; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Baseline: `/tmp/rustress-012/target/release/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-101618/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 300 | 51.3 | 51.9 | 52.1 | 52.1..52.2 | 8320 | 101.0 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 300 | 51.2 | 51.9 | 52.1 | 52.1..52.1 | 11184 | 100.0 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 7860 | 100.0 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 11040 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.3 | 1.4 | 1.5 | 1.4..1.7 | 7740 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.2 | 1.4 | 1.7 | 1.5..1.7 | 10952 | 100.0 | — |
| S10 bimodal-tail (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.4 | 50.3 | 51.9 | 51.7..51.9 | 9212 | 45.0 | — |
| S10 bimodal-tail (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.3 | 50.3 | 51.9 | 51.8..52.0 | 12268 | 45.0 | — |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1960 | 51.4 | 52.1 | 52.3 | 52.2..52.4 | 9092 | 25.6 | cancelled-on-natural-end, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1960 | 51.5 | 52.1 | 52.3 | 52.3..52.4 | 12112 | 25.5 | — |
| S25 users-thinktime-noop (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 76 | — | missing-counts, missing-failures, missing-percentile, missing-queue-wait, tool-status |
| S25 users-thinktime-noop (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 490 | 1.2 | 1.4 | 1.5 | 1.5..1.7 | 11444 | 20.4 | — |
| S26 users-templated-header (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 26196 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 14868 | 13.7 | — |
| S26 users-templated-header (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 27278 | 1.2 | 1.2 | 1.2 | 1.2..1.3 | 18056 | 13.5 | — |
| S27 big-bytes-rehearsal (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 60 | 1.8 | 2.0 | 2.1 | 2.0..2.2 | 9660 | 1000.0 | missing-bytes |
| S27 big-bytes-rehearsal (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 60 | 1.8 | 1.9 | 2.0 | 2.0..2.2 | 13064 | 1000.0 | — |
| S28 heldout-flat50-250rps (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1000 | 51.2 | 51.8 | 52.1 | 52.0..52.1 | 8400 | 50.4 | cancelled-on-natural-end, failures-present |
| S28 heldout-flat50-250rps (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1000 | 51.2 | 51.9 | 52.1 | 52.0..52.1 | 12120 | 50.0 | — |
| S29 heldout-sized2048 (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 7784 | 100.0 | missing-bytes |
| S29 heldout-sized2048 (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 10976 | 100.0 | — |

## Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 2999 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 8576 | 16.7 | — |
| S12 noise-noop-1k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11704 | 16.7 | — |
| S13 noise-noop-5k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14998 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 11968 | 15.3 | — |
| S13 noise-noop-5k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14997 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 15048 | 14.0 | — |
| S14 noise-noop-20k (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59055 | 1.5 | 1.6 | 1.6 | 1.6..1.6 | 46788 | 14.0 | shed-at-noise-floor, shed-misreported |
| S14 noise-noop-20k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59980 | 1.5 | 1.6 | 2.1 | 2.0..2.1 | 58828 | 13.5 | — |

## Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59117 | 1.5 | 1.6 | 1.6 | 1.6..1.8 | 44932 | 13.9 | ceiling-shortfall, shed-at-ceiling, shed-misreported |
| S15 ceiling-64b (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59988 | 1.4 | 1.6 | 2.0 | 2.0..2.1 | 58520 | 13.5 | — |
| S16 ceiling-4kb (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14996 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 12008 | 15.3 | — |
| S16 ceiling-4kb (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14997 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 14984 | 14.7 | — |
| S17 ceiling-templated-5mib-body (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 3.3 | 14.5 | 48.8 | 48.6..49.2 | 197264 | 2892.0 | failures-present |
| S17 ceiling-templated-5mib-body (CUJ-2) | current | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 1.3 | 1.3 | 1.4 | 1.3..1.5 | 41840 | 371.6 | failures-present |
| S18 ceiling-https (CUJ-1) | baseline | 0 | skipped | — | — | — | — | — | — | — | — | — | — |
| S18 ceiling-https (CUJ-1) | current | 0 | skipped | — | — | — | — | — | — | — | — | — | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1262 | 6.4 | 445.7 | 501.5 | 501.5..501.8 | 9068 | 56.5 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1302 | 6.4 | 6.8 | 501.5 | 501.5..502.0 | 12340 | 46.1 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-60k (CUJ-3) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 59998 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 41508 | 14.3 | — |
| S19 rss-slope-low-60k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 59994 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 47572 | 13.7 | — |
| S20 rss-slope-high-200k (CUJ-3) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 199998 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 51444 | 13.7 | — |
| S20 rss-slope-high-200k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 199993 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 52204 | 13.1 | — |
| S21 concurrency-big-rss (CUJ-4) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.8 | 2.0 | 2.1 | 2.0..2.2 | 9756 | 933.3 | — |
| S21 concurrency-big-rss (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.8 | 2.0 | 2.1 | 2.0..2.1 | 12836 | 933.3 | — |
| S22 fd-highwater-200users (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 275336 | 2.1 | 2.2 | 2.2 | 2.2..2.3 | 59560 | 10.9 | — |
| S22 fd-highwater-200users (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 272351 | 2.2 | 2.2 | 2.2 | 2.2..2.3 | 60024 | 10.9 | — |
| S23 low-rps-cancel (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 7508 | — | cancel-slow, missing-exit, tool-status |
| S23 low-rps-cancel (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 2 | 1.9 | 51.3 | 51.3 | 51.3..51.3 | 10632 | 0.0 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 -0.1% (52.1 -> 52.1) | CPU µs/succ -1.0% (101.0 -> 100.0) | peak RSS KiB +34.4% (8320.0 -> 11184.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +2.3% (0.3 -> 0.3) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +40.5% (7860.0 -> 11040.0)
- S03 stall-saturation-honesty: requests +3.2% (1262.0 -> 1302.0) | p99 +0.0% (501.5 -> 501.5) | CPU µs/succ -18.4% (56.5 -> 46.1) | peak RSS KiB +36.1% (9068.0 -> 12340.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +11.1% (1.5 -> 1.7) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +41.5% (7740.0 -> 10952.0)
- S10 bimodal-tail: requests +0.0% (4000.0 -> 4000.0) | p99 -0.1% (51.9 -> 51.9) | CPU µs/succ +0.0% (45.0 -> 45.0) | peak RSS KiB +33.2% (9212.0 -> 12268.0)
- S12 noise-noop-1k: requests +0.0% (2999.0 -> 3000.0) | p99 -0.1% (1.1 -> 1.1) | CPU µs/succ -0.0% (16.7 -> 16.7) | peak RSS KiB +36.5% (8576.0 -> 11704.0)
- S13 noise-noop-5k: requests -0.0% (14998.0 -> 14997.0) | p99 -0.3% (1.2 -> 1.2) | CPU µs/succ -8.7% (15.3 -> 14.0) | peak RSS KiB +25.7% (11968.0 -> 15048.0)
- S14 noise-noop-20k: requests +1.6% (59055.0 -> 59980.0) | p99 +26.4% (1.6 -> 2.1) | CPU µs/succ -3.8% (14.0 -> 13.5) | peak RSS KiB +25.7% (46788.0 -> 58828.0)
- S15 ceiling-64b: requests +1.5% (59117.0 -> 59988.0) | p99 +24.0% (1.6 -> 2.0) | CPU µs/succ -2.7% (13.9 -> 13.5) | peak RSS KiB +30.2% (44932.0 -> 58520.0)
- S16 ceiling-4kb: requests +0.0% (14996.0 -> 14997.0) | p99 -33.3% (0.1 -> 0.1) | CPU µs/succ -4.3% (15.3 -> 14.7) | peak RSS KiB +24.8% (12008.0 -> 14984.0)
- S17 ceiling-templated-5mib-body: requests +0.0% (600.0 -> 600.0) | p99 -97.2% (48.8 -> 1.4) | CPU µs/succ -87.1% (2892.0 -> 371.6) | peak RSS KiB -78.8% (197264.0 -> 41840.0)
- S18 ceiling-https: requests — | p99 — | CPU µs/succ — | peak RSS KiB —
- S19 rss-slope-low-60k: requests -0.0% (59998.0 -> 59994.0) | p99 -1.8% (1.3 -> 1.3) | CPU µs/succ -4.6% (14.3 -> 13.7) | peak RSS KiB +14.6% (41508.0 -> 47572.0)
- S20 rss-slope-high-200k: requests -0.0% (199998.0 -> 199993.0) | p99 -1.8% (1.3 -> 1.3) | CPU µs/succ -4.4% (13.7 -> 13.1) | peak RSS KiB +1.5% (51444.0 -> 52204.0)
- S21 concurrency-big-rss: requests +0.0% (150.0 -> 150.0) | p99 -2.6% (2.1 -> 2.1) | CPU µs/succ +0.0% (933.3 -> 933.3) | peak RSS KiB +31.6% (9756.0 -> 12836.0)
- S22 fd-highwater-200users: requests -1.1% (275336.0 -> 272351.0) | p99 +0.8% (2.2 -> 2.2) | CPU µs/succ +0.5% (10.9 -> 10.9) | peak RSS KiB +0.8% (59560.0 -> 60024.0)
- S23 low-rps-cancel: requests — | p99 — | CPU µs/succ — | peak RSS KiB +41.6% (7508.0 -> 10632.0)
- S24 users-flat50-accuracy: requests +0.0% (1960.0 -> 1960.0) | p99 +0.1% (52.3 -> 52.3) | CPU µs/succ -0.4% (25.6 -> 25.5) | peak RSS KiB +33.2% (9092.0 -> 12112.0)
- S25 users-thinktime-noop: requests — | p99 — | CPU µs/succ — | peak RSS KiB +14957.9% (76.0 -> 11444.0)
- S26 users-templated-header: requests +4.1% (26196.0 -> 27278.0) | p99 -0.2% (1.2 -> 1.2) | CPU µs/succ -1.7% (13.7 -> 13.5) | peak RSS KiB +21.4% (14868.0 -> 18056.0)
- S27 big-bytes-rehearsal: requests +0.0% (60.0 -> 60.0) | p99 -1.7% (2.1 -> 2.0) | CPU µs/succ +0.0% (1000.0 -> 1000.0) | peak RSS KiB +35.2% (9660.0 -> 13064.0)
- S28 heldout-flat50-250rps: requests +0.0% (1000.0 -> 1000.0) | p99 +0.0% (52.1 -> 52.1) | CPU µs/succ -0.7% (50.4 -> 50.0) | peak RSS KiB +44.3% (8400.0 -> 12120.0)
- S29 heldout-sized2048: requests +0.0% (600.0 -> 600.0) | p99 +0.0% (0.3 -> 0.3) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +41.0% (7784.0 -> 10976.0)

## Memory slope pair verdicts (S19 60k vs S20 200k at 10k/s, post-plateau one-sided +10% growth (high <= low x1.10) and plateau bound 98304 KiB)

- FAIL: rss-slope-baseline (post-plateau (ring capacity 50000 entries): median VmHWM low 41508 KiB -> high 51444 KiB (+23.9%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))
- PASS: rss-slope-current (post-plateau (ring capacity 50000 entries): median VmHWM low 47572 KiB -> high 52204 KiB (+9.7%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok))

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S02 sized4096-capture — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: safety/report S03 stall-saturation-honesty — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: safety/report S05 report-roundtrip — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: accuracy S10 bimodal-tail — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: noise-floor S12 noise-noop-1k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: noise-floor S13 noise-noop-5k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: noise-floor S14 noise-noop-20k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: ceiling-vs-baseline S15 ceiling-64b — median completed current 59988 vs baseline 59117 (within-noise floor 99%); zero-shed detail in pillar table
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
- PASS: rss-slope — post-plateau (ring capacity 50000 entries): median VmHWM low 47572 KiB -> high 52204 KiB (+9.7%, one-sided growth bound +10% i.e. high <= low x1.10); plateau bound 98304 KiB (low ok, high ok)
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
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 445.44ms vs oracle 6.49ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 446.98ms vs oracle 6.51ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 445.69ms vs oracle 6.47ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=339 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 446.21ms vs oracle 6.44ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 444.42ms vs oracle 6.49ms (tol max(5%, 2ms))
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=981 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(981) valid=Some(false) exit=Some(0) requests=Some(59005) oracle=59005
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=808 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(808) valid=Some(false) exit=Some(0) requests=Some(59178) oracle=59178
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=857 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(857) valid=Some(false) exit=Some(0) requests=Some(59129) oracle=59129
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=925 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(925) valid=Some(false) exit=Some(0) requests=Some(59055) oracle=59055
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=946 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(946) valid=Some(false) exit=Some(0) requests=Some(59033) oracle=59033
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=773 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(773) valid=Some(false) exit=Some(0) requests=Some(59204)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59204) oracle=59204 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=917 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(917) valid=Some(false) exit=Some(0) requests=Some(59079)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59079) oracle=59079 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=883 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(883) valid=Some(false) exit=Some(0) requests=Some(59117)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59117) oracle=59117 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=971 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(971) valid=Some(false) exit=Some(0) requests=Some(59028)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59028) oracle=59028 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=779 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(779) valid=Some(false) exit=Some(0) requests=Some(59209)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59209) oracle=59209 offered=60000 (tol 600)
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=5 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=9 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=16 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=28 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=11 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=8 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=26 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=23 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=8 on a clean scenario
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
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=19 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=15 on a clean scenario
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
- S28 baseline trial-zero-failures [failures-present] FAIL: failures=8 on a clean scenario
- S28 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S29 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
