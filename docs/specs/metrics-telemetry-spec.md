# Metrics and Telemetry Spec — RuStress 0.1.2

> **Phase 1 target (0.1.3) — source of truth.** The block below supersedes 0.1.2 descriptions where they conflict. Locked decisions: `StatsSnapshot` carries `measurement_valid: bool` as single-owner truth; run counters (`inflight`, `dropped_scheduled`, `dropped_results`) move into `StatsCollector` and its `snapshot()` is `pub(crate)`; success derives as `success && error.is_none()`; no nested locks in `add()` (drop status/error guards before `response_samples`); all percentiles read under one histogram lock; `ResultLog` exists only when exporting (`Option<ResultLog>`); truncated samples append a marker and `MAX_SAMPLE_CHARS` moves to `core/constants.rs`; headless labels service-time percentiles `Service Time`, never `Latency`.


| Field | Value |
| :--- | :--- |
| Version | 0.1.2 (`Cargo.toml:3`) |
| Status | Current-state (as-is) |
| Seam | Metrics and telemetry |
| Source files | `src/metrics/collector.rs`, `src/metrics/histogram.rs`, `src/metrics/percentiles.rs`, `src/metrics/mod.rs`, `src/runner/stats.rs`, `src/core/snapshot.rs`, `src/core/result.rs`, `src/core/constants.rs` (bounds only) |
| Context read | `PRODUCT.md`, `.agents/rules/telemetry-seams.md`, `.agents/rules/load-testing-domain.md` |

Rule: code is the source of truth.
This spec states current behaviour only.
Section 10 lists each conflict with rules.

## 1. Intent and Scope

The seam MUST aggregate one `ExperimentResult` per request.
The seam MUST give totals that do not grow with request count.
The seam MUST give service-time percentiles from one HDR histogram.
The seam MUST give one point-in-time `StatsSnapshot` for display and export.
The seam MUST count scheduler drops and result evictions.
The seam MUST bound error keys, samples, results, and status frames.

Out of scope: request execution, body capture, TUI rendering, and file export.
Out of scope: open-loop scheduling and closed-loop user logic.
Out of scope: threshold pass or fail gates.
Out of scope: new metrics with no current field or counter.

## 2. Vocabulary

`service_time`:
The time from actual request start to response completion (`src/core/result.rs:15-17`).
The histogram stores `service_time` only (`src/metrics/collector.rs:72-73`).

`latency`:
The time from scheduled time to response completion (`src/core/result.rs:11-13`).
The seam stores `latency` on the result.
The seam does not aggregate `latency` into a histogram or snapshot field.

`queue_wait`:
The time from scheduled start to actual start (`src/core/result.rs:19-21`).
The collector sums `queue_wait` and reports only the mean (`src/metrics/collector.rs:68-69,131-138`).

`dropped_scheduled`:
The count of requests the scheduler did not dispatch (`src/runner/stats.rs:20-23`).
`RunStats` owns this counter.
`StatsCollector` does not own this counter.

`measurement_valid`:
A derived boolean, not a snapshot field.
The snapshot has no `measurement_valid` field (`src/core/snapshot.rs:6-39`).
The summary exporter derives it as `dropped_scheduled == 0` (`src/export/summary.rs:19`).

Status/error independence:
The collector records status and error in separate branches.
A mid-body failure therefore keeps both values (`src/metrics/collector.rs:77-104`).

Overflow bucket:
The single key `(other)` for errors past the key budget (`src/core/constants.rs:51`).
The collector creates this key only on first overflow (`src/metrics/collector.rs:197-202`).

Snapshot:
One `StatsSnapshot` value copied from counters, histogram, and maps.
The snapshot has no single lock or sequence number (`src/metrics/collector.rs:108-128`).

## 3. User Stories

- MT-1: As an operator, I see request, success, fail, and byte totals for the whole run.
- MT-2: As an operator, I see p50, p90, p95, and p99 service times in milliseconds.
- MT-3: As an operator, I see status codes even when the body stream fails.
- MT-4: As an operator, I see errors even when no status exists.
- MT-5: As an operator, I see dropped scheduled counts and an invalid flag when drops occur.
- MT-6: As an operator, I see inflight count during the run.
- MT-7: As a library user, I see retained results evicted from the ring counted, not hidden.
- MT-8: As an operator, I see one sample body per failing status and one error sample.

## 4. Behaviour Rules

### 4.1 `StatsCollector::add`

- MT-R1: `add` MUST increment `requests` by 1 for every call (`collector.rs:60`).
- MT-R2: `add` MUST increment `success` if `result.success` is true (`collector.rs:61-62`).
- MT-R3: `add` MUST increment `fail` if `result.success` is false (`collector.rs:63-65`).
- MT-R4: `add` MUST trust the `success` flag.
- MT-R5: `add` MUST NOT derive `success` from `status` or `error`.
- MT-R6: `add` MUST add `max(result.bytes, 0)` to the byte counter (`collector.rs:66-67`).
- MT-R7: `add` MUST add `queue_wait` microseconds to the queue-wait sum (`collector.rs:68-69`).
- MT-R8: `add` MUST record `service_time` microseconds in the histogram (`collector.rs:72-73`).
- MT-R9: `add` MUST record a non-zero status in `status_codes` (`collector.rs:81-83`).
- MT-R10: `add` MUST NOT record status `0` in `status_codes` (`collector.rs:81`).
- MT-R11: `add` MUST record an error independently of status (`collector.rs:95-98`).
- MT-R12: A result with status 200 and an error MUST count in both maps.
- MT-R13: A result with status 0 and an error MUST count only in the error map.
- MT-R14: `add` with `status >= 400` and a body MUST keep the first sample for that status (`collector.rs:85-92`).
- MT-R15: `add` with an error and a body MUST keep the first sample under key `0` (`collector.rs:100-103`).
- MT-R16: Later bodies for the same sample key MUST NOT replace the first sample.
- MT-R17: Each sample MUST hold at most 200 characters (`collector.rs:183-188`).
- MT-R18: Sample truncation MUST NOT add a truncation marker in this seam.
- MT-R19: `add` MUST NOT read the `latency` field.

### 4.2 Bounded error keys

- MT-R20: The error map MUST hold at most 64 named keys (`constants.rs:34`).
- MT-R21: A tracked error MUST keep its own key after the budget is spent (`collector.rs:198`).
- MT-R22: An untracked error at the budget MUST use the key `(other)` (`collector.rs:201`, `constants.rs:51`).
- MT-R23: The map MUST hold at most 65 keys in total.
- MT-R24: The `(other)` key MUST NOT exist before the first overflow (`collector.rs:198-201`).
- MT-R25: Each overflow error MUST add 1 to the `(other)` count.
- MT-R26: The error key MUST NOT include the response body.

### 4.3 Histogram

- MT-R27: `LatencyHistogram::new` MUST use bounds 1us to 600000000us and 3 sig figs (`constants.rs:204-206`, `histogram.rs:16-20`).
- MT-R28: `record` MUST call `saturating_record` (`histogram.rs:36-39`).
- MT-R29: A value above the ceiling MUST count at the ceiling.
- MT-R30: A value of 0us MUST count in `len` (`histogram.rs:121-126` test).
- MT-R31: A value of 0us MUST report `max()` 0 (`histogram.rs:132-139` test).
- MT-R32: An empty histogram MUST report min, max, and len 0 (`histogram.rs:157-162` test).
- MT-R33: `reset` MUST empty the histogram (`histogram.rs:80-82`).

### 4.4 Percentiles

- MT-R34: `PercentileExt` MUST pass fractions 0.50, 0.90, 0.95, 0.99, and 0.999 (`percentiles.rs:27-45`).
- MT-R35: Each percentile method MUST divide microseconds by 1000.0 (`percentiles.rs:28-57`).
- MT-R36: An empty histogram MUST report 0.0 for p50 and p99 (`percentiles.rs:76-80` test).
- MT-R37: A single sample MUST report that value for p50, p90, and p99 (`percentiles.rs:83-93` test).
- MT-R38: On a spread distribution, p50 < p90 < p95 < p99 MUST hold (`percentiles.rs:101-120` test).
- MT-R39: `mean_ms`, `max_ms`, and `min_ms` MUST divide the microsecond value by 1000.0 (`percentiles.rs:47-57`).
- MT-R40: The public `value_at_quantile` MUST pass its argument unchanged to hdrhistogram (`histogram.rs:45-48`).

### 4.5 `RunStats` counters

- MT-R41: `RunStats::record` MUST call `collector.add`, then push to the result log (`stats.rs:78-81`).
- MT-R42: `inc_inflight` MUST run at dispatch time, as its doc states (`stats.rs:38-45`).
- MT-R43: `InflightGuard::admit` MUST increment inflight (`stats.rs:122-127`).
- MT-R44: `InflightGuard` MUST decrement inflight on drop, including panic (`stats.rs:130-134`).
- MT-R45: `record_scheduled_drop` MUST add 1 to `dropped_scheduled` (`stats.rs:56-58`).
- MT-R46: `record_scheduled_drops(n)` MUST add `n` in one operation if `n > 0` (`stats.rs:66-70`).
- MT-R47: `record_scheduled_drops(0)` MUST NOT change the counter (`stats.rs:67`).
- MT-R48: `RunStats::snapshot` MUST overwrite inflight, dropped_scheduled, and dropped_results (`stats.rs:85-91`).
- MT-R49: `get_results` MUST return retained results, oldest first (`stats.rs:93-96`).
- MT-R50: `publish_snapshot` MUST use `try_send` and ignore failure (`stats.rs:106-108`).

### 4.6 Snapshot and result fields

- MT-R51: `StatsCollector::snapshot` MUST set `inflight` to 0 (`collector.rs:114`).
- MT-R52: `StatsCollector::snapshot` MUST set `dropped_scheduled` to 0 (`collector.rs:122`).
- MT-R53: `StatsCollector::snapshot` MUST set `dropped_results` to 0 (`collector.rs:123`).
- MT-R54: `StatsSnapshot` MUST carry requests, success, fail, bytes, and inflight (`snapshot.rs:7-11`).
- MT-R55: `StatsSnapshot` MUST carry dropped_scheduled and dropped_results (`snapshot.rs:13-18`).
- MT-R56: `StatsSnapshot` MUST carry p50, p90, p95, p99, max, and mean service ms (`snapshot.rs:20-26`).
- MT-R57: `StatsSnapshot` MUST carry avg_queue_wait_ms (`snapshot.rs:28-29`).
- MT-R58: `StatsSnapshot` MUST carry cloned status, error, and sample maps (`snapshot.rs:31-38`, `collector.rs:124-126`).
- MT-R59: `StatsSnapshot` MUST NOT carry p999 or min service time.
- MT-R60: `StatsSnapshot` MUST NOT carry `measurement_valid`.
- MT-R61: `avg_queue_wait_ms` MUST divide total queue micros by request count (`collector.rs:131-138`).
- MT-R62: `avg_queue_wait_ms` MUST be 0.0 when request count is 0 (`collector.rs:134-136`).
- MT-R63: `ExperimentResult` MUST carry timestamp, latency, service_time, and queue_wait durations (`result.rs:8-21`).
- MT-R64: `ExperimentResult` MUST carry status, success, bytes, user_id, and query (`result.rs:23-37`).
- MT-R65: `ExperimentResult` MUST carry optional error and optional response_body (`result.rs:39-43`).
- MT-R66: Serde duration fields MUST store microseconds as u64 (`result.rs:50-68`).
- MT-R67: A missing `query` on decode MUST default to `"custom"` (`result.rs:36-37,46-48`).

### 4.7 Locking, ordering, and atomics

- MT-R68: Collector counters MUST use `Ordering::Relaxed` (`collector.rs:60-69`).
- MT-R69: Collector maps MUST use separate `parking_lot::Mutex` values (`collector.rs:28-30`).
- MT-R70: The histogram MUST hold its own mutex (`histogram.rs:9-11`).
- MT-R71: `add` MUST lock `status_codes` and then `response_samples` for a failing status with a body (`collector.rs:82-92`).
- MT-R72: `add` MUST lock `error_counts` and then `response_samples` for an error with a body (`collector.rs:96-103`).
- MT-R73: No lock in this seam MUST be held across `.await`.
- MT-R74: `snapshot` MUST load each atomic, histogram value, and map clone separately (`collector.rs:110-126`).
- MT-R75: Percentile reads in one snapshot MUST each lock the histogram separately (`collector.rs:115-120`).
- MT-R76: RunStats inflight MUST use `Ordering::SeqCst` (`stats.rs:44,48,52`).
- MT-R77: RunStats dropped_scheduled MUST use `Ordering::Relaxed` (`stats.rs:68,74`).
- MT-R78: The snapshot MUST NOT guarantee one atomic point in time.

## 5. Interface Shape

| Type | Meaning and key signatures |
| :--- | :--- |
| `StatsCollector` | Aggregate counters, one service-time histogram, bounded maps. `new() -> Self`; `add(&self, &ExperimentResult)`; `snapshot(&self) -> StatsSnapshot`; `avg_queue_wait_ms(&self) -> f64`; `request_count/success_count/fail_count/total_bytes(&self) -> u64`; `reset(&self)` (`collector.rs:16-31,35-173`). Fields are private. |
| `LatencyHistogram` | Thread-safe HDR histogram over microseconds. `new() -> Self`; `record(&self, u64)`; `value_at_quantile(&self, f64) -> u64`; `mean(&self) -> f64`; `max/min/len(&self) -> u64`; `is_empty(&self) -> bool`; `reset(&self)` (`histogram.rs:9-83`). |
| `PercentileExt` | Millisecond views on `LatencyHistogram`. `p50_ms/p90_ms/p95_ms/p99_ms/p999_ms/mean_ms/max_ms/min_ms(&self) -> f64` (`percentiles.rs:15-58`). |
| `RunStats` | Collector plus result log, inflight, drops, and UI sender. `new(mpsc::Sender<StatsSnapshot>) -> Self`; `inc/dec_inflight(&self)`; `inflight_count(&self) -> i64`; `record_scheduled_drop(s)(&self)`; `record(&self, ExperimentResult)`; `snapshot(&self) -> StatsSnapshot`; `get_results(&self) -> Vec<ExperimentResult>`; `publish_snapshot(&self)` (`stats.rs:16-109`). |
| `InflightGuard` | RAII counter. `admit(&Arc<RunStats>) -> Self`; decrements on `Drop` (`stats.rs:116-134`). |
| `StatsSnapshot` | Cloneable, serializable copy for TUI and export. Fields in MT-R54 to MT-R58. `Default` is all zeros and empty maps (`snapshot.rs:41-63`). |
| `ExperimentResult` | One completed request. Fields in MT-R63 to MT-R65 (`result.rs:7-44`). |

Re-exports: `metrics/mod.rs:7-9` exports `StatsCollector`, `LatencyHistogram`, and `PercentileExt`.

## 6. Constants and Bounds

| Name | Value | Why | Location |
| :--- | :--- | :--- | :--- |
| `HISTOGRAM_LOW_US` | 1 | Lowest HDR bucket, 1 microsecond | `constants.rs:204` |
| `HISTOGRAM_HIGH_US` | 600000000 | Highest HDR bucket, 10 minutes | `constants.rs:205` |
| `HISTOGRAM_SIGFIGS` | 3 | HDR precision | `constants.rs:206` |
| `MAX_TRACKED_ERROR_KEYS` | 64 | Caps target-controlled error cardinality | `constants.rs:33-34` |
| `ERROR_KEY_OVERFLOW_LABEL` | `(other)` | Single bucket past the budget | `constants.rs:50-51` |
| `RESULT_RING_CAPACITY` | 50000 | Retained results for export, not totals | `constants.rs:30-31` |
| `STATS_CHANNEL_CAPACITY` | 64 | Bounded snapshot frames to consumer | `constants.rs:116` |
| `MAX_CAPTURED_BODY_BYTES` | 2048 | Upstream capture cap; seam tests use it | `constants.rs:16-17` |
| `MAX_SAMPLE_CHARS` | 200 | Diagnostic sample length in this seam | `collector.rs:187-188` |

Derived bounds: error map ≤ 65 keys.
Histogram memory is fixed by HDR parameters, not by request count.
Status map keys are `u16` values, so distinct keys ≤ 65536 by type.
No named constant caps the status map in code.
No named constant caps the sample map in code.

## 7. Errors and Failure Paths

- The seam returns no `Result` from `add`, `record`, or snapshot methods.
- `LatencyHistogram::new` MUST panic if hdrhistogram rejects the constants (`histogram.rs:21`).
- `publish_snapshot` MUST drop the frame silently if the channel is full (`stats.rs:107`).
- No counter records a dropped snapshot frame.
- `reset` MUST zero the five collector atomics (`collector.rs:162-166`).
- `reset` MUST clear the histogram and the three maps (`collector.rs:168-172`).
- `reset` MUST NOT reset RunStats inflight or dropped_scheduled, as `StatsCollector` does not own them.
- Negative `bytes` MUST contribute 0 bytes (`collector.rs:67`).
- A contradictory result with `success=true` and `error=Some(_)` MUST count as success and still record the error.

## 8. Verification Map

Observed tests only.
No test was run for this spec.

Unit tests in `src/metrics/collector.rs`:
`new_collector_reports_zeroed_counters`, `success_increments_success_counter_and_status_map`,
`failure_increments_fail_counter_and_error_map`, `transport_errors_do_not_pollute_status_code_map`,
`a_mid_body_error_keeps_its_observed_status` (MT-R11, MT-R12), `status_codes_accumulate_per_code`,
`error_body_sample_is_length_capped` (MT-R17), `avg_queue_wait_divides_by_request_count`,
`avg_queue_wait_is_zero_with_no_requests`, `reset_clears_counters_and_maps`,
`error_key_space_is_bounded_under_unique_errors` (MT-R20 to MT-R25),
`tracked_error_keeps_incrementing_after_budget_spent`,
`exactly_the_key_budget_opens_no_overflow_bucket`,
`one_error_past_the_key_budget_lands_in_the_overflow_bucket`,
`the_overflow_bucket_accumulates_rather_than_replacing,`
`a_captured_body_does_not_change_the_error_key`, `bytes_counter_clamps_a_negative_result` (MT-R6),
`concurrent_recording_is_lossless`, `histogram_records_into_service_time`,
`retention_capacity_constant_is_sane` (checks non-zero only).

Unit tests in `src/metrics/histogram.rs`:
`a_sample_above_the_ceiling_is_kept_at_the_ceiling` (MT-R28, MT-R29),
`a_sub_microsecond_sample_is_still_counted` (MT-R30, MT-R31),
`a_sample_exactly_at_the_ceiling_is_kept_without_clamping`,
`an_empty_histogram_reports_nothing_recorded` (MT-R32), `reset_empties_the_histogram` (MT-R33).

Unit tests in `src/metrics/percentiles.rs`:
`empty_histogram_reports_zero_percentiles` (MT-R36),
`single_sample_reports_that_value_for_every_percentile` (MT-R37),
`percentiles_are_distinct_on_a_spread_distribution` (MT-R34, MT-R38),
`percentiles_land_near_the_analytic_values`, `a_small_tail_of_outliers_does_not_move_p50`,
`mean_tracks_the_actual_average` (MT-R39), `min_and_max_bound_every_percentile`.

Unit tests in `src/runner/stats.rs`:
`inflight_returns_to_zero_when_guards_drop` (MT-R43, MT-R44),
`guard_releases_on_panic` (MT-R44), `snapshot_reports_drops_and_evictions` (MT-R41, MT-R45, MT-R48).

Integration in `tests/latency_percentile_test.rs`:
`percentiles_increase_strictly_across_a_known_latency_spread` and
`the_latency_fixture_actually_produces_the_intended_distribution` (MT-R34, MT-R38, MT-R56).

Integration in `tests/crash_safety_test.rs` (seam parts only):
`error_key_space_is_capped_and_the_overflow_bucket_holds_the_remainder` (MT-R20 to MT-R25),
`tracked_error_keys_keep_counting_after_the_budget_is_spent`,
`error_status_is_recorded_alongside_the_captured_body` (MT-R9, MT-R14),
`every_dispatched_request_produces_exactly_one_result` (MT-R41),
`an_oversized_body_is_drained_to_eof_and_every_byte_is_counted` (byte total, MT-R6 indirectly).

Not observed in the seam tests: no test for `latency` aggregation.
No test for `measurement_valid` in `StatsSnapshot`.
No test for a contradictory success-plus-error result.
No test for torn snapshot consistency.
No test for dropped snapshot frames.

## 9. Observed Deviations vs Rules

Rules source: `.agents/rules/telemetry-seams.md` and `.agents/rules/load-testing-domain.md`.

- D1. Direct collector snapshot zeroes run fields. Rule §1 calls the snapshot authoritative. `StatsCollector::snapshot` sets inflight 0 (`collector.rs:114`), dropped_scheduled 0 (`collector.rs:122`), and dropped_results 0 (`collector.rs:123`). Only `RunStats::snapshot` corrects them (`stats.rs:87-89`).
- D2. `measurement_valid` is absent from the snapshot. Rules §2 require it in `summary.json`. The snapshot has no such field (`snapshot.rs:6-39`). The exporter derives it outside this seam (`src/export/summary.rs:19`).
- D3. Nested locks exist in the hot path. Rule §4 forbids nested locks. `add` holds `status_codes` while locking `response_samples` (`collector.rs:82-92`). `add` holds `error_counts` while locking `response_samples` (`collector.rs:96-103`).
- D4. Snapshot reads are torn. Rule §1 implies one authoritative snapshot. `snapshot` reads atomics, histogram, and maps in separate steps with `Relaxed` loads (`collector.rs:110-126`). No lock or sequence makes the set atomic.
- D5. Sample truncation is silent. Rule §3 requires truncation to be reported. `sample_of` cuts at 200 chars with no marker and no counter (`collector.rs:183-188`).
- D6. `MAX_SAMPLE_CHARS` is a local bound. Workspace rule requires bounds in `core/constants.rs` with validation. The constant lives at `collector.rs:188`. No validation references it.
- D7. `latency` has no percentile. Domain §5 defines latency and its invalidity. The seam records only `service_time` (`collector.rs:72-73`) and exposes no latency field in the snapshot (`snapshot.rs:20-26`).
- D8. p999 and min exist but are unused in snapshots. `PercentileExt` provides them (`percentiles.rs:20-23,43-57`). `StatsSnapshot` omits both (`snapshot.rs:20-26`).
- D9. Success is trusted, not derived. Rule §3 states a mid-body error counts as failure. The collector branches on `result.success` only (`collector.rs:61-65`). A caller-set `success=true` with an error counts as success.
- D10. Status and sample maps have no named cap. Rule §1 requires O(1) counters and bounded key spaces. `status_codes` and `response_samples` have no cap constant (`collector.rs:28-30`). The `u16` key type bounds them implicitly only.
- D11. Dropped frames are uncounted. Rule §4 allows dropped frames. `publish_snapshot` discards the `try_send` error with `let _ =` and records nothing (`stats.rs:107`).
- D12. Byte source is outside the seam. Rule §3 requires stream counting, never `content_length()`. This seam only trusts `result.bytes` (`result.rs:29-30`, `collector.rs:66-67`). It cannot verify the upstream source.

## 10. Open Questions

- OQ1: Is a direct `StatsCollector::snapshot()` a public contract? If yes, are zero inflight and zero drops correct?
- OQ2: Should `StatsSnapshot` carry `measurement_valid`, or only `summary.json`?
- OQ3: Is the absence of latency percentiles intentional, or a planned addition?
- OQ4: Are p999 and min intentionally excluded from the snapshot?
- OQ5: Should the collector derive failure from `error.is_some()`, or trust `success`?
- OQ6: Should status and sample maps get named caps, or is the `u16` bound sufficient?
- OQ7: Should sample truncation add a marker or a counter?
- OQ8: Should a snapshot guarantee one point in time under concurrency?
- OQ9: `result.status` is documented as script exit code too (`result.rs:23`). How should collector treat script results? No seam test covers this.

## 11. Appendix: Candidate ADRs Embodied in This Seam

- ADR candidate A: Totals come from O(1) counters and one HDR histogram, never from the retention ring. The ring holds at most 50000 samples for export.
- ADR candidate B: Status and error are independent observations. A mid-body failure keeps its real status and counts as an error.
- ADR candidate C: Target-controlled error cardinality is capped at 64 keys plus `(other)`. Tracked keys keep counting after the cap.
- ADR candidate D: Open-mode drops invalidate target latency claims. Validity derives from `dropped_scheduled == 0` in the summary exporter.
