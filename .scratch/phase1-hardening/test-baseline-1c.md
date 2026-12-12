# Phase 1 Test Baseline 1C — tickets 10, 11

- **Role:** Test Engineer (evidence only; not an approval). Production code was not modified.
- **Date:** 2026-12-12. Tickets 01–09 landed (through `2bd4349`); this batch is test-first
  against 10/11 on that code. Ticket 04 (cache caps + `Arc` reads) and ticket 08
  (collector `pub(crate)` + single-lock snapshot percentiles) verified present in source.
- **Files changed:** `tests/template_bounds_test.rs` (clippy `ptr_arg` fix, §0 below),
  `tests/eager_templates_test.rs` (new, 14 tests), `tests/retention_totals_test.rs` (new,
  5 tests), this report. No `src/`, benches, docs (beyond this report), or Cargo changes.
  Memory `#[ignore]`s untouched (still 2 ignored in the sweep).
- **New-test shape:** 19 tests, every one carrying a SCENE/SEAM/ASSERTS/MUTANT intent
  block (`grep -c '^// MUTANT:'` = 14 + 5, one per test).

## Run evidence

Mandated gates, in order:

```bash
./scripts/safe-cargo.sh fmt
./scripts/safe-cargo.sh clippy --all-targets -- -D warnings   # exit 0, see below
./scripts/safe-cargo.sh test --all-targets --no-fail-fast     # ONE sweep, exit 101 (reds)
```

Environment blocker (confirmed, same as 1A/1B): as root the wrapper cannot reach the user
systemd bus, so its uncapped fallback was taken via the `/tmp/opencode/shim` PATH shim
(shim `systemd-run` strips options and execs cargo directly; jobs still 2). All runs went
through `./scripts/safe-cargo.sh`; only the cgroup cap was unavailable. QA should re-run
the plain gate in a normal desktop session.

**Sweep totals: 241 passed, 11 failed, 2 ignored.** Every failure is a new 1C red:
10 in `eager_templates_test` (ticket 10) and 1 in `retention_totals_test` (ticket 11).
No pre-existing test regressed. The 2 ignored tests are the pre-existing `/big` memory tests.

| Binary | Result | Composition |
|---|---|---|
| `eager_templates_test` | 4 passed, 10 failed | 10 reds (10), 4 green controls |
| `retention_totals_test` | 4 passed, 1 failed | 1 red (11), 4 green preservation pins |
| `template_bounds_test` | 3 passed | unchanged behaviour; clippy fix only (§0) |
| all other binaries (lib 129, config 29, etc.) | ok | unchanged |

**Clippy:** `./scripts/safe-cargo.sh clippy --all-targets -- -D warnings` → **exit 0**;
the `ptr_arg` lint is gone (zero `ptr_arg` hits in the log). Pre-existing cargo *manifest*
warnings remain (not clippy errors; untouched per boundaries — Cargo is forbidden here):

```text
warning: `package.homepage` is redundant with `package.repository`
warning: unused dependency `clap_complete`
warning: unused dependency `thiserror`
warning: unused dependency `tracing-subscriber`
```

## 0. Small fix first — clippy `ptr_arg` (`tests/template_bounds_test.rs:38`)

`fn path_str(path: &PathBuf)` → `fn path_str(path: &Path)` (plus the `Path` import).
Semantics unchanged: callers pass `&PathBuf`, which derefs to `&Path`. This was the
only production-adjacent change in the batch, and it is test-only.

## Audit of existing tests vs the create-test rubric

Method: read `src/templates/engine.rs`, `src/runner/request.rs`, `src/runner/engine.rs`,
`src/runner/stats.rs`, `src/metrics/collector.rs`, `src/cli/commands/headless.rs` (the
`--out` consumer), `tests/common/mod.rs`, `benches/hot_path_bench.rs`,
`benches/aggregation_bench.rs`, and the Phase 1 blocks of the three specs.

1. **Template rendering had no integration coverage.** Per `templates-spec.md` §9, no test
   under `tests/` rendered a template end to end. The alias rewrites, `random_int`/
   `random_choice` degenerate cases, and rendered body/header values were covered only by
   unit tests inside `src/`, several of which pin the 0.1.2 behaviour ticket 10 overturns:
   - `src/runner/request.rs` unit test `an_empty_body_file_is_still_treated_as_carrying_a_body`
     explicitly characterises empty `@file` ⇒ body present + Content-Type injected. That is
     the exact defect ticket 10 fixes; the backend must reverse that unit test when
     implementing (backend-owned `src/`, recorded here as an expand step, §10.Expand).
   - `src/templates/engine.rs` `preprocess` rewrites only the three no-space literals
     (`{{userID}}`, `{{uuid}}`, `{{requestID}}`); spaced forms fall through.
2. **Entry seams confirmed production-grade:** `LoadEngine::new` (composition root for
   startup), `PreparedRequest::new`/`build` (the per-request render seam the runner calls),
   real `LoadEngine` runs against in-test axum capture servers and the crate dummy server,
   and `RunStats::record` (the executor's public fold, the same seam `aggregation_bench`
   drives). Zero-mock holds; no new fixture in `src/` was needed.
3. **Retention consumers to coordinate (ticket 11 expand risk, recorded not touched):**
   existing tests call `harness.results()` with `out_prefix: None`
   (`tests/report_test.rs`, `tests/scheduling_test.rs`, `tests/crash_safety_test.rs`).
   If ticket 11 makes retention opt-in keyed only on `out_prefix`, those tests go red
   unless the harness opts in. The seam name does not exist yet, so this batch does not
   guess it; see §11.Expand steps 2–3.
4. **Already satisfied (not re-pinned):** ticket 04 cache caps/`Arc` reads
   (`template_bounds_test`, green), ticket 08 single-lock percentiles and
   `measurement_valid` (`snapshot_authority_test`, green). Ticket 11's sharded-histogram
   work must keep those green; no new snapshot-consistency test is needed here.

## Ticket 10 — eager templates and zero-copy PreparedRequest (F-08, F-28, F-29, F-30, F-41, bug 4)

**Scene contract.** Operator supplies URL/body/header templates. Invalid templates fail at
construction (`LoadEngine::new`/`PreparedRequest::new`), before any request is sent; valid
templates render per request, including whitespace alias forms; an empty `@file` body sends
no body and no Content-Type. Entry seams: `LoadEngine::new` for startup (the highest public
seam that exists today — it calls `PreparedRequest::new`, so one construction path covers
both), `PreparedRequest::new`→`build` for alias rendering, real engine runs against an
axum capture server for wire-level body/header assertions. Observable exits: construction
accept/reject, rendered request URL/header, headers+body captured at the server, snapshot
counters.

**Zero-copy internals** (`Arc<PreparedRequest>`, `Bytes` body, pre-parsed
`(HeaderName, HeaderValue)` headers, no template-context allocation for static requests)
are not directly observable at these seams; their proof is the release bench gate
(allocs/request), recorded under ticket 11's bench block below per the task instruction
not to write bench code in this batch.

**New tests** (`tests/eager_templates_test.rs`), 10 RED + 4 GREEN now:

| Test | Result now |
|---|---|
| `random_int_with_equal_bounds_is_rejected_at_startup` | RED — `LoadEngine::new accepted…` for `{{ random_int(5, 5) }}` |
| `random_int_with_inverted_bounds_is_rejected_at_startup` | RED — accepted for `{{ random_int(10, 2) }}` |
| `random_choice_with_empty_list_is_rejected_at_startup` | RED — accepted for `{{ random_choice([]) }}` |
| `broken_template_syntax_in_url_is_rejected_at_startup` | RED — accepted for `http://127.0.0.1:9/{{ user_id }` |
| `broken_template_syntax_in_body_is_rejected_at_startup` | RED — accepted for body `{{ user_id }` |
| `broken_template_syntax_in_header_is_rejected_at_startup` | RED — accepted for header `{{ user_id }` |
| `valid_templates_in_url_body_and_header_are_accepted_at_startup` | GREEN (control) |
| `spaced_user_id_alias_renders_the_user_id` | RED — `left: "http://127.0.0.1:9/u/" right: "…/u/user-42"` |
| `spaced_uuid_alias_renders_a_fresh_uuid` | RED — rendered `…/register_functions::%7B%7Bclosure%7D%7D` (function value, not a UUID) |
| `spaced_request_id_alias_renders_a_fresh_uuid` | RED — `got ""` |
| `an_empty_body_file_sends_no_body_and_no_content_type` | RED — capture shows `Some("application/json")`, expected `None` |
| `a_nonempty_body_still_injects_content_type_at_the_server` | GREEN (positive control: capture *can* see a Content-Type) |
| `a_plain_static_request_still_succeeds` | GREEN (control) |
| `a_templated_request_still_renders_at_the_server` | GREEN (control: no literal directive on the wire) |

All three startup assertions compile against today's signatures and fail for behavioural
reasons only (construction currently accepts). The literal forms used
(`random_int(5, 5)`, `random_choice([])`) are forms the current public API accepts and
silently degrades, so a render-time-only error fix will **not** turn these green — the
ticket contract is rejection at startup, and the tests say so in their MUTANT blocks.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Upstream silent: templates never validated at construction | Every `construction_error` panics on `Ok(_)` |
| Validation only in `Config::validate` (not reachable via embedder engine) | Tests enter through `LoadEngine::new`, which must reject |
| Broken-syntax check covers URL only | Separate body/header startup tests |
| `random_int`/`random_choice` fixed at render only | Startup tests stay red (by design, ticket verify) |
| Whitespace aliases rewritten in `execute_str` only, not at compile | Alias tests enter through `PreparedRequest::build`, the runner path |
| Empty `@file` still classified as a present empty body (0.1.2) | Server capture: Content-Type `Some("application/json")` ≠ `None` |
| Content-Type never injected for real bodies | Non-empty-body positive control goes red |
| Static/templated path broken by the refactor | Plain-static and templated-render controls go red |

**Expand steps (backend/QA).**

1. If `PreparedRequest::new` gains a `CompiledTemplate` return/component or
   `TemplateEngine::compile()` is added and `execute_str` is retired from the runner path,
   move the three alias tests to the new compile+render seam; the asserted behaviour
   (rendered URL/header values) is the contract, not the current call shape.
2. Reverse the `src/` unit characterisation test
   `an_empty_body_file_is_still_treated_as_carrying_a_body` when empty `@file` becomes
   `(None, None)` (backend-owned; this batch cannot edit `src/`).
3. `random_line` on an empty/blank file: the spec makes it an explicit template error and
   the ticket verify line lists it under startup rejection, but this batch's task scope
   pinned `random_int`/`random_choice`/syntax only. QA should add the empty-`random_line`
   startup (or render-error) pin once the backend states which phase rejects it.
4. If literal validation cannot be done at compile time for non-literal arguments
   (e.g. `random_int(user_id, 5)`), only the literal forms above are contractual here;
   any wider dynamic check is a backend design decision to record in the ticket.

## Ticket 11 — hot-path aggregation without global-lock-per-request (F-23, bug 3)

**Scene contract.** The same fixed workload produces identical snapshot totals whether or
not export retention is requested; reports requested explicitly are still complete; every
HTTP status code 100..=599 (plus the cold fallback) is accounted exactly once. Entry seams:
real `LoadEngine` runs (Users mode, one virtual user, cancelled deterministically when the
server-side counter reaches the target inside the 50 ms think-time window, so executed
counts are exact rather than timed), the export writers fed by retained results, and
`RunStats::record` → `snapshot()` for the code sweep. Observable exits: snapshot counters
field-for-field, captured server counts, report files read back from disk.

**New tests** (`tests/retention_totals_test.rs`), 1 RED + 4 GREEN now:

| Test | Result now |
|---|---|
| `totals_are_identical_with_and_without_export_retention` | GREEN (preservation pin; `out_prefix` is the existing `--out`-equivalent field) |
| `requests_are_not_retained_without_an_export_prefix` | RED — `retained 10 results`, expected empty |
| `exported_reports_are_complete_when_retention_is_requested` | GREEN (pin: csv header+10 rows, json 10 records, summary totals) |
| `every_http_status_code_is_accounted_at_the_aggregation_seam` | GREEN (pin: 100..=599 ×1, 600 cold fallback ×1, 0 absent, 502 requests) |
| `dummy_and_edge_status_codes_reach_the_snapshot` | GREEN (pin: dummy `/fast` 200s sum to requests; live axum 599 ×10) |

**Why the status sweep enters at `RunStats::record`, honestly:** codes 100..=199 are
informational in HTTP/1.1 and cannot be final responses from a real axum/hyper server, and
600 can never arrive over the wire — so those edges are only reachable at the aggregation
seam (the executor's production fold, and the seam `aggregation_bench` measures). The live
edges that *are* reachable are pinned over the wire: 200 via the crate dummy server and
599 via a real axum route. When the `[AtomicU64; 500]` array lands, the sweep's
per-code `Some(&1)` assertions are the off-by-one guard for both array edges.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Engine never runs / server count diverges (upstream silent) | `observed == TARGET_REQUESTS` and `requests == TARGET_REQUESTS` guards in every run test |
| Totals folded through (or gated on) the retention ring | `totals_are_identical…`: no-export snapshot undercounts → equality red |
| `ResultLog` allocated unconditionally (0.1.2) | `requests_are_not_retained…`: retained len 10 ≠ 0 |
| Retention dropped when exporting | Report-completeness pin: csv/json/summary counts fall short |
| Array index off-by-one at 100 or 599 | Sweep: per-code `== Some(&1)` for all 500 codes; live 599 run |
| Cold fallback drops out-of-range codes | Sweep: `status_codes[600] == Some(&1)` |
| Transport 0 pollutes the status map | Sweep: `!status_codes.contains_key(&0)` |

Percentiles are deliberately **not** compared across the two retention runs (timing
differs run to run); counters, bytes, drops, status distribution, and validity are.

**Bench/alloc gate for ticket 11 (backend+QA; not run in this batch, per task scope).**
Run before (baseline on current code) and after, sequentially, release only:

```bash
./scripts/safe-cargo.sh bench --bench aggregation_bench
./scripts/safe-cargo.sh bench --bench hot_path_bench
```

Optional sweeps without recompiling (env knobs documented in the bench headers):
`RUSTRESS_BENCH_FOLDS` / `RUSTRESS_BENCH_RING` / `RUSTRESS_BENCH_SNAPSHOT` /
`RUSTRESS_BENCH_EXPORT` (aggregation) and `RUSTRESS_BENCH_ITERS` /
`RUSTRESS_BENCH_WIRE_ITERS` / `RUSTRESS_BENCH_BULK_ITERS` (hot path). Gate criteria per
the ticket: throughput up or allocs/locks per request measurably down on the
`RunStats::record` and templated-build rows, with this file's totals tests green.

**Expand steps (backend/QA).**

1. **Retention seam choice.** The red test assumes `Config::out_prefix` (today's
   `--out`-equivalent field, already the headless export trigger) drives retention in
   `LoadEngine::new`. If the backend instead adds an explicit retention constructor
   (the ticket's parenthetical allows it), move `requests_are_not_retained…` and the
   totals pair to that constructor; the counters-equal contract is unchanged.
2. **Harness opt-in.** Whichever seam lands, `tests/common/mod.rs` `cfg_for`/`Harness`
   consumers that read `results()` (`report_test`, `scheduling_test`, `crash_safety_test`)
   need the opt-in form, or they go red for a test-harness reason. Coordinate in the
   ticket-11 commit; do not lower their assertions.
3. **Sharded histograms** merge at snapshot tick: no new seam test is needed beyond the
   green percentile pins already in `latency_percentile_test`/`snapshot_authority_test`
   plus the bench gate; if the merge introduces a tick-cadence observable, QA adds a
   mid-run snapshot pin then.

## Blockers summary

- **Environment:** `systemd-run` user bus unreachable as root (shim fallback, see Run
  evidence); compilation and all tests ran, only the cgroup cap was unavailable. QA
  re-runs the plain gate natively.
- **Ticket 10:** nothing blocks the tests — all compile today and fail behaviourally.
  They turn green only if validation happens at construction (not render-only fixes);
  the `src/` characterisation unit test must be reversed by the backend (Expand 2).
  `random_line`-empty phase (startup vs render) is unpinned pending backend decision.
- **Ticket 11:** retention seam is unnamed in production today; the `out_prefix` reading
  is pinned with an explicit alternative expand step. Bench proof is backend+QA work
  with the exact commands above; 1xx/600 edges cannot be driven over a real socket and
  are pinned at the aggregation seam instead (documented above).
- **Clippy:** exit 0 after the `ptr_arg` fix; only the four pre-existing cargo manifest
  warnings listed in Run evidence remain (Cargo edits are out of this batch's boundary).
