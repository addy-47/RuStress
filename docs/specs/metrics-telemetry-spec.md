# Metrics & Telemetry Spec — RuStress

## Intent and scope

`metrics` turns per-request results into the one authoritative snapshot consumed by the TUI, headless summary, and exporters. Counters are O(1) in request count; latency lives in sharded HDR histograms; validity is computed once, by the snapshot owner.

## User stories

- **US-M1** As an operator, I want totals from counters, not from a sample ring, so long runs never under-report.
- **US-M2** As a pipeline consumer, I want `measurement_valid` on the snapshot, so gating never recomputes validity.
- **US-M3** As an engineer at high RPS, I want lock-minimal aggregation, so the generator does not saturate itself.

## Behaviour rules

- **MT-1 (MUST)** `StatsCollector` is the single snapshot owner. It holds run counters (`inflight`, `dropped_scheduled`, `dropped_results`) and produces `StatsSnapshot` with `measurement_valid = (dropped_scheduled == 0)`. Its `snapshot()` is `pub(crate)`; no public path returns zeroed run fields.
- **MT-2 (MUST)** Success derives defensively: a result counts as success only when `success && error.is_none()`.
- **MT-3 (MUST)** Status and transport error are recorded independently: a known status lands in `status_codes` even when the body stream failed; a mid-body error counts as failure.
- **MT-4 (MUST)** Standard HTTP status codes (100–599) count into a lock-free `[AtomicU64; 500]` array. Other codes (script exits, ≥600) use a bounded cold fallback. Snapshots emit codes in ascending HTTP order, then cold codes in first-seen order.
- **MT-5 (MUST)** Error keys are budgeted: at most 64 distinct keys, remainder in the `(other)` overflow bucket. Steady-state tracked-key counting allocates nothing.
- **MT-6 (MUST)** Response samples are captured once per distinct status code (atomic gate before the lock); truncated samples carry the truncation marker and respect `MAX_SAMPLE_CHARS` from `core::constants`.
- **MT-7 (MUST)** No nested locks in `add()`: status/error guards drop before the samples lock. No lock is held across an `.await`.
- **MT-8 (MUST)** Latency histograms are sharded (16 shards, cache-line padded, thread-local shard choice) and merged at snapshot. All percentiles in one snapshot come from one merged image under one lock discipline. The merge reuses a scratch histogram: the 100 ms snapshot tick allocates no fresh histogram.
- **MT-9 (MUST)** Percentiles are fractions (0.0–1.0) into `value_at_quantile`. Samples above the histogram ceiling saturate (`saturating_record`), never vanish.
- **MT-10 (MUST)** Aggregate counters use relaxed atomics; exactness comes from single-owner accounting, not lock ordering.
- **MT-11 (MUST)** Stats frames travel a bounded channel (capacity 64). Dropped frames are acceptable because counters remain authoritative; the consumer keeps the newest frame.
- **MT-12 (SHOULD)** `PercentileExt` per-call reads allocate a merged histogram per call; batch snapshot reads are preferred for telemetry paths.

## Snapshot fields (contract)

- **0.1.3 baseline:** Totals: `requests`, `success`, `failures`, `inflight`, `dropped_scheduled`, `dropped_results` (ring evictions), `bytes`. Percentiles over service time: `p50`/`p90`/`p95`/`p99`/`max`/`mean` (`*_service_ms`), plus `avg_queue_wait_ms`. Breakdowns: `status_codes`, `error_counts`. Validity: `measurement_valid` (single-owner on `StatsSnapshot`).
- **[0.2.0 planned]:** Add a dedicated sharded end-to-end **`latency` histogram** (`queue_wait + service_time`) alongside the `service_time` histogram. Expose **`p99.9`** and **`min`** on both distributions in `StatsSnapshot` with consistent explicit unit suffixes (`_service_ms` vs `_latency_ms`, or `_us` where specified). `measurement_valid` remains single-owner on `StatsSnapshot`.

## Vocabulary

- **service_time** — request start → response complete; describes the target.
- **latency** — scheduled → response complete; includes generator queue wait. Equal to `queue_wait + service_time` by construction (one clock read per request).
- **Measurement invalid** — `dropped_scheduled > 0`; latency figures then describe the generator, not the target, and MUST be flagged wherever shown.

## Decisions

- Sharded histograms over one global mutex: reason — one mutex per request serialises all Tokio workers at high RPS. Rejected: single histogram with faster lock.
- Atomic status array over mutex map: reason — status counting is the hottest shared write. Cold fallback keeps rare codes bounded.

## Verification

- Percentile ordering and scale tests on known distributions, including a multi-thread disjoint-range merge test against a single-histogram oracle.
- Success-plus-error, error-key budget, sample-marker, and validity unit tests at the collector seam (the only seam that can inject `success=true` with an error).
- Release aggregation bench with construction-baseline-subtracted allocation deltas.

## Open questions / 0.2.0 planned work

- Dedicated `latency` histogram (`queue_wait + service_time`) alongside `service_time` histogram, plus `p99.9` and `min`, is locked for 0.1.5–0.1.9 → 0.2.0.
