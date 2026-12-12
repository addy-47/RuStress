# Phase 1 Test Baseline 1A — tickets 01, 02, 03, 04, 06

- **Role:** Test Engineer (evidence only; not an approval). Production code was not modified.
- **Date:** 2026-12-12, on 0.1.2 code (`97b0b7a`).
- **Files changed:** `tests/signal_shutdown_test.rs` (new), `tests/drain_cap_test.rs` (new),
  `tests/template_bounds_test.rs` (new), `tests/constants_bounds_test.rs` (new),
  `tests/scheduling_test.rs` (+1 test). No `src/`, `benches/`, docs, or Cargo changes.
  Memory `#[ignore]`s kept untouched.

## Run evidence

Mandated gate: `./scripts/safe-cargo.sh test --all-targets`.

Environment blocker (confirmed): in this container the wrapper exits 1 before cargo
starts — `Failed to connect to bus: No medium found` (`systemd-run --scope --user` as
root; `XDG_RUNTIME_DIR` unset, uid-1000 bus denies root). The wrapper's designed
fallback (run uncapped with `SAFE_CARGO_JOBS=2` when `systemd-run` is unavailable)
was therefore taken by removing `systemd-run` from `PATH` (shim dir of symlinks to
the other `/usr/bin` tools, so tests still spawn real `sh`/`kill`). All runs below
still went through `./scripts/safe-cargo.sh`; only its cgroup cap was unavailable.

Final run: `./scripts/safe-cargo.sh test --all-targets --no-fail-fast`
(`--no-fail-fast` added only to enumerate every binary in one run; the plain gate
stops at the first red binary, `constants_bounds_test`, as expected).

**Totals: 197 passed, 13 failed, 2 ignored.** All 13 failures are the new red tests.
All 196 pre-existing non-ignored tests pass (the 1 additional pass is the new green
proxy control in ticket 01); the 2 ignored tests are the pre-existing `/big` memory
tests in `tests/memory_bound_test.rs`. No pre-existing test regressed. No compiler
warnings from the new test code.

New tests: 14 total — **13 red (expected failures on 0.1.2), 1 green control**.

| Binary | Result | New tests |
|---|---|---|
| `constants_bounds_test` | 0 passed, 4 failed | 4 red (06) |
| `drain_cap_test` | 0 passed, 2 failed (8.00 s) | 2 red (03) |
| `scheduling_test` | 6 passed, 1 failed (7.00 s) | 1 red (02), 6 pre-existing green |
| `signal_shutdown_test` | 1 passed, 3 failed (1.26 s) | 3 red + 1 green control (01) |
| `template_bounds_test` | 0 passed, 3 failed | 3 red (04) |
| all other binaries (lib 121, config 21, cli_output 5, etc.) | ok | unchanged |

## Audit of existing tests vs the create-test rubric

Method: read every file in `tests/` plus the `#[cfg(test)]` modules in `src/`
(relevant seams in full). Findings:

1. **No `MUTANT:` intent blocks exist anywhere** (`grep MUTANT tests/ src/` = 0 hits).
   Tests carry good doc comments naming the defect they catch, but none carries the
   create-test SCENE/SEAM/ASSERTS/MUTANT block. All new tests in this batch carry one.
   Existing tests were not retrofitted in this batch (out of scope); recorded here.
2. **Entry seams are mostly production-grade (confirmed):** `LoadEngine::new`/`run`
   against real axum/dummy servers on ephemeral ports, the real binary via
   `CARGO_BIN_EXE_rustress` in `cli_output_test`, `RunController` in `tui_run_test`,
   raw `TcpListener` fixtures in `error_path_test`. Assertions read the observable
   exit (`StatsSnapshot`, retained results, captured stdout), not internal state.
   Zero-mock holds and is itself structural-tested.
3. **Fixture self-validation is a strength:** `throughput_bytes_test` proves the
   chunked fixture really lacks `content-length`; `latency_percentile_test` proves
   its fixture produces the intended spread; `error_path_test` proves its raw
   socket target speaks HTTP. New tests follow the same pattern (finite oversized
   fixture asserts its exact 2×cap size before running).
4. **False-green / mirrored-0.1.2 tests found (not rewritten here; owners noted):**
   - `tests/cli_output_test.rs::the_shed_warning_survives_quiet_mode` asserts
     `out.status.success()` on a shed run — mirrors the 0.1.2 exit-0 defect (F-12).
     Ticket 05 (exit codes) must rewrite it to expect exit 1, per
     `testing-governance.md` §6.
   - `tests/config_test.rs::a_header_without_a_colon_reaches_the_config_instead_of_vanishing`
     pins the silent-empty-value behaviour the CLI spec target overturns
     (`-H` without `:` exits 2). Later-batch ticket.
   - `tests/crash_safety_test.rs::an_oversized_body_is_drained_to_eof_and_every_byte_is_counted`
     uses a 100 KB body, below the 8 MiB drain cap, so it stays correct after
     ticket 03 — its name overstates the general claim; rename suggested then.
   - `tests/concurrency_memory_test.rs` documents itself as budget arithmetic only
     (no live RSS relationship) — honest, deliberate, but it would stay green if
     the engine stopped honouring the ceiling. The live-RSS guard remains the
     ignored `memory_bound_test`.
   - `tests/structural_safety_test.rs::memory_bounds_are_named_constants_not_inline_literals`
     asserts substring presence (`contains`), so a comment mentioning the constant
     would satisfy it. Weak oracle; acceptable as a tripwire, not proof of wiring.
   - `tests/public_api_test.rs::version_is_a_semver_string` asserts only non-empty
     plus one character class — near-tautological, kept as a smoke test.
5. **Negative assertions via sleep:** `tui_run_test::dropping_the_controller…` and
   `scheduling_test::cancellation_stops_scheduling…` prove "nothing more happens"
   by sleep-then-compare. create-test prefers a quiescence proof (returned
   `run()` + `inflight == 0`); the scheduling test also has those, the drop test
   relies on sleeps alone. Recorded; not rewritten here.
6. **Shadow logic:** existing helpers iterate (`wait_for`, inflight sampler,
   cache-fill loops). They wire production calls and assert on exits; no helper
   reimplements SUT logic. Assertion loops over retained results are the suite
   idiom and are preserved in the new tests.
7. **Ignored memory tests:** both remain `#[ignore]`d with their rationale intact.

## Ticket 01 — process-signal shutdown restores terminal and drains (F-01)

**Scene contract.** Operator/CI sends SIGINT or SIGTERM to a running process.
Expected trajectory: signal received → loops break → input joined → controller
shutdown drains in-flight work → `TerminalGuard::drop` restores → partial summary
(headless) → exit 130. Entry seam: the real binary process. Observable exit:
exit code `Some(130)` plus summary counters on stdout.

**New tests** (`tests/signal_shutdown_test.rs`):

| Test | Result now |
|---|---|
| `sigterm_to_a_headless_run_drains_and_exits_130` | RED |
| `sigint_to_a_headless_run_drains_and_exits_130` | RED |
| `one_shared_shutdown_signal_helper_races_both_loops` (structural) | RED |
| `controller_shutdown_drains_in_flight_work_before_returning` (proxy control) | GREEN |

Exact red output:

```text
assertion `left == right` failed: SIGTERM must become a clean exit 130 after drain,
not death by signal (None) or a full-length run: stdout=""
  left: None
 right: Some(130)
```
(SIGINT identical.) Structural:
`the TUI loop must race a shared shutdown_signal() helper; a Ctrl+C key event alone does not restore the terminal on SIGTERM (F-01)`.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Signal handling deleted entirely (upstream silent) | Binary tests: exit `code()` is `None` (death by signal), stdout empty |
| Helper wired into headless only, not TUI | Structural: `shutdown_signal` absent from `src/tui/app.rs` |
| Helper handles SIGTERM but not SIGINT | `sigint_…` test red while `sigterm_…` green |
| `shutdown()` cancels without joining the run task | Proxy control: `inflight != 0` or `is_running()` at return |

**Testability blockers / expand notes.** The TUI loop itself cannot be driven
without a TTY, so the TUI half is pinned structurally (spec-locked helper name in
both loops) plus by the headless binary behaviour; the drain half is pinned
behaviourally through the `RunController::shutdown` proxy, which is the exact
call the signal path must make. No production seam change is needed beyond the
ticket's own `shutdown_signal()` helper.

## Ticket 02 — low-RPS open-loop sleep cancels immediately

**Scene contract.** Operator cancels a run parked in a long open-loop sleep
(600 s ramp to 1 RPS ⇒ ~600 s period after the 0.001 RPS crossing at ~0.6 s).
Expected: `LoadEngine::run` returns promptly after cancellation, drained.
Entry seam: `LoadEngine::run` with a real cancellation token. Observable exit:
return from `run()`, `inflight == 0`, requests ≥ 1.

**New test** (`tests/scheduling_test.rs`):
`cancelling_a_run_parked_in_a_long_low_rps_sleep_returns_immediately` — RED now:

```text
cancelling during a minutes-long sleep must return at once; waiting out the
period is the low-RPS hang (ticket 02): Elapsed(())
```

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| `sleep_until` ignores the token (upstream silent) | 7 s deadline fires; `Elapsed(())` |
| Cancellation checked only after dispatch burst | Same deadline; requests keep arriving past cancel |
| Run returns without draining | `inflight == 0` assertion; settled-count check in sibling test |
| Scheduler never dispatches (vacuous park) | `requests > 0` (slot at threshold crossing) |

**Notes.** The `target_rps <= 0.001` idle branch sleeps only 100 ms, so its
cancellation latency is not separately observable at test scale; the parked
`sleep_until` case above is the discriminating seam. Both branches share the
fix (select on `cancelled()`); a structural assertion was deliberately not
added because the 100 ms branch cannot go observably red.

## Ticket 03 — response drain cap enforced in executor (F-06, F-26)

**Scene contract.** Target streams a body past `MAX_DRAINED_BODY_BYTES`
(8 MiB). Expected: reading stops at the cap, a drain-cap failure is recorded,
the dirty socket is dropped, the permit is released immediately. Entry seam:
`LoadEngine::run` → executor → real streaming axum routes. Observable exit:
retained `ExperimentResult`s (failure + error + counted bytes ≤ cap + one
chunk) and snapshot counters.

**New tests** (`tests/drain_cap_test.rs`), both RED now:

```text
request 0: a body past the drain cap must not count as success: status=200 bytes=16777216
```
(finite 16 MiB body drained to EOF and counted as success — the 0.1.2 defect), and

```text
an endless body must be cut by the drain cap within seconds; waiting for the
request timeout pins the permit and the run: Elapsed(())
```
(endless 64 KiB/5 ms stream still being read at the 8 s deadline).

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Cap check removed from `read_response` (upstream silent) | Finite test: `success == true`, bytes == 16 MiB |
| Cap stops reading but records success | `!result.success` and snapshot `success == 0` |
| Cap stops reading but records no error | `result.error.is_some()` |
| Cap counted but reading continues to EOF | bytes ≤ cap + one chunk |
| Executor replaced by local stub (tautology guard) | Fixture streams real HTTP chunked bodies; `requests > 0` required before any cap assertion |

**Expand notes.** Error *text* is deliberately not asserted (implementation
choice); presence of an error plus failure classification is the contract.
Socket-drop-on-overflow and connection reuse below the cap are covered by
code path (drop of `Response`) and by the pre-existing throughput tests
(8 MiB exactly at cap remains a full success — unchanged and green).

## Ticket 04 — template cache aggregate byte cap and zero-clone reads (F-02, F-03, F-08 cache half)

**Scene contract.** Templates name many/large files through `read_file`,
`random_line`, and `@file` bodies. Expected: one shared 256-entry cap and one
64 MiB aggregate byte cap across both maps; compiled registries cap at 256.
Entry seam: public `FileCache::get_raw`/`get_lines` and
`TemplateEngine::execute_str` on real tempfiles. Observable exit: refusal
errors and `compiled_template_count()`.

**New tests** (`tests/template_bounds_test.rs`), all RED now:

```text
40 MiB raw + 40 MiB lines = 80 MiB exceeds the single 64 MiB aggregate cap
across both maps; accepting it keeps the old 32 GiB per-cache worst case (F-02)
```
```text
with 256 raw entries cached, a new lines entry must be refused by the one
shared entry cap, not accepted into a second 256 (F-02)
```
```text
the compiled registry must cap at 256 distinct templates, holds 300
```

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Aggregate byte accounting removed (per-file only) | Cross-map 40+40 MiB load accepted |
| Entry cap kept per-map | 257th overall entry (other map) accepted |
| Compiled-registry cap removed | `compiled_template_count() == 300 > 256` |
| Cap churn breaks previously compiled templates | First template still renders `value-0-user-1` after 300 distinct renders |

**Expand steps (recorded, not written here).**
1. Zero-clone `Arc` returns (`get_lines -> Arc<Vec<String>>`,
   `get_raw -> Arc<str>`) need a signature change. Per instructions these tests
   assert only `.is_ok()`/`.is_err()`, which survive the change. The expand
   step adds `Arc::ptr_eq` hit-identity assertions once signatures land.
2. The `parse()` registry has no public count getter, so its 256 cap has no
   observable exit today; only the `execute_str` compiled registry is pinned.
   If the backend exposes a count or chooses rejection semantics, add the
   `parse` cap test then. The compiled test accepts either eviction or
   rejection (only the ≤256 bound and continued rendering are contractual).
3. Sparse tempfiles keep the 80 MiB aggregate fixture cheap on disk; the
   bytes are read for real on 0.1.2 (and refused pre-read under the target).

## Ticket 06 — constants cleanup and truthful bound help (F-04, F-17, F-22)

**Scene contract.** Operator/embedder reads `core::constants` and `--help`
and sets bounds. Expected: no dead constants; every Phase 1 bound named;
`think_time_ms` bounded in `validate()`; bound-flag help states default,
maximum, and memory consequence, with `max_concurrency` — not the idle pool —
named as the memory term. Entry seams: `Config::validate()`, real binary
`--help`, and (structurally, since deletion has no runtime behaviour)
`src/core/constants.rs`.

**New tests** (`tests/constants_bounds_test.rs`), all RED now:

```text
MAX_IDLE_CONNS: is a declared-but-unwired bound; it must be deleted…
MAX_THINK_TIME_MS: must exist as a named constant in core/constants.rs…
think_time_ms one past the maximum must be rejected: ()
--max-concurrency help must state its default 128: --max-concurrency <MAX_CONCURRENCY>
          Max concurrent in-flight requests (open-loop/RPS mode only)
```

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| `think_time_ms` check dropped from `validate()` | 300_001 validates (`()` Ok) at line 113 |
| Dead constant re-added | Presence check on exact `pub const NAME:` line |
| New bound defined but not wired | Named-constant presence + `validate()` behaviour (above) |
| Old pool help restored (“knob that caps resident memory”) | Pool segment must-not-contain assertion |
| Numbers stripped from max-concurrency help | Segment contains `128` and `100000`/`100_000` |

**Expand/robustness notes.** Boundary values (300_000 max think time, 128 /
100_000 concurrency, 2000 pool) come from the Phase 1 spec blocks, not from
code. Help assertions bind to the flag's own segment and accept either
`100000` or `100_000` formatting; if the backend chooses different tokens,
that is a deliberate help-text decision to reconcile at implementation time,
not a silent weakening. Segment extraction is a fixed test helper following
the existing structural-test idiom.

## Blockers summary

- **Environment:** `systemd-run` user bus unreachable as root (see Run
  evidence). Compilation and all tests ran; only the cgroup memory cap was
  unavailable. QA should re-run the plain gate in a normal desktop session.
- **Ticket 01:** TUI loop has no TTY-free seam; signal race for the TUI half
  is structural + proxy-pinned until the helper exists.
- **Ticket 04:** `Arc` identity and `parse()`-registry cap need the signature
  change / a count seam (expand steps above). Nothing else blocks ticket 04.
- No other testability blockers: every other asserted behaviour is reachable
  through current public seams and fails for behavioural reasons today.
