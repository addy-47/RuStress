# Engine RULES — RuStress (shared boundary)

Implementer invariants for the shared engine (`core`, `metrics`, `runner`, `templates`, `dummy`): dependency flow, facades, constants, hot path, telemetry, stack conventions, build/host safety, library contracts, domain vocabulary, and testing governance. This is the backend/test/QA read set for engine work; the matching contract lives in `docs/engine/SPEC.md` (architect and reviewer only).

Folded verbatim, section by section, from the former rule files named in each section heading. Where a former file split across boundaries, only its engine sections appear here.

## Architecture invariants

Single crate, lib + bin, no workspace. Check `PRODUCT.md` (Production tier) before applying depth.

### 1. Dependency flow: Entry → Feature → Leaf

| Layer | Modules | Rule |
|---|---|---|
| Entry | `src/main.rs`, `src/cli/` | Wiring and dispatch only. No domain logic. |
| Feature | `src/runner/`, `src/tui/`, `src/export/`, `src/templates/` | Own workflows; call downward only. Never reach into another feature's internals. |
| Leaf | `src/core/`, `src/metrics/` | Shared primitives, constants, snapshot types. Import nothing upward. `core` has zero subsystem knowledge. |

Sibling imports: `super::` inside a domain, `crate::<domain>::` across domains. A leaf importing a feature is a defect.

### 2. Facades and trait seams

- Each subsystem exposes a small front door (`src/runner/mod.rs`, `LoadEngine`, `Config`). Helpers stay `pub(crate)` by default; `pub` requires a published-API reason.
- **Define traits at the consumer.** RuStress today has exactly one trait (`PercentileExt`). New seams (transport, clock, sampler) are added only when a real second implementation or a zero-mock test need exists — never speculative trait-for-mock.[^1]
- Construct through validating constructors (`LoadEngine::new` runs `Config::validate`). No mutable globals, no module-level `static` black boxes.

[^1]: Load-bearing tension, recorded honestly: the zero-mock rule (`docs/engine/RULES.md`) forbids test-only trait impls, so traits here earn their place via production substitutability (e.g. a second HTTP transport), not testability alone.

### 3. Constants hierarchy

Every tunable/bound gets a name in `src/core/constants.rs` with a comment justifying the value, grouped by concern (capture limits, retention, scheduling ceilings, defaults, pool, cadence, histogram bounds). A bound is not finished until it has a validation rule in `Config::validate` and a crash-safety test.

### 4. Clean cuts

One canonical path per operation. When replacing an interface, delete the old path in the same change — no fallback chains, no compatibility shims inside the crate (public-API breaking changes follow `docs/engine/RULES.md` §5). Split files by boundary/domain, never by Rust construct (`models.rs`, `utils.rs` banned).

### 5. The two architectural properties

1. **Bounded memory is architectural.** Any design letting state grow with request count is wrong at design stage regardless of implementation.
2. **Measurement validity is architectural.** Any design that can emit latency numbers not describing the target is defective even if the code is correct.

See `docs/engine/RULES.md` and `docs/engine/RULES.md`.

### 6. Phase 1 structural gates (2026-12-12 retro)

The Phase 1 audit (F-01–F-44, recorded in `docs/work_log.md`) plus source review found defects that prose rules alone missed. These gates are checkable:

1. **Aggregate bounds, not per-entry bounds.** Every cache or registry states entry cap **and** aggregate byte cap. Worst case = entries × max entry × maps. State that number in the constant comment. Template cache: one 256-entry cap and one 64 MiB aggregate cap shared across both maps; compiled templates cap at 256.
2. **Zero dead constants.** Every constant in `core/constants.rs` is wired or deleted in the same change. Review greps each constant name in `src/`.
3. **Narrow crate surface.** `cli` is binary-only (`mod cli` in `main.rs`, never `pub mod cli` in `lib.rs`). Internals default `pub(crate)`; `pub` needs a published-API reason. `StatsCollector` is `pub(crate)`.
4. **One snapshot owner.** Run counters (`inflight`, `dropped_scheduled`, `dropped_results`) and `measurement_valid` live with the collector that produces `StatsSnapshot`. No public method returns zeroed run fields.
5. **No split-brain validity.** Validity is computed once, stored on the snapshot, and read by TUI, headless, and exporters.
6. **Scheduler split before growth.** Open-loop and closed-loop scheduling split (`runner/scheduler.rs`) before new modes are added.
7. **Charge per chunk, not per line (0.1.3 retro).** A streaming loader enforces its byte budget on every chunk as it arrives: reject when `charge + line_charge(current.len()) > remaining`, not only when a `\n` or EOF completes a line. A file with one giant newline-free line must trip the cap while it streams; checking only at line boundaries lets the in-flight buffer grow to the per-file limit regardless of the aggregate cap. The same applies to any buffered reader whose retained charge is computed from completed units.

Completion criterion: each gate has a grep, a test, or a compile-time shape proving it. Prose alone fails this section.

## Rust stack conventions

Ground truth: Rust **edition 2024, MSRV 1.88** (`Cargo.toml`, `rust-toolchain.toml`), `rustfmt.toml`, single crate (lib + bin). Verified 2026-12-12. Do not raise MSRV or job counts casually (`docs/engine/RULES.md` §1).

### 1. Verification gates (canonical list: `AGENTS.md` §3 / `make check`; sequential, via safe-cargo)

```bash
./scripts/safe-cargo.sh fmt --check
./scripts/safe-cargo.sh clippy --all-targets -- -D warnings
./scripts/safe-cargo.sh test --all-targets
./scripts/safe-cargo.sh test --doc
```

Plus `cargo doc --no-deps` warning-free before publishing. **Zero `#[allow(...)]` suppressions in `src/`** — fix the lint, don't silence it (recorded exception: `benches/eval/` `too_many_arguments` allows). Zero warnings left unreviewed.

### 2. Traits and types

- Traits are defined at the **consumer** and exist only for real substitutability: today exactly one (`metrics::PercentileExt` over the histogram). A trait whose only second impl would be a test mock is banned (`docs/engine/RULES.md` §1).
- Prefer concrete structs + free pure functions (`runner/ramp.rs`) for testable logic. Newtype/validated construction at boundaries (URL scheme, header names, cookie pairs) over raw `String` plumbing.
- Derives by need: `Debug` everywhere; `Clone` on a per-request type is a cost decision — justify it. Failures are `thiserror` enums in the library, `anyhow` only in `cli/`.

### 3. Hot path (per-request rules)

Decide once at construction (`PreparedRequest::new`): method parsing, header validation/lowercasing, `content-type` detection, `@file` loading, template **compilation**. Per request: render, never recompile, never re-`preprocess`, never re-hash template text (F-28). One shared `Environment` per engine (landed); eager compile in `PreparedRequest::new` stores a lightweight compiled-template handle for O(1) lookup (Phase 1, F-08/F-28). Static headers store pre-parsed `(HeaderName, HeaderValue)` pairs; static bodies store `bytes::Bytes`; the engine holds `Arc<PreparedRequest>` — per-request work clones a refcount, never strings or vectors (F-41). Capture `Instant::now()` once per request for `latency` and `service_time` so `latency == queue_wait + service_time` holds. `ResultLog` allocates only when exporting; `--out` unset means zero ring locks on the hot path.

- Banned in the executor: `Response::bytes()`/`text()` (stream with `chunk()`), `content_length()` for byte counts, `to_lowercase()`/`format!` unless the value is genuinely per-request-unique.
- Semaphore permit acquired **before** `tokio::spawn`. Blocking work via `spawn_blocking`, never on a runtime worker. File reads happen **outside** locks: check size, read to a buffer, then take the write lock only to insert (F-08). `parking_lot` locks: small state only, never across `.await`, no nesting in the hot path — drop `status_codes`/`error_counts` guards before locking `response_samples` (F-23). Shard or batch histogram updates merged on the snapshot tick; one global histogram mutex per request is a known 50k+ RPS bottleneck.

### 4. Banned antipatterns (from the retired backend-style-guide, still law)

- Unbounded collection keyed/grown by request count or target-supplied text; unbounded channel on a per-request path.
- `panic = "abort"` in any profile (breaks terminal `Drop` restore).
- Silent fallbacks: invalid method→GET, dropped malformed header, swallowed errors (`let _ =`), config-file erasure by unconditional `Option` assignment.
- Step-comment sequences, toggle functions, >5 positional args where a struct carries the value (`StatsCollector::add` takes one `ExperimentResult`).
- File named after its parent module; catch-all modules (`utils`, `models`, `helpers`).
- `unsafe` outside `tui/guard.rs` without an ADR; `println!` diagnostics in library code (use `tracing`).

### 5. Mechanical review gates

Mechanical checks live in `scripts/lint-gates.sh` (wired into `make check` and CI), not in reviewer memory. Run it on every diff; a FAIL needs a fix or a written, ticketed exception in the script header. The script encodes the old grep table (executor `expect(`, swallowed joins, cache clones, `pub mod cli`, `anyhow` leakage, dead constants, unguarded sleeps, `content_length()`, latency mislabels) plus the 0.1.3 gates: no raw `-H`/`--cookie` interpolation in `CliError` formats (credential leak), no bare `+` on ramp stage durations, and deadline-bounded `sleep_until` calls — extend the script, never a prose checklist, when a new mechanical class appears. Each new gate is proven red-on-seeded-defect and green-on-fix in a scratch copy before it lands.

Reviewer judgment (what scripts cannot check), per `.agents/rules/backend-engineer.md (Reviewer mode)`:
1. Bound arithmetic: plug realistic production inputs into every new cap formula (would a 5 MiB file pass? what does the constant claim vs actually retain?).
2. Cross-boundary lifecycle trace: start → steady → natural end → signal/cancel → teardown, across caller and callee.
3. Hot-path payload sweep: run the diff mentally on 64 B, 4 KB, and 8 MB responses, success and error.
4. Complexity budget: challenge any new >80-line custom parser/scanner/state machine; prefer platform features.

### 6. File grammar

`use` (std → external → `crate::` → `super::`) → constants → types → `impl` → helpers → `#[cfg(test)] mod tests`. One responsibility per file; >~600 lines needs justification. Tests/benches/examples carry the standard header block (filename, category, component, prerequisites, exact execution command) — see any file in `tests/`.

## Telemetry & metrics

### 1. One authoritative source

- `StatsSnapshot` (from `StatsCollector` atomics + HDR histograms) is the only source for totals, TUI figures, summaries, and `summary.json`. The 50k retention ring is a *sample store for export*, never a source of totals — deriving totals from it previously under-reported by ~50% and disagreed with itself.
- Counters are O(1) memory in request count. Latency lives in **lazily allocated** sharded HDR histograms (`HISTOGRAM_LOW_US..HISTOGRAM_HIGH_US`, 3 sig figs): untouched shards and merge scratch must not allocate eagerly at construction (`StatsCollector::new()` idle RSS stays `< 1 MiB` on 1-core runs). Use `saturating_record` so samples above the ceiling saturate instead of vanishing.
- Percentiles take fractions 0.0–1.0 (`value_at_quantile(0.99)`), never `99.0`. Regression test asserts strict increase on a known spread.

### 2. Validity signalling

- `dropped_scheduled > 0` ⇒ run is measurement-invalid. Surface in TUI (`render_shed_notice`) and headless summary. `--quiet` never suppresses it (`docs/cli/RULES.md` §1).
- `measurement_valid: bool` is a field on `StatsSnapshot`, set once by the single snapshot owner (F-09/F-11). Exporters and headless read it; nobody recomputes it. A shed run exits `1` (`docs/cli/RULES.md` §2).
- `summary.json` carries `schema_version: 2`, `dropped_scheduled`, `results_evicted_from_ring`, `measurement_valid`, bytes, means, `status_codes`, `error_counts`. Report consumers branch on these, never on recomputed ring contents.

### 3. Honest accounting

- Status and transport error are recorded independently: a known status lands in `status_codes` even when the body stream failed; a mid-body error counts as failure, never success. Success derives defensively: `result.success && result.error.is_none()` (F-10).
- Percentiles in a snapshot read under **one** histogram lock; torn snapshots (separate lock per percentile) are a defect (F-23). Headless labels service-time percentiles `Service Time`, never `Latency` (F-11). Truncated samples append the marker; `MAX_SAMPLE_CHARS` lives in `core/constants.rs` (F-24).
- Bytes counted from the stream (`Response::chunk()`), never `content_length()`.
- Evictions from the ring, error-key overflow (`(other)` bucket), and body truncation (`TRUNCATION_MARKER`, 2 KB capture cap) are counted and reported — never hidden, never silently dropped.

### 4. Hot-path telemetry discipline

- Stats frames to TUI/progress travel a bounded channel (`STATS_CHANNEL_CAPACITY`); dropped frames are acceptable because counters remain authoritative. No unbounded channel on any per-request path.
- Diagnostics go through `tracing::`; `println!` is user-facing CLI output only. Never log header/cookie values — credentials in `-H`/`--cookie` are secrets (see `docs/engine/RULES.md`).
- No lock held across `.await`; no nested locks in the hot path. Atomics default to `Relaxed` for aggregate-only counters.

### 5. Exporters consume bounds, not history

CSV/JSON/sample export reads the bounded ring only. A long run exports a window, and says so via the eviction count. Changing `ExperimentResult`/`StatsSnapshot` shape is a contract change (`docs/engine/RULES.md` §5).

## Load-testing domain

RuStress speaks the industry vocabulary below. The canonical 0.2.0 contract follows ADR-0002; never invent a third synonym.

### 1. Ubiquitous Language (Load Models & Timing)

| Term | Meaning | RuStress |
|---|---|---|
| **Open-loop / arrival rate** | Iterations start on a wall-clock schedule, independent of completions. Decouples offered load from target response time. | RPS mode (`--arrival-rate`, alias `--rate`/`-r`, `Config::target_rps`, `Mode::Rps`) |
| **Closed-loop / virtual users (VUs)** | A fixed pool of workers; next iteration starts only after the previous finishes (+ think time). Offered load falls as the target slows. | Users mode (`--vus`, alias `--users`/`-n`, `Config::num_users`, `Mode::Users`) |
| **Iteration** | One execution of the configured request or script command by a VU or arrival slot. | One HTTP request or script execution |
| **Think time** | Pause between consecutive iterations of a closed-loop VU. | `think_time_ms` (default `0`, cap `MAX_THINK_TIME_MS = 300_000`, CLI `--think-time`) |
| **Coordinated omission** | Closed-model bias: when the target stalls, scheduled work is never sent and its long latencies go unsampled, making percentiles look artificially healthy. Named by Gil Tene. | Open mode drops-and-counts on saturation, never queues unboundedly (§3) |
| **Dropped iterations** | Open-model iterations that could not start within the bounded permit wait. | `dropped_scheduled` — surfaced in TUI and headless summary |
| **`service_time`** | Request start → response complete. Describes the target alone. | `service_time` HDR histogram (`*_service_ms`) |
| **`queue_wait`** | Scheduled instant → request start (permit wait / dispatch delay). Describes generator backlog. | `queue_wait` (`avg_queue_wait_ms`; component of `latency`) |
| **`latency` (end-to-end)** | Scheduled instant → response complete (`queue_wait + service_time` from a single clock read). Describes target *plus* generator delay. | `latency` HDR histogram (`*_latency_ms`) |

State the load model in every report — a latency number without its model is not interpretable.

### 2. Test Types (Intent, Not a Flag)

| Type | Intent | Typical RuStress shape |
|---|---|---|
| Smoke | Minimal load; does it run at all? | Dummy target, 10 RPS, `30s` |
| Load | Expected peak production traffic | Steady rate/VUs at expected peak |
| Stress | Beyond peak to find the breaking point | Ramp/stages past peak until errors or saturation |
| Spike | Sudden step change | Ramp-up ≈ 0 to peak |
| Soak / endurance | Sustained load; leaks, drift, exhaustion | Long steady phase, small bodies |
| Breakpoint | Ramp until failure to find max capacity | Slow ramp, abort/fail via thresholds |

Do not add a `--type` enum — intent is expressed through rate/VUs + ramp/stages + duration.

### 3. Ramps, Stages, and Thresholds

- **Single ramp & multi-stage profiles:** `runner/ramp.rs` models ramp-up → steady → ramp-down as pure functions of elapsed time. Multi-stage profiles (repeatable `--stage <dur>:<target>`, open-loop only) extend this while preserving pure-function shape; `--stage` conflicts with `--duration`/`--ramp-up`/`--ramp-down` (exit `2`).
- **Thresholds (k6-style):** repeatable `--threshold <metric><op><value>` (e.g. `p95<500ms`, `errors<1%`, `dropped=0`) evaluated purely on post-drain `StatsSnapshot`. Breach exits `1` naming each breach on stderr; malformed exits `2` before workers spawn.
- **Saturation honesty:** open mode drops and counts past the bounded permit wait (ADR-0008); closed mode is bounded by `num_users` alone (`max_concurrency` does not apply in Users mode — emits an explicit `tracing::warn!` when configured to a non-default value). Both RPS and Users modes enforce the 30 s `DRAIN_GRACE_SECS` backstop and finalize against late counter writes (RN-6, RN-23). Users mode supports **both** `ramp_up_secs` (`user_spawn_interval`) and `ramp_down_secs` (`current_users`) via `runner/ramp.rs`.
- **End-time bound:** every wait clamps to `start + total_duration()` (`end_time`). `sleep_until` deadlines are `min(next_deadline, end_time)`.
- **Ramp sleep slicing:** during ramps the scheduler re-evaluates `current_rps` at least every 50 ms (sleep slices ≤50 ms); steady state uses a single deadline-bounded sleep.
- **O(1) missed-slot drop:** missed slots are dropped by arithmetic (`record_scheduled_drops`), never by iterating slot-by-slot.

### 4. Flag Conventions (ADR-0002)

Cross-tool norm (k6, wrk, hey, vegeta): **Go-style durations (`30s`, `2m`, `1h30m`, `500ms`)**, bare-number seconds accepted for back-compat.

1. **Canonical names & aliases:** `--vus` (alias `--users`/`-n`), `--arrival-rate` (alias `--rate`/`-r`), `--think-time` (duration-parsed). Deprecated aliases remain visible in `--help` for at least one minor release with deprecation notes; config keys keep `#[serde(alias)]`.
2. **Conflict rule:** passing both a canonical flag and its alias, or mixing open and closed model flags, exits `2` naming both. Last-one-wins is banned.
3. **Full CLI exposure:** every `Config` field is CLI-exposed. `-H` without `:` exits `2`. Bound flags state default, maximum, and memory consequence in `--help`.
4. **Precedence (0.2.0):** `CLI > env > file > defaults`.
5. **TLS & protocol (0.2.0):** verify TLS by default; opt-in `--insecure`, `--cacert <PATH>`, `--http2`.

### 5. Measurement Vocabulary (Never Conflate)

- `service_time`: request start → response complete (target).
- `queue_wait`: scheduled → request start (generator wait).
- `latency`: scheduled → response complete (`queue_wait + service_time`).
- `dropped_scheduled > 0` ⇒ `measurement_valid = false`; latency figures describe the generator, not the target, and MUST be flagged in TUI and summary.
- Bytes are counted from the response stream, never from `content_length()`.

Full rules: `docs/engine/RULES.md`.

## Infra, build safety & security

There is no `infra/`, no Docker, no cloud deployment: the deployment target is a single desktop binary (`PRODUCT.md`). Upstream container/cloud clauses do not apply. The real "infrastructure" risks are the build host and the untrusted target.

### 1. Build memory safety (P0)

- **Every cargo invocation goes through `./scripts/safe-cargo.sh`** (cgroup v2 `MemoryMax`, 6G default). An uncapped release build OOM-killed this 15GB/8-core host twice. `.cargo/config.toml` pins `jobs = 2` — do not raise it.
- Exit 137/143 from the wrapper = the failsafe firing, not a bug. Lower jobs before raising memory; confirm headroom with `free -g` first. Never run a build, a benchmark, and the load generator concurrently — verification is sequential.
- This rule binds subagents too. No agent raises the cap or job count on its own initiative.

### 2. Threat model: the target is hostile by default

A load generator points at servers it does not control. Assume every response is adversarial:

| Surface | Rule |
|---|---|
| Response bodies | Streamed, counted, never materialised; capture capped (2KB) with explicit truncation marker; drain stops at `MAX_DRAINED_BODY_BYTES` (8 MiB) and drops the response, closing the keep-alive socket (F-06) |
| Error text | Key space capped (64) + overflow bucket; a unique string per request must not grow a map |
| Template files | Paths may be target-influenced (`{{ read_file(...) }}`); cache capped by **aggregate bytes** (256 entries shared, 64 MiB total across both maps — see `docs/engine/RULES.md` §6) |
| URLs/headers | Validated at construction; control characters rejected (`--cookie` parser is the model) |
| Anything per-request | Bounded by a named constant (§3 of `docs/engine/RULES.md`) or it does not ship |

### 3. Sandbox / resource ceiling

Design bounds (semaphores, pool caps, ring) limit *planned* work; they are not a runtime kill-switch. Shipped in 0.2.0 (ADR-0001, contract in `docs/cli/SPEC.md` "Native sandbox ceiling"): a terminal-owning supervisor re-execs the load engine as a **child worker** under `systemd-run --user --scope` (`MemoryMax`/`CPUQuota`/`RLIMIT_CPU`) on Linux cgroup v2, with an in-process RSS watchdog fallback under `--sandbox=auto`. Hard invariants:

- A limit kill must never skip terminal restoration (`docs/tui/RULES.md` §5). Never `rlimit` the supervisor process itself.
- `RLIMIT_RSS` is unenforced on modern Linux. **`RLIMIT_AS` is not an RSS proxy:** it caps virtual address space, and a threaded Rust/Tokio binary reserves large virtual arenas at startup, so a fudge factor either panics the child with `ENOMEM` at ~20 MB RSS or protects nothing (tech-lead review of ADR-0001). Mechanism: cgroup v2 `MemoryMax`/`CPUQuota` via `systemd-run --user --scope` (the `safe-cargo.sh` mechanism) as primary; in-process RSS watchdog (`/proc/self/statm`, graceful cancel + drain) as library/fallback path; `RLIMIT_CPU` on the child (CPU limits are accurate).
- Host protection (above) and target protection (error-rate/latency circuit breaker, k6 `abortOnFail` style) are separate concepts. Never merge them into one flag.
- Library embedders get the in-process watchdog path; the supervisor pattern is a binary concern.

### 4. Secrets

- Header/cookie values are credentials (auth tokens, session cookies). Never log them, never include them in reports, errors, or `tracing` spans. Parse errors name the flag, not the value.
- No secret lives in the repo. Tokens used in examples are placeholders (`abc123`).

### 5. Release hygiene

`cargo publish` excludes `.agents/` and `/docs/skills` (see `exclude` in `Cargo.toml`); check that list when adding top-level paths. `cargo doc --no-deps` warning-free and clippy `-D warnings` clean before publishing (see `docs/engine/RULES.md`).

## Library & config contracts (engine parts)

Upstream `docs/engine/RULES.md` assumes a server: versioned `/api/<service>/v1` routes, JSON response envelopes, middleware pipelines, pagination, ORM transactions. **None of that applies here.** RuStress is an HTTP *client* (load generator) plus a dummy target server. This file is the calibrated replacement; where upstream clauses conflict with this file, this file wins.

### 1. Public library contract

- The crate publishes `rustress::` (lib) + `rustress` (bin). Public surface = `src/lib.rs` re-exports (`Config`, `Mode`, `ExperimentResult`, `StatsSnapshot`, `LoadEngine`) plus documented subsystem modules.
- Constructors validate: `LoadEngine::new` runs `Config::validate`. Library embedders must not be able to bypass bounds. `Config::default()` stays valid-or-rejected at construction; `total_duration()` uses checked or saturating arithmetic, never bare `+` on untrusted `u64`.
- Errors are typed (`thiserror`) at the library boundary; `anyhow` context is CLI-layer only. No `.unwrap()`/`.expect()` in production paths except invariants enforced at construction from compile-time constants. No `let _ = fallible()`.

### 2. Config contract

- `Config` is the wire shape for TOML config files (serde) with `#[serde(deny_unknown_fields)]`. A typo key fails loudly; silent defaults are a defect. Field renames/removals need `#[serde(alias)]` and a changelog entry — user config files are a persisted contract.
- Precedence: CLI > env > config file > defaults (`docs/cli/RULES.md` §3). A named-but-unreadable config file is a hard error, never silent defaults.
- Every bounds-bearing field has a named constant, a justified value, and a `validate()` rule (`docs/engine/RULES.md` §3).
- **Static-input validation is owned by `Config::validate()` (0.1.3 retro).** Header names/values, HTTP method tokens, and cookie syntax are *static* inputs: they are fully knowable before any worker spawns. `validate()` rejects them (library embedders get the same rejection as CLI users), `main.rs` maps `RunnerError::Config` → exit `2`, and the CLI parser's `CliError` path also exits `2` without echoing the raw value. A static-input defect reaching per-request rendering — or exiting `1` as a runtime failure — is a contract breach. Parse errors name the flag and the reason, never the credential (see `docs/engine/RULES.md` §4; mechanical gate in `lint-gates.sh`).

### 4. Dummy server contract

`src/dummy/` is production code: a real axum server tests stand up on real sockets. Routes: `/fast`, `/medium`, `/slow`, `/spike`, `/error`, `/big`, `/big-ok`, `/sized?bytes=N` (query parameter, not path — host `matchit` cache quirk, see `docs/work_log.md`). `/random` does not exist; remove it from docs on sight. Dummy binds loopback by default; a non-loopback bind needs an explicit opt-in flag. Missing fixture behaviour ⇒ add a real route, never a mock (`docs/engine/RULES.md`).

### 5. Breaking changes

Pre-1.0 semver: breaking public-API or flag changes are allowed in a minor bump **only** with visible aliases kept at least one minor release, a deprecation note in `--help`, a changelog entry, and an ADR (ADR-0002 rule — every rename, not only architectural ones). Silent contract changes are banned regardless of version. A contract change propagates in the same change to: TUI, exporters, `tests/`, examples, README flag table.

## Testing governance

### 1. The zero-mock rule (hard)

No hand-written mocks for production interfaces: no `MockHttpClient`, fake transport, stub responder, or `#[cfg(test)]` production branches that exist only for tests. The `dummy` axum server is **production code on a real socket** — using it is integration testing, not mocking.

| Need | Real mechanism |
|---|---|
| HTTP target | `rustress::dummy::DummyServer` on an ephemeral port |
| Specific status/latency/body | Real in-test axum `Router` bound to port 0; `tokio::time::sleep` in a handler |
| Malformed/truncated response | Real `TcpListener` writing raw bytes then closing |
| File templates | Real `tempfile` files |

Missing fixture behaviour ⇒ add a route to the dummy server. It improves the product.

### 2. Taxonomy and placement

| Category | Location | Command |
|---|---|---|
| Unit | `#[cfg(test)] mod tests` in target file | `cargo test --lib` (via safe-cargo) |
| Integration | `tests/<feature>_test.rs`, public API only | `cargo test --test <name>` |
| Benchmark | `benches/<feature>_bench.rs`, `harness = false`, refuse under `debug_assertions` | `cargo bench` |
| Example | `examples/<name>.rs`, public API only | `cargo run --release --example <name>` |

**Direction check:** assert on the observable exit of the production entry seam (engine → real socket → `StatsSnapshot`), never on a downstream consumer of a value or a leaf helper in disguise.

### 3. Crash-safety tests (mandatory, never delete)

These exist because the tool OOM'd its author's machine. Every bound needs a test that goes red when the bound is removed, mutation-validated (§5):

- Retention ring: 100k results into capacity-16 ring ⇒ `len()==16`, evictions counted.
- Error-key budget: thousands of unique errors ⇒ capped keys + overflow bucket holds remainder.
- Capture cap at the exact boundary: 2048 bytes complete, 2049 truncated with marker (`/sized?bytes=N`).
- Memory scaling: identical concurrency, different request counts ⇒ same peak RSS (positive control proves the `/proc` probe can see retention).
- Concurrency ceiling high-water mark + `dropped_scheduled > 0` under saturation.
- Terminal restoration is structural: grep-assert terminal calls exist only in `tui/guard.rs`; no profile sets `panic`.
- **Positive-control rule (retro):** every cap/bound test pairs an over-cap rejection case with a realistic mid-range workload that MUST succeed (e.g. a 5 MiB file of 100-byte lines under a 64 MiB aggregate cap). A cap that rejects ordinary inputs is a failing test, not a passing one.
- **Realistic-payload rule (retro):** hot-path tests and bench stages must cross the capture/size thresholds they interact with (64 B, 4 KB, and 8 MB responses) — a bench that only ever sees 64-byte bodies cannot catch capture-allocation bugs.
- Phase 1 crash-safety additions (0.1.3): signal teardown seam (SIGINT/SIGTERM handler breaks loop and drains — structural grep plus cancellation-token proxy test); `MAX_DRAINED_BODY_BYTES` enforcement on a >8 MiB/streamed body (dummy `/sized` or infinite route); aggregate template-cache byte cap; fast `run_rps` cancellation at low RPS (0.05 RPS must cancel in well under one period); exit `1` on a shed run; `deny_unknown_fields` TOML rejection; checked `total_duration()` at `u64` extremes. Each carries a `MUTANT:` intent line and mutation proof (§5) before its ticket closes.

**Hazard:** the `/big`-route memory tests allocate hundreds of MB and are `#[ignore]`d locally by design. Run explicitly: `./scripts/safe-cargo.sh test --test memory_bound_test -- --ignored`. Do not remove the `#[ignore]` — that decision belongs to the person at the keyboard. CI runs them on a disposable runner.

### 4. Execution discipline

- Always through `./scripts/safe-cargo.sh`; sequential only (contention invalidates timing/RSS); benchmarks/perf always `--release`.
- **Test-data isolation (retro S4, session `b2a4314e`):** tests never write to the developer's real data dir. Anything touching the history store sets `RUSTRESS_DATA_DIR` (or `XDG_DATA_HOME`) to a fresh tempdir first; a test run that leaves files in `~/.local/share/rustress/runs/` is a failing test, not residue to clean up later.
- Exit code 0 is not evidence. State expected values first; check semantics (p99 ordering, `dropped_scheduled`, bytes on chunked responses), not just "completed".
- External-target tests are `#[ignore]`d opt-in. Never lower a threshold to get green — a failing assertion is a finding about production.

### 5. Lifecycle: `/create-test` → `/qa` → `/mutate`

Construction (`create-test` skill: entry seam + False-Green table) → execution (`qa` skill: evidence against pre-stated criteria) → mutation proof (`mutate` skill: seed the defect, suite goes red, revert, green). Seven mutations seeded so far all went red (percentile scale, `content_length`, unbounded ring, dropped `validate()`, config erasure, error-key budget, always-truncate). An unmutated crash-safety test is a comment, not a guard.

Roles: Test Engineer produces evidence; QA Engineer audits and gates. Neither approves its own work (`.agents/rules/`).

### 6. Defect loop-back rule (retro, 2026-12-12)

No agent sequence is fixed in this repo. The user directs sequencing per task, using the `orchestrate` skill when subagents are needed. **Loop-back rule:** when the Backend Engineer introduces a new heuristic, formula, or concurrency branch that the pre-written tests do not cover, the ticket returns to the Test Engineer for targeted adversarial edge-case tests before sign-off. Test Engineer never edits `src/`; Backend Engineer never edits `tests/` in the same ticket. One incremental commit per ticket, made by the subagent that owns the change. **Retro loop-back (retro S8):** every BLOCKER or user-reported defect becomes a new failing test, a new `lint-gates.sh` gate, or an explicit waiver line in `docs/work_log.md` — no silent fixes, including visual/TUI defects (see `docs/cli/RULES.md` §7). A test that mirrored 0.1.2 broken behaviour (e.g. exit `0` on shed runs, `Latency` label on service time) is rewritten against the Phase 1 spec, not deleted to get green.
