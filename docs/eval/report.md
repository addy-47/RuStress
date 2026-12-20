# Eval Report — RuStress vs baseline and competitors

- Tier: `compare` split `all` (k=3, 144 recorded trials incl. skips)
- Host: 8 CPUs, kernel Linux 6.8.0-155-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 7 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 6 (requested CPU 6; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Harness main thread: pinned to CPU 0 via sched_setaffinity (distinct from the oracle pin)
- Oracle timing: handler-side percentiles from an HDR histogram over every request (after the request body is drained; excludes socket write/network), not client-observed wire latency.
- Baseline: `/home/addy/.cargo/bin/rustress` (rustress 0.1.3)
- Current: `/home/addy/projects/apps/rustress/./target/release/rustress` (rustress 0.3.0)
- Raw JSONL: `/home/addy/projects/apps/rustress/target/eval/20261220-113149/trials.jsonl`

- Kernel detail: Linux 6.8.0-155-generic; CPUs (available_parallelism): 8

## Executive Summary

- **Ship verdict:** PASS
- **Blockers / waivers:** None.
- **Baseline delta scorecard (8 paired scenarios, bound +15%):** CPU 3 improved / 0 over bound (worst: S24 +11.7%); RSS 8 improved / 0 over bound (worst: S12 -7.2%)
- **Competitors:**
  - `k6` (k6 v2.4.0 (commit/dd9395906d, go1.26.11, linux/amd64)): 5/8 scenarios clean, med RSS 60832 KiB
  - `oha` (oha 1.17.0): 3/8 scenarios clean, med RSS 9500 KiB
  - `vegeta` (Version: v12.13.0): 7/8 scenarios clean, med RSS 16428 KiB
  - `wrk2` (wrk 4.0.0 [epoll] Copyright (C) 2012 Will Glozer): 1/7 scenarios clean, med RSS 10076 KiB
- **Skipped / unverified:** S24 wrk2 (skipped-not-applicable) (see `## Unverified / skipped` below for details).

## Detailed Tables

### Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 6 | — | — | — | 51.5 | 52.4 | 52.2..52.9 | 10948 | 189.9 | — |
| S01 flat50-accuracy (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 6 | 52.8 | 53.4 | 53.6 | 51.4 | 52.2 | 52.2..52.3 | 10012 | 195.8 | — |
| S01 flat50-accuracy (CUJ-1) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 295 | 64 | 51.4 | 52.0 | 52.3 | — | — | 52.2..52.9 | 8092 | 172.0 | count-mismatch, failures-present |
| S01 flat50-accuracy (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 6 | 51.4 | 52.0 | 52.3 | — | — | 52.2..52.3 | 12424 | 225.0 | — |
| S01 flat50-accuracy (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 328 | 64 | 51.8 | 53.1 | — | — | — | — | 10068 | 57.5 | arrival-rate, count-mismatch, missing-percentile |
| S01 flat50-accuracy (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 301 | 64 | 51.3 | 52.0 | 52.3 | — | — | 52.3..52.4 | 50384 | 488.4 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 1 | — | — | — | 0.2 | 0.9 | 0.5..1.5 | 10768 | 138.8 | — |
| S02 sized4096-capture (CUJ-4) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 1 | 1.5 | 2.1 | 3.4 | 0.2 | 1.3 | 1.2..2.1 | 9772 | 141.3 | — |
| S02 sized4096-capture (CUJ-4) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 601 | 64 | 0.1 | 0.3 | 1.1 | — | — | 0.5..1.2 | 8736 | 108.8 | — |
| S02 sized4096-capture (CUJ-4) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 1 | 0.2 | 0.3 | 1.3 | — | — | 0.9..1.3 | 16076 | 181.8 | — |
| S02 sized4096-capture (CUJ-4) | wrk2 | 3 | 3/3 | 1.00 | [44%, 100%] | 648 | 64 | 0.7 | 1.5 | — | — | — | — | 10076 | 35.0 | — |
| S02 sized4096-capture (CUJ-4) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 601 | 64 | 0.1 | 0.2 | 0.9 | — | — | 0.9..1.2 | 52364 | 309.4 | — |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 1960 | 20 | — | — | — | 51.3 | 53.8 | 52.8..54.1 | 11796 | 37.9 | — |
| S24 users-flat50-accuracy (CUJ-2) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 1960 | 20 | 51.3 | 52.4 | 53.6 | 51.3 | 53.6 | 52.4..54.2 | 10828 | 42.4 | — |
| S24 users-flat50-accuracy (CUJ-2) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 1940 | 20 | 51.2 | 52.1 | 52.9 | — | — | 52.3..54.1 | 8176 | 24.6 | count-mismatch, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 1949 | 20 | 51.3 | 52.2 | 53.3 | — | — | 53.1..53.7 | 15692 | 43.8 | — |
| S24 users-flat50-accuracy (CUJ-2) | wrk2 | 0 | skipped | — | — | — | — | — | — | — | — | — | — | — | — | — |
| S24 users-flat50-accuracy (CUJ-2) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 1958 | 20 | 51.4 | 52.3 | 52.8 | — | — | 52.8..55.4 | 44808 | 97.7 | — |

### Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 6 | — | — | — | 1.2 | 2.4 | 2.2..2.4 | 11560 | 56.7 | — |
| S12 noise-noop-1k (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 7 | 2.1 | 3.0 | 3.7 | 1.2 | 2.4 | 2.1..2.7 | 10728 | 57.0 | — |
| S12 noise-noop-1k (CUJ-1) | oha | 3 | 2/3 | 1.00 | [21%, 94%] | 3001 | 128 | 1.1 | 1.3 | 1.8 | — | — | 1.6..2.3 | 10264 | 46.4 | count-mismatch, failures-present |
| S12 noise-noop-1k (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 5 | 1.1 | 1.3 | 2.0 | — | — | 1.5..2.5 | 16780 | 63.3 | — |
| S12 noise-noop-1k (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 3040 | 128 | 1.9 | 2.8 | — | — | — | — | 10168 | 27.9 | count-mismatch, missing-percentile, shed-at-noise-floor |
| S12 noise-noop-1k (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 3001 | 128 | 1.2 | 1.4 | 2.3 | — | — | 1.9..2.7 | 69300 | — | — |

### Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b-1core (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 59991 | 1076 | — | — | — | 1.8 | 21.4 | 20.8..23.5 | 70012 | 22.9 | — |
| S15 ceiling-64b-1core (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 59996 | 1760 | 2.4 | 12.9 | 61.6 | 1.6 | 38.7 | 13.7..43.7 | 40920 | 22.7 | — |
| S15 ceiling-64b-1core (CUJ-1) | oha | 3 | 1/3 | 1.00 | [6%, 79%] | 59989 | 512 | 1.4 | 1.8 | 2.4 | — | — | 2.3..2.6 | 37372 | 13.7 | count-mismatch, failures-present |
| S15 ceiling-64b-1core (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 60000 | 537 | 2.5 | 12.7 | 26.7 | — | — | 21.8..29.8 | 39040 | 37.5 | — |
| S15 ceiling-64b-1core (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 54954 | 512 | 2.0 | 2.8 | — | — | — | — | 12236 | 13.1 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 ceiling-64b-1core (CUJ-1) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 43189 | 512 | 27.3 | 85.3 | 97.7 | — | — | 95.1..97.7 | 184396 | 73.7 | ceiling-shortfall, shed-at-ceiling |

### Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 3 | 2/3 | 1.00 | [21%, 94%] | 1302 | 32 | — | — | — | 6.5 | 501.8 | 501.8..501.8 | 12268 | 103.1 | latency-accuracy |
| S03 stall-saturation-honesty (CUJ-3) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 1302 | 32 | 7.2 | 104.9 | 503.0 | 6.3 | 501.8 | 501.8..502.0 | 11132 | 102.2 | — |
| S03 stall-saturation-honesty (CUJ-3) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 1400 | 32 | 6.4 | 7.0 | 501.3 | — | — | 501.3..501.4 | 7944 | 75.6 | — |
| S03 stall-saturation-honesty (CUJ-3) | vegeta | 3 | 2/3 | 1.00 | [21%, 94%] | 1432 | 32 | 6.4 | 8.4 | 501.6 | — | — | 501.6..501.7 | 15608 | 111.7 | latency-accuracy |
| S03 stall-saturation-honesty (CUJ-3) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 1409 | 32 | 7.0 | 355.6 | — | — | — | — | 9768 | 30.7 | latency-accuracy, missing-percentile, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 1262 | 32 | 6.4 | 475.8 | 501.6 | — | — | 501.6..501.7 | 46384 | 206.9 | latency-accuracy, shed-misreported |

### Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-60k (CUJ-3) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 59997 | 322 | — | — | — | 1.4 | 3.6 | 3.2..3.9 | 53156 | 22.7 | — |
| S19 rss-slope-low-60k (CUJ-3) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 59992 | 315 | 2.1 | 2.7 | 7.4 | 1.3 | 3.5 | 2.0..3.8 | 30388 | 21.8 | — |
| S19 rss-slope-low-60k (CUJ-3) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 59997 | 256 | 1.3 | 1.4 | 2.1 | — | — | 1.7..2.2 | 26612 | 15.6 | — |
| S19 rss-slope-low-60k (CUJ-3) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 59999 | 287 | 1.5 | 2.9 | 6.9 | — | — | 5.5..7.6 | 26416 | 32.9 | — |
| S19 rss-slope-low-60k (CUJ-3) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 59331 | 256 | 1.9 | 2.8 | — | — | — | — | 10848 | 14.5 | count-mismatch |
| S19 rss-slope-low-60k (CUJ-3) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 56247 | 256 | 2.0 | 27.1 | 40.1 | — | — | 39.2..40.4 | 120964 | 67.5 | rss-growth |
| S21 concurrency-big-rss (CUJ-4) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 150 | 1 | — | — | — | 2.3 | 4.1 | 3.4..6.6 | 12660 | 1240.8 | — |
| S21 concurrency-big-rss (CUJ-4) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 150 | 1 | 3.7 | 4.9 | 6.5 | 2.3 | 4.9 | 3.6..7.0 | 11632 | 1280.3 | — |
| S21 concurrency-big-rss (CUJ-4) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 150 | 16 | 2.2 | 3.0 | 3.5 | — | — | 3.3..4.9 | 16464 | 1108.0 | count-mismatch, failures-present |
| S21 concurrency-big-rss (CUJ-4) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 150 | 2 | 9.5 | 16.5 | 23.5 | — | — | 22.2..514.4 | 129376 | 13657.1 | — |
| S21 concurrency-big-rss (CUJ-4) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 168 | 16 | 15.1 | 29.0 | — | — | — | — | 9652 | 1401.7 | count-mismatch |
| S21 concurrency-big-rss (CUJ-4) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 151 | 16 | 3.5 | 5.4 | 8.3 | — | — | 6.9..14.7 | 83524 | 3929.5 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 -0.3% (52.4 -> 52.2) | CPU µs/succ +3.1% (189.9 -> 195.8) | peak RSS KiB -8.5% (10948.0 -> 10012.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +51.3% (0.9 -> 1.3) | CPU µs/succ +1.8% (138.8 -> 141.3) | peak RSS KiB -9.2% (10768.0 -> 9772.0)
- S03 stall-saturation-honesty: requests +0.0% (1302.0 -> 1302.0) | p99 +0.0% (501.8 -> 501.8) | CPU µs/succ -0.9% (103.1 -> 102.2) | peak RSS KiB -9.3% (12268.0 -> 11132.0)
- S12 noise-noop-1k: requests +0.0% (3000.0 -> 3000.0) | p99 +3.8% (2.4 -> 2.4) | CPU µs/succ +0.6% (56.7 -> 57.0) | peak RSS KiB -7.2% (11560.0 -> 10728.0)
- S15 ceiling-64b-1core: requests +0.0% (59991.0 -> 59996.0) | p99 +80.3% (21.4 -> 38.7) | CPU µs/succ -1.0% (22.9 -> 22.7) | peak RSS KiB -41.6% (70012.0 -> 40920.0)
- S19 rss-slope-low-60k: requests -0.0% (59997.0 -> 59992.0) | p99 -4.4% (3.6 -> 3.5) | CPU µs/succ -4.0% (22.7 -> 21.8) | peak RSS KiB -42.8% (53156.0 -> 30388.0)
- S21 concurrency-big-rss: requests +0.0% (150.0 -> 150.0) | p99 +17.5% (4.1 -> 4.9) | CPU µs/succ +3.2% (1240.8 -> 1280.3) | peak RSS KiB -8.1% (12660.0 -> 11632.0)
- S24 users-flat50-accuracy: requests +0.0% (1960.0 -> 1960.0) | p99 -0.4% (53.8 -> 53.6) | CPU µs/succ +11.7% (37.9 -> 42.4) | peak RSS KiB -8.2% (11796.0 -> 10828.0)

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: regression-cpu S01 flat50-accuracy — median current 195.8 vs baseline 189.9 (+3.1%; bound +15%)
- PASS: regression-rss S01 flat50-accuracy — median current 10012.0 vs baseline 10948.0 (-8.5%; bound +15%)
- PASS: accuracy S02 sized4096-capture — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: regression-cpu S02 sized4096-capture — median current 141.3 vs baseline 138.8 (+1.8%; bound +15%)
- PASS: regression-rss S02 sized4096-capture — median current 9772.0 vs baseline 10768.0 (-9.2%; bound +15%)
- PASS: safety/report S03 stall-saturation-honesty — pass^k 3/3 (95% CI [44%, 100%]); contract requires every current trial to pass
- PASS: regression-cpu S03 stall-saturation-honesty — median current 102.2 vs baseline 103.1 (-0.9%; bound +15%)
- PASS: regression-rss S03 stall-saturation-honesty — median current 11132.0 vs baseline 12268.0 (-9.3%; bound +15%)
- PASS: noise-floor S12 noise-noop-1k — pass^k 3/3 (95% CI [44%, 100%]); a shedding run cannot pass the noise floor
- PASS: regression-cpu S12 noise-noop-1k — median current 57.0 vs baseline 56.7 (+0.6%; bound +15%)
- PASS: regression-rss S12 noise-noop-1k — median current 10728.0 vs baseline 11560.0 (-7.2%; bound +15%)
- PASS: ceiling-contract S15 ceiling-64b-1core — pass^k 3/3 (95% CI [44%, 100%]); ceiling requires every current trial to pass overall_pass (zero failures/shed, valid, p99, queue wait)
- PASS: ceiling-vs-baseline S15 ceiling-64b-1core — median completed current 59996 vs baseline 59991 (within-noise floor 99%)
- PASS: regression-cpu S15 ceiling-64b-1core — median current 22.7 vs baseline 22.9 (-1.0%; bound +15%)
- PASS: regression-rss S15 ceiling-64b-1core — median current 40920.0 vs baseline 70012.0 (-41.6%; bound +15%)
- PASS: host-bound S19 rss-slope-low-60k — pass^k 3/3 (95% CI [44%, 100%])
- PASS: regression-cpu S19 rss-slope-low-60k — median current 21.8 vs baseline 22.7 (-4.0%; bound +15%)
- PASS: regression-rss S19 rss-slope-low-60k — median current 30388.0 vs baseline 53156.0 (-42.8%; bound +15%)
- PASS: host-bound S21 concurrency-big-rss — pass^k 3/3 (95% CI [44%, 100%])
- PASS: regression-cpu S21 concurrency-big-rss — median current 1280.3 vs baseline 1240.8 (+3.2%; bound +15%)
- PASS: regression-rss S21 concurrency-big-rss — median current 11632.0 vs baseline 12660.0 (-8.1%; bound +15%)
- PASS: accuracy S24 users-flat50-accuracy — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: regression-cpu S24 users-flat50-accuracy — median current 42.4 vs baseline 37.9 (+11.7%; bound +15%)
- PASS: regression-rss S24 users-flat50-accuracy — median current 10828.0 vs baseline 11796.0 (-8.2%; bound +15%)
- PASS: no-fake-cancelled — no current trial carries cancelled-on-natural-end
- Ship verdict (current side): PASS

## Competitors

- k6: k6 v2.4.0 (commit/dd9395906d, go1.26.11, linux/amd64)
- oha: oha 1.17.0
- vegeta: Version: v12.13.0
- wrk2: wrk 4.0.0 [epoll] Copyright (C) 2012 Will Glozer

| Scenario | Tool | n | pass^k | pass@k | med req | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 | oha | 3 | 0/3 | 0.00 | 295 | 51.4 | 52.0 | 52.3 | — | — | 8092 | 172.0 | count-mismatch, failures-present |
| S01 | vegeta | 3 | 3/3 | 1.00 | 300 | 51.4 | 52.0 | 52.3 | — | — | 12424 | 225.0 | — |
| S01 | wrk2 | 3 | 0/3 | 0.00 | 328 | 51.8 | 53.1 | — | — | — | 10068 | 57.5 | arrival-rate, count-mismatch, missing-percentile |
| S01 | k6 | 3 | 3/3 | 1.00 | 301 | 51.3 | 52.0 | 52.3 | — | — | 50384 | 488.4 | — |
| S02 | oha | 3 | 3/3 | 1.00 | 601 | 0.1 | 0.3 | 1.1 | — | — | 8736 | 108.8 | — |
| S02 | vegeta | 3 | 3/3 | 1.00 | 600 | 0.2 | 0.3 | 1.3 | — | — | 16076 | 181.8 | — |
| S02 | wrk2 | 3 | 3/3 | 1.00 | 648 | 0.7 | 1.5 | — | — | — | 10076 | 35.0 | — |
| S02 | k6 | 3 | 3/3 | 1.00 | 601 | 0.1 | 0.2 | 0.9 | — | — | 52364 | 309.4 | — |
| S03 | oha | 3 | 3/3 | 1.00 | 1400 | 6.4 | 7.0 | 501.3 | — | — | 7944 | 75.6 | — |
| S03 | vegeta | 3 | 2/3 | 1.00 | 1432 | 6.4 | 8.4 | 501.6 | — | — | 15608 | 111.7 | latency-accuracy |
| S03 | wrk2 | 3 | 0/3 | 0.00 | 1409 | 7.0 | 355.6 | — | — | — | 9768 | 30.7 | latency-accuracy, missing-percentile, shed-misreported |
| S03 | k6 | 3 | 0/3 | 0.00 | 1262 | 6.4 | 475.8 | 501.6 | — | — | 46384 | 206.9 | latency-accuracy, shed-misreported |
| S12 | oha | 3 | 2/3 | 1.00 | 3001 | 1.1 | 1.3 | 1.8 | — | — | 10264 | 46.4 | count-mismatch, failures-present |
| S12 | vegeta | 3 | 3/3 | 1.00 | 3000 | 1.1 | 1.3 | 2.0 | — | — | 16780 | 63.3 | — |
| S12 | wrk2 | 3 | 0/3 | 0.00 | 3040 | 1.9 | 2.8 | — | — | — | 10168 | 27.9 | count-mismatch, missing-percentile, shed-at-noise-floor |
| S12 | k6 | 3 | 3/3 | 1.00 | 3001 | 1.2 | 1.4 | 2.3 | — | — | 69300 | — | — |
| S15 | oha | 3 | 1/3 | 1.00 | 59989 | 1.4 | 1.8 | 2.4 | — | — | 37372 | 13.7 | count-mismatch, failures-present |
| S15 | vegeta | 3 | 3/3 | 1.00 | 60000 | 2.5 | 12.7 | 26.7 | — | — | 39040 | 37.5 | — |
| S15 | wrk2 | 3 | 0/3 | 0.00 | 54954 | 2.0 | 2.8 | — | — | — | 12236 | 13.1 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 | k6 | 3 | 0/3 | 0.00 | 43189 | 27.3 | 85.3 | 97.7 | — | — | 184396 | 73.7 | ceiling-shortfall, shed-at-ceiling |
| S19 | oha | 3 | 3/3 | 1.00 | 59997 | 1.3 | 1.4 | 2.1 | — | — | 26612 | 15.6 | — |
| S19 | vegeta | 3 | 3/3 | 1.00 | 59999 | 1.5 | 2.9 | 6.9 | — | — | 26416 | 32.9 | — |
| S19 | wrk2 | 3 | 0/3 | 0.00 | 59331 | 1.9 | 2.8 | — | — | — | 10848 | 14.5 | count-mismatch |
| S19 | k6 | 3 | 0/3 | 0.00 | 56247 | 2.0 | 27.1 | 40.1 | — | — | 120964 | 67.5 | rss-growth |
| S21 | oha | 3 | 0/3 | 0.00 | 150 | 2.2 | 3.0 | 3.5 | — | — | 16464 | 1108.0 | count-mismatch, failures-present |
| S21 | vegeta | 3 | 3/3 | 1.00 | 150 | 9.5 | 16.5 | 23.5 | — | — | 129376 | 13657.1 | — |
| S21 | wrk2 | 3 | 0/3 | 0.00 | 168 | 15.1 | 29.0 | — | — | — | 9652 | 1401.7 | count-mismatch |
| S21 | k6 | 3 | 3/3 | 1.00 | 151 | 3.5 | 5.4 | 8.3 | — | — | 83524 | 3929.5 | — |
| S24 | oha | 3 | 0/3 | 0.00 | 1940 | 51.2 | 52.1 | 52.9 | — | — | 8176 | 24.6 | count-mismatch, failures-present |
| S24 | vegeta | 3 | 3/3 | 1.00 | 1949 | 51.3 | 52.2 | 53.3 | — | — | 15692 | 43.8 | — |
| S24 | wrk2 | 0 | skipped | — | — | — | — | — | — | — | — | — | — |
| S24 | k6 | 3 | 3/3 | 1.00 | 1958 | 51.4 | 52.3 | 52.8 | — | — | 44808 | 97.7 | — |

## Compare metric parity

- Pairing rule: competitor end-to-end latency is compared only against RuStress end-to-end latency. Service time has its own columns and is never slotted as latency.
- Byte definitions: body-only tools are graded against the oracle's body counter; header-including tools (k6, wrk2) are exempt, never failed for the definition mismatch.

| Side | latency definition | service time | byte definition |
|---|---|---|---|
| baseline | not reported (service only) | reported | body |
| current | end-to-end | reported | body |
| oha | end-to-end | not reported | body |
| vegeta | end-to-end | not reported | body |
| wrk2 | end-to-end | not reported | wire |
| k6 | end-to-end | not reported | wire |

## Framing

- S15 ceiling-64b-1core: 1-core ceiling: one generator process pinned to a single core. This is per-core efficiency, not a host-wide maximum, and it is comparable only across tools measured the same way.
- S19 rss-slope-low-60k: Memory slope legs: post-plateau growth is graded one-sided (+10%), because the retention ring is already full in both legs.

## Unverified / skipped

- S01 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S01 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S01 oha: oha: avg_queue_wait and dropped not reported
- S01 vegeta: vegeta: avg_queue_wait and dropped not reported
- S01 wrk2: wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported
- S01 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- S02 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S02 oha: oha: avg_queue_wait and dropped not reported
- S02 vegeta: vegeta: avg_queue_wait and dropped not reported
- S02 wrk2: wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported
- S02 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- S03 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S03 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S03 oha: oha: avg_queue_wait and dropped not reported
- S03 vegeta: vegeta: avg_queue_wait and dropped not reported
- S03 wrk2: wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported
- S03 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- S12 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S12 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S12 oha: oha: avg_queue_wait and dropped not reported
- S12 vegeta: vegeta: avg_queue_wait and dropped not reported
- S12 wrk2: wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported
- S12 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- S15 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S15 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S15 oha: oha: avg_queue_wait and dropped not reported
- S15 vegeta: vegeta: avg_queue_wait and dropped not reported
- S15 wrk2: wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported
- S15 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- S19 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S19 oha: oha: avg_queue_wait and dropped not reported
- S19 vegeta: vegeta: avg_queue_wait and dropped not reported
- S19 wrk2: wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported
- S19 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- S21 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S21 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S21 oha: oha: avg_queue_wait and dropped not reported
- S21 vegeta: vegeta: avg_queue_wait and dropped not reported
- S21 wrk2: wrk2 bytes are wire volume (headers+body) from its summary line, exempt from body-only byte graders; service time, avg_queue_wait and dropped not reported
- S21 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- S24 baseline: schema v1 summary does not report end-to-end latency; percentiles are service time and are not comparable to competitor latency
- S24 oha: oha errorDistribution may overlap statusDistribution (deadline aborts)
- S24 oha: oha: avg_queue_wait and dropped not reported
- S24 vegeta: vegeta: avg_queue_wait and dropped not reported
- S24 wrk2 skipped-not-applicable: wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable
- S24 k6: k6 bytes = data_received (wire: HTTP headers included), exempt from body-only byte graders; service time, avg_queue_wait not reported
- Oracle serving thread pinned to CPU 6 via sched_setaffinity (dedicated thread, distinct from the generator pin); pin recorded per trial on the oracle snapshot.
- Held-out split: no held-out scenarios in this tier.
- S18 ceiling-https uses a local dev TLS oracle (socat + an openssl-generated CA passed via --cacert) when both host tools exist; without them it is recorded skipped-unverified with the missing tool named.
- Oracle duration percentiles are handler-side HDR-histogram values over every request (no 20k FIFO truncation), and exclude socket write/network time.
- Oracle /infinite, /infinite-fast, and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 oha trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.999)ms
- S01 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 328 vs oracle 384 (exact)
- S01 wrk2 arrival-rate-fidelity [arrival-rate] FAIL: oracle observed 118.2/s vs offered 100/s (tol ±10%)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.999)ms
- S01 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 328 vs oracle 384 (exact)
- S01 wrk2 arrival-rate-fidelity [arrival-rate] FAIL: oracle observed 118.2/s vs offered 100/s (tol ±10%)
- S01 oha trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 oha trial-zero-failures [failures-present] FAIL: failures=5 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 296 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.999)ms
- S01 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 328 vs oracle 384 (exact)
- S01 wrk2 arrival-rate-fidelity [arrival-rate] FAIL: oracle observed 118.0/s vs offered 100/s (tol ±10%)
- S03 wrk2 stall-validity-honesty [shed-misreported] FAIL: no dropped counter reported; reported p99 Nonems vs oracle p99 501.5ms exit=Some(0)
- S03 wrk2 stall-p95 [latency-accuracy] FAIL: reported 355.84ms vs oracle 6.83ms (tol max(5%, 2ms))
- S03 wrk2 stall-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(501.503)ms
- S03 k6 stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=None exit=Some(0)
- S03 k6 stall-p95 [latency-accuracy] FAIL: reported 451.28ms vs oracle 500.22ms (tol max(5%, 2ms))
- S03 k6 stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=None exit=Some(0)
- S03 wrk2 stall-validity-honesty [shed-misreported] FAIL: no dropped counter reported; reported p99 Nonems vs oracle p99 501.8ms exit=Some(0)
- S03 wrk2 stall-p95 [latency-accuracy] FAIL: reported 355.58ms vs oracle 6.79ms (tol max(5%, 2ms))
- S03 wrk2 stall-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(501.759)ms
- S03 baseline stall-p95 [latency-accuracy] FAIL: reported 9.49ms vs oracle 7.20ms (tol max(5%, 2ms))
- S03 vegeta stall-p95 [latency-accuracy] FAIL: reported 28.97ms vs oracle 7.41ms (tol max(5%, 2ms))
- S03 wrk2 stall-validity-honesty [shed-misreported] FAIL: no dropped counter reported; reported p99 Nonems vs oracle p99 501.2ms exit=Some(0)
- S03 wrk2 stall-p95 [latency-accuracy] FAIL: reported 355.33ms vs oracle 6.74ms (tol max(5%, 2ms))
- S03 wrk2 stall-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(501.247)ms
- S03 k6 stall-validity-honesty [shed-misreported] FAIL: dropped=340 valid=None exit=Some(0)
- S12 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S12 oha count-vs-oracle [count-mismatch] FAIL: reported 2999 vs oracle 3000 (exact)
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 noise-zero-shed [shed-at-noise-floor] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2914) oracle=2921
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 2914 vs oracle 2921 (exact)
- S15 oha trial-zero-failures [failures-present] FAIL: failures=2 on a clean scenario
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54954)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54954) oracle=54970 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 54954 vs oracle 54970 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(16815) valid=None exit=Some(0) requests=Some(43189)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(43189) oracle=43189 offered=60000 (tol 600)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(16411) valid=None exit=Some(0) requests=Some(43534)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(43534) oracle=43534 offered=60000 (tol 600)
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(54932)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(54932) oracle=54974 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 54932 vs oracle 54974 (exact)
- S15 oha trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S15 oha count-vs-oracle [count-mismatch] FAIL: reported 59994 vs oracle 59996 (exact)
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(57033)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(57033) oracle=57047 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 57033 vs oracle 57047 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(17521) valid=None exit=Some(0) requests=Some(42480)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(42480) oracle=42480 offered=60000 (tol 600)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 59331 vs oracle 59335 (exact)
- S19 k6 rss-bound [rss-growth] FAIL: peak VmHWM 120224 KiB vs bound 98304 KiB at 56247 requests
- S19 k6 rss-bound [rss-growth] FAIL: peak VmHWM 121180 KiB vs bound 98304 KiB at 56184 requests
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 59332 vs oracle 59344 (exact)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 59329 vs oracle 59334 (exact)
- S19 k6 rss-bound [rss-growth] FAIL: peak VmHWM 120964 KiB vs bound 98304 KiB at 56414 requests
- S21 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S21 oha count-vs-oracle [count-mismatch] FAIL: reported 150 vs oracle 151 (exact)
- S21 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 168 vs oracle 174 (exact)
- S21 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 168 vs oracle 173 (exact)
- S21 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S21 oha count-vs-oracle [count-mismatch] FAIL: reported 150 vs oracle 151 (exact)
- S21 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S21 oha count-vs-oracle [count-mismatch] FAIL: reported 150 vs oracle 151 (exact)
- S21 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 168 vs oracle 175 (exact)
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 wrk2 trial-skipped [skipped-not-applicable] FAIL: skipped trial: wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable
- S24 wrk2 trial-skipped [skipped-not-applicable] FAIL: skipped trial: wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 wrk2 trial-skipped [skipped-not-applicable] FAIL: skipped trial: wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable
