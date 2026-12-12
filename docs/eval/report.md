# Eval Report — RuStress vs baseline and competitors

- Tier: `smoke` (k=1, 12 recorded trials incl. skips)
- Host: 32 CPUs, kernel Linux 6.17.0-22-generic
- Sequential execution only; warmup runs discarded (not recorded).
- Generator pinning: pinned via taskset (last CPU); oracle target runs in-process in the harness and is unpinned
- Baseline: `/tmp/opencode/r012/bin/rustress` (rustress 0.1.2)
- Current: `/opt/RuStress/target/release/rustress` (rustress 0.1.3)
- Raw JSONL: `/opt/RuStress/target/eval/20261212-190319/trials.jsonl`

- Kernel detail: Linux 6.17.0-22-generic; CPUs (available_parallelism): 32

## Pillar 1

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S01 flat50-accuracy | baseline | 1 | 0/1 | 300 | 51.3 | 51.9 | 52.1 | 52.1..52.1 | 8044 | 133.3 | cancelled-on-natural-end |
| S01 flat50-accuracy | current | 1 | 1/1 | 300 | 51.3 | 52.0 | 52.2 | 52.2..52.2 | 10900 | 133.3 | — |
| S02 sized4096-capture | baseline | 1 | 0/1 | 600 | 0.2 | 0.3 | 0.3 | 0.3..0.3 | 7912 | 133.3 | missing-bytes |
| S02 sized4096-capture | current | 1 | 1/1 | 600 | 0.2 | 0.2 | 0.3 | 0.3..0.3 | 10924 | 133.3 | — |
| S05 report-roundtrip | baseline | 1 | 1/1 | 200 | 1.3 | 1.6 | 1.7 | 1.7..1.7 | 7712 | 100.0 | — |
| S05 report-roundtrip | current | 1 | 1/1 | 200 | 1.3 | 1.7 | 1.7 | 1.7..1.7 | 10496 | 150.0 | — |

## Pillar 4

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S03 stall-saturation-honesty | baseline | 1 | 0/1 | 1263 | 6.4 | 446.2 | 501.2 | 501.2..501.2 | 9272 | 63.3 | cancelled-on-natural-end, shed-misreported |
| S03 stall-saturation-honesty | current | 1 | 1/1 | 1262 | 6.4 | 500.5 | 501.8 | 501.8..501.8 | 11904 | 47.5 | — |

## Pillar 5

| Scenario | Side | n | pass^k | med req | med p50 ms | med p95 ms | med p99 ms | p99 range | med peak RSS KiB | med CPU µs/req | taxonomies |
|---|---|---|---|---|---|---|---|---|---|---|---|
| S04 infinite-stream-abort | baseline | 1 | 0/1 | 150 | 1515.5 | 2001.9 | 2001.9 | 2001.9..2001.9 | 11348 | 266.7 | cancelled-on-natural-end |
| S04 infinite-stream-abort | current | 1 | 1/1 | 150 | 2001.9 | 2001.9 | 2002.9 | 2002.9..2002.9 | 14512 | 400.0 | — |
| S06 pty-signal-restore | baseline | 1 | 0/1 | 240 | 1.3 | 1.7 | 1.8 | 1.8..1.8 | — | — | signal-no-restore |
| S06 pty-signal-restore | current | 1 | 1/1 | 40 | 1.3 | 1.4 | 1.4 | 1.4..1.4 | — | — | — |

## Baseline vs current deltas (median, current relative to baseline)

- S01 flat50-accuracy: requests +0.0% (300.0 -> 300.0) | p99 +0.2% (52.1 -> 52.2) | CPU µs/req +0.0% (133.3 -> 133.3) | peak RSS KiB +35.5% (8044.0 -> 10900.0)
- S02 sized4096-capture: requests +0.0% (600.0 -> 600.0) | p99 -5.2% (0.3 -> 0.3) | CPU µs/req +0.0% (133.3 -> 133.3) | peak RSS KiB +38.1% (7912.0 -> 10924.0)
- S03 stall-saturation-honesty: requests -0.1% (1263.0 -> 1262.0) | p99 +0.1% (501.2 -> 501.8) | CPU µs/req -24.9% (63.3 -> 47.5) | peak RSS KiB +28.4% (9272.0 -> 11904.0)
- S04 infinite-stream-abort: requests +0.0% (150.0 -> 150.0) | p99 +0.1% (2001.9 -> 2002.9) | CPU µs/req +50.0% (266.7 -> 400.0) | peak RSS KiB +27.9% (11348.0 -> 14512.0)
- S05 report-roundtrip: requests +0.0% (200.0 -> 200.0) | p99 +1.0% (1.7 -> 1.7) | CPU µs/req +50.0% (100.0 -> 150.0) | peak RSS KiB +36.1% (7712.0 -> 10496.0)
- S06 pty-signal-restore: requests -83.3% (240.0 -> 40.0) | p99 -17.9% (1.8 -> 1.4) | CPU µs/req — | peak RSS KiB —

## Competitors

- None requested in this tier.

## Unverified / skipped

- S06 PTY probe is headless rustress under script(1) with SIGINT to the binary pid; TUI-form PTY runs are covered by tests/tui_test.rs
- Oracle target runs in-process (unpinned); generator pinning via taskset only.
- S18 ceiling-https has no TLS oracle in this harness; recorded skipped-unverified when run.
- Oracle /infinite and /chunked stream bytes are not counted server-side (handler returns first).

## Failed checks detail

- S01 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S02 baseline bytes-vs-oracle [missing-bytes] FAIL: tool reported no byte count
- S03 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S03 baseline shed-exit-nonzero [shed-misreported] FAIL: dropped_scheduled=337 but exit code 0
- S03 baseline stall-validity-honesty [shed-misreported] FAIL: dropped=337 valid=Some(false) exit=Some(0)
- S04 baseline no-fake-cancelled [cancelled-on-natural-end] FAIL: error_counts contains 'cancelled' on a natural completion
- S06 baseline pty-signal-restore [signal-no-restore] FAIL: terminal_restored=Some(true) exit=Some(0) timed_out=false wall=12.1s
