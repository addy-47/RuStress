# Eval Report — RuStress vs baseline and competitors

- Tier: `compare` split `all` (k=3, 144 recorded trials incl. skips)
- Host: 8 CPUs, kernel Linux 6.8.0-155-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset to CPU 7 (last CPU)
- Oracle pinning: oracle pinned via sched_setaffinity (dedicated serving thread) to CPU 6 (requested CPU 6; distinct from the generator pin); per-trial actual pin is recorded on each oracle snapshot in the raw JSONL
- Harness main thread: pinned to CPU 0 via sched_setaffinity (distinct from the oracle pin)
- Oracle timing: handler-side percentiles from an HDR histogram over every request (after the request body is drained; excludes socket write/network), not client-observed wire latency.
- Baseline: `/home/addy/.cargo/bin/rustress` (rustress 0.1.3)
- Current: `/home/addy/projects/apps/rustress/target/release/rustress` (rustress 0.2.0)
- Raw JSONL: `/home/addy/projects/apps/rustress/target/eval/20261219-164338/trials.jsonl`

- Kernel detail: Linux 6.8.0-155-generic; CPUs (available_parallelism): 8

## Pillar 1

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 6 | — | — | — | 51.6 | 52.5 | 52.5..52.5 | 11456 | 350.5 | — |
| S01 flat50-accuracy (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 6 | 52.9 | 53.7 | 53.9 | 51.6 | 52.5 | 52.5..53.3 | 15256 | 391.0 | — |
| S01 flat50-accuracy (CUJ-1) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 295 | 64 | 51.5 | 52.2 | 52.5 | — | — | 52.3..53.8 | 8052 | 318.6 | count-mismatch, failures-present |
| S01 flat50-accuracy (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 300 | 6 | 51.5 | 52.2 | 52.5 | — | — | 52.4..52.5 | 12620 | 451.2 | — |
| S01 flat50-accuracy (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 328 | 64 | 51.9 | 53.2 | — | — | — | — | 10076 | 129.4 | arrival-rate, count-mismatch, missing-percentile |
| S01 flat50-accuracy (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 301 | 64 | 51.5 | 52.2 | 52.5 | — | — | 52.5..52.9 | 50904 | 839.8 | — |
| S02 sized4096-capture (CUJ-4) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 1 | — | — | — | 0.4 | 0.7 | 0.6..2.1 | 10724 | 257.4 | — |
| S02 sized4096-capture (CUJ-4) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 1 | 1.4 | 2.0 | 3.5 | 0.3 | 2.2 | 0.6..3.2 | 14816 | 270.9 | — |
| S02 sized4096-capture (CUJ-4) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 601 | 64 | 0.3 | 0.7 | 2.6 | — | — | 0.6..2.7 | 8696 | 213.0 | — |
| S02 sized4096-capture (CUJ-4) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 600 | 1 | 0.2 | 0.5 | 1.5 | — | — | 0.8..1.8 | 15912 | 229.5 | — |
| S02 sized4096-capture (CUJ-4) | wrk2 | 3 | 3/3 | 1.00 | [44%, 100%] | 648 | 64 | 0.8 | 1.7 | — | — | — | — | 10096 | 68.6 | — |
| S02 sized4096-capture (CUJ-4) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 601 | 64 | 0.2 | 0.4 | 1.8 | — | — | 0.6..2.9 | 53072 | 432.0 | — |
| S24 users-flat50-accuracy (CUJ-2) | baseline | 3 | 2/3 | 1.00 | [21%, 94%] | 1940 | 20 | — | — | — | 51.7 | 54.0 | 53.0..54.2 | 12012 | 82.1 | latency-accuracy |
| S24 users-flat50-accuracy (CUJ-2) | current | 3 | 1/3 | 1.00 | [6%, 79%] | 1940 | 20 | 51.8 | 52.4 | 54.0 | 51.8 | 54.0 | 54.0..54.4 | 16120 | 90.4 | latency-accuracy |
| S24 users-flat50-accuracy (CUJ-2) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 1938 | 20 | 51.5 | 52.4 | 52.6 | — | — | 52.4..52.6 | 8172 | 51.0 | count-mismatch, failures-present |
| S24 users-flat50-accuracy (CUJ-2) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 1941 | 20 | 51.5 | 52.4 | 53.6 | — | — | 53.4..53.7 | 15844 | 114.8 | — |
| S24 users-flat50-accuracy (CUJ-2) | wrk2 | 0 | skipped | — | — | — | — | — | — | — | — | — | — | — | — | — |
| S24 users-flat50-accuracy (CUJ-2) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 1940 | 20 | 51.6 | 53.1 | 55.7 | — | — | 55.7..55.8 | 45104 | 226.5 | latency-accuracy |

## Pillar 2

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S12 noise-noop-1k (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 6 | — | — | — | 1.3 | 1.8 | 1.6..2.5 | 11472 | 105.3 | — |
| S12 noise-noop-1k (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 2999 | 5 | 2.2 | 3.0 | 3.1 | 1.3 | 1.7 | 1.6..1.7 | 15576 | 109.4 | — |
| S12 noise-noop-1k (CUJ-1) | oha | 3 | 2/3 | 1.00 | [21%, 94%] | 3000 | 128 | 1.2 | 1.4 | 1.4 | — | — | 1.4..1.4 | 10172 | 69.3 | count-mismatch, failures-present |
| S12 noise-noop-1k (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 3000 | 6 | 1.1 | 1.2 | 1.3 | — | — | 1.3..1.6 | 16892 | 59.3 | — |
| S12 noise-noop-1k (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 3035 | 128 | 1.8 | 2.7 | — | — | — | — | 10228 | 48.3 | count-mismatch, missing-percentile, shed-at-noise-floor |
| S12 noise-noop-1k (CUJ-1) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 3001 | 128 | 1.3 | 1.6 | 2.4 | — | — | 2.3..2.5 | 71528 | 187.8 | — |

## Pillar 3

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S15 ceiling-64b-1core (CUJ-1) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 59982 | 746 | — | — | — | 1.6 | 20.1 | 13.8..27.6 | 68968 | 19.9 | — |
| S15 ceiling-64b-1core (CUJ-1) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 59985 | 821 | 2.4 | 4.1 | 50.9 | 1.6 | 21.5 | 20.1..46.3 | 58292 | 20.8 | — |
| S15 ceiling-64b-1core (CUJ-1) | oha | 3 | 1/3 | 1.00 | [6%, 79%] | 59989 | 512 | 1.4 | 1.9 | 2.2 | — | — | 2.2..2.3 | 37392 | 16.1 | count-mismatch, failures-present |
| S15 ceiling-64b-1core (CUJ-1) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 59985 | 526 | 2.0 | 9.5 | 22.3 | — | — | 20.8..22.5 | 38680 | 29.2 | — |
| S15 ceiling-64b-1core (CUJ-1) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 52780 | 512 | 2.0 | 3.0 | — | — | — | — | 12240 | 18.3 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 ceiling-64b-1core (CUJ-1) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 46998 | 512 | 19.8 | 65.4 | 86.2 | — | — | 85.8..87.3 | 192692 | 66.9 | ceiling-shortfall, shed-at-ceiling |

## Pillar 4

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty (CUJ-3) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 1302 | 32 | — | — | — | 6.4 | 502.0 | 502.0..502.0 | 12004 | 197.4 | — |
| S03 stall-saturation-honesty (CUJ-3) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 1303 | 32 | 7.5 | 105.7 | 503.3 | 6.4 | 502.0 | 501.8..502.0 | 16316 | 220.2 | — |
| S03 stall-saturation-honesty (CUJ-3) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 1402 | 32 | 6.3 | 7.2 | 501.4 | — | — | 501.3..501.5 | 7956 | 153.4 | — |
| S03 stall-saturation-honesty (CUJ-3) | vegeta | 3 | 1/3 | 1.00 | [6%, 79%] | 1432 | 32 | 6.4 | 30.8 | 501.7 | — | — | 501.6..501.7 | 15712 | 100.8 | latency-accuracy |
| S03 stall-saturation-honesty (CUJ-3) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 1411 | 32 | 7.0 | 355.8 | — | — | — | — | 9792 | 62.0 | latency-accuracy, missing-percentile, shed-misreported |
| S03 stall-saturation-honesty (CUJ-3) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 1262 | 32 | 6.4 | 475.8 | 501.7 | — | — | 501.6..501.7 | 46440 | 200.0 | latency-accuracy, shed-misreported |

## Pillar 5

| Scenario | Side | n | pass^k | pass@k | pass% 95% CI | med req | med peers | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | p99 range | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S19 rss-slope-low-60k (CUJ-3) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 59989 | 206 | — | — | — | 1.4 | 4.3 | 1.5..5.1 | 41580 | 23.4 | — |
| S19 rss-slope-low-60k (CUJ-3) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 59989 | 142 | 2.1 | 3.2 | 5.5 | 1.4 | 4.0 | 1.6..5.9 | 40480 | 25.0 | — |
| S19 rss-slope-low-60k (CUJ-3) | oha | 3 | 3/3 | 1.00 | [44%, 100%] | 59994 | 256 | 1.3 | 1.7 | 2.4 | — | — | 1.8..3.4 | 26540 | 17.0 | — |
| S19 rss-slope-low-60k (CUJ-3) | vegeta | 3 | 3/3 | 1.00 | [44%, 100%] | 59995 | 288 | 1.5 | 2.9 | 5.2 | — | — | 4.8..11.5 | 28672 | 32.9 | — |
| S19 rss-slope-low-60k (CUJ-3) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 58192 | 256 | 1.9 | 2.8 | — | — | — | — | 10932 | 16.8 | count-mismatch |
| S19 rss-slope-low-60k (CUJ-3) | k6 | 3 | 0/3 | 0.00 | [0%, 56%] | 56441 | 256 | 2.0 | 26.3 | 39.5 | — | — | 36.7..40.3 | 124872 | 63.7 | rss-growth |
| S21 concurrency-big-rss (CUJ-4) | baseline | 3 | 3/3 | 1.00 | [44%, 100%] | 150 | 1 | — | — | — | 4.2 | 5.1 | 4.9..7.0 | 13040 | 2382.4 | — |
| S21 concurrency-big-rss (CUJ-4) | current | 3 | 3/3 | 1.00 | [44%, 100%] | 150 | 1 | 5.9 | 6.5 | 7.1 | 4.4 | 5.9 | 5.3..6.5 | 17376 | 2738.0 | — |
| S21 concurrency-big-rss (CUJ-4) | oha | 3 | 0/3 | 0.00 | [0%, 56%] | 150 | 16 | 4.0 | 4.9 | 5.2 | — | — | 5.2..7.5 | 17484 | 2113.8 | count-mismatch, failures-present |
| S21 concurrency-big-rss (CUJ-4) | vegeta | 3 | 2/3 | 1.00 | [21%, 94%] | 150 | 3 | 9.0 | 16.3 | 46.0 | — | — | 32.0..162.9 | 249468 | 13710.1 | rss-growth |
| S21 concurrency-big-rss (CUJ-4) | wrk2 | 3 | 0/3 | 0.00 | [0%, 56%] | 168 | 16 | 21.4 | 40.6 | — | — | — | — | 9684 | 1844.9 | count-mismatch |
| S21 concurrency-big-rss (CUJ-4) | k6 | 3 | 3/3 | 1.00 | [44%, 100%] | 151 | 16 | 4.9 | 6.4 | 7.3 | — | — | 6.5..8.0 | 89900 | 5217.5 | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 -0.1% (52.5 -> 52.5) | CPU µs/succ +11.6% (350.5 -> 391.0) | peak RSS KiB +33.2% (11456.0 -> 15256.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 +213.7% (0.7 -> 2.2) | CPU µs/succ +5.2% (257.4 -> 270.9) | peak RSS KiB +38.2% (10724.0 -> 14816.0)
- S03 stall-saturation-honesty: requests +0.1% (1302.0 -> 1303.0) | p99 +0.0% (502.0 -> 502.0) | CPU µs/succ +11.6% (197.4 -> 220.2) | peak RSS KiB +35.9% (12004.0 -> 16316.0)
- S12 noise-noop-1k: requests -0.0% (3000.0 -> 2999.0) | p99 -4.9% (1.8 -> 1.7) | CPU µs/succ +4.0% (105.3 -> 109.4) | peak RSS KiB +35.8% (11472.0 -> 15576.0)
- S15 ceiling-64b-1core: requests +0.0% (59982.0 -> 59985.0) | p99 +6.8% (20.1 -> 21.5) | CPU µs/succ +4.6% (19.9 -> 20.8) | peak RSS KiB -15.5% (68968.0 -> 58292.0)
- S19 rss-slope-low-60k: requests +0.0% (59989.0 -> 59989.0) | p99 -6.4% (4.3 -> 4.0) | CPU µs/succ +6.8% (23.4 -> 25.0) | peak RSS KiB -2.6% (41580.0 -> 40480.0)
- S21 concurrency-big-rss: requests +0.0% (150.0 -> 150.0) | p99 +14.1% (5.1 -> 5.9) | CPU µs/succ +14.9% (2382.4 -> 2738.0) | peak RSS KiB +33.3% (13040.0 -> 17376.0)
- S24 users-flat50-accuracy: requests +0.0% (1940.0 -> 1940.0) | p99 +0.0% (54.0 -> 54.0) | CPU µs/succ +10.2% (82.1 -> 90.4) | peak RSS KiB +34.2% (12012.0 -> 16120.0)

## Ship gate (enforced)

- PASS: accuracy S01 flat50-accuracy — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: regression-cpu S01 flat50-accuracy — median current 391.0 vs baseline 350.5 (+11.6%; bound +15%)
- FAIL: regression-rss S01 flat50-accuracy — median current 15256.0 vs baseline 11456.0 (+33.2%; bound +15%)
- PASS: accuracy S02 sized4096-capture — pass^k 3/3 (95% CI [44%, 100%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: regression-cpu S02 sized4096-capture — median current 270.9 vs baseline 257.4 (+5.2%; bound +15%)
- FAIL: regression-rss S02 sized4096-capture — median current 14816.0 vs baseline 10724.0 (+38.2%; bound +15%)
- PASS: safety/report S03 stall-saturation-honesty — pass^k 3/3 (95% CI [44%, 100%]); contract requires every current trial to pass
- PASS: regression-cpu S03 stall-saturation-honesty — median current 220.2 vs baseline 197.4 (+11.6%; bound +15%)
- FAIL: regression-rss S03 stall-saturation-honesty — median current 16316.0 vs baseline 12004.0 (+35.9%; bound +15%)
- PASS: noise-floor S12 noise-noop-1k — pass^k 3/3 (95% CI [44%, 100%]); a shedding run cannot pass the noise floor
- PASS: regression-cpu S12 noise-noop-1k — median current 109.4 vs baseline 105.3 (+4.0%; bound +15%)
- FAIL: regression-rss S12 noise-noop-1k — median current 15576.0 vs baseline 11472.0 (+35.8%; bound +15%)
- PASS: ceiling-contract S15 ceiling-64b-1core — pass^k 3/3 (95% CI [44%, 100%]); ceiling requires every current trial to pass overall_pass (zero failures/shed, valid, p99, queue wait)
- PASS: ceiling-vs-baseline S15 ceiling-64b-1core — median completed current 59985 vs baseline 59982 (within-noise floor 99%)
- PASS: regression-cpu S15 ceiling-64b-1core — median current 20.8 vs baseline 19.9 (+4.6%; bound +15%)
- PASS: regression-rss S15 ceiling-64b-1core — median current 58292.0 vs baseline 68968.0 (-15.5%; bound +15%)
- PASS: host-bound S19 rss-slope-low-60k — pass^k 3/3 (95% CI [44%, 100%])
- PASS: regression-cpu S19 rss-slope-low-60k — median current 25.0 vs baseline 23.4 (+6.8%; bound +15%)
- PASS: regression-rss S19 rss-slope-low-60k — median current 40480.0 vs baseline 41580.0 (-2.6%; bound +15%)
- PASS: host-bound S21 concurrency-big-rss — pass^k 3/3 (95% CI [44%, 100%])
- PASS: regression-cpu S21 concurrency-big-rss — median current 2738.0 vs baseline 2382.4 (+14.9%; bound +15%)
- FAIL: regression-rss S21 concurrency-big-rss — median current 17376.0 vs baseline 13040.0 (+33.3%; bound +15%)
- FAIL: accuracy S24 users-flat50-accuracy — pass^k 1/3 (95% CI [6%, 79%]); accuracy requires exact counts/bytes and in-tolerance percentiles
- PASS: regression-cpu S24 users-flat50-accuracy — median current 90.4 vs baseline 82.1 (+10.2%; bound +15%)
- FAIL: regression-rss S24 users-flat50-accuracy — median current 16120.0 vs baseline 12012.0 (+34.2%; bound +15%)
- PASS: no-fake-cancelled — no current trial carries cancelled-on-natural-end
- Ship verdict (current side): BLOCK

## Competitors

- k6: k6 v2.4.0 (commit/dd9395906d, go1.26.11, linux/amd64)
- oha: oha 1.17.0
- vegeta: Version: v12.13.0
- wrk2: wrk 4.0.0 [epoll] Copyright (C) 2012 Will Glozer

| Scenario | Tool | n | pass^k | pass@k | med req | med p50 e2e ms | med p95 e2e ms | med p99 e2e ms | med p50 svc ms | med p99 svc ms | med peak RSS KiB | med CPU µs/succ | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 | oha | 3 | 0/3 | 0.00 | 295 | 51.5 | 52.2 | 52.5 | — | — | 8052 | 318.6 | count-mismatch, failures-present |
| S01 | vegeta | 3 | 3/3 | 1.00 | 300 | 51.5 | 52.2 | 52.5 | — | — | 12620 | 451.2 | — |
| S01 | wrk2 | 3 | 0/3 | 0.00 | 328 | 51.9 | 53.2 | — | — | — | 10076 | 129.4 | arrival-rate, count-mismatch, missing-percentile |
| S01 | k6 | 3 | 3/3 | 1.00 | 301 | 51.5 | 52.2 | 52.5 | — | — | 50904 | 839.8 | — |
| S02 | oha | 3 | 3/3 | 1.00 | 601 | 0.3 | 0.7 | 2.6 | — | — | 8696 | 213.0 | — |
| S02 | vegeta | 3 | 3/3 | 1.00 | 600 | 0.2 | 0.5 | 1.5 | — | — | 15912 | 229.5 | — |
| S02 | wrk2 | 3 | 3/3 | 1.00 | 648 | 0.8 | 1.7 | — | — | — | 10096 | 68.6 | — |
| S02 | k6 | 3 | 3/3 | 1.00 | 601 | 0.2 | 0.4 | 1.8 | — | — | 53072 | 432.0 | — |
| S03 | oha | 3 | 3/3 | 1.00 | 1402 | 6.3 | 7.2 | 501.4 | — | — | 7956 | 153.4 | — |
| S03 | vegeta | 3 | 1/3 | 1.00 | 1432 | 6.4 | 30.8 | 501.7 | — | — | 15712 | 100.8 | latency-accuracy |
| S03 | wrk2 | 3 | 0/3 | 0.00 | 1411 | 7.0 | 355.8 | — | — | — | 9792 | 62.0 | latency-accuracy, missing-percentile, shed-misreported |
| S03 | k6 | 3 | 0/3 | 0.00 | 1262 | 6.4 | 475.8 | 501.7 | — | — | 46440 | 200.0 | latency-accuracy, shed-misreported |
| S12 | oha | 3 | 2/3 | 1.00 | 3000 | 1.2 | 1.4 | 1.4 | — | — | 10172 | 69.3 | count-mismatch, failures-present |
| S12 | vegeta | 3 | 3/3 | 1.00 | 3000 | 1.1 | 1.2 | 1.3 | — | — | 16892 | 59.3 | — |
| S12 | wrk2 | 3 | 0/3 | 0.00 | 3035 | 1.8 | 2.7 | — | — | — | 10228 | 48.3 | count-mismatch, missing-percentile, shed-at-noise-floor |
| S12 | k6 | 3 | 3/3 | 1.00 | 3001 | 1.3 | 1.6 | 2.4 | — | — | 71528 | 187.8 | — |
| S15 | oha | 3 | 1/3 | 1.00 | 59989 | 1.4 | 1.9 | 2.2 | — | — | 37392 | 16.1 | count-mismatch, failures-present |
| S15 | vegeta | 3 | 3/3 | 1.00 | 59985 | 2.0 | 9.5 | 22.3 | — | — | 38680 | 29.2 | — |
| S15 | wrk2 | 3 | 0/3 | 0.00 | 52780 | 2.0 | 3.0 | — | — | — | 12240 | 18.3 | ceiling-shortfall, count-mismatch, missing-percentile, shed-at-ceiling |
| S15 | k6 | 3 | 0/3 | 0.00 | 46998 | 19.8 | 65.4 | 86.2 | — | — | 192692 | 66.9 | ceiling-shortfall, shed-at-ceiling |
| S19 | oha | 3 | 3/3 | 1.00 | 59994 | 1.3 | 1.7 | 2.4 | — | — | 26540 | 17.0 | — |
| S19 | vegeta | 3 | 3/3 | 1.00 | 59995 | 1.5 | 2.9 | 5.2 | — | — | 28672 | 32.9 | — |
| S19 | wrk2 | 3 | 0/3 | 0.00 | 58192 | 1.9 | 2.8 | — | — | — | 10932 | 16.8 | count-mismatch |
| S19 | k6 | 3 | 0/3 | 0.00 | 56441 | 2.0 | 26.3 | 39.5 | — | — | 124872 | 63.7 | rss-growth |
| S21 | oha | 3 | 0/3 | 0.00 | 150 | 4.0 | 4.9 | 5.2 | — | — | 17484 | 2113.8 | count-mismatch, failures-present |
| S21 | vegeta | 3 | 2/3 | 1.00 | 150 | 9.0 | 16.3 | 46.0 | — | — | 249468 | 13710.1 | rss-growth |
| S21 | wrk2 | 3 | 0/3 | 0.00 | 168 | 21.4 | 40.6 | — | — | — | 9684 | 1844.9 | count-mismatch |
| S21 | k6 | 3 | 3/3 | 1.00 | 151 | 4.9 | 6.4 | 7.3 | — | — | 89900 | 5217.5 | — |
| S24 | oha | 3 | 0/3 | 0.00 | 1938 | 51.5 | 52.4 | 52.6 | — | — | 8172 | 51.0 | count-mismatch, failures-present |
| S24 | vegeta | 3 | 3/3 | 1.00 | 1941 | 51.5 | 52.4 | 53.6 | — | — | 15844 | 114.8 | — |
| S24 | wrk2 | 0 | skipped | — | — | — | — | — | — | — | — | — | — |
| S24 | k6 | 3 | 0/3 | 0.00 | 1940 | 51.6 | 53.1 | 55.7 | — | — | 45104 | 226.5 | latency-accuracy |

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

- S01 oha trial-zero-failures [failures-present] FAIL: failures=5 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 296 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.967)ms
- S01 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 328 vs oracle 384 (exact)
- S01 wrk2 arrival-rate-fidelity [arrival-rate] FAIL: oracle observed 118.1/s vs offered 100/s (tol ±10%)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(51.935)ms
- S01 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 328 vs oracle 384 (exact)
- S01 wrk2 arrival-rate-fidelity [arrival-rate] FAIL: oracle observed 118.0/s vs offered 100/s (tol ±10%)
- S01 oha trial-zero-failures [failures-present] FAIL: failures=7 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 oha trial-zero-failures [failures-present] FAIL: failures=6 on a clean scenario
- S01 oha count-vs-oracle [count-mismatch] FAIL: reported 295 vs oracle 301 (exact)
- S01 wrk2 flat-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(52.127)ms
- S01 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 328 vs oracle 384 (exact)
- S01 wrk2 arrival-rate-fidelity [arrival-rate] FAIL: oracle observed 118.0/s vs offered 100/s (tol ±10%)
- S03 vegeta stall-p95 [latency-accuracy] FAIL: reported 58.13ms vs oracle 6.94ms (tol max(5%, 2ms))
- S03 wrk2 stall-validity-honesty [shed-misreported] FAIL: no dropped counter reported; reported p99 Nonems vs oracle p99 501.5ms exit=Some(0)
- S03 wrk2 stall-p95 [latency-accuracy] FAIL: reported 355.84ms vs oracle 6.93ms (tol max(5%, 2ms))
- S03 wrk2 stall-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(501.503)ms
- S03 k6 stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=None exit=Some(0)
- S03 k6 stall-validity-honesty [shed-misreported] FAIL: dropped=338 valid=None exit=Some(0)
- S03 k6 stall-p95 [latency-accuracy] FAIL: reported 451.15ms vs oracle 500.22ms (tol max(5%, 2ms))
- S03 wrk2 stall-validity-honesty [shed-misreported] FAIL: no dropped counter reported; reported p99 Nonems vs oracle p99 501.5ms exit=Some(0)
- S03 wrk2 stall-p95 [latency-accuracy] FAIL: reported 355.84ms vs oracle 6.83ms (tol max(5%, 2ms))
- S03 wrk2 stall-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(501.503)ms
- S03 vegeta stall-p95 [latency-accuracy] FAIL: reported 30.83ms vs oracle 6.84ms (tol max(5%, 2ms))
- S03 wrk2 stall-validity-honesty [shed-misreported] FAIL: no dropped counter reported; reported p99 Nonems vs oracle p99 501.5ms exit=Some(0)
- S03 wrk2 stall-p95 [latency-accuracy] FAIL: reported 355.84ms vs oracle 6.86ms (tol max(5%, 2ms))
- S03 wrk2 stall-p99 [missing-percentile] FAIL: reported Nonems vs oracle Some(501.503)ms
- S03 k6 stall-validity-honesty [shed-misreported] FAIL: dropped=339 valid=None exit=Some(0)
- S12 oha trial-zero-failures [failures-present] FAIL: failures=15 on a clean scenario
- S12 oha count-vs-oracle [count-mismatch] FAIL: reported 2999 vs oracle 3000 (exact)
- S12 wrk2 noise-zero-shed [shed-at-noise-floor] FAIL: dropped=None valid=None exit=Some(0) requests=Some(2914) oracle=2919
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 2914 vs oracle 2919 (exact)
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S12 wrk2 noise-floor-p99 [missing-percentile] FAIL: tool reported no p99
- S15 oha trial-zero-failures [failures-present] FAIL: failures=5 on a clean scenario
- S15 oha count-vs-oracle [count-mismatch] FAIL: reported 59989 vs oracle 59990 (exact)
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(57041)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(57041) oracle=57049 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 57041 vs oracle 57049 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(12671) valid=None exit=Some(0) requests=Some(47153)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(47153) oracle=47153 offered=60000 (tol 600)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(13003) valid=None exit=Some(0) requests=Some(46998)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(46998) oracle=46998 offered=60000 (tol 600)
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(52731)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(52731) oracle=52799 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 52731 vs oracle 52799 (exact)
- S15 oha trial-zero-failures [failures-present] FAIL: failures=3 on a clean scenario
- S15 wrk2 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=None valid=None exit=Some(0) requests=Some(52780)
- S15 wrk2 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(52780) oracle=52863 offered=60000 (tol 600)
- S15 wrk2 ceiling-p99-bound [missing-percentile] FAIL: tool reported no p99 at ceiling
- S15 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 52780 vs oracle 52863 (exact)
- S15 k6 ceiling-zero-shed [shed-at-ceiling] FAIL: dropped=Some(13005) valid=None exit=Some(0) requests=Some(46996)
- S15 k6 ceiling-completed-vs-offered [ceiling-shortfall] FAIL: completed=Some(46996) oracle=46996 offered=60000 (tol 600)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 58192 vs oracle 58200 (exact)
- S19 k6 rss-bound [rss-growth] FAIL: peak VmHWM 122996 KiB vs bound 98304 KiB at 57004 requests
- S19 k6 rss-bound [rss-growth] FAIL: peak VmHWM 124872 KiB vs bound 98304 KiB at 56314 requests
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 58175 vs oracle 58191 (exact)
- S19 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 59330 vs oracle 59338 (exact)
- S19 k6 rss-bound [rss-growth] FAIL: peak VmHWM 125236 KiB vs bound 98304 KiB at 56441 requests
- S21 oha trial-zero-failures [failures-present] FAIL: failures=2 on a clean scenario
- S21 oha count-vs-oracle [count-mismatch] FAIL: reported 150 vs oracle 151 (exact)
- S21 vegeta rss-bound [rss-growth] FAIL: peak VmHWM 309028 KiB vs bound 262144 KiB at 148 requests
- S21 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 168 vs oracle 173 (exact)
- S21 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 168 vs oracle 175 (exact)
- S21 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S21 oha count-vs-oracle [count-mismatch] FAIL: reported 150 vs oracle 151 (exact)
- S21 oha trial-zero-failures [failures-present] FAIL: failures=1 on a clean scenario
- S21 oha count-vs-oracle [count-mismatch] FAIL: reported 150 vs oracle 151 (exact)
- S21 wrk2 count-vs-oracle [count-mismatch] FAIL: reported 168 vs oracle 174 (exact)
- S24 baseline flat-p99 [latency-accuracy] FAIL: reported 54.21ms vs oracle 51.94ms (tol max(2%, 2ms))
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1940 vs oracle 1960 (exact)
- S24 wrk2 trial-skipped [skipped-not-applicable] FAIL: skipped trial: wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable
- S24 k6 flat-p99 [latency-accuracy] FAIL: reported 55.80ms vs oracle 51.90ms (tol max(2%, 2ms))
- S24 k6 flat-p99 [latency-accuracy] FAIL: reported 55.68ms vs oracle 51.94ms (tol max(2%, 2ms))
- S24 wrk2 trial-skipped [skipped-not-applicable] FAIL: skipped trial: wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1920 vs oracle 1940 (exact)
- S24 current flat-p99 [latency-accuracy] FAIL: reported 54.02ms vs oracle 51.97ms (tol max(2%, 2ms))
- S24 current flat-p99 [latency-accuracy] FAIL: reported 54.40ms vs oracle 52.13ms (tol max(2%, 2ms))
- S24 oha trial-zero-failures [failures-present] FAIL: failures=20 on a clean scenario
- S24 oha count-vs-oracle [count-mismatch] FAIL: reported 1938 vs oracle 1958 (exact)
- S24 wrk2 trial-skipped [skipped-not-applicable] FAIL: skipped trial: wrk2 requires -R (open-loop rate); closed-loop users mode is not comparable
- S24 k6 flat-p99 [latency-accuracy] FAIL: reported 55.71ms vs oracle 52.03ms (tol max(2%, 2ms))
