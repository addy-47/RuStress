# Eval Report — Ticket 06 campaign (2026-12-13)

## Campaign identity

- Date: 2026-12-13 (host local time +0530).
- HEAD: `d0c0ecc0c609f355fd019aea983fc3902acb7e8d` (`fix(gates): close gate10 suffix + gate12 guard bypasses (review round 2)`).
- Current binary: `target/release/rustress` — `rustress 0.1.3`. The agent rebuilt it from HEAD before measuring. The prior binary predated HEAD.
- Baseline binary: `rustress 0.1.2`. For smoke: `/tmp/opencode/r012/bin/rustress`. For full and compare: `/tmp/rustress-012/target/release/rustress`, built from a clean `git worktree add /tmp/rustress-012 v0.1.2` (detached HEAD `f8bf652`). Build exit 0. Both paths print `rustress 0.1.2`.
- Competitors: wrk2 `wrk 4.0.0 [epoll]` (`/usr/local/bin/wrk2`); k6 `v2.4.0 (commit/dd9395906d, go1.26.11, linux/amd64)` (`/usr/local/bin/k6`); oha `1.17.0` (`/root/.cargo/bin/oha`); vegeta at `/root/go/bin/vegeta` (see correction below).
- Host: Linux 6.17.0-22-generic, 32 CPUs. Generator pinned via taskset (last CPU). Oracle target runs in-process and unpinned. This limitation binds every latency number below.
- Method: sequential runs, one discarded warmup per scenario and side, alternating side order per trial. Full and compare use the harness defaults (split `all`).

Correction to the ticket premise: the ticket states vegeta is absent. That claim is false on this host. Plain `which vegeta` misses it. The harness finds `~/go/bin/vegeta`. Vegeta was measured live in compare (18 records). No vegeta row below is a skip.

## Commands, exits, and ship-gate verdicts

| # | Command (after `PATH=/tmp/opencode/shim:$PATH`) | Exit | Verdict |
|---|---|---|---|
| 0 | `./scripts/safe-cargo.sh build --release` (refresh current binary from HEAD) | 0 | — |
| 1 | `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke` | 0 | Smoke ship verdict PASS (current side) |
| 2 | `git worktree add /tmp/rustress-012 v0.1.2`, then `./scripts/safe-cargo.sh build --release` in that worktree | 0 | Isolated `rustress 0.1.2` confirmed |
| 3a | `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress` | 1 | Full ship verdict **BLOCK** (current side) |
| 3b | `./scripts/safe-cargo.sh bench --bench eval -- --tier compare --baseline /tmp/rustress-012/target/release/rustress --competitors oha,vegeta,wrk2,k6` | 0 | Compare is exploratory. The harness always exits 0 for compare. Its PASS line is not a ship gate. |
| 5 | `./scripts/safe-cargo.sh bench --bench hot_path_bench` | 0 | All allocation ceilings held (see below) |
| 6 | `curl -s -A rustress-ci https://crates.io/api/v1/crates/rustress/0.1.3 -w %{http_code}` and crates.io crate index | 0 (HTTP 404 for 0.1.3) | 0.1.3 is not published. Latest published version is 0.1.2. |
| 6 | `./scripts/safe-cargo.sh publish --dry-run` (two plain attempts) | 101 both times | Blocked by uncommitted changes (details below) |
| 6 | `./scripts/safe-cargo.sh publish --dry-run --allow-dirty` (one packaging probe) | 101 | Blocked by a tracked filename containing `:` (details below) |

No code was edited for this campaign. No grader was loosened. No version was bumped. Nothing was published or tagged.

Wiring note (step 2): `benches/eval/main.rs` accepts `--baseline PATH`. The compare tier includes the baseline side only when `--baseline` is explicit. The agent passed it explicitly. No code edit was needed.

## Ship-gate outcome (measured)

- Smoke: PASS. Every enforced current-side line passed at k=1. Raw trials: `target/eval/20261213-081121/trials.jsonl` (12 recorded trials).
- Full: **BLOCK**. The harness wrote the full report, then exited 1. Two enforced lines failed on the current side:
  - `FAIL: noise-floor S14 noise-noop-20k — pass^k 0/5 (95% CI [0%, 43%]); a shedding run cannot pass the noise floor`. Current shed 797–960 scheduled requests per trial at 20k offered rate, flagged the measurement invalid, and exited 1. The shedding was honest. The zero-shed requirement still failed.
  - `FAIL: rss-slope — median VmHWM low 14328 KiB -> high 46792 KiB (+226.6%, bound ±10%)`. The baseline side also failed this pair: `FAIL: rss-slope-baseline (median VmHWM low 11620 KiB -> high 50540 KiB (+334.9%, bound ±10%))`. Pair layout: S19 10k vs S20 200k at 10k/s.
- Full detail that does not block the gate but binds reading: S15 ceiling trials shed on both sides; the ceiling-vs-baseline ship line passed (median completed current 59145 vs baseline 59115). S17 per-trial `failures-present` grades failed on both sides (current failures 9–26 per trial); the S17 ceiling-vs-baseline ship line passed (600 vs 600 completed). Numbers trace to `target/eval/20261213-081404/trials.jsonl` (230 recorded trials).
- Compare: 108 recorded trials in `target/eval/20261213-083225/trials.jsonl`. All four competitors ran. Vegeta ran live (see correction above). Compare numbers are exploratory and gate nothing.

The full BLOCK is a measured release stop. The agent did not fix product code and did not loosen any grader, per ticket instructions. The architect owns the next decision.

## Hot-path bench (step 5)

Command: `./scripts/safe-cargo.sh bench --bench hot_path_bench`. Exit 0.

| Stage | ns/op | allocs/op | Ceiling | Within ceiling |
|---|---|---|---|---|
| PreparedRequest::new (static) | 37.4 | 2.00 | - | — |
| PreparedRequest::build (static) | 314.7 | 3.00 | 24 | yes |
| PreparedRequest::build (templated) | 655.6 | 12.00 | 32 | yes |
| TemplateEngine::execute_str | 865.4 | 14.00 | 32 | yes |
| wire: request -> headers | 22192.8 | - | - | — |
| wire: drain body to EOF | 212.6 | - | - | — |
| RunStats::record (200, no body) | 47.7 | 2.00 | 3 | yes |

Small-body wire: 128000 bytes over 2000 requests. Large-body transfer: 1600.00 MiB in 0.304 s = 5262.6 MiB/s sequential.

## Release checks (step 6, no publish)

- crates.io version 0.1.3: HTTP 404. Body: `{"errors":[{"detail":"crate `rustress` does not have a version `0.1.3`"}]}`.
- crates.io crate index: `max_version: 0.1.2`, `newest: 0.1.2`, versions `['0.1.2', '0.1.1', '0.1.0']`.
- Plain dry-run (`./scripts/safe-cargo.sh publish --dry-run`), attempt 1 and attempt 2: exit 101 both times. Verbatim cause: `error: 9 files in the working directory contain changes that were not yet committed into git:` followed by `.scratch/production-013/PLAN.md`, the seven `.scratch/production-013/issues/*.md` files, `.scratch/test-consolidation-audit.md`, and `docs/eval/report.md`. The scratch files predate this campaign and sit outside this ticket whitelist. This ticket commits only `docs/eval/report.md`.
- Packaging probe (`--allow-dirty`): exit 101. Verbatim: ``error: cannot package a filename with a special character `:`: .scratch/phase1-hardening/issues/13-cli-hygiene:-streams,-tty,-conflicts,-missing-flags.md``. That file is tracked (22 tracked files under `.scratch/phase1-hardening/`). `Cargo.toml` `exclude` does not list `/.scratch`. A real publish will hit this error until the architect excludes `.scratch` or untracks/renames those files. This ticket forbids `Cargo.toml` edits, so the agent changed nothing.
- Version recommendation: keep `0.1.3`. The registry has no 0.1.3, so no bump to 0.1.4 is required by registry state. Publish stays blocked by the full ship BLOCK and by the packaging defects above. The architect approves any bump.

## Unverified and skipped (plain list)

- Vegeta: measured live this campaign at `/root/go/bin/vegeta`. Upstream version fields are blank (`Version:` / `Commit:` / `Date:` empty, `Runtime: go1.27.4 linux/amd64`). The adapter source header in `benches/eval/adapters/vegeta.rs` still claims vegeta is unverified on this host. That comment is stale after this campaign. It sits outside this ticket whitelist.
- Oracle limitation: the oracle target runs in-process on harness threads and is unpinned. Only the generator is pinned. This binds all latency comparisons.
- S18 ceiling-https: `skipped-unverified` in full. The harness has no TLS oracle.
- Slope pair: measured FAIL on both sides (current +226.6%, baseline +334.9%, bound ±10%). It is a gate failure, not a skip.
- S14 noise-noop-20k: measured 0/5 on current. Shedding was flagged honestly (invalid measurement, exit 1). It is a gate failure, not a skip.
- S17 ceiling-templated-5mib-body: measured. Per-trial `failures-present` failed on both sides. The ceiling-vs-baseline ship line passed. Read the per-trial detail in the full tables below before citing S17.
- S15 ceiling-64b: measured. Both sides shed at the offered overload. Current flagged and exited 1. Baseline completed a similar count. The ship line for S15 passed on completed-count parity.
- PTY probe S06: measured in smoke only (real TUI form via script(1)). Current passed. Baseline parse-failed under the probe. See the smoke tables below.
- Oracle `/infinite` and `/chunked` stream bytes are not counted server-side. The harness report states this in its unverified section.
- Competitor adapters do not report dropped counts or average queue wait. Their accuracy grades bind counts, bytes where parsed, and percentiles only.

## Fresh measured tables

The three sections below are verbatim harness output. Each run overwrote `docs/eval/report.md`. The agent preserved each output before the next run and assembled this file from those copies. Every number traces to the cited `trials.jsonl`.

### Smoke tier (exit 0, ship PASS)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier smoke`
Raw trials: `target/eval/20261213-081121/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `smoke` split `all` (k=1, 12 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset (last CPU); oracle target runs in-process in the harness and is unpinned
- Baseline: `/tmp/opencode/r012/bin/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-081121/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 300 | 51.3 | 51.9 | 52.2 | 52.2..52.2 | 8156 | 134.7 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 300 | 51.2 | 52.0 | 52.1 | 52.1..52.1 | 10728 | 100.0 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 7820 | 116.7 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 10812 | 133.3 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.3 | 1.6 | 1.8 | 1.8..1.8 | 7564 | 100.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 200 | 1.3 | 1.4 | 1.7 | 1.7..1.7 | 10704 | 100.0 | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 1262 | 6.3 | 444.7 | 501.5 | 501.5..501.5 | 9060 | 40.4 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 1261 | 6.4 | 500.5 | 501.8 | 501.8..501.8 | 11700 | 55.5 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S04 infinite-stream-abort (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | 150 | 1515.5 | 2001.9 | 2001.9 | 2001.9..2001.9 | 11460 | — | cancelled-on-natural-end, drain-cap-exceeded |
| S04 infinite-stream-abort (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 150 | 2001.9 | 2001.9 | 2001.9 | 2001.9..2001.9 | 14392 | — | — |
| S06 pty-signal-restore (CUJ-3) | baseline | 1 | 0/1 | 0.00 | [0%, 79%] | — | — | — | — | — | — | — | signal-no-restore, tool-status |
| S06 pty-signal-restore (CUJ-3) | current | 1 | 1/1 | 1.00 | [21%, 100%] | 40 | 1.3 | 1.3 | 1.7 | 1.7..1.7 | — | — | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 -0.1% (52.2 -> 52.1) | CPU µs/succ -25.7% (134.7 -> 100.0) | peak RSS KiB +31.5% (8156.0 -> 10728.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +14.5% (0.3 -> 0.3) | CPU µs/succ +14.3% (116.7 -> 133.3) | peak RSS KiB +38.3% (7820.0 -> 10812.0)
- S03 stall-saturation-honesty: requests -0.1% (1262.0 -> 1261.0) | p99 +0.1% (501.5 -> 501.8) | CPU µs/succ +37.4% (40.4 -> 55.5) | peak RSS KiB +29.1% (9060.0 -> 11700.0)
- S04 infinite-stream-abort: requests +0.0% (150.0 -> 150.0) | p99 +0.0% (2001.9 -> 2001.9) | CPU µs/succ — | peak RSS KiB +25.6% (11460.0 -> 14392.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 -6.4% (1.8 -> 1.7) | CPU µs/succ +0.0% (100.0 -> 100.0) | peak RSS KiB +41.5% (7564.0 -> 10704.0)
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
- Oracle CPU isolation NOT provided: the oracle target runs in-process on harness threads (unpinned); only the generator is pinned via taskset when available. Oracle CPU contention is a documented limitation of this harness, not a measured impossibility.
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
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 444.67ms vs oracle 6.41ms (tol max(5%, 2ms))
- S04 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S04 baseline infinite-bytes-capped [drain-cap-exceeded] FAIL: bytes=None requests=Some(150) per-request cap 8388608B (MAX_DRAINED_BODY_BYTES)
- S06 baseline trial-status-ok [tool-status] FAIL: status=parse-failed (adapter must report ok; parse/spawn/timeout fail here)
- S06 baseline pty-signal-restore [signal-no-restore] FAIL: tui_entered=Some(true) terminal_restored=Some(false) exit=Some(130) timed_out=false wall=9.1s

### Full tier (exit 1, ship BLOCK)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier full --baseline /tmp/rustress-012/target/release/rustress`
Raw trials: `target/eval/20261213-081404/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `full` split `all` (k=5, 230 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset (last CPU); oracle target runs in-process in the harness and is unpinned
- Baseline: `/tmp/rustress-012/target/release/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-081404/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 300 | 51.3 | 52.0 | 52.2 | 52.1..52.2 | 8312 | 134.7 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.3 | 10996 | 133.3 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.1 | 0.3 | 0.3 | 0.3..0.3 | 7748 | 116.7 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 10840 | 116.7 | — |
| S05 report-roundtrip (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.3 | 1.6 | 1.7 | 1.7..1.7 | 7720 | 150.0 | — |
| S05 report-roundtrip (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 200 | 1.3 | 1.6 | 1.7 | 1.7..1.7 | 10676 | 150.0 | — |
| S10 bimodal-tail (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.4 | 50.4 | 51.9 | 51.9..52.0 | 9144 | 35.0 | — |
| S10 bimodal-tail (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 4000 | 6.4 | 50.3 | 51.9 | 51.8..51.9 | 11952 | 45.0 | — |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 5 | 2/5 | 1.00 | [12%, 77%] | 1960 | 51.6 | 52.2 | 52.4 | 52.4..52.6 | 9124 | 25.8 | cancelled-on-natural-end, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1960 | 51.5 | 52.3 | 52.5 | 52.5..52.5 | 11888 | 25.5 | — |
| S25 users-thinktime-noop (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 76 | — | missing-counts, missing-failures, missing-percentile, missing-queue-wait, tool-status |
| S25 users-thinktime-noop (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 490 | 1.2 | 1.6 | 1.8 | 1.6..1.9 | 11184 | 40.8 | — |
| S26 users-templated-header (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 26338 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 14844 | 14.0 | — |
| S26 users-templated-header (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 26611 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 17760 | 13.5 | — |
| S27 big-bytes-rehearsal (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 60 | 1.9 | 2.3 | 2.5 | 2.3..2.6 | 9936 | 1000.0 | missing-bytes |
| S27 big-bytes-rehearsal (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 60 | 1.9 | 2.4 | 2.5 | 2.4..3.5 | 12800 | 1000.0 | — |
| S28 heldout-flat50-250rps (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1000 | 51.2 | 51.9 | 52.2 | 52.1..52.2 | 8708 | 70.5 | cancelled-on-natural-end, failures-present |
| S28 heldout-flat50-250rps (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1000 | 51.2 | 51.9 | 52.2 | 52.1..52.2 | 11772 | 70.0 | — |
| S29 heldout-sized2048 (CUJ-4) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 7812 | 116.7 | missing-bytes |
| S29 heldout-sized2048 (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 10788 | 133.3 | — |

## Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 8568 | 20.0 | — |
| S12 noise-noop-1k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11352 | 16.7 | — |
| S13 noise-noop-5k (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14998 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 12012 | 14.7 | — |
| S13 noise-noop-5k (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14996 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 14616 | 14.7 | — |
| S14 noise-noop-20k (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59104 | 1.5 | 1.7 | 1.7 | 1.6..1.7 | 45440 | 14.4 | shed-at-noise-floor, shed-misreported |
| S14 noise-noop-20k (CUJ-1) | current | 5 | 0/5 | 0.00 | [0%, 43%] | 59081 | 1.4 | 1.6 | 1.6 | 1.6..1.7 | 50952 | 13.9 | shed-at-noise-floor |

## Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b (CUJ-1) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 59115 | 1.5 | 1.7 | 1.7 | 1.6..1.7 | 45160 | 14.4 | ceiling-shortfall, shed-at-ceiling, shed-misreported |
| S15 ceiling-64b (CUJ-1) | current | 5 | 0/5 | 0.00 | [0%, 43%] | 59145 | 1.5 | 1.7 | 1.7 | 1.7..1.7 | 49532 | 13.9 | ceiling-shortfall, shed-at-ceiling |
| S16 ceiling-4kb (CUJ-1) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 14996 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 11936 | 15.3 | — |
| S16 ceiling-4kb (CUJ-1) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 14997 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 14672 | 14.7 | — |
| S17 ceiling-templated-5mib-body (CUJ-2) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 3.3 | 12.2 | 49.1 | 46.0..49.4 | 192096 | 2950.5 | failures-present |
| S17 ceiling-templated-5mib-body (CUJ-2) | current | 5 | 0/5 | 0.00 | [0%, 43%] | 600 | 1.3 | 1.3 | 1.4 | 1.3..1.4 | 41680 | 359.0 | failures-present |
| S18 ceiling-https (CUJ-1) | baseline | 0 | skipped | — | — | — | — | — | — | — | — | — | — |
| S18 ceiling-https (CUJ-1) | current | 0 | skipped | — | — | — | — | — | — | — | — | — | — |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | 1263 | 6.4 | 443.4 | 501.5 | 501.2..501.8 | 9132 | 64.6 | cancelled-on-natural-end, latency-accuracy, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 1261 | 6.4 | 500.5 | 501.5 | 501.5..501.8 | 11920 | 47.6 | — |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-10k (CUJ-3) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 9998 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 11620 | 14.0 | — |
| S19 rss-slope-low-10k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 9992 | 1.2 | 1.3 | 1.3 | 1.3..1.4 | 14328 | 14.0 | — |
| S20 rss-slope-high-200k (CUJ-3) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 199992 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 50540 | 13.9 | — |
| S20 rss-slope-high-200k (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 199997 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 46792 | 13.4 | — |
| S21 concurrency-big-rss (CUJ-4) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.9 | 2.4 | 2.5 | 2.4..2.6 | 9884 | 1000.0 | — |
| S21 concurrency-big-rss (CUJ-4) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 150 | 1.9 | 2.4 | 2.4 | 2.3..3.6 | 12740 | 1066.7 | — |
| S22 fd-highwater-200users (CUJ-2) | baseline | 5 | 5/5 | 1.00 | [57%, 100%] | 260395 | 2.3 | 2.9 | 3.1 | 3.1..3.2 | 59600 | 11.5 | — |
| S22 fd-highwater-200users (CUJ-2) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 257445 | 2.3 | 2.9 | 3.1 | 3.1..3.2 | 59568 | 11.5 | — |
| S23 low-rps-cancel (CUJ-3) | baseline | 5 | 0/5 | 0.00 | [0%, 43%] | — | — | — | — | — | 7528 | — | cancel-slow, missing-exit, tool-status |
| S23 low-rps-cancel (CUJ-3) | current | 5 | 5/5 | 1.00 | [57%, 100%] | 2 | 1.9 | 51.3 | 51.3 | 51.3..51.5 | 10464 | 0.0 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 +0.0% (52.2 -> 52.2) | CPU µs/succ -1.0% (134.7 -> 133.3) | peak RSS KiB +32.3% (8312.0 -> 10996.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +1.1% (0.3 -> 0.3) | CPU µs/succ +0.0% (116.7 -> 116.7) | peak RSS KiB +39.9% (7748.0 -> 10840.0)
- S03 stall-saturation-honesty: requests -0.2% (1263.0 -> 1261.0) | p99 +0.0% (501.5 -> 501.5) | CPU µs/succ -26.3% (64.6 -> 47.6) | peak RSS KiB +30.5% (9132.0 -> 11920.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +1.1% (1.7 -> 1.7) | CPU µs/succ +0.0% (150.0 -> 150.0) | peak RSS KiB +38.3% (7720.0 -> 10676.0)
- S10 bimodal-tail: requests +0.0% (4000.0 -> 4000.0) | p99 +0.0% (51.9 -> 51.9) | CPU µs/succ +28.6% (35.0 -> 45.0) | peak RSS KiB +30.7% (9144.0 -> 11952.0)
- S12 noise-noop-1k: requests +0.0% (3000.0 -> 3000.0) | p99 +0.2% (1.1 -> 1.1) | CPU µs/succ -16.6% (20.0 -> 16.7) | peak RSS KiB +32.5% (8568.0 -> 11352.0)
- S13 noise-noop-5k: requests -0.0% (14998.0 -> 14996.0) | p99 +0.2% (1.2 -> 1.2) | CPU µs/succ +0.0% (14.7 -> 14.7) | peak RSS KiB +21.7% (12012.0 -> 14616.0)
- S14 noise-noop-20k: requests -0.0% (59104.0 -> 59081.0) | p99 -5.5% (1.7 -> 1.6) | CPU µs/succ -3.6% (14.4 -> 13.9) | peak RSS KiB +12.1% (45440.0 -> 50952.0)
- S15 ceiling-64b: requests +0.1% (59115.0 -> 59145.0) | p99 -0.9% (1.7 -> 1.7) | CPU µs/succ -3.5% (14.4 -> 13.9) | peak RSS KiB +9.7% (45160.0 -> 49532.0)
- S16 ceiling-4kb: requests +0.0% (14996.0 -> 14997.0) | p99 -34.9% (0.1 -> 0.1) | CPU µs/succ -4.4% (15.3 -> 14.7) | peak RSS KiB +22.9% (11936.0 -> 14672.0)
- S17 ceiling-templated-5mib-body: requests +0.0% (600.0 -> 600.0) | p99 -97.2% (49.1 -> 1.4) | CPU µs/succ -87.8% (2950.5 -> 359.0) | peak RSS KiB -78.3% (192096.0 -> 41680.0)
- S18 ceiling-https: requests — | p99 — | CPU µs/succ — | peak RSS KiB —
- S19 rss-slope-low-10k: requests -0.1% (9998.0 -> 9992.0) | p99 -0.7% (1.3 -> 1.3) | CPU µs/succ +0.0% (14.0 -> 14.0) | peak RSS KiB +23.3% (11620.0 -> 14328.0)
- S20 rss-slope-high-200k: requests +0.0% (199992.0 -> 199997.0) | p99 -0.5% (1.3 -> 1.3) | CPU µs/succ -3.2% (13.9 -> 13.4) | peak RSS KiB -7.4% (50540.0 -> 46792.0)
- S21 concurrency-big-rss: requests +0.0% (150.0 -> 150.0) | p99 -1.7% (2.5 -> 2.4) | CPU µs/succ +6.7% (1000.0 -> 1066.7) | peak RSS KiB +28.9% (9884.0 -> 12740.0)
- S22 fd-highwater-200users: requests -1.1% (260395.0 -> 257445.0) | p99 +1.1% (3.1 -> 3.1) | CPU µs/succ +0.5% (11.5 -> 11.5) | peak RSS KiB -0.1% (59600.0 -> 59568.0)
- S23 low-rps-cancel: requests — | p99 — | CPU µs/succ — | peak RSS KiB +39.0% (7528.0 -> 10464.0)
- S24 users-flat50-accuracy: requests +0.0% (1960.0 -> 1960.0) | p99 +0.1% (52.4 -> 52.5) | CPU µs/succ -1.0% (25.8 -> 25.5) | peak RSS KiB +30.3% (9124.0 -> 11888.0)
- S25 users-thinktime-noop: requests — | p99 — | CPU µs/succ — | peak RSS KiB +14615.8% (76.0 -> 11184.0)
- S26 users-templated-header: requests +1.0% (26338.0 -> 26611.0) | p99 -0.6% (1.3 -> 1.3) | CPU µs/succ -3.5% (14.0 -> 13.5) | peak RSS KiB +19.6% (14844.0 -> 17760.0)
- S27 big-bytes-rehearsal: requests +0.0% (60.0 -> 60.0) | p99 +3.2% (2.5 -> 2.5) | CPU µs/succ +0.0% (1000.0 -> 1000.0) | peak RSS KiB +28.8% (9936.0 -> 12800.0)
- S28 heldout-flat50-250rps: requests +0.0% (1000.0 -> 1000.0) | p99 +0.1% (52.2 -> 52.2) | CPU µs/succ -0.7% (70.5 -> 70.0) | peak RSS KiB +35.2% (8708.0 -> 11772.0)
- S29 heldout-sized2048: requests +0.0% (600.0 -> 600.0) | p99 -1.5% (0.3 -> 0.3) | CPU µs/succ +14.3% (116.7 -> 133.3) | peak RSS KiB +38.1% (7812.0 -> 10788.0)

## Memory slope pair verdicts (S19 10k vs S20 200k at 10k/s, ±10%)

- FAIL: rss-slope-baseline (median VmHWM low 11620 KiB -> high 50540 KiB (+334.9%, bound ±10%))
- FAIL: rss-slope-current (median VmHWM low 14328 KiB -> high 46792 KiB (+226.6%, bound ±10%))

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S02 sized4096-capture — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: safety/report S03 stall-saturation-honesty — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: safety/report S05 report-roundtrip — pass^k 5/5 (95% CI [57%, 100%]); contract requires every current trial to pass
- PASS: accuracy S10 bimodal-tail — pass^k 5/5 (95% CI [57%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: noise-floor S12 noise-noop-1k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- PASS: noise-floor S13 noise-noop-5k — pass^k 5/5 (95% CI [57%, 100%]); a shedding run cannot pass the noise floor
- FAIL: noise-floor S14 noise-noop-20k — pass^k 0/5 (95% CI [0%, 43%]); a shedding run cannot pass the noise floor
- PASS: ceiling-vs-baseline S15 ceiling-64b — median completed current 59145 vs baseline 59115 (within-noise floor 99%); zero-shed detail in pillar table
- PASS: ceiling-vs-baseline S16 ceiling-4kb — median completed current 14997 vs baseline 14996 (within-noise floor 99%); zero-shed detail in pillar table
- PASS: ceiling-vs-baseline S17 ceiling-templated-5mib-body — median completed current 600 vs baseline 600 (within-noise floor 99%); zero-shed detail in pillar table
- NOT-EVALUATED: ceiling-vs-baseline S18 ceiling-https — not evaluated (no baseline+current pair in this tier)
- PASS: host-bound S19 rss-slope-low-10k — pass^k 5/5 (95% CI [57%, 100%])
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
- FAIL: rss-slope — median VmHWM low 14328 KiB -> high 46792 KiB (+226.6%, bound ±10%)
- Ship verdict (current side): BLOCK

## Competitors

- None requested in this tier.

## Unverified / skipped

- S18 baseline skipped-unverified: no TLS oracle in harness (S18 https ceiling unverified)
- S18 current skipped-unverified: no TLS oracle in harness (S18 https ceiling unverified)
- Oracle CPU isolation NOT provided: the oracle target runs in-process on harness threads (unpinned); only the generator is pinned via taskset when available. Oracle CPU contention is a documented limitation of this harness, not a measured impossibility.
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
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 443.39ms vs oracle 6.74ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 443.39ms vs oracle 6.52ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 443.90ms vs oracle 6.72ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 443.13ms vs oracle 6.45ms (tol max(5%, 2ms))
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=339 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=Some(false) exit=Some(0)
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 446.98ms vs oracle 6.51ms (tol max(5%, 2ms))
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=834 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(834) valid=Some(false) exit=Some(0) requests=Some(59160) oracle=59160
- S14 current noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(840) valid=Some(false) exit=Some(1) requests=Some(59158) oracle=59158
- S14 current noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(797) valid=Some(false) exit=Some(1) requests=Some(59200) oracle=59200
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=873 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(873) valid=Some(false) exit=Some(0) requests=Some(59125) oracle=59125
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=966 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(966) valid=Some(false) exit=Some(0) requests=Some(59012) oracle=59012
- S14 current noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(919) valid=Some(false) exit=Some(1) requests=Some(59069) oracle=59069
- S14 current noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(960) valid=Some(false) exit=Some(1) requests=Some(59037) oracle=59037
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=927 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(927) valid=Some(false) exit=Some(0) requests=Some(59071) oracle=59071
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=895 but exit code 0
- S14 baseline noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(895) valid=Some(false) exit=Some(0) requests=Some(59104) oracle=59104
- S14 current noise-zero-shed [shed-at-noise-floor] FAIL: dropped=Some(905) valid=Some(false) exit=Some(1) requests=Some(59081) oracle=59081
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=939 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(939) valid=Some(false) exit=Some(0) requests=Some(59039)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59039) oracle=59039 offered=60000 (tol 600)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(852) valid=Some(false) exit=Some(1) requests=Some(59145)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59145) oracle=59145 offered=60000 (tol 600)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(790) valid=Some(false) exit=Some(1) requests=Some(59191)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59191) oracle=59191 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=786 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(786) valid=Some(false) exit=Some(0) requests=Some(59197)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59197) oracle=59197 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=913 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(913) valid=Some(false) exit=Some(0) requests=Some(59085)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59085) oracle=59085 offered=60000 (tol 600)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(1047) valid=Some(false) exit=Some(1) requests=Some(58953)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(58953) oracle=58953 offered=60000 (tol 600)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(811) valid=Some(false) exit=Some(1) requests=Some(59187)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59187) oracle=59187 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=673 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(673) valid=Some(false) exit=Some(0) requests=Some(59307)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59307) oracle=59307 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=866 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(866) valid=Some(false) exit=Some(0) requests=Some(59115)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59115) oracle=59115 offered=60000 (tol 600)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(876) valid=Some(false) exit=Some(1) requests=Some(59121)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59121) oracle=59121 offered=60000 (tol 600)
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=9 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=15 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=31 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=40 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=11 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=12 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=22 on a clean scenario
- S17 baseline trial-zero-failures [failures-present] FAIL: failures=34 on a clean scenario
- S17 current trial-zero-failures [failures-present] FAIL: failures=26 on a clean scenario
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

### Compare tier (exit 0, exploratory)

Command: `./scripts/safe-cargo.sh bench --bench eval -- --tier compare --baseline /tmp/rustress-012/target/release/rustress --competitors oha,vegeta,wrk2,k6`
Raw trials: `target/eval/20261213-083225/trials.jsonl`

# Eval Report — RuStress vs baseline and competitors

- Tier: `compare` split `all` (k=3, 108 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset (last CPU); oracle target runs in-process in the harness and is unpinned
- Baseline: `/tmp/rustress-012/target/release/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261213-083225/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.2 | 8080 | 134.7 | cancelled-on-natural-end, failures-present |
| S01 flat50-accuracy (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 51.3 | 52.0 | 52.2 | 52.1..52.2 | 10844 | 133.3 | — |
| S01 flat50-accuracy (CUJ-1) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 295 | 51.2 | 51.9 | 52.1 | 52.0..52.3 | 12808 | 135.1 | count-mismatch, failures-present |
| S01 flat50-accuracy (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 51.2 | 51.4 | 51.7 | 51.6..51.7 | 13724 | 66.7 | — |
| S01 flat50-accuracy (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 304 | 51.8 | 52.6 | — | — | 9656 | 32.9 | missing-percentile |
| S01 flat50-accuracy (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 345 | 51.3 | 51.5 | 51.6 | 51.6..51.8 | 48212 | 173.9 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 600 | 0.1 | 0.3 | 0.3 | 0.3..0.3 | 7864 | 116.7 | missing-bytes |
| S02 sized4096-capture (CUJ-4) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 10828 | 133.3 | — |
| S02 sized4096-capture (CUJ-4) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 601 | 0.1 | 0.2 | 0.2 | 0.2..0.2 | 13224 | 99.8 | — |
| S02 sized4096-capture (CUJ-4) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 0.1 | 0.1 | 0.3 | 0.3..0.3 | 16936 | 66.7 | — |
| S02 sized4096-capture (CUJ-4) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 616 | 0.8 | 1.3 | — | — | 9732 | 16.2 | byte-count-mismatch |
| S02 sized4096-capture (CUJ-4) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 650 | 0.1 | 0.1 | 0.1 | 0.1..0.2 | 49832 | 115.4 | byte-count-mismatch |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 1960 | 51.5 | 52.2 | 52.4 | 52.4..52.4 | 8836 | 25.8 | cancelled-on-natural-end, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 1960 | 51.4 | 52.2 | 52.4 | 52.4..52.5 | 11736 | 25.5 | — |
| S24 users-flat50-accuracy (CUJ-2) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 1940 | 51.4 | 52.3 | 52.5 | 52.5..52.6 | 14916 | 25.8 | count-mismatch, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 1947 | 51.3 | 52.2 | 52.5 | 52.5..52.6 | 17204 | 36.0 | — |
| S24 users-flat50-accuracy (CUJ-2) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 1566 | 2476.0 | 4698.1 | — | — | 9676 | 19.2 | count-mismatch, latency-accuracy, missing-percentile |
| S24 users-flat50-accuracy (CUJ-2) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 1953 | 51.4 | 52.4 | 53.0 | 52.6..53.0 | 44952 | 71.7 | — |

## Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 8568 | 16.7 | — |
| S12 noise-noop-1k (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11592 | 16.7 | — |
| S12 noise-noop-1k (CUJ-1) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 2999 | 1.1 | 1.1 | 1.1 | 1.1..1.2 | 14172 | 23.3 | count-mismatch, failures-present |
| S12 noise-noop-1k (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 1.1 | 1.1 | 1.2 | 1.1..1.2 | 16992 | 23.3 | — |
| S12 noise-noop-1k (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 3021 | 1.9 | 2.6 | — | — | 10424 | 19.8 | missing-percentile |
| S12 noise-noop-1k (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 3050 | 1.1 | 1.1 | 1.2 | 1.2..1.2 | 53204 | 49.2 | — |

## Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b (CUJ-1) | baseline | 3 | 0/3 | 0.00 | [0%, 56%] | 59140 | 1.5 | 1.7 | 1.7 | 1.7..1.7 | 45712 | 14.2 | ceiling-shortfall, shed-at-ceiling, shed-misreported |
| S15 ceiling-64b (CUJ-1) | current | 3 | 0/3 | 0.00 | [0%, 56%] | 59179 | 1.5 | 1.6 | 1.7 | 1.7..1.7 | 51052 | 13.7 | ceiling-shortfall, shed-at-ceiling |
| S15 ceiling-64b (CUJ-1) | oha | 3 | 1/3 | 1.00 | [6%, 79%] | 59990 | 1.3 | 1.7 | 1.8 | 1.8..1.8 | 27148 | 17.8 | count-mismatch, failures-present |
| S15 ceiling-64b (CUJ-1) | vegeta | 3 | 0/3 | 0.00 | [0%, 56%] | 2898 | 1596.1 | 2914.2 | 3028.3 | 3027.2..3053.3 | 91908 | 1055.9 | ceiling-shortfall, count-mismatch, failures-present, queueing-at-ceiling, shed-at-ceiling |
| S15 ceiling-64b (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 57082 | 1.8 | 2.5 | — | — | 12204 | 13.3 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 ceiling-64b (CUJ-1) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 55066 | 1.6 | 3.0 | 5.0 | 5.0..5.1 | 72012 | 27.4 | ceiling-shortfall, shed-at-ceiling |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-10k (CUJ-3) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 9992 | 1.2 | 1.3 | 1.3 | 1.3..1.3 | 11652 | 14.0 | — |
| S19 rss-slope-low-10k (CUJ-3) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 9996 | 1.2 | 1.3 | 1.3 | 1.3..1.4 | 14656 | 14.0 | — |
| S19 rss-slope-low-10k (CUJ-3) | oha | 3 | 2/3 | 1.00 | [21%, 94%] | 9984 | 1.2 | 1.4 | 1.4 | 1.4..1.5 | 16612 | 19.0 | failures-present |
| S19 rss-slope-low-10k (CUJ-3) | vegeta | 3 | 2/3 | 1.00 | [21%, 94%] | 9993 | 1.3 | 1.4 | 1.9 | 1.7..243.7 | 17756 | 16.0 | rss-growth |
| S19 rss-slope-low-10k (CUJ-3) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 8697 | 1.7 | 2.6 | — | — | 12168 | 16.1 | count-mismatch |
| S19 rss-slope-low-10k (CUJ-3) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 10031 | 1.4 | 2.1 | 3.9 | 3.8..4.0 | 57872 | 29.4 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 +0.0% (52.2 -> 52.2) | CPU µs/succ -1.0% (134.7 -> 133.3) | peak RSS KiB +34.2% (8080.0 -> 10844.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +4.1% (0.3 -> 0.3) | CPU µs/succ +14.3% (116.7 -> 133.3) | peak RSS KiB +37.7% (7864.0 -> 10828.0)
- S12 noise-noop-1k: requests +0.0% (3000.0 -> 3000.0) | p99 +0.2% (1.1 -> 1.1) | CPU µs/succ -0.0% (16.7 -> 16.7) | peak RSS KiB +35.3% (8568.0 -> 11592.0)
- S15 ceiling-64b: requests +0.1% (59140.0 -> 59179.0) | p99 -0.6% (1.7 -> 1.7) | CPU µs/succ -3.7% (14.2 -> 13.7) | peak RSS KiB +11.7% (45712.0 -> 51052.0)
- S19 rss-slope-low-10k: requests +0.0% (9992.0 -> 9996.0) | p99 +0.6% (1.3 -> 1.3) | CPU µs/succ -0.0% (14.0 -> 14.0) | peak RSS KiB +25.8% (11652.0 -> 14656.0)
- S24 users-flat50-accuracy: requests +0.0% (1960.0 -> 1960.0) | p99 +0.0% (52.4 -> 52.4) | CPU µs/succ -1.0% (25.8 -> 25.5) | peak RSS KiB +32.8% (8836.0 -> 11736.0)

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: accuracy S02 sized4096-capture — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: noise-floor S12 noise-noop-1k — pass^k 3/3 (95% CI [44%, 100%]); a shedding run cannot pass the noise floor
- PASS: ceiling-vs-baseline S15 ceiling-64b — median completed current 59179 vs baseline 59140 (within-noise floor 99%); zero-shed detail in pillar table
- PASS: host-bound S19 rss-slope-low-10k — pass^k 3/3 (95% CI [44%, 100%])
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
| S01 | oha | 3 | 0/3 | 0.00 | 52.1 | 135.1 | count-mismatch, failures-present |
| S01 | vegeta | 3 | 3/3 | 1.00 | 51.7 | 66.7 | — |
| S01 | wrk2 | 3 | 0/3 | 0.00 | — | 32.9 | missing-percentile |
| S01 | k6 | 3 | 3/3 | 1.00 | 51.6 | 173.9 | — |
| S02 | oha | 3 | 3/3 | 1.00 | 0.2 | 99.8 | — |
| S02 | vegeta | 3 | 3/3 | 1.00 | 0.3 | 66.7 | — |
| S02 | wrk2 | 3 | 0/3 | 0.00 | — | 16.2 | byte-count-mismatch |
| S02 | k6 | 3 | 0/3 | 0.00 | 0.1 | 115.4 | byte-count-mismatch |
| S12 | oha | 3 | 0/3 | 0.00 | 1.1 | 23.3 | count-mismatch, failures-present |
| S12 | vegeta | 3 | 3/3 | 1.00 | 1.2 | 23.3 | — |
| S12 | wrk2 | 3 | 0/3 | 0.00 | — | 19.8 | missing-percentile |
| S12 | k6 | 3 | 3/3 | 1.00 | 1.2 | 49.2 | — |
| S15 | oha | 3 | 1/3 | 1.00 | 1.8 | 17.8 | count-mismatch, failures-present |
| S15 | vegeta | 3 | 0/3 | 0.00 | 3028.3 | 1055.9 | ceiling-shortfall, count-mismatch, failures-present, queueing-at-ceiling, shed-at-ceiling |
| S15 | wrk2 | 3 | 0/3 | 0.00 | — | 13.3 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 | k6 | 3 | 0/3 | 0.00 | 5.0 | 27.4 | ceiling-shortfall, shed-at-ceiling |
| S19 | oha | 3 | 2/3 | 1.00 | 1.4 | 19.0 | failures-present |
| S19 | vegeta | 3 | 2/3 | 1.00 | 1.9 | 16.0 | rss-growth |
| S19 | wrk2 | 3 | 0/3 | 0.00 | — | 16.1 | count-mismatch |
| S19 | k6 | 3 | 3/3 | 1.00 | 3.9 | 29.4 | — |
| S24 | oha | 3 | 0/3 | 0.00 | 52.5 | 25.8 | count-mismatch, failures-present |
| S24 | vegeta | 3 | 3/3 | 1.00 | 52.5 | 36.0 | — |
| S24 | wrk2 | 3 | 0/3 | 0.00 | — | 19.2 | count-mismatch, latency-accuracy, missing-percentile |
| S24 | k6 | 3 | 3/3 | 1.00 | 53.0 | 71.7 | — |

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
- S15 oha: oha: avg_queue_wait and dropped not reported
- S15 vegeta: vegeta: avg_queue_wait and dropped not reported
- S15 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S15 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S15 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S15 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S19 oha: oha: avg_queue_wait and dropped not reported
- S19 vegeta: vegeta: avg_queue_wait and dropped not reported
- S19 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S19 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S19 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S19 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S24 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S24 oha: oha: avg_queue_wait and dropped not reported
- S24 vegeta: vegeta: avg_queue_wait and dropped not reported
- S24 wrk2: wrk2 requires -R; derived rate 20000 from users
- S24 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S24 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S24 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- Oracle CPU isolation NOT provided: the oracle target runs in-process on harness threads (unpinned); only the generator is pinned via taskset when available. Oracle CPU contention is a documented limitation of this harness, not a measured impossibility.
- Held-out split: no held-out scenarios in this tier.
- S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run.
- Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 oha trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.794463)ms
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.899941)ms
- S01 oha trial-zero-failures [failures-present] FAIL: failures=5 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 296 vs oracle 301 (exact)
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 oha trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.084245)ms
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
- S12 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S12 oha count-vs-oracle [count-mismatch] FAIL: reported 2999 vs oracle 3000 (exact)
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=840 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(840) valid=Some(false) exit=Some(0) requests=Some(59156)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59156) oracle=59156 offered=60000 (tol 600)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(905) valid=Some(false) exit=Some(1) requests=Some(59073)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59073) oracle=59073 offered=60000 (tol 600)
- S15 vegeta ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2926)
- S15 vegeta ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(2926) oracle=2926 offered=60000 (tol 600)
- S15 vegeta ceiling-p99-bound [queueing-at-ceiling] FAIL: p99 3028.3ms vs bound 1000ms
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(57110)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(57110) oracle=57117 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 57110 vs oracle 57117 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54972)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54972) oracle=54972 offered=60000 (tol 600)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(55066)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(55066) oracle=55066 offered=60000 (tol 600)
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54996)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54996) oracle=55070 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 54996 vs oracle 55070 (exact)
- S15 vegeta ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2898)
- S15 vegeta ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(2898) oracle=2898 offered=60000 (tol 600)
- S15 vegeta ceiling-p99-bound [queueing-at-ceiling] FAIL: p99 3027.2ms vs bound 1000ms
- S15 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S15 oha count-vs-oracle [count-mismatch] FAIL: reported 59990 vs oracle 59991 (exact)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(800) valid=Some(false) exit=Some(1) requests=Some(59179)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59179) oracle=59179 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=846 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(846) valid=Some(false) exit=Some(0) requests=Some(59140)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59140) oracle=59140 offered=60000 (tol 600)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=923 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(923) valid=Some(false) exit=Some(0) requests=Some(59062)
- S15 baseline ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59062) oracle=59062 offered=60000 (tol 600)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(746) valid=Some(false) exit=Some(1) requests=Some(59243)
- S15 current ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(59243) oracle=59243 offered=60000 (tol 600)
- S15 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S15 vegeta trial-zero-failures [failures-present] FAIL: failures=844 on a clean scenario
- S15 vegeta ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2110)
- S15 vegeta ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(2110) oracle=1266 offered=60000 (tol 600)
- S15 vegeta ceiling-p99-bound [queueing-at-ceiling] FAIL: p99 3053.3ms vs bound 1000ms
- S15 vegeta count-vs-oracle [count-mismatch] FAIL: reported 2110 vs oracle 1266 (exact)
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(57082)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(57082) oracle=57099 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 57082 vs oracle 57099 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(55091)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(55091) oracle=55091 offered=60000 (tol 600)
- S19 vegeta rss-bound [rss-growth] FAIL: peak VmHWM 95428 KiB vs bound 65536 KiB at 10000 requests
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 8696 vs oracle 8700 (exact)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 8697 vs oracle 8702 (exact)
- S19 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 8703 vs oracle 8707 (exact)
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 wrk2 flat-p50 [latency-accuracy] FAIL: reported 2478.08ms vs oracle 51.14ms (tol max(2%, 2ms))
- S24 wrk2 flat-p95 [latency-accuracy] FAIL: reported 4694.02ms vs oracle 51.92ms (tol max(2%, 2ms))
- S24 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.135349)ms
- S24 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 1563 vs oracle 1568 (exact)
- S24 wrk2 flat-p50 [latency-accuracy] FAIL: reported 2473.98ms vs oracle 51.14ms (tol max(2%, 2ms))
- S24 wrk2 flat-p95 [latency-accuracy] FAIL: reported 4698.11ms vs oracle 51.89ms (tol max(2%, 2ms))
- S24 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.029779)ms
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 baseline trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 wrk2 flat-p50 [latency-accuracy] FAIL: reported 2476.03ms vs oracle 51.08ms (tol max(2%, 2ms))
- S24 wrk2 flat-p95 [latency-accuracy] FAIL: reported 4698.11ms vs oracle 51.97ms (tol max(2%, 2ms))
- S24 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.144259)ms
- S24 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 1566 vs oracle 1568 (exact)

## Historical pre-fix report — SUPERSEDED, retained verbatim

The document below is the pre-fix report that this campaign replaced. Its grader produced false-greens (see its own methodology-correction banner). Do not cite its verdicts as current evidence. It is retained only as a historical record.

---

# Eval Report — RuStress current (0.1.3 + tech-lead fixes) vs published 0.1.2 and competitors

Generated 2026-12-13 by `benches/eval/` (see `eval-card.md`, `eval-shape.md`).
Tiers: `full` k=5 A/B (170 trials) and `compare` k=3 (75 trials), sequential,
warmup discarded, generator pinned via taskset, oracle target in-process.
Tools: rustress 0.1.2 (published) / HEAD, oha 1.17.0, vegeta (go1.27.4 build),
wrk2 4.0.0, k6 v2.4.0. Raw JSONL under `target/eval/` (local).

> **Methodology correction (ticket 04, 2026-12-13).** The tables below were
> generated with the pre-fix grader and are retained as historical records.
> Several verdicts in the hand-written summary were false-greens of that
> grader and are superseded where noted below: `CeilingValid` trusted
> `exit == 0` when no dropped counter existed, `NoiseFloor` passed shedding
> runs on p99 alone, `MemoryRun` passed on mere RSS sampling, S06 ran
> `--quiet` headless (raw mode never taken), and S05 never invoked
> `rustress report -i`. The grader fixes and their mutation proofs live in
> `benches/eval/grader.rs` + `tests/eval_grader_test.rs`; regenerate these
> tables with a fresh full/compare campaign before citing verdicts.
> Host note (ticket-04 recheck): wrk2 4.0.0, k6 v2.4.0 and oha 1.17.0 are
> installed; vegeta is absent on this host, so vegeta adapter behaviour
> below is unverified here. CPU figures below divide by attempted
> requests; the fixed harness divides by successful requests.

## Verdict by pillar

| Pillar | Current (fixed) | Baseline 0.1.2 | Reading |
|---|---|---|---|
| 1 Accuracy | pass^k 5/5 all scenarios | fails `cancelled-on-natural-end` (S01/S10) and `missing-bytes` (S02) | Percentile accuracy identical where comparable (~±0.2%); the fixes remove fake cancellations and add byte accounting. |
| 2 Noise floor | 5/5 at 1k/5k; 20k verdict superseded (see note) | 5/5 at 1k/5k; 20k sheds but exits 0 | Same noise floor (~1.1–1.7 ms p99); current flags shed correctly. **Superseded:** the pre-fix grader passed current's shedding 20k run (dropped ≈800, measurement invalid) on p99 alone. The fixed NoiseFloor grader requires proven zero shed. |
| 3 Ceiling & CPU | ~59.1k req/3 s at 20k target rate, CPU 13.7 µs/req; templated CPU −46%, RSS −37% vs baseline | ~59.2k req/3 s, CPU 14.4 µs/req | Ceiling unchanged (both shed at the offered overload by design; current exits 1, baseline exits 0). Templated path is the real win. HTTPS unverified (no TLS oracle). |
| 4 Saturation honesty | 5/5 validity + exit 1 | 0/5 `shed-misreported` (exit 0 with ~338 dropped) | The headline contract fix. |
| 5 Safety & memory | Signals 130 (restore claim superseded, see note); FDs equal; RSS slope gate FAIL | Signals ignored (ran full duration); RSS slope also FAIL | Slope gate fails for **both** versions — see caveat below. **Superseded:** pre-fix S06 ran with `--quiet`, i.e. headless — raw mode was never taken, so "terminal restored" proved nothing. Ticket 04 drives the real TUI form (type URL, Ctrl+R, SIGINT) and requires alternate-screen entry + exit 130 + termios restore; its smoke run passes on current and fails on baseline. |

## Where RuStress loses

- **Absolute RSS on short runs:** +28–41% vs 0.1.2 (e.g. 8.3 → 10.9 MB at 300 requests), narrowing to +10–14% on long runs. Startup/resident footprint grew with the new subsystems; per-request growth did not (slope is better than baseline: +240% vs +282% over the same pair).
- **RSS slope gate (±10%) fails for both versions.** Correction to the original caveat: both legs ran 10 s — the confound is rate, not duration (S19 at 1,000/s vs S20 at 20,000/s), so pool/buffer growth from a 20× rate difference is conflated with count growth. Ticket 04 changes the pair to a same-rate 10k/s layout (1 s vs 20 s). The per-trial `MemoryRun` grades in the tables below only asserted an RSS sample existed; the pair verdicts are the real signal.
- **Ceiling honesty asymmetry vs competitors:** at the overload scenario RuStress reports its own shedding and exits 1 (recorded `shed-at-ceiling`), while oha/vegeta/wrk2/k6 expose no dropped count for the grader to bind. **Superseded:** their pre-fix "pass" rows were grader false-greens — `CeilingValid` passed on `exit == 0` alone with no completed-vs-offered or p99 bound. oha completed 59,972/60,000 offered at 64 B, the strongest completion showing (it survives the fixed offered-count check); wrk2 completed 55,015 and k6 54,798 of 60,000, which the fixed grader now fails as shortfalls.
- **wrk2 adapter gap:** the harness parser did not extract wrk2 p99 (`missing-percentile`) because percentile tokens carry units (`1.71ms`) the parser rejected; ticket 04 fixes the parser to use the unit-aware helper. wrk2 p50/CPU/RSS comparisons above remain valid; p99 comparisons are not, and the S15 wrk2 "pass" is superseded (shortfall + missing p99). Vegeta's ceiling row (2,950 requests, p99 3,020 ms) is excluded from conclusions: the adapter passed `-max-body=0`, discarding response bodies (its byte counts read 0 in S02 for the same reason — an adapter defect, not a vegeta measurement, and not "counts not extracted"). Ticket 04 removes `-max-body=0`; vegeta is absent on the ticket-04 host, so vegeta behaviour is unverified there.

## Where RuStress wins

- Saturation honesty end-to-end (flag + exit 1, 5/5) where 0.1.2 exited 0.
- No fake `cancelled` errors on natural completion (baseline produced them in every accuracy scenario).
- Signal handling: exit 130 with terminal restored in ~2 s (baseline ignored SIGINT and ran the full duration).
- Templated load: −46% CPU µs/req and −37% RSS vs baseline (cache streaming/preload, no per-request clones).
- CPU efficiency at ceiling beats oha (13.7 vs 18.0 µs/req) and k6 (27.0); RSS at 10k requests (13.1 MB) is ~4× lower than k6 (55.5 MB) and below oha/vegeta.
- Report round-trip **correction:** the claim "report round-trip and legacy-CSV reading pass on both versions" was not exercised by the runs tabulated below — pre-fix S05 only compared summary JSON against stdout and never invoked `rustress report -i` or a legacy-layout CSV. Ticket 04 adds both seams to the harness; its smoke run (2026-12-13) passes S05 on current and baseline. Legacy-layout reading is also covered by `tests/export_report_test.rs`.

## Caveats that bind every number above

- Adapter-reported competitor bytes include transport overhead for wrk2/k6. Vegeta byte counts read 0 because the adapter passed `-max-body=0` (ticket 04 removes it); the S02 `byte-count-mismatch` rows for vegeta, wrk2 and k6 are adapter limits (body discarded / headers included), not tool errors.
- Competitors do not report dropped/queue-wait; accuracy comparisons for them bind only counts, bytes (where parsed), and percentiles.
- Oracle streams (`/infinite`, `/chunked`) do not count server-side bytes; HTTPS ceiling unverified (`skipped-unverified`).
- One host, one day, sequential runs; medians over k=5 (full) / k=3 (compare) with min–max in tables.

---



# Full tier (k=5): published 0.1.2 vs current

## Pillar 1

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy | baseline | 5 | 0/5 | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.2 | 8324 | 166.7 | cancelled-on-natural-end |
| S01 flat50-accuracy | current | 5 | 5/5 | 300 | 51.3 | 51.9 | 52.1 | 52.1..52.2 | 10896 | 133.3 | — |
| S02 sized4096-capture | baseline | 5 | 0/5 | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 7780 | 133.3 | missing-bytes |
| S02 sized4096-capture | current | 5 | 5/5 | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 10900 | 133.3 | — |
| S05 report-roundtrip | baseline | 5 | 5/5 | 200 | 1.3 | 1.6 | 1.7 | 1.7..1.7 | 7596 | 150.0 | — |
| S05 report-roundtrip | current | 5 | 5/5 | 200 | 1.3 | 1.7 | 1.7 | 1.7..1.8 | 10736 | 150.0 | — |
| S10 bimodal-tail | baseline | 5 | 2/5 | 1000 | 6.4 | 50.4 | 51.8 | 51.8..52.3 | 8160 | 120.0 | cancelled-on-natural-end |
| S10 bimodal-tail | current | 5 | 5/5 | 1000 | 6.3 | 50.4 | 52.0 | 51.9..52.2 | 11008 | 120.0 | — |

## Pillar 2

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k | baseline | 5 | 5/5 | 2999 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 8516 | 20.0 | — |
| S12 noise-noop-1k | current | 5 | 5/5 | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11520 | 16.7 | — |
| S13 noise-noop-5k | baseline | 5 | 5/5 | 14999 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 11908 | 14.7 | — |
| S13 noise-noop-5k | current | 5 | 5/5 | 14999 | 1.2 | 1.2 | 1.2 | 1.2..1.2 | 14752 | 14.7 | — |
| S14 noise-noop-20k | baseline | 5 | 0/5 | 59041 | 1.4 | 1.7 | 1.7 | 1.6..1.8 | 46504 | 14.5 | shed-misreported |
| S14 noise-noop-20k | current | 5 | 5/5 | 59191 | 1.5 | 1.6 | 1.7 | 1.6..1.7 | 51160 | 13.7 | — |

## Pillar 3

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b | baseline | 5 | 0/5 | 59150 | 1.4 | 1.7 | 1.7 | 1.7..1.7 | 45576 | 14.4 | shed-at-ceiling, shed-misreported |
| S15 ceiling-64b | current | 5 | 0/5 | 59143 | 1.4 | 1.6 | 1.7 | 1.6..1.7 | 49848 | 13.7 | shed-at-ceiling |
| S16 ceiling-4kb | baseline | 5 | 5/5 | 14998 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 11864 | 16.0 | — |
| S16 ceiling-4kb | current | 5 | 5/5 | 14998 | 0.0 | 0.1 | 0.1 | 0.1..0.1 | 14788 | 14.7 | — |
| S17 ceiling-templated-5mib-body | baseline | 5 | 5/5 | 600 | 1.3 | 1.3 | 1.4 | 1.3..1.4 | 33184 | 433.3 | — |
| S17 ceiling-templated-5mib-body | current | 5 | 5/5 | 600 | 1.2 | 1.2 | 1.2 | 1.2..1.3 | 20836 | 233.3 | — |
| S18 ceiling-https | baseline | 5 | skipped | — | — | — | — | — | — | — | — |
| S18 ceiling-https | current | 5 | skipped | — | — | — | — | — | — | — | — |

## Pillar 4

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty | baseline | 5 | 0/5 | 1261 | 6.4 | 445.7 | 501.5 | 501.5..501.8 | 9064 | 55.5 | cancelled-on-natural-end, shed-misreported |
| S03 stall-saturation-honesty | current | 5 | 5/5 | 1261 | 6.4 | 500.5 | 501.5 | 501.5..501.8 | 12012 | 47.6 | — |

## Pillar 5

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-10k | baseline | 5 | 5/5 | 10000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 10356 | 20.0 | — |
| S19 rss-slope-low-10k | current | 5 | 5/5 | 10000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 13276 | 19.0 | — |
| S20 rss-slope-high-200k | baseline | 5 | 0/5 | 199057 | 1.5 | 1.7 | 1.7 | 1.7..1.7 | 39604 | 13.7 | shed-misreported |
| S20 rss-slope-high-200k | current | 5 | 5/5 | 199067 | 1.4 | 1.6 | 1.7 | 1.7..1.7 | 45152 | 13.0 | — |
| S21 concurrency-big-rss | baseline | 5 | 5/5 | 150 | 1.9 | 2.3 | 2.5 | 2.4..2.7 | 9580 | 1000.0 | — |
| S21 concurrency-big-rss | current | 5 | 5/5 | 150 | 1.9 | 2.3 | 2.5 | 2.4..3.4 | 12940 | 1066.7 | — |
| S22 fd-highwater-200users | baseline | 5 | 5/5 | 262177 | 2.3 | 2.9 | 3.1 | 3.1..3.1 | 59592 | 11.4 | — |
| S22 fd-highwater-200users | current | 5 | 5/5 | 261044 | 2.3 | 2.9 | 3.1 | 3.0..3.2 | 59568 | 11.5 | — |
| S23 low-rps-cancel | baseline | 5 | 0/5 | — | — | — | — | — | 7488 | — | cancel-slow |
| S23 low-rps-cancel | current | 5 | 5/5 | 2 | 2.0 | 51.4 | 51.4 | 51.4..51.6 | 10260 | 0.0 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 -0.2% (52.2 -> 52.1) | CPU µs/req -20.0% (166.7 -> 133.3) | peak RSS KiB +30.9% (8324.0 -> 10896.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 -3.3% (0.3 -> 0.3) | CPU µs/req +0.0% (133.3 -> 133.3) | peak RSS KiB +40.1% (7780.0 -> 10900.0)
- S03 stall-saturation-honesty: requests +0.0% (1261.0 -> 1261.0) | p99 +0.0% (501.5 -> 501.5) | CPU µs/req -14.3% (55.5 -> 47.6) | peak RSS KiB +32.5% (9064.0 -> 12012.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +0.2% (1.7 -> 1.7) | CPU µs/req +0.0% (150.0 -> 150.0) | peak RSS KiB +41.3% (7596.0 -> 10736.0)
- S10 bimodal-tail: requests +0.0% (1000.0 -> 1000.0) | p99 +0.2% (51.8 -> 52.0) | CPU µs/req +0.0% (120.0 -> 120.0) | peak RSS KiB +34.9% (8160.0 -> 11008.0)
- S12 noise-noop-1k: requests +0.0% (2999.0 -> 3000.0) | p99 +0.2% (1.1 -> 1.1) | CPU µs/req -16.7% (20.0 -> 16.7) | peak RSS KiB +35.3% (8516.0 -> 11520.0)
- S13 noise-noop-5k: requests +0.0% (14999.0 -> 14999.0) | p99 -0.2% (1.2 -> 1.2) | CPU µs/req -0.0% (14.7 -> 14.7) | peak RSS KiB +23.9% (11908.0 -> 14752.0)
- S14 noise-noop-20k: requests +0.3% (59041.0 -> 59191.0) | p99 -2.7% (1.7 -> 1.7) | CPU µs/req -5.7% (14.5 -> 13.7) | peak RSS KiB +10.0% (46504.0 -> 51160.0)
- S15 ceiling-64b: requests -0.0% (59150.0 -> 59143.0) | p99 -1.3% (1.7 -> 1.7) | CPU µs/req -4.6% (14.4 -> 13.7) | peak RSS KiB +9.4% (45576.0 -> 49848.0)
- S16 ceiling-4kb: requests +0.0% (14998.0 -> 14998.0) | p99 -34.0% (0.1 -> 0.1) | CPU µs/req -8.3% (16.0 -> 14.7) | peak RSS KiB +24.6% (11864.0 -> 14788.0)
- S17 ceiling-templated-5mib-body: requests +0.0% (600.0 -> 600.0) | p99 -11.2% (1.4 -> 1.2) | CPU µs/req -46.2% (433.3 -> 233.3) | peak RSS KiB -37.2% (33184.0 -> 20836.0)
- S18 ceiling-https: requests — | p99 — | CPU µs/req — | peak RSS KiB —
- S19 rss-slope-low-10k: requests +0.0% (10000.0 -> 10000.0) | p99 +0.6% (1.1 -> 1.1) | CPU µs/req -5.0% (20.0 -> 19.0) | peak RSS KiB +28.2% (10356.0 -> 13276.0)
- S20 rss-slope-high-200k: requests +0.0% (199057.0 -> 199067.0) | p99 -1.9% (1.7 -> 1.7) | CPU µs/req -4.8% (13.7 -> 13.0) | peak RSS KiB +14.0% (39604.0 -> 45152.0)
- S21 concurrency-big-rss: requests +0.0% (150.0 -> 150.0) | p99 +2.5% (2.5 -> 2.5) | CPU µs/req +6.7% (1000.0 -> 1066.7) | peak RSS KiB +35.1% (9580.0 -> 12940.0)
- S22 fd-highwater-200users: requests -0.4% (262177.0 -> 261044.0) | p99 +0.0% (3.1 -> 3.1) | CPU µs/req +0.1% (11.4 -> 11.5) | peak RSS KiB -0.0% (59592.0 -> 59568.0)
- S23 low-rps-cancel: requests — | p99 — | CPU µs/req — | peak RSS KiB +37.0% (7488.0 -> 10260.0)

## Memory slope pair verdicts (S19 10k vs S20 200k, ±10%)

- FAIL: rss-slope-baseline (median VmHWM low 10356 KiB -> high 39604 KiB (+282.4%, bound ±10%))
- FAIL: rss-slope-current (median VmHWM low 13276 KiB -> high 45152 KiB (+240.1%, bound ±10%))

## Competitors

- None requested in this tier.

## Unverified / skipped

- S18 baseline skipped-unverified: no TLS oracle in harness (S18 https ceiling unverified)
- S18 current skipped-unverified: no TLS oracle in harness (S18 https ceiling unverified)
- Oracle target runs in-process (unpinned); generator pinning via taskset only.
- S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run.
- Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=339 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=Some(false) exit=Some(0)
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=339 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=Some(false) exit=Some(0)
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=339 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=Some(false) exit=Some(0)
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=338 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=Some(false) exit=Some(0)
- S10 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S10 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S10 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=945 but exit code 0
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=962 but exit code 0
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=623 but exit code 0
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=1061 but exit code 0
- S14 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=747 but exit code 0
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=395 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(395) valid=Some(false) exit=Some(0) requests=Some(59602)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(921) valid=Some(false) exit=Some(1) requests=Some(59061)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(747) valid=Some(false) exit=Some(1) requests=Some(59251)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=845 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(845) valid=Some(false) exit=Some(0) requests=Some(59150)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=653 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(653) valid=Some(false) exit=Some(0) requests=Some(59332)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(342) valid=Some(false) exit=Some(1) requests=Some(59657)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(870) valid=Some(false) exit=Some(1) requests=Some(59127)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=980 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(980) valid=Some(false) exit=Some(0) requests=Some(59017)
- S15 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=847 but exit code 0
- S15 baseline ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(847) valid=Some(false) exit=Some(0) requests=Some(59149)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(836) valid=Some(false) exit=Some(1) requests=Some(59143)
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=683 but exit code 0
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=835 but exit code 0
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=992 but exit code 0
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=924 but exit code 0
- S20 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=987 but exit code 0
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +5s) timed_out=false
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +5s) timed_out=false
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +5s) timed_out=false
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +5s) timed_out=false
- S23 baseline signal-cancel-prompt [cancel-slow] FAIL: exit=None wall=1.1s (signalled at 1s, bound +5s) timed_out=false


# Compare tier (k=3): current vs competitors

## Pillar 1

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy | current | 3 | 3/3 | 300 | 51.3 | 52.0 | 52.3 | 52.3..52.3 | 10992 | 133.3 | — |
| S01 flat50-accuracy | oha | 3 | 0/3 | 296 | 51.3 | 51.9 | 52.1 | 52.1..52.1 | 12808 | 135.6 | count-mismatch |
| S01 flat50-accuracy | vegeta | 3 | 3/3 | 300 | 51.2 | 51.4 | 51.8 | 51.6..51.9 | 13644 | 66.7 | — |
| S01 flat50-accuracy | wrk2 | 3 | 0/3 | 304 | 51.9 | 52.8 | — | — | 9580 | 32.9 | missing-percentile |
| S01 flat50-accuracy | k6 | 3 | 3/3 | 345 | 51.3 | 51.5 | 51.7 | 51.6..51.7 | 48344 | 173.9 | — |
| S02 sized4096-capture | current | 3 | 3/3 | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 10904 | 150.0 | — |
| S02 sized4096-capture | oha | 3 | 3/3 | 601 | 0.1 | 0.2 | 0.2 | 0.2..0.2 | 13452 | 116.5 | — |
| S02 sized4096-capture | vegeta | 3 | 0/3 | 600 | 0.1 | 0.2 | 0.3 | 0.3..0.3 | 15704 | 66.7 | byte-count-mismatch |
| S02 sized4096-capture | wrk2 | 3 | 0/3 | 616 | 0.7 | 1.2 | — | — | 9652 | 16.2 | byte-count-mismatch |
| S02 sized4096-capture | k6 | 3 | 0/3 | 650 | — | 0.1 | — | — | 49988 | 123.1 | byte-count-mismatch |

## Pillar 2

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k | current | 3 | 3/3 | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 11540 | 16.7 | — |
| S12 noise-noop-1k | oha | 3 | 3/3 | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.2 | 14216 | 23.3 | — |
| S12 noise-noop-1k | vegeta | 3 | 3/3 | 3000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 17012 | 23.3 | — |
| S12 noise-noop-1k | wrk2 | 3 | 0/3 | 3020 | 1.7 | 2.6 | — | — | 10448 | 19.8 | missing-percentile |
| S12 noise-noop-1k | k6 | 3 | 3/3 | 3050 | 1.1 | 1.1 | 1.2 | 1.2..1.2 | 53280 | 45.9 | — |

## Pillar 3

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b | current | 3 | 0/3 | 59326 | 1.5 | 1.6 | 1.7 | 1.7..1.7 | 50912 | 13.7 | shed-at-ceiling |
| S15 ceiling-64b | oha | 3 | 3/3 | 59972 | 1.3 | 1.7 | 1.8 | 1.8..1.8 | 26668 | 18.0 | — |
| S15 ceiling-64b | vegeta | 3 | 3/3 | 2950 | 1585.9 | 2922.4 | 3019.8 | 3018.9..3042.3 | 96328 | 1044.1 | — |
| S15 ceiling-64b | wrk2 | 3 | 3/3 | 55015 | 1.8 | 2.5 | — | — | 12224 | 13.1 | — |
| S15 ceiling-64b | k6 | 3 | 3/3 | 54798 | 1.6 | 3.0 | 5.1 | 5.1..5.2 | 70988 | 27.0 | — |

## Pillar 5

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-10k | current | 3 | 3/3 | 10000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 13124 | 19.0 | — |
| S19 rss-slope-low-10k | oha | 3 | 3/3 | 10000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 16080 | 22.0 | — |
| S19 rss-slope-low-10k | vegeta | 3 | 3/3 | 10000 | 1.1 | 1.1 | 1.1 | 1.1..1.1 | 17544 | 25.0 | — |
| S19 rss-slope-low-10k | wrk2 | 3 | 3/3 | 10016 | 1.8 | 2.6 | — | — | 10360 | 19.0 | — |
| S19 rss-slope-low-10k | k6 | 3 | 3/3 | 10050 | 1.1 | 1.1 | 1.2 | 1.2..1.2 | 55552 | 42.8 | — |

## Baseline vs current deltas (median, current relative to baseline)

- No scenario has both sides recorded.

## Competitors

- k6: k6 v2.4.0 (commit/dd9395906d, go1.26.11, linux/amd64)
- oha: oha 1.17.0
- vegeta: Version:
- wrk2: wrk 4.0.0 [epoll] Copyright (C) 2012 Will Glozer

| Scenario | Tool | n | pass^k | med p99 ms | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|
| S01 | oha | 3 | 0/3 | 52.1 | 135.6 | count-mismatch |
| S01 | vegeta | 3 | 3/3 | 51.8 | 66.7 | — |
| S01 | wrk2 | 3 | 0/3 | — | 32.9 | missing-percentile |
| S01 | k6 | 3 | 3/3 | 51.7 | 173.9 | — |
| S02 | oha | 3 | 3/3 | 0.2 | 116.5 | — |
| S02 | vegeta | 3 | 0/3 | 0.3 | 66.7 | byte-count-mismatch |
| S02 | wrk2 | 3 | 0/3 | — | 16.2 | byte-count-mismatch |
| S02 | k6 | 3 | 0/3 | — | 123.1 | byte-count-mismatch |
| S12 | oha | 3 | 3/3 | 1.1 | 23.3 | — |
| S12 | vegeta | 3 | 3/3 | 1.1 | 23.3 | — |
| S12 | wrk2 | 3 | 0/3 | — | 19.8 | missing-percentile |
| S12 | k6 | 3 | 3/3 | 1.2 | 45.9 | — |
| S15 | oha | 3 | 3/3 | 1.8 | 18.0 | — |
| S15 | vegeta | 3 | 3/3 | 3019.8 | 1044.1 | — |
| S15 | wrk2 | 3 | 3/3 | — | 13.1 | — |
| S15 | k6 | 3 | 3/3 | 5.1 | 27.0 | — |
| S19 | oha | 3 | 3/3 | 1.1 | 22.0 | — |
| S19 | vegeta | 3 | 3/3 | 1.1 | 25.0 | — |
| S19 | wrk2 | 3 | 3/3 | — | 19.0 | — |
| S19 | k6 | 3 | 3/3 | 1.2 | 42.8 | — |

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
- S12 oha: oha: avg_queue_wait and dropped not reported
- S12 vegeta: vegeta: avg_queue_wait and dropped not reported
- S12 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S12 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S12 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S12 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S15 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S15 oha: oha: avg_queue_wait and dropped not reported
- S15 vegeta: vegeta: avg_queue_wait and dropped not reported
- S15 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S15 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S15 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S19 oha: oha: avg_queue_wait and dropped not reported
- S19 vegeta: vegeta: avg_queue_wait and dropped not reported
- S19 wrk2: wrk2 bytes are body+headers read volume from its summary line; avg_queue_wait and dropped not reported
- S19 k6: k6 adapter does not set a per-request timeout (script-level option not generated)
- S19 k6: k6 bytes = data_received (includes HTTP headers); avg_queue_wait and dropped not reported
- S19 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- Oracle target runs in-process (unpinned); generator pinning via taskset only.
- S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run.
- Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 296 vs oracle 300 (tol 3)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.149943)ms
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.993838000000004)ms
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 296 vs oracle 301 (tol 3)
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (tol 3)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.007123)ms
- S02 vegeta bytes-vs-oracle [byte-count-mismatch] FAIL: reported 0 body bytes vs oracle 2457600 (4096B x 600 oracle requests)
- S02 wrk2 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2600468 body bytes vs oracle 2523136 (4096B x 616 oracle requests)
- S02 k6 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2739100 body bytes vs oracle 2662400 (4096B x 650 oracle requests)
- S02 k6 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2739100 body bytes vs oracle 2662400 (4096B x 650 oracle requests)
- S02 wrk2 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2600468 body bytes vs oracle 2523136 (4096B x 616 oracle requests)
- S02 vegeta bytes-vs-oracle [byte-count-mismatch] FAIL: reported 0 body bytes vs oracle 2457600 (4096B x 600 oracle requests)
- S02 vegeta bytes-vs-oracle [byte-count-mismatch] FAIL: reported 0 body bytes vs oracle 2457600 (4096B x 600 oracle requests)
- S02 wrk2 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2600468 body bytes vs oracle 2523136 (4096B x 616 oracle requests)
- S02 k6 bytes-vs-oracle [byte-count-mismatch] FAIL: reported 2739100 body bytes vs oracle 2662400 (4096B x 650 oracle requests)
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(671) valid=Some(false) exit=Some(1) requests=Some(59326)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(297) valid=Some(false) exit=Some(1) requests=Some(59686)
- S15 current ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(846) valid=Some(false) exit=Some(1) requests=Some(59134)
