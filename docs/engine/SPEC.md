# Engine SPEC — RuStress (shared boundary)

Behavioural contract for the shared engine: `core`, `metrics`, `runner`, `templates`, plus the `dummy` target. Both product surfaces (CLI/headless, TUI) and the eval harness consume this boundary; neither surface owns it.

Read access: system architect (read/write) and reviewer in read-only mode. Backend, test, and QA agents do not read this file; they work from the ticket and `docs/engine/RULES.md`.

## Decision records (ADR entrypoint)

This SPEC is the entrypoint. Follow a row to the decision record that governs this boundary.
Only the system architect writes specs and ADRs. The reviewer reads this table read-only.

| ADR | Governs |
|---|---|
| [ADR-0003](../adr/0003-bounded-memory.md) | Bounded memory by construction |
| [ADR-0004](../adr/0004-measurement-validity.md) | Measurement validity over apparent success |
| [ADR-0005](../adr/0005-single-crate-domain-modules.md) | Single crate, domain modules, thin binary |
| [ADR-0007](../adr/0007-zero-mock-testing.md) | Zero-mock testing against the real dummy server |
| [ADR-0008](../adr/0008-bounded-permit-wait.md) | Bounded permit wait in open-loop scheduling |
| [ADR-0010](../adr/0010-unified-config-and-constants-boundary.md) | Unified config and constants boundary |
| [ADR-0011](../adr/0011-collections-curl-import-and-credential-hygiene.md) | Collections, cURL import, credential hygiene (bounds half) |

## Architecture

### Intent and scope

RuStress is one crate publishing a library (`rustress`) and a binary (`rustress`). The binary is a thin shell; the library is the product. This spec fixes module shape, dependency direction, and cross-seam contracts. Per-seam behaviour lives in the seam specs.

Sandbox resource ceilings, flag renames, thresholds, and machine-readable summary mode shipped in 0.2.0; their contracts live in `docs/cli/SPEC.md`.

### User stories

- **US-A1** As a library embedder, I want one validating constructor and typed errors, so that invalid bounds cannot reach the engine.
- **US-A2** As a maintainer, I want subsystem internals private by default, so refactoring internals cannot silently break embedders.
- **US-A3** As an operator, I want the binary to be a thin shell over the library, so CLI and library behaviour cannot diverge.

### Behaviour rules

- **AR-1 (MUST)** Dependencies flow Entry → Feature → Leaf. Entry is the binary and `cli/`; features are `runner`, `tui`, `export`, `templates`; leaves are `core` and `metrics`. A leaf MUST NOT import a feature. `core` holds zero subsystem knowledge.
- **AR-2 (MUST)** `cli` is binary-only, declared in `main.rs`. It MUST NOT appear in the library root. Subsystem internals default to `pub(crate)`; a `pub` item requires a published-API reason.
- **AR-3 (MUST)** The library root facade exposes only: `Config`, `Mode`, `LoadEngine`, `RunController`, `StatsSnapshot`, `ExperimentResult`, and the typed errors in `core::error`. Embedders reach subsystems through documented modules, never through binary code.
- **AR-4 (MUST)** Library boundaries return typed `thiserror` errors. `anyhow` appears only in `cli/` and `main.rs`. Enforced mechanically by `scripts/lint-gates.sh`.
- **AR-5 (MUST)** Every bound is a named constant in `core/constants.rs`, justified by its worst case, wired in code, validated where user-configurable, and covered by a crash-safety test. An unwired constant is a defect (lint gate).
- **AR-6 (MUST)** Every cache or registry states an entry cap **and** an aggregate byte cap. Worst-case retention is the product of entries, maximum entry size, and owner-map count, stated in the constant comment.
- **AR-7 (MUST)** One canonical path per operation. A replaced interface is deleted in the same change; no fallback chains inside the crate.
- **AR-8 (MUST)** Scheduling splits by model: `runner/scheduler.rs` owns both run loops; `runner/engine.rs` owns construction and spawn helpers; `runner/executor.rs` owns per-request execution. No loop logic in `cli/` or `tui/`.
- **AR-9 (MUST)** Terminal state has exactly one owner (`tui/guard.rs`). No other module touches raw mode, alternate screen, or mouse capture.
- **AR-10 (SHOULD)** Files split by domain boundary, never by Rust construct. A file over ~600 lines carries a written justification.

### Module map and dependency direction

| Module | Role | May depend on |
|---|---|---|
| `core` | `Config`, constants, typed errors, `ExperimentResult`, `StatsSnapshot` | std, serde, thiserror only |
| `metrics` | Collector, sharded HDR histograms | `core` |
| `templates` | Eager-compiled template engine, bounded file cache | `core` |
| `runner` | Scheduling, execution, client, ramp, retention ring, controller, stats glue | `core`, `metrics`, `templates` |
| `tui` | Configurator + dashboard, `TerminalGuard` | `core`, `runner` controller/snapshot only |
| `export` | CSV/JSON/summary writers | `core`, `runner` result types |
| `history` | Bounded local run-history store (ADR-0009) | `core` |
| `dummy` | Production axum target server | axum, `core` constants |
| `cli` | Binary-only clap shell and dispatch | library root and subsystem modules |

### Cross-seam contracts

1. **Config is the only input contract.** Every bound lives in `core/constants.rs` with a `validate()` rule.
2. **Snapshot is the only output contract.** `StatsSnapshot` sources the TUI, headless summary, and `summary.json`, with `measurement_valid` computed once by its single owner. The retention ring feeds only per-request export files.
3. **Cancellation is the only stop mechanism.** A `CancellationToken` stops scheduling; admitted in-flight work drains through the barrier. Process signals translate into cancellation plus drain, never into task abandonment as the normal path.
4. **Target data is untrusted everywhere.** Bodies are streamed and capped, error keys are budgeted, template file paths are bounded by aggregate cache caps and preloaded when literal.

### Decisions

- **Single crate, domain modules.** Reason: one binary plus library, no workspace build or memory overhead. Rejected: multi-crate workspace.
- **Bounded memory is architectural.** Any design whose state grows with request count is rejected at design stage.
- **Measurement validity is architectural.** Any design that can emit latency numbers not describing the target is defective even if the code is correct.
- **Facade over modules.** Reason: embedders get validated entry points; internals stay refactorable. Rejected: exposing every subsystem type.

Decision records: `docs/adr/0001`–`0012` (0010 unified config/constants boundary, 0011 collections/cURL/credentials, 0012 eval parity/regression gates — accepted 2026-12-19, implementation 0.3.0).

### Verification

- Dependency direction and terminal ownership: structural tests plus `scripts/lint-gates.sh`.
- Facade behaviour: public-API tests at the library root.
- Bounds: crash-safety tests per bound (see `docs/engine/RULES.md`).

### Open questions

- Real-time steering of a running load from the TUI (currently observation only).

## Core & config

### Intent and scope

`core` is the leaf module: configuration, named bounds, typed errors, per-request results, and the authoritative snapshot type. It contains no subsystem knowledge and imports nothing from feature modules. This spec covers `Config`, its serde shape, `validate()`, and the constants contract.

### User stories

- **US-C1** As an operator, I want a TOML config file with strict keys, so that a typo fails loudly instead of silently running defaults.
- **US-C2** As a library embedder, I want construction to reject every invalid bound, so the engine can never run with a deadlocking or unbounded configuration.
- **US-C3** As a maintainer, I want every bound named once, so memory worst cases are auditable in one file.

### Vocabulary

- **Mode::Rps** — open-loop scheduling at `target_rps` arrivals per second.
- **Mode::Users** — closed-loop scheduling with `num_users` virtual users.
- **Bound** — a named constant in `core/constants.rs` that caps a field, collection, cache, pool, or retained byte count.

### Behaviour rules

#### Defaults and serde

- **CC-1 (MUST)** `Config` deserialises with `deny_unknown_fields`. An unknown TOML key is a hard error.
- **CC-2 (MUST)** Field defaults: method `GET`; duration 30 s; target RPS 100; users 10; timeout 30 s; think time 0 ms; max concurrency 128; pool idle per host 64; pool idle timeout 15 s; ramps 0.
- **CC-3 (MUST)** A field rename keeps the old key working via `#[serde(alias)]` for one release, with a changelog entry.

#### Duration arithmetic

- **CC-4 (MUST)** `total_duration()` uses saturating addition. Overflow is impossible; validation rejects out-of-range totals before scheduling.

#### Validation (`validate()` returns `ConfigError::Invalid(Vec<String>)` listing every violation)

- **CC-5 (MUST)** `target_rps` is > 0 in RPS mode and ≤ 1,000,000.
- **CC-6 (MUST)** `num_users` is > 0 in Users mode and ≤ 100,000.
- **CC-7 (MUST)** `steady_dur_secs` is > 0 and ≤ 604,800 (7 days). `ramp_up_secs` and `ramp_down_secs` are each ≤ 604,800, and the saturating total is ≤ 604,800.
- **CC-8 (MUST)** `think_time_ms` ≤ 300,000.
- **CC-9 (MUST)** `timeout_secs` is > 0 and ≤ 300.
- **CC-10 (MUST)** `max_concurrency` is ≥ 1 and ≤ 100,000. Zero would deadlock the permit semaphore.
- **CC-11 (MUST)** `pool_max_idle_per_host` is > 0 and ≤ 2,000. `pool_idle_timeout_secs` ≤ 300.
- **CC-12 (MUST)** `headers` holds at most 128 entries.
- **CC-13 (MUST)** `method` is a non-empty RFC 9110 token.
- **CC-14 (MUST)** When `command` is present it is non-blank after trimming. `Some("")` never counts as script mode.
- **CC-15 (MUST)** `url` or `command` is present. A present URL has an `http://` or `https://` scheme and a non-empty host: port-only authorities (`http://:8080`), userinfo with empty host, whitespace/control/backslash in the authority, unterminated bracketed hosts, and non-numeric or out-of-range ports are rejected.

#### Snapshot and result types

- **CC-16 (MUST)** `StatsSnapshot` carries `measurement_valid`, computed once by the collector (`dropped_scheduled == 0`). Consumers read it; nobody recomputes it.
- **CC-17 (MUST)** `ExperimentResult.origin` carries the origin label (`custom`, `script`, or `shell`), keeping `#[serde(alias = "query")]` for deserialization migration from v1 exports.

### Bounds table (contractual values)

| Bound | Value | Meaning |
|---|---|---|
| `MAX_CAPTURED_BODY_BYTES` | 2,048 | Response body retained for diagnostics |
| `MAX_DRAINED_BODY_BYTES` | 8 MiB | Response body drained before the socket is dropped |
| `RESULT_RING_CAPACITY` | 50,000 | Retained results when exporting |
| `MAX_TRACKED_ERROR_KEYS` | 64 | Distinct error keys before the overflow bucket |
| `MAX_CACHED_TEMPLATE_FILES` | 256 | Template cache entries, both maps combined |
| `MAX_TEMPLATE_CACHE_TOTAL_BYTES` | 64 MiB | Aggregate template cache retained bytes |
| `MAX_TEMPLATE_FILE_BYTES` | 64 MiB | Largest single template file read |
| `MAX_COMPILED_TEMPLATES` | 256 | Compiled templates per registry (two registries share one environment) |
| `MAX_REQUEST_HEADERS` | 128 | Configured request headers |
| `MAX_DURATION_SECS` | 604,800 | Per-stage and total duration ceiling |
| `MAX_THINK_TIME_MS` | 300,000 | Think-time ceiling |
| `MAX_REQUEST_TIMEOUT_SECS` | 300 | Per-request timeout ceiling |
| `DRAIN_GRACE_SECS` | 30 | Drain backstop after cancellation |
| `STATS_CHANNEL_CAPACITY` | 64 | Bounded stats-frame channel |
| `HISTOGRAM_LOW_US` / `HIGH_US` / `SIGFIGS` | 1 / 600,000,000 / 3 | HDR histogram range and precision |
| `HISTOGRAM_SHARDS` | 16 | Histogram shards merged at snapshot |
| `MAX_HISTORY_ENTRIES` | 500 | Local TUI history store entry cap (ADR-0009) |
| `MAX_HISTORY_TOTAL_BYTES` | 50 MiB | Local TUI history store aggregate byte cap (ADR-0009) |
| `MAX_HISTORY_SPARKLINE_POINTS` | 60 | Bounded replay points per `HistoryEntry` series (`rps`, `p99_ms`; ADR-0009) |

### Errors

- Library boundaries return typed errors from `core::error` (`ConfigError`, `TemplateError`, `RunnerError`, `ExportError`). `ConfigError::Invalid` carries all violation messages; `messages()` exposes them; `Display` reproduces the `invalid configuration:` list format.

### Verification

- Unit tests per validation rule, including boundary accept/reject pairs and host edge cases.
- Integration tests at the binary seam for TOML strictness and exit code 2 on invalid configuration.
- Positive controls: every ceiling accepts its exact maximum and ordinary mid-range workloads.

### Open questions / future additions

- `ExperimentResult.query` → `origin` rename (CC-17) and summary schema v2 (docs/cli/SPEC.md EX-1a) are future work; current behaviour is `query` and `schema_version: 1`.
- Shipped in 0.2.0: environment precedence tier (`CLI > env > file > defaults`), TLS verification by default (`--insecure`, `--cacert`, `--http2` opt-in), repeatable `--stage`, sandbox ceiling bounds (`--max-rss-mb`, `--max-cpu-secs`, `--cpus`, `--sandbox`).

## Runner & scheduling

### Intent and scope

`runner` owns load scheduling, request execution, the HTTP client, ramps, retention, and lifecycle control. The hot path decides everything decidable at construction, acquires a permit before spawning, and never queues work beyond the bounded permit wait of RN-3 (ADR-0008).

### User stories

- **US-R1** As an operator, I want open-loop requests scheduled on a wall-clock timeline, so offered load is independent of target response time.
- **US-R2** As an operator, I want saturation past a small bounded wait to drop-and-count instead of queueing indefinitely, so latency numbers describe the target plus visible queue wait, or are flagged invalid.
- **US-R3** As an operator, I want natural run end to drain in-flight work, so a completed run has no fake failures.
- **US-R4** As an embedder, I want retention only when exporting, so headless/library runs pay no ring cost.
- **US-R5** As an operator, I want hostile targets (huge or endless bodies) stopped by caps, so a run cannot pin permits or exhaust memory.

### Behaviour rules

#### Construction

- **RN-1 (MUST)** `LoadEngine::new` validates the config, builds the client, compiles all templates, and preloads literal template files. Any failure is a typed `RunnerError` before any request is scheduled.
- **RN-2 (MUST)** Retention is enabled iff the explicit retention flag is true **or** `out_prefix` is set. With retention off, recording a result performs no ring lock and no result clone.

#### Open loop (RPS)

- **RN-3 (MUST)** Requests are admitted by semaphore permit acquired **before** spawn. On permit exhaustion the scheduler may park ≤100 ms (`PERMIT_WAIT_MAX_LATENESS`, ADR-0008) awaiting a recycle; a dispatched slot keeps its scheduled instant so the wait is counted in `queue_wait`/`latency`. A slot later than the bound at acquire time is shed and `dropped_scheduled` increments (invalidating measurement per ADR-0004); younger due slots retry. Work is never queued beyond the bound.
- **RN-4 (MUST)** Schedule slip past `MAX_SCHEDULE_SLIP` (1 s) resynchronises to now; every skipped slot counts as a scheduled drop.
- **RN-5 (MUST)** Every scheduler sleep selects on cancellation. Cancelling during a long low-RPS period returns immediately (no sleep-until hang).
- **RN-6 (MUST)** At schedule end the engine drains: in-flight requests complete or are abandoned only after the 30 s grace backstop (`DRAIN_GRACE_SECS`). If the backstop expires, `StatsCollector` marks itself finalized, records `abandoned_at_drain` equal to the remaining `inflight` count at that instant, and ignores late counter mutations so Live Dashboard, History, and `--out` agree on exact totals.

#### Closed loop (Users)

- **RN-7 (MUST)** A fixed pool of virtual users iterates request → think time → request. Concurrency is bounded by `num_users` alone; `max_concurrency` does not apply in this mode.
- **RN-8 (MUST)** Think-time sleep is capped by the remaining run duration on natural expiry, and remains cancellation-aware. A run never overruns its total duration by a think sleep.
- **RN-9 (MUST)** Every virtual user has a stable non-empty id (`vu-{index}` static, UUID when templated). Static RPS requests record user id `open-loop` without per-request allocation.

#### Execution

- **RN-10 (MUST)** One clock read per request: `latency == queue_wait + service_time` exactly, from a single finished instant.
- **RN-11 (MUST)** Response bodies are streamed and counted from the stream, never `content_length()`. Draining stops past 8 MiB: reading stops, a drain-cap failure is recorded, and the response (and its dirty keep-alive socket) is dropped. Clean responses keep socket reuse.
- **RN-12 (MUST)** Captured body text is materialised and retained only for `status >= 400` or a stream/drain error, capped at 2,048 bytes with one truncation marker. Clean responses retain nothing regardless of size. Lazy error-body capture avoids allocating/buffering capture buffers until an error status or stream failure is actually observed.
- **RN-13 (MUST)** The script path contains no `expect()`: missing piped stdio and stdout-task failures propagate as `io::Error`. Capture is truncated exactly once, byte-capped and UTF-8-boundary-safe, marker preserved.
- **RN-14 (MUST)** Script commands compile once at construction; a bad script template fails startup. Per-iteration work renders the stored handle only.

#### Client

- **RN-15 (MUST)** Pool settings come from config independently: `pool_max_idle_per_host` (default 64, max 2,000) bounds retained sockets; `pool_idle_timeout_secs` (default 15 s, max 300) bounds idle lifetime. Neither derives from `max_concurrency`.
- **RN-15a (MUST)** TLS certificate verification is enabled by default (unconditional `danger_accept_invalid_certs(true)` removed from default contract). Opt-in controls: `--insecure`, `--cacert <PATH>`, and `--http2`.

#### Prepared requests

- **RN-16 (MUST)** All decidable work happens in `PreparedRequest::new`: method and header validation (pre-parsed `HeaderName`/`HeaderValue`), content-type detection, `@file` loading, eager template compilation. An empty `@file` body maps to no body and no Content-Type, identically to an empty inline body.
- **RN-17 (MUST)** The engine holds one `Arc<PreparedRequest>`; spawn paths clone the `Arc`. Static bodies are `bytes::Bytes`. Static requests allocate no template context or UUID.
- **RN-18 (MUST)** Ramp functions are pure functions of elapsed time (linear up, steady, linear down). Multi-stage ramp profiles (repeatable `--stage`) extend `runner/ramp.rs` while preserving the pure-function shape (`target_at(elapsed) -> f64`).

#### Retention and stats entry points

- **RN-19 (MUST)** The retention ring holds at most 50,000 results; evictions are counted exactly once, by the collector, from the ring push result. Snapshot totals never derive from the ring.
- **RN-20 (MUST)** Task failures are never swallowed: join errors are logged (`tracing::error!`) and, where the caller owns the outcome, propagated to the exit code. Detached open-loop request tasks carry a zero-allocation `Drop` panic guard that, on `std::thread::panicking()`, logs `tracing::error!` and increments `StatsCollector`'s `task_panics` counter (`StatsSnapshot::task_panics`). Frame drops on the bounded stats channel are counted by design and lose nothing authoritative.

### Lifecycle

- **RN-21 (MUST)** `RunController` owns start/stop/shutdown. `stop()` cancels scheduling; admitted work drains via the inflight barrier. A finished controller reports its recorded failure to the TUI (FAILED, not completion). Drain wait uses a `tokio::sync::Notify` drain barrier so completion wakes immediately without timer latency.
- **RN-22 (MUST)** Process signals are translated to cancellation by the shared `ShutdownSignals` helper (registered eagerly before terminal takeover and before engine spawn). First signal drains; second signal force-quits.
- **RN-23 (MUST)** Both `run_rps` and `run_users` enforce the `DRAIN_GRACE_SECS` (30 s) backstop after cancellation (`await_drain` / bounded VU join timeout); abandoned tasks freeze out late counter mutations per RN-6. In Users mode, `ramp_down_secs` retires excess VUs proportionally via `runner/ramp.rs` (in-flight iterations finish cleanly). `max_concurrency` remains inert in Users mode (RN-7: `num_users` is the sole concurrency bound), but emits an explicit `tracing::warn!` when explicitly configured to a non-default value (`!= DEFAULT_MAX_CONCURRENCY`).

### Verification

- Scheduling accuracy and saturation tests against real servers; cancellation-at-low-RPS test.
- Natural-expiry drain test: a clean timed run records zero `cancelled` errors.
- Drain-cap tests against finite oversized and endless streams.
- Latency identity (`latency == queue_wait + service_time`) on HTTP and script paths.
- Release benches for per-request allocation ceilings (`hot_path_bench`).

### Open questions

- None for 0.3.0 (C5 detached panic visibility closed via RN-20 `Drop` guard + `task_panics`; C6 drain-grace late writes closed via RN-6 finalization + `abandoned_at_drain`; C10 Users drain/ramp-down/warn closed via RN-23).

## Metrics & telemetry

### Intent and scope

`metrics` turns per-request results into the one authoritative snapshot consumed by the TUI, headless summary, and exporters. Counters are O(1) in request count; latency lives in sharded HDR histograms; validity is computed once, by the snapshot owner.

### User stories

- **US-M1** As an operator, I want totals from counters, not from a sample ring, so long runs never under-report.
- **US-M2** As a pipeline consumer, I want `measurement_valid` on the snapshot, so gating never recomputes validity.
- **US-M3** As an engineer at high RPS, I want lock-minimal aggregation, so the generator does not saturate itself.

### Behaviour rules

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

### Snapshot fields (contract)

- **Active (0.2.0 / 0.3.0):** Totals: `requests`, `success`, `failures`, `inflight`, `dropped_scheduled`, `dropped_results` (ring evictions), `bytes`, plus `0.3.0` fields `task_panics` (RN-20) and `abandoned_at_drain` (RN-6). Percentiles over service time: `p50`/`p90`/`p95`/`p99`/`max`/`mean` (`*_service_ms`), plus `avg_queue_wait_ms`. Breakdowns: `status_codes`, `error_counts`. Validity: `measurement_valid` (single-owner on `StatsSnapshot`).
- Sharded end-to-end **`latency` histogram** (`queue_wait + service_time`) ships alongside the `service_time` histogram. Both distributions expose **`p99.9`** and **`min`** in `StatsSnapshot` (`*_service_ms` vs `*_latency_ms`). `measurement_valid` remains single-owner on `StatsSnapshot`.

### Vocabulary

- **service_time** — request start → response complete; describes the target.
- **latency** — scheduled → response complete; includes generator queue wait. Equal to `queue_wait + service_time` by construction (one clock read per request).
- **Measurement invalid** — `dropped_scheduled > 0`; latency figures then describe the generator, not the target, and MUST be flagged wherever shown.

### Decisions

- Sharded histograms over one global mutex: reason — one mutex per request serialises all Tokio workers at high RPS. Rejected: single histogram with faster lock.
- Atomic status array over mutex map: reason — status counting is the hottest shared write. Cold fallback keeps rare codes bounded.

### Verification

- Percentile ordering and scale tests on known distributions, including a multi-thread disjoint-range merge test against a single-histogram oracle.
- Success-plus-error, error-key budget, sample-marker, and validity unit tests at the collector seam (the only seam that can inject `success=true` with an error).
- Release aggregation bench with construction-baseline-subtracted allocation deltas.

### Open questions

- None for 0.2.0 surface. Summary-schema unit suffixes (`_us` in `_summary.json` v1) are reconciled under the future schema v2 (docs/cli/SPEC.md EX-1a).

## Templates

### Intent and scope

Templates inject per-request values into URLs, bodies, and headers, and supply file-backed data (`random_line`, `read_file`). Compilation is eager; file access is bounded and preloaded when literal; rendering never silently degrades on bad input.

### User stories

- **US-T1** As an operator, I want bad templates to fail at startup, so a run never discovers a typo at request 50,000.
- **US-T2** As an operator, I want credential/payload files served from a bounded cache, so a multi-megabyte wordlist works without unbounded memory.
- **US-T3** As an engineer, I want per-request rendering allocation-free of engine construction, so templating does not become the throughput ceiling.

### Behaviour rules

#### Compilation and rendering

- **TP-1 (MUST)** Templates compile once at construction (`PreparedRequest::new`, script command at engine build). Render paths (`execute`, `execute_str`, runner rendering) share one compile+render path; `execute_str`/`execute` fast-path an already-compiled registration without re-preprocessing on an exact-text hit, and via a bounded raw→name map for alias forms.
- **TP-2 (MUST)** A `CompiledTemplate` handle is bound to its owning engine. Rendering on a foreign engine compiles the stored source there; a name collision never renders another engine's template.
- **TP-3 (MUST)** A `ParsedTemplate` handle renders its own source. If its name was re-parsed with different source, the handle recompiles its stored source instead of trusting the name.
- **TP-4 (MUST)** Compiled registries are capped at 256 entries each refusal past the cap is an explicit error, never silent eviction of in-use templates. Past the cap, new alias mappings stop being recorded and calls fall through to the preprocess path.
- **TP-5 (MUST)** Alias rewrite covers `userID`, `uuid`, `requestID` with any inner whitespace and optional `-` whitespace-control markers (`{{- userID -}}` renders `user_id` with trim semantics preserved).

#### Directives

- **TP-6 (MUST)** `random_int(min, max)` with literal `min >= max`, and literal `random_choice([])`, are rejected at compile time. Non-literal arguments (expressions, variables) compile and fail explicitly at render. No directive ever degrades silently to `min`, `""`, or an empty pick.
- **TP-7 (MUST)** `random_line` on an empty/blank-only file is an explicit render error.
- **TP-8 (MUST)** `read_file` on a missing file is an explicit error naming the path.

#### File cache

- **TP-9 (MUST)** One cache owner holds both maps under one accounting: at most 256 entries total and 64 MiB aggregate retained bytes, whichever binds first. Per-file ceiling is 64 MiB.
- **TP-10 (MUST)** Line charging is honest retained-memory accounting: per kept line, `2 × size_of::<String>() + 16 + max(len, 24)` (Vec slot, overallocation headroom, allocator chunk rounding). Charging streams as lines arrive and aborts the load the moment the running charge would exceed the remaining budget; no pre-reservation multiplier.
- **TP-11 (MUST)** File reads happen outside the cache lock (metadata size check, bounded streamed read with a hard `take(limit+1)`), serialised by one loader lock so at most one miss materialises at a time. Cache hits return `Arc` handles — zero per-request clone.
- **TP-12 (MUST)** `clear()` takes the loader lock before the cache lock: no in-flight load can resurrect a cleared entry.
- **TP-13 (MUST)** Literal `read_file`/`random_line` paths (plain string-literal arguments) preload through the cache at construction; a missing literal file fails construction. Dynamic paths load at render under the same caps.
- **TP-14 (MUST)** Blank lines are dropped from `random_line` pools, as before.

### Vocabulary

- **Templated request** — URL, body, any header value, or script command contains a directive; detection happens once at construction.
- **Literal path** — a plain quoted string argument to `read_file`/`random_line`, knowable and preloadable at construction.

### Decisions

- Eager compile over lazy first-render: failures surface at startup when the operator can fix them. Rejected: per-request compile (re-preprocess + re-hash per request).
- Rejection past registry caps over eviction: in-use templates are never silently replaced under a live run.
- Streaming charge-as-you-read over reserve-then-read: reservations based on file size misjudge both directions (the 33× defect).

### Verification

- Startup rejection tests (syntax, literal degenerates in URL/body/header/script).
- Cache bound tests: realistic mid-range workload (multi-MB wordlist of 100-byte lines) MUST load; adversarial many-short-lines file MUST refuse; aggregate cap spans both maps; clear-under-load postcondition.
- Alias rendering tests including whitespace-control forms; cross-engine handle test; stale parsed-handle test.

### Open questions

- None for 0.3.0. Dynamic-path cache misses (`C7`) MUST offload blocking `std::fs` work to `tokio::task::spawn_blocking` on the async render path (leaving sync unit tests usable via direct cache access). Line-offset buffer representation (`C8`) is closed as deferred / won't-do for 0.3.0 unless profiling shows a measured bottleneck under the 64 MiB cap.

## Dummy target

#### User stories (dummy)
- **US-E3** As a developer, I want a local target with known behaviour, so rehearsal and tests use the real thing.

#### Dummy target

- **EX-7 (MUST)** `dummy` binds `127.0.0.1` by default on every start path (subcommand and library). A non-loopback bind requires explicit opt-in (`--bind` / `with_bind`).
- **EX-8 (MUST)** Routes: `/fast` (10–50 ms), `/medium` (100–300 ms), `/slow` (1000–2000 ms), `/spike` (95% 20 ms, 5% 2000 ms), `/error` (60% 200, 20% 429, 20% 500), `/big` (8 MB, 500), `/big-ok` (8 MB, 200), `/sized?bytes=N` (500 with exactly N bytes). All answer GET and POST. There is no `/random` route.
- **EX-9 (MUST)** `BIG_BODY_BYTES` is exported from the `dummy` module root.

#### Verification (dummy)

- Loopback bind test at the real bound socket; route behaviour via real HTTP.
- Crash-safety tests at `/sized` boundaries (capture cap exact-fit and one-past).
