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
