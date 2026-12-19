# ADR-0003 — Bounded memory by construction

- **Boundary:** engine. **Spec:** docs/engine/SPEC.md.

- **Status:** Accepted (retroactive record, 2026-12-12).
- **Context:** An earlier version retained every `ExperimentResult` (incl. full error bodies) in an unbounded `Vec` and OOM'd the author's machine. A load generator runs on the operator's machine, pointed at targets it does not control.

## Decision

Memory is a function of configured ceilings, never of request count or target behaviour:

- Aggregates are O(1): atomics + HDR histograms. Per-request samples live only in a fixed 50k ring (`RESULT_RING_CAPACITY`); evictions counted and reported.
- Every read from a response is capped: stream counting, 2KB capture with truncation marker, error-key space capped at 64 keys + overflow bucket.
- Work is bounded at spawn: semaphore permit acquired **before** `tokio::spawn` (`try_acquire_owned`); saturated open-loop dispatches are dropped and counted, never queued.
- In-flight concurrency (`--max-concurrency`, default 128) and idle-pool retention (`--pool-max-idle-per-host`, default 64) are independent knobs. Measured: peak RSS on 8MB bodies ≈ 750KB × in-flight; 1000 in-flight ≈ 750MB. Idle pool is a secondary term.
- Every bound gets a named constant in `core/constants.rs`, a justification comment, a `validate()` rule, and a crash-safety test.

## Rejected alternatives

- Retain-all results for exact exports (the original OOM).
- Queue-on-saturation (converts generator limits into fake target latency).
- Deriving pool size from concurrency (conflates work with retention).

## Consequences

Exports are a window, not history — and say so via eviction counts. Breaches of this decision found in audit are recorded in `docs/work_log.md` (template registries, file-cache worst case, unenforced drain cap) and closed by Phase 1 hardening. The runtime backstop (sandbox ceiling) is Phase 2 work: ADR-0001.
