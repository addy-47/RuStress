# ADR-0004 — Measurement validity over apparent success

- **Boundary:** engine. **Spec:** docs/engine/SPEC.md.

- **Status:** Accepted (retroactive record, 2026-12-12).
- **Context:** A load generator's output is a claim about the target. Three failure modes make plausible-looking false claims: coordinated omission (closed-loop tools under-report latency when the target stalls), generator saturation masquerading as target latency, and totals derived from a sample window.

## Decision

- Open-loop (arrival-rate) scheduling keeps wall-clock time. On saturation the request is **dropped and counted** (`dropped_scheduled`), never queued.
- `dropped_scheduled > 0` invalidates the run's latency figures. The fact is surfaced in the TUI, the headless summary, and `summary.json` (`measurement_valid`), never buried in a report file.
- `service_time` (start→response) and `latency` (scheduled→response, incl. queue wait) are distinct measurements with distinct names. Bytes are counted from the stream, never `content_length()`.
- Totals come from authoritative counters (`StatsSnapshot`), never from the bounded retention ring.
- Latency percentiles use `saturating_record` so extreme samples saturate instead of vanishing from the distribution.

## Rejected alternatives

- Queue-until-done scheduling (hides saturation inside latency).
- Ring-derived summaries (window ≠ history; previously under-reported ≈50%).
- Treating a mid-body stream error as success because the status was 2xx.

## Consequences

Some runs must honestly report "invalid" where competitors report green numbers. Gaps found in this decision (exit code on shed runs, `Latency` label over service-time figures, no latency percentile in the snapshot) are recorded in `docs/work_log.md` and closed by Phase 1 hardening.
