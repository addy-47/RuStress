# ADR-0008 — Bounded permit wait in open-loop scheduling

- **Boundary:** engine. **Spec:** docs/engine/SPEC.md.

- **Status:** Accepted (architect decision, 2026-12-13). Amends ADR-0004; does not repeal it.
- **Context:** ADR-0004/RN-3 require drop-and-count on permit exhaustion, never queue. Ticket 07 measurement (pinned 1-core, 20k RPS, 50µs slot period): tokio wake lateness of 1–5ms (max ~27ms) makes whole due batches arrive at once; spawned-but-unpolled tasks hold permits on the same core; drop-fast then sheds 142–914 of 60,000 scheduled requests per run on an unsaturated generator (CPU ~25% of one core), in both 0.1.2 and 0.1.3, while a competitor completes the same shape pinned with ~0 shed. Drop-fast here destroys valid offered load for a timer-granularity artifact, not for target saturation.

## Decision

- On permit exhaustion the scheduler may park ≤ `PERMIT_WAIT_MAX_LATENESS` (100 ms) awaiting a permit recycle, instead of dropping immediately. In-flight work stays semaphore-bounded at all times; nothing is spawned without a permit.
- A slot dispatched after a park keeps its original scheduled instant. The full wait is therefore inside `queue_wait` and `latency` (RN-10 identity unchanged) — generator wait is measured and exported, never hidden.
- Slots later than the bound at acquire time are shed arithmetically (`dropped_scheduled` increments, `measurement_valid` becomes false) exactly as under drop-fast. Younger due slots retry. Past-bound shedding is O(1) per batch.
- The bound is enforced after every acquire, not only on the timer path (biased select alone can dispatch arbitrarily late slots).
- `MAX_SCHEDULE_SLIP` (1 s) resync behaviour is unchanged.

## Rejected alternatives

- Immediate drop-fast (status quo ante): sheds valid load on timer artifacts; measured 142–914 false drops per 60k at 20k RPS pinned.
- Unbounded queue-until-done: repeals ADR-0004 honesty; saturation would hide in latency with `measurement_valid=true`.
- Spin-wait scheduling: burns a core at ≥20k RPS slot periods and starves permit-holding tasks on single-core pins.

## Consequences

- `measurement_valid=true` now means "no slot exceeded the bounded-wait shed"; latency may still include up to 100 ms of generator queue wait per request, visible via `queue_wait`/`avg_queue_wait_ms` in exports. Operators must read queue wait alongside percentiles (eval S03 already grades it separately).
- Genuine saturation still sheds past the bound and invalidates the run (slow-target falsifiable test retained).
- Spec RN-3 and the runner-scheduling intent/US-R2 are amended to match; any future bound change requires amending this ADR first.
