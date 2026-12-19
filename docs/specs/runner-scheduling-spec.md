# Runner & Scheduling Spec — RuStress

## Intent and scope

`runner` owns load scheduling, request execution, the HTTP client, ramps, retention, and lifecycle control. The hot path decides everything decidable at construction, acquires a permit before spawning, and never queues work beyond the bounded permit wait of RN-3 (ADR-0008).

## User stories

- **US-R1** As an operator, I want open-loop requests scheduled on a wall-clock timeline, so offered load is independent of target response time.
- **US-R2** As an operator, I want saturation past a small bounded wait to drop-and-count instead of queueing indefinitely, so latency numbers describe the target plus visible queue wait, or are flagged invalid.
- **US-R3** As an operator, I want natural run end to drain in-flight work, so a completed run has no fake failures.
- **US-R4** As an embedder, I want retention only when exporting, so headless/library runs pay no ring cost.
- **US-R5** As an operator, I want hostile targets (huge or endless bodies) stopped by caps, so a run cannot pin permits or exhaust memory.

## Behaviour rules

### Construction

- **RN-1 (MUST)** `LoadEngine::new` validates the config, builds the client, compiles all templates, and preloads literal template files. Any failure is a typed `RunnerError` before any request is scheduled.
- **RN-2 (MUST)** Retention is enabled iff the explicit retention flag is true **or** `out_prefix` is set. With retention off, recording a result performs no ring lock and no result clone.

### Open loop (RPS)

- **RN-3 (MUST)** Requests are admitted by semaphore permit acquired **before** spawn. On permit exhaustion the scheduler may park ≤100 ms (`PERMIT_WAIT_MAX_LATENESS`, ADR-0008) awaiting a recycle; a dispatched slot keeps its scheduled instant so the wait is counted in `queue_wait`/`latency`. A slot later than the bound at acquire time is shed and `dropped_scheduled` increments (invalidating measurement per ADR-0004); younger due slots retry. Work is never queued beyond the bound.
- **RN-4 (MUST)** Schedule slip past `MAX_SCHEDULE_SLIP` (1 s) resynchronises to now; every skipped slot counts as a scheduled drop.
- **RN-5 (MUST)** Every scheduler sleep selects on cancellation. Cancelling during a long low-RPS period returns immediately (no sleep-until hang).
- **RN-6 (MUST)** At schedule end the engine drains: in-flight requests complete or are abandoned only after the 30 s grace backstop.

### Closed loop (Users)

- **RN-7 (MUST)** A fixed pool of virtual users iterates request → think time → request. Concurrency is bounded by `num_users` alone; `max_concurrency` does not apply in this mode.
- **RN-8 (MUST)** Think-time sleep is capped by the remaining run duration on natural expiry, and remains cancellation-aware. A run never overruns its total duration by a think sleep.
- **RN-9 (MUST)** Every virtual user has a stable non-empty id (`vu-{index}` static, UUID when templated). Static RPS requests record user id `open-loop` without per-request allocation.

### Execution

- **RN-10 (MUST)** One clock read per request: `latency == queue_wait + service_time` exactly, from a single finished instant.
- **RN-11 (MUST)** Response bodies are streamed and counted from the stream, never `content_length()`. Draining stops past 8 MiB: reading stops, a drain-cap failure is recorded, and the response (and its dirty keep-alive socket) is dropped. Clean responses keep socket reuse.
- **RN-12 (MUST)** Captured body text is materialised and retained only for `status >= 400` or a stream/drain error, capped at 2,048 bytes with one truncation marker. Clean responses retain nothing regardless of size. Lazy error-body capture avoids allocating/buffering capture buffers until an error status or stream failure is actually observed.
- **RN-13 (MUST)** The script path contains no `expect()`: missing piped stdio and stdout-task failures propagate as `io::Error`. Capture is truncated exactly once, byte-capped and UTF-8-boundary-safe, marker preserved.
- **RN-14 (MUST)** Script commands compile once at construction; a bad script template fails startup. Per-iteration work renders the stored handle only.

### Client

- **RN-15 (MUST)** Pool settings come from config independently: `pool_max_idle_per_host` (default 64, max 2,000) bounds retained sockets; `pool_idle_timeout_secs` (default 15 s, max 300) bounds idle lifetime. Neither derives from `max_concurrency`.
- **RN-15a (MUST)** TLS certificate verification is enabled by default (unconditional `danger_accept_invalid_certs(true)` removed from default contract). Opt-in controls: `--insecure`, `--cacert <PATH>`, and `--http2`.

### Prepared requests

- **RN-16 (MUST)** All decidable work happens in `PreparedRequest::new`: method and header validation (pre-parsed `HeaderName`/`HeaderValue`), content-type detection, `@file` loading, eager template compilation. An empty `@file` body maps to no body and no Content-Type, identically to an empty inline body.
- **RN-17 (MUST)** The engine holds one `Arc<PreparedRequest>`; spawn paths clone the `Arc`. Static bodies are `bytes::Bytes`. Static requests allocate no template context or UUID.
- **RN-18 (MUST)** Ramp functions are pure functions of elapsed time (linear up, steady, linear down). Multi-stage ramp profiles (repeatable `--stage`) extend `runner/ramp.rs` while preserving the pure-function shape (`target_at(elapsed) -> f64`).

### Retention and stats entry points

- **RN-19 (MUST)** The retention ring holds at most 50,000 results; evictions are counted exactly once, by the collector, from the ring push result. Snapshot totals never derive from the ring.
- **RN-20 (MUST)** Task failures are never swallowed: join errors are logged (`tracing::error!`) and, where the caller owns the outcome, propagated to the exit code. Frame drops on the bounded stats channel are counted by design and lose nothing authoritative.

## Lifecycle

- **RN-21 (MUST)** `RunController` owns start/stop/shutdown. `stop()` cancels scheduling; admitted work drains via the inflight barrier. A finished controller reports its recorded failure to the TUI (FAILED, not completion). Drain wait uses a `tokio::sync::Notify` drain barrier so completion wakes immediately without timer latency.
- **RN-22 (MUST)** Process signals are translated to cancellation by the shared `ShutdownSignals` helper (registered eagerly before terminal takeover and before engine spawn). First signal drains; second signal force-quits.
- **RN-23 (MUST)** Drain asymmetry is contractual, not accidental: `run_rps` ends through the inflight barrier with the `DRAIN_GRACE_SECS` (30 s) backstop (`await_drain`); `run_users` has **no** grace timeout — it awaits each VU join handle, relying on cancellation-awareness of VU/executor paths. A non-cancellable VU path therefore hangs shutdown indefinitely; adding one requires a grace bound or a spec amendment first. (`max_concurrency` remains inert in Users mode — see `load-testing-domain.md` §3.)

## Verification

- Scheduling accuracy and saturation tests against real servers; cancellation-at-low-RPS test.
- Natural-expiry drain test: a clean timed run records zero `cancelled` errors.
- Drain-cap tests against finite oversized and endless streams.
- Latency identity (`latency == queue_wait + service_time`) on HTTP and script paths.
- Release benches for per-request allocation ceilings (`hot_path_bench`).

## Open questions

- Detached open-loop request tasks hold no join handle by design; the inflight barrier is their completion proof. Panic visibility there is documented asymmetry vs Users mode.
- Requests abandoned at the drain grace backstop can record after the final snapshot; no snapshot field marks this yet.
