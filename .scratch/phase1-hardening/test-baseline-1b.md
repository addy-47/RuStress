# Phase 1 Test Baseline 1B — tickets 05, 07, 08, 09

- **Role:** Test Engineer (evidence only; not an approval). Production code was not modified.
- **Date:** 2026-12-12. Tickets 01–04 and 06 already landed (through `b5b9209`); this batch is test-first against 05/07/08/09 on that code.
- **Files changed:** `tests/config_test.rs` (+8 tests), `tests/script_capture_test.rs` (new, 4 tests),
  `tests/snapshot_authority_test.rs` (new, 4 tests), `tests/exit_codes_test.rs` (new, 1 test),
  `tests/cli_output_test.rs` (shed assert rewritten to exit 1; valid-run assert strengthened to exact code 0).
  No `src/`, benches, docs (beyond this report), or Cargo changes. Memory `#[ignore]`s untouched.
  The ticket-05 think_time test from 1A (`tests/constants_bounds_test.rs`) is unchanged.

## Run evidence

Mandated gate: `./scripts/safe-cargo.sh fmt` on these files, then ONE sweep
`./scripts/safe-cargo.sh test --all-targets --no-fail-fast`.

Environment blocker (confirmed, same as 1A): as root the wrapper cannot reach the
user systemd bus (`Failed to connect to bus: No medium found`), so its designed
uncapped fallback was taken by removing `systemd-run` from `PATH` (shim dir, jobs still 2).
All runs still went through `./scripts/safe-cargo.sh`; only the cgroup cap was unavailable.
QA should re-run the plain gate in a normal desktop session. `fmt` reformatted three
pre-existing 1A files; that churn was reverted — only the files above were formatted.

**Totals: 212 passed, 18 failed, 2 ignored.** Every failure is accounted for below:
17 are this batch's new/rewritten reds, 1 is the pre-existing 1A think_time red
(ticket 05 turns it green). No pre-existing green test regressed. The 2 ignored
tests are the pre-existing `/big` memory tests.

| Binary | Result | Composition |
|---|---|---|
| `config_test` | 21 passed, 8 failed | 8 new reds (05) |
| `cli_output_test` | 4 passed, 1 failed | rewritten shed assert red (09); strengthened quiet control green |
| `script_capture_test` | 1 passed, 3 failed | 3 reds (07), 1 green multibyte guard |
| `snapshot_authority_test` | 0 passed, 4 failed | 4 reds (08) |
| `exit_codes_test` | 0 passed, 1 failed | 1 structural red (09) |
| `constants_bounds_test` | 3 passed, 1 failed | pre-existing 1A think_time red (05) |
| all other binaries (lib 124, etc.) | ok | unchanged |

## Audit of existing tests vs the create-test rubric

Method: read `tests/config_test.rs`, `tests/cli_output_test.rs`, `tests/cancellation_test.rs`,
`tests/crash_safety_test.rs`, `tests/report_test.rs`, `tests/scheduling_test.rs` (snapshot parts),
plus the production seams in `src/core/config.rs`, `src/runner/executor.rs`, `src/runner/engine.rs`,
`src/runner/stats.rs`, `src/metrics/collector.rs`, `src/cli/commands/headless.rs`.

1. **Mirrored 0.1.2 assertions — action taken:**
   - `cli_output_test::the_shed_warning_survives_quiet_mode` asserted `status.success()` on a
     shed run. **Rewritten** to exact exit code 1 (ticket 09 owns it). The valid-run sibling
     `quiet_emits_the_summary_without_preamble_or_ansi` was strengthened from `success()` to
     exact code 0 (control). Both now carry intent blocks.
   - `config_test::a_header_without_a_colon_reaches_the_config_instead_of_vanishing` pins the
     silent-empty-value behaviour. Ticket 13 owns it; **recorded, not touched** (per 1B scope).
2. **False-green seams found (recorded; new tests close them where 05/07/08/09 own them):**
   - Script capture was only unit-tested at `run_script_capped` (in `src/runner/executor.rs`),
     which bypasses `execute_script`'s second truncation — the exact seam that strips the
     marker. Closed by `script_capture_test` through a real engine run.
   - `report_test` asserts `measurement_valid` only in `summary.json`, where the exporter
     derives it from `dropped_scheduled`. That stays green regardless of the snapshot field.
     Closed for the snapshot itself by `snapshot_authority_test` (serde-form assertions, below).
   - Collector unit tests never inject `success=true` with an error, and the sample-cap test
     asserts only `chars <= 200` (no marker). Both closed at the collector seam (08).
   - `scheduling_test::users_mode_publishes_a_final_frame_after_drain` compares channel frame
     vs final counters for the requests counter only. Extended to all run counters plus
     `measurement_valid` in `snapshot_authority_test`.
   - No test anywhere covered: unknown TOML keys, per-stage/total duration caps,
     `total_duration()` overflow, header count, method validity, blank command, bare-scheme
     URLs, or the headless monitor's early-finish break. All covered now (05/09).
3. **Seams confirmed production-grade (unchanged):** `LoadEngine::new` validation gate,
   real binary via `CARGO_BIN_EXE_rustress`, real `sh -c` children, real axum/dummy targets,
   retained `ExperimentResult`s and `RunStats::snapshot()` as observable exits. Zero-mock holds.
4. **Already satisfied by landed tickets (not re-pinned):** JoinError logging exists in
   `engine.rs` (virtual-user drain), `controller.rs` (shutdown) and `headless.rs` (engine drain,
   `tracing::error!`); no `let _ = handle.await` remains in those files. Ticket 09's remaining
   work is the monitor break and the exit-1 mapping only.

## Ticket 05 — config validation, serde strictness, checked durations (F-04, F-05, F-19, F-20, F-21)

**Scene contract.** Operator/embedder supplies a config (struct, TOML file, or CLI flags).
Invalid shapes fail at construction/load; valid shapes (including each documented maximum)
still pass. Entry seams: `LoadEngine::new`/`Config::validate` for struct configs, the real
binary's `--config` load for unknown-key rejection (`Cli::into_config` exits the process on
parse failure, so it cannot be driven in-process). Observable exits: construction
accept/reject + named reason, process exit code 2 + stderr, `total_duration()` value.

**New tests** (`tests/config_test.rs`), all RED now:

| Test | Exact red output (abridged) |
|---|---|
| `an_unknown_toml_key_is_rejected_at_config_load` | `left: Some(0) right: Some(2)` — typo key `targt_rps` ignored, run executed (10 requests) |
| `a_duration_stage_above_the_maximum_is_rejected_at_construction` | `LoadEngine::new accepted a configuration it must reject` (steady 604_801; at-max control 604_800 passes) |
| `a_total_duration_above_the_maximum_is_rejected_even_when_each_stage_is_within_it` | `LoadEngine::new accepted…` (400_000 + 400_000) |
| `total_duration_saturates_at_u64_extremes_without_wrapping_or_panicking` | panic `attempt to add with overflow` at `src/core/config.rs:134` (debug); wraps in release |
| `more_than_128_headers_are_rejected_at_construction` | `LoadEngine::new accepted…` (129 headers; 128 control passes) |
| `an_empty_or_invalid_method_is_rejected_at_validation` | `an empty/invalid method must be rejected at validation: ()` |
| `a_blank_script_command_is_rejected_at_validation` | `a blank command must be rejected at validation: ()` |
| `a_bare_scheme_url_with_no_host_is_rejected_at_construction` | `LoadEngine::new accepted…` (`http://`) |

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Upstream silent: `validate()` never called by `LoadEngine::new` | Every `rejection_reason` helper panics on `Ok(_)` |
| `deny_unknown_fields` dropped | Binary test: exit 0 with a completed run instead of exit 2 |
| Per-stage caps without total cap (or vice versa) | Stage test / total test respectively |
| Unchecked addition kept in `total_duration()` | Overflow panic (debug) / wrapped small duration (release) |
| Header/method/command/URL checks dropped from `validate()` | Matching test accepts and goes red |
| Reject-everything regression | At-maximum and valid controls in the same tests |

**Expand notes.** `MAX_REQUEST_HEADERS` does not exist yet (constants landed for durations and
think time only); the header test uses the spec literal 128 as independent oracle and does not
import a constant. Bare-URL assertions cover exactly `http://`/`https://` (empty host), not
`http:///path`, to avoid pinning behaviour the spec does not lock. Method assertions reject
empty and space-containing tokens only; no allowlist is pinned.

## Ticket 07 — script executor capture + single clock read (F-07, F-24)

**Scene contract.** A failing script floods stderr; the retained result must carry a bounded,
UTF-8-safe capture with the truncation marker intact, and every result's latency must
decompose as `queue_wait + service_time`. Entry seam: `LoadEngine` run with `command = Some(..)`
(real `sh -c`), and an HTTP run for the second path. Observable exit: retained
`ExperimentResult`s (public fields `latency`, `queue_wait`, `service_time`, `response_body`).

**New tests** (`tests/script_capture_test.rs`):

| Test | Result now |
|---|---|
| `a_flooded_script_stderr_keeps_exactly_one_truncation_marker` | RED — tail is all `E`, marker sliced off by the second truncation |
| `a_multibyte_script_stderr_is_byte_capped_with_one_marker` | GREEN (guard, see below) |
| `http_results_read_the_finish_instant_once` | RED — `latency=794.435µs` vs sum `794.475µs` (two clock reads) |
| `script_results_read_the_finish_instant_once` | RED — `latency=546.434µs` vs sum `546.464µs` |

Latency identity **is** observable through public result fields, so no unit-level deferral
was needed. The exact-equality assertion is the ticket contract; both paths fail today by
tens of nanoseconds, i.e. the gap between the two `Instant::now()` reads.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Script dispatch bypassed (upstream silent) | `results.is_empty()` guards in every test |
| Second `truncate_capture` kept | ASCII test: marker absent |
| Second truncation kept but marker re-appended twice | `matches(marker).count() == 1` |
| Capture widened to 2,048 chars instead of bytes | Multibyte guard: retained `é` count would double to 2,048 |
| Byte slicing without char-boundary handling | Multibyte guard: panic or replacement chars in retained prefix |
| Two clock reads kept on either path | Exact `latency == queue_wait + service_time` per result |

**Why the multibyte test is green today (honest note).** With a 2,048-byte first-stage cap,
2,048 retained bytes of two-byte `é` are only 1,024 chars, so the old char-based second pass
cannot reach the marker. The ASCII sibling is the discriminating red; the multibyte test is a
guard that must *stay* green when the backend deletes the second pass (byte cap, not char cap,
exactly one marker). The `expect("stdout was piped")` panic path has no public trigger (stdout
is always piped by construction in `run_script_capped`), so it is pinned only by the ticket's
grep gate, not behaviourally — recorded as a testability note, not a seam test.

## Ticket 08 — single-owner snapshot with measurement_valid (F-09, F-10, F-11, F-23, F-24)

**Scene contract.** After a run, every access path to run counters returns the same values,
and the snapshot itself reports whether the measurement is valid. Entry seam: production
engine run → `RunStats::snapshot()` and the final published channel frame. Observable exits:
both snapshots, field for field.

**Choice on the missing field (task-sanctioned).** `StatsSnapshot::measurement_valid` does not
exist yet; a typed reference would break compilation of its test binary. Instead of isolating
a non-compiling file (which would poison the mandated sweep), the tests read the field through
the snapshot's public serde form (`serde_json::to_value(snap)["measurement_valid"]`). This
compiles today, is red today (key absent → `Null != Bool`), and turns green when the backend
adds the field under its spec-locked name. **Expand step for backend/QA:** the one-line stub
the backend must add first is `pub measurement_valid: bool` on `StatsSnapshot` (with `Default`
supplying `true` for an empty snapshot) set by the single snapshot owner from
`dropped_scheduled == 0`; once it lands, add direct `snap.measurement_valid` assertions next
to the serde ones. Note the spec also makes `StatsCollector::snapshot()` `pub(crate)`, so
integration tests deliberately do not call it — collector-level pinning goes through
`StatsCollector::add` + its public getters/snapshot as it exists today, and the
pub(crate) move needs a unit-level counterpart in `src/` (backend-owned).

**New tests** (`tests/snapshot_authority_test.rs`), all RED now:

| Test | Exact red output (abridged) |
|---|---|
| `a_valid_run_snapshot_is_measurement_valid_on_every_path` | `left: Null right: Bool(true)`; counters agree across paths today |
| `a_shed_run_snapshot_is_measurement_invalid_on_every_path` | `left: Null right: Bool(false)`, `dropped_scheduled: 9982` on the authoritative snapshot |
| `a_success_flag_with_an_error_counts_as_failure` | `left: 1 right: 0` — `success=true` + error counts as success today |
| `a_truncated_response_sample_carries_one_truncation_marker` | sample tail all `x`, no marker today |

The first two tests also pin cross-path equality (requests/success/fail/bytes/dropped_*),
which already holds via `RunStats::snapshot` vs the channel frame — that half is a guard
against the collector refactor zeroing fields on one path.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Engine never runs / produces nothing (upstream silent) | `requests > 0` and `dropped_scheduled > 0` fixture guards |
| Collector snapshot zeroes run fields on one path | Path-equality assertions per counter |
| `measurement_valid` derived by consumers, absent from snapshot | Serde-form presence asserted on **both** paths |
| Validity inverted | Valid run asserts `true`, shed run asserts `false` |
| `success` flag trusted over error | Collector test: success must be 0, fail 1 |
| Silent sample cut kept | Marker presence + exact 200-char cap + one marker |

## Ticket 09 — panic propagation and deterministic exit codes (F-12, F-25)

**Scene contract.** A CI pipeline gates on the binary's exit code: valid run 0, shed
(measurement-invalid) run 1. The headless monitor must also stop waiting when the engine
finishes early. Entry seam: the real binary (behavioural) and the headless source
(structural, see blocker). Observable exit: process exit code + summary on stdout.

**Tests:**

| Test | Result now |
|---|---|
| `cli_output_test::the_shed_warning_survives_quiet_mode` (rewritten mirror) | RED — `left: Some(0) right: Some(1)` |
| `cli_output_test::quiet_emits_the_summary_without_preamble_or_ansi` (strengthened control) | GREEN — exact code 0 |
| `exit_codes_test::the_headless_monitor_breaks_when_the_engine_handle_finishes` | RED — no `engine_handle.is_finished()` in `headless.rs` today |

**Blocker (recorded, per task instruction).** No bounded-timeout binary test exists for the
early-finish break: no production input makes the engine finish before its configured
duration without cancelling it first (cancellation already breaks the monitor via the signal
race, landed in ticket 01), and forcing an engine panic would require a production seam that
does not exist. The break is therefore pinned structurally on the ticket's locked call shape
(`engine_handle.is_finished()`), following the ticket-01 precedent for the signal helper.
If the backend adds any early-finish trigger, QA should add the binary-level version.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Headless returns `Ok(())` unconditionally (0.1.2) | Shed binary test: exit code 0 ≠ 1 |
| All runs mapped to exit 1 | Strengthened quiet control: exact code 0 |
| Monitor waits out the full timer for a finished engine | Structural `is_finished()` presence |
| Warning suppressed under `--quiet` while fixing the code | `MEASUREMENT INVALID` assertion kept in the rewritten test |

JoinError logging (the other half of ticket 09) is already in place from tickets 01/03-era
work (see Audit §4); no test added because there is no remaining `let _ = handle.await` to pin.

## Expand steps for Backend/QA

1. **08 typed-field step:** add direct `snap.measurement_valid` assertions beside the serde ones
   once the field lands; add a `src/` unit test that `StatsCollector::snapshot()` is no longer
   callable externally (pub(crate)) — integration tests cannot observe that.
2. **08 collector seam post-refactor:** if `StatsCollector` or its getters lose `pub`, move the
   success-derivation and sample-marker tests to unit level in `src/metrics/collector.rs`
   (the behaviours, not the exact test code, are the contract here).
3. **07 panic path:** `child.stdout.take().expect(..)` has no public trigger; cover by the
   ticket's grep gate (`expect(` absent from the script path) at review, not by a seam test.
4. **05 header constant:** once `MAX_REQUEST_HEADERS` exists, the literal-128 oracle in
   `more_than_128_headers_are_rejected_at_construction` may additionally assert the constant's
   value; do not replace the literal with the constant (independent oracle).
5. **09 binary early-finish:** add a bounded-timeout binary test if an early-finish seam appears.

## Blockers summary

- **Environment:** `systemd-run` user bus unreachable as root (see Run evidence); compilation
  and all tests ran, only the cgroup cap was unavailable. QA re-runs the plain gate natively.
- **Ticket 08:** typed `measurement_valid` assertions blocked on the field existing; serde-form
  assertions stand in and are documented above. Nothing else blocks 08.
- **Ticket 09:** behavioural early-finish test blocked on a production seam (see above);
  structural pin stands in. Exit-code behaviour is fully binary-pinned.
- **Ticket 07:** stdout-pipe `expect` panic path has no public trigger; grep-gate only.
- No other testability blockers: every other asserted behaviour is reachable through current
  public seams and fails for behavioural reasons today.
