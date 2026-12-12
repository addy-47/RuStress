---
description: Metrics and telemetry rules for RuStress — authoritative counters, HDR histograms, snapshot contract, measurement validity. Read before touching metrics, stats, TUI data, or exporters.
---

# RuStress — Telemetry & Metrics

## 1. One authoritative source

- `StatsSnapshot` (from `StatsCollector` atomics + HDR histograms) is the only source for totals, TUI figures, summaries, and `summary.json`. The 50k retention ring is a *sample store for export*, never a source of totals — deriving totals from it previously under-reported by ~50% and disagreed with itself.
- Counters are O(1) memory in request count. Latency lives in HDR histograms (`HISTOGRAM_LOW_US..HISTOGRAM_HIGH_US`, 3 sig figs); use `saturating_record` so samples above the ceiling saturate instead of vanishing.
- Percentiles take fractions 0.0–1.0 (`value_at_quantile(0.99)`), never `99.0`. Regression test asserts strict increase on a known spread.

## 2. Validity signalling

- `dropped_scheduled > 0` ⇒ run is measurement-invalid. Surface in TUI (`render_shed_notice`) and headless summary. `--quiet` never suppresses it (`cli-and-tui.md` §1).
- `measurement_valid: bool` is a field on `StatsSnapshot`, set once by the single snapshot owner (F-09/F-11). Exporters and headless read it; nobody recomputes it. A shed run exits `1` (`cli-and-tui.md` §2).
- `summary.json` carries `schema_version: 1`, `dropped_scheduled`, `results_evicted_from_ring`, `measurement_valid`, bytes, means, `status_codes`, `error_counts`. Report consumers branch on these, never on recomputed ring contents.

## 3. Honest accounting

- Status and transport error are recorded independently: a known status lands in `status_codes` even when the body stream failed; a mid-body error counts as failure, never success. Success derives defensively: `result.success && result.error.is_none()` (F-10).
- Percentiles in a snapshot read under **one** histogram lock; torn snapshots (separate lock per percentile) are a defect (F-23). Headless labels service-time percentiles `Service Time`, never `Latency` (F-11). Truncated samples append the marker; `MAX_SAMPLE_CHARS` lives in `core/constants.rs` (F-24).
- Bytes counted from the stream (`Response::chunk()`), never `content_length()`.
- Evictions from the ring, error-key overflow (`(other)` bucket), and body truncation (`TRUNCATION_MARKER`, 2 KB capture cap) are counted and reported — never hidden, never silently dropped.

## 4. Hot-path telemetry discipline

- Stats frames to TUI/progress travel a bounded channel (`STATS_CHANNEL_CAPACITY`); dropped frames are acceptable because counters remain authoritative. No unbounded channel on any per-request path.
- Diagnostics go through `tracing::`; `println!` is user-facing CLI output only. Never log header/cookie values — credentials in `-H`/`--cookie` are secrets (see `infra-and-security.md`).
- No lock held across `.await`; no nested locks in the hot path. Atomics default to `Relaxed` for aggregate-only counters.

## 5. Exporters consume bounds, not history

CSV/JSON/sample export reads the bounded ring only. A long run exports a window, and says so via the eviction count. Changing `ExperimentResult`/`StatsSnapshot` shape is a contract change (`backend-contracts.md` §5).
