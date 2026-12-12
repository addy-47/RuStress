# Phase 1 Test Baseline 1D — tickets 12, 13, 14, 15

- **Role:** Test Engineer (evidence only; not an approval). Production code was not modified.
- **Date:** 2026-12-12. Tickets 01–11 landed (through `3d30ceb`); this batch is test-first
  against 12/13/14/15 on that code.
- **Files changed:** `tests/cli_hygiene_test.rs` (new, 6 tests),
  `tests/tui_controls_test.rs` (new, 6 tests), `tests/export_honesty_test.rs` (new, 3 tests),
  `tests/config_test.rs` (the 0.1.2 `-H` pin rewritten to the ticket-13 contract),
  `tests/cli_output_test.rs` (pipe/preamble control flipped to the spec stream),
  `tests/public_api_test.rs` (+1 crate-root facade pin), this report.
  No `src/`, benches, docs (beyond this report), or Cargo changes. Memory `#[ignore]`s untouched.
- **New-test shape:** 18 new/rewritten tests, every one carrying a SCENE/SEAM/ASSERTS/MUTANT
  intent block (6 + 6 + 3 in the new files, plus the flipped `-H`, pipe, and facade pins).

## Run evidence

Mandated gates, in order:

```bash
PATH="/tmp/opencode/shim:$PATH" ./scripts/safe-cargo.sh fmt
PATH="/tmp/opencode/shim:$PATH" ./scripts/safe-cargo.sh clippy --all-targets -- -D warnings  # exit 0
PATH="/tmp/opencode/shim:$PATH" ./scripts/safe-cargo.sh test --all-targets --no-fail-fast    # ONE sweep, exit 101 (reds)
```

Environment blocker (confirmed, same as 1A/1B/1C): as root the wrapper cannot reach the user
systemd bus (`Failed to connect to bus: No medium found`), so its uncapped fallback was taken
via the `/tmp/opencode/shim` PATH shim (shim `systemd-run` strips options and execs cargo
directly; jobs still 2). All runs went through `./scripts/safe-cargo.sh`; only the cgroup cap
was unavailable. QA should re-run the plain gate in a normal desktop session.

**Sweep totals: 262 passed, 16 failed, 2 ignored.** Every failure is a new/rewritten 1D red
(§§13–15 below). No pre-existing green test regressed — the two flipped pins
(`config_test` `-H`, `cli_output_test` pipe preamble) are the intended ticket-13
overturns of 0.1.2 characterisations, and both are counted in the 16. The 2 ignored
tests are the pre-existing `/big` memory tests.

| Binary | Result | Composition |
|---|---|---|
| `cli_hygiene_test` (new) | 0 passed, 6 failed | 6 reds (13) |
| `tui_controls_test` (new) | 1 passed, 5 failed | 5 reds (14), 1 green Esc control |
| `export_honesty_test` (new) | 0 passed, 3 failed | 3 reds (15) |
| `cli_output_test` | 4 passed, 1 failed | flipped pipe pin red (13); shed/quiet pins stay green |
| `config_test` | 28 passed, 1 failed | rewritten `-H` pin red (13) |
| `public_api_test` | all passed | +1 green facade pin (12) |
| all other binaries (lib 136, etc.) | ok | unchanged |

**Clippy:** exit 0 after fixing two compile errors in the new files during drafting
(an unused `Config` import in `tui_controls_test`, a bad `Command as` alias name in
`export_honesty_test`). Only the pre-existing cargo *manifest* warnings remain
(not clippy errors; untouched per boundaries — Cargo is forbidden here):

```text
warning: `package.homepage` is redundant with `package.repository`
warning: unused dependency `clap_complete`
warning: unused dependency `thiserror`
warning: unused dependency `tracing-subscriber`
```

**Exact red evidence (abridged, from the sweep log):**

| Test | Observed today |
|---|---|
| `rate_and_users_together_are_a_conflict_exit_2` | run executes (36,387 requests to the dead port), exit 0 |
| `rate_alone_forces_rps_mode_over_a_users_config_file` | stderr empty; preamble (Mode: Users) on stdout |
| `the_preamble_goes_to_stderr_not_stdout` | `URL:` preamble on stdout |
| `a_pipe_suppresses_the_ansi_banner_even_without_quiet` (flipped) | `URL:` on stdout, nothing on stderr |
| `a_header_without_a_colon_is_rejected_with_exit_2` (rewritten) | run executes 100 requests, exit 0 |
| `a_non_tty_tui_launch_exits_2_with_usage_on_stderr` | exit 1, `Error: No such device or address (os error 6)` |
| `think_time_flag_paces_the_closed_loop` | clap: `unexpected argument '--think-time'`, exit 2 |
| `command_flag_runs_a_script_without_a_url` | clap: `unexpected argument '--command'`, exit 2 |
| `digits_1_and_2_reach_the_url_field` | view = Dashboard (the `2` switched views) |
| `digits_1_and_2_reach_the_duration_field` | view = Dashboard |
| `esc_quits_from_the_dashboard` | `handle_key(Esc)` returns false |
| `ctrl_r_refreshes_the_dashboard_duration_from_the_form` | dash duration `30s`, expected `7s` (start itself works: view switched) |
| `get_config_preserves_the_initial_timeout_concurrency_and_pool` | timeout `30`, expected `7` (hardcoded literals) |
| `the_written_summary_is_versioned_and_complete` | no `schema_version` key (`Null`); 12-field summary |
| `the_csv_url_column_is_honest_or_absent` | URL column present, 20/20 rows empty |
| `the_dummy_subcommand_binds_loopback_by_default` | connects on `192.168.50.187:<port>` (0.0.0.0 bind) |

## Audit of existing tests vs the create-test rubric

Method: read `src/cli/args.rs`, `src/cli/commands/headless.rs`, `src/main.rs`, `src/tui/app.rs`,
`src/tui/views/runner.rs`, `src/tui/views/dashboard.rs`, `src/export/summary.rs`,
`src/export/csv.rs`, `src/dummy/server.rs`, `src/lib.rs`, plus the existing suites
`cli_output_test`, `config_test`, `tui_run_test`, `report_test`, `public_api_test`, and the
Phase 1 blocks of the cli/tui/export-dummy/architecture/core-config specs.

1. **Mirrored 0.1.2 pins — flipped, per spec:**
   - `config_test::a_header_without_a_colon_reaches_the_config_instead_of_vanishing`
     pinned the silent empty-value header. **Rewritten** as
     `a_header_without_a_colon_is_rejected_with_exit_2` at the binary seam (exit 2 +
     named diagnostic). The in-process `Cli::into_config` seam is deliberately not used:
     today it returns `Config` (no `Result`), and after ticket 13 it returns
     `Result<_, CliError>` — the binary pin compiles and is meaningful under both.
   - `cli_output_test::a_pipe_suppresses_the_ansi_banner_even_without_quiet` asserted the
     preamble (`URL:`) **on stdout** as its control case. **Flipped**: preamble must be on
     stderr, stdout clean. This is the same class of mirror the 1B shed-assert rewrite fixed.
2. **Seams confirmed production-grade today (no new fixture needed):**
   - The real binary via `CARGO_BIN_EXE_rustress` with piped streams (conflicts, streams,
     TTY guard, `--think-time`, `--command`, `-H`, `--out` exports, `dummy` subcommand).
     Binary seams deliberately chosen over `Cli::into_config` so the tests survive
     ticket 12 removing `pub mod cli` from `lib.rs`.
   - `App::handle_key` / `App.view` / `RunnerView.{inputs, focused_field, get_config}` /
     `DashboardView.duration` are all `pub` today (`src/tui/app.rs:24-37,64`,
     `src/tui/views/runner.rs:187-194,321,411`, `src/tui/views/dashboard.rs:94-108`), so
     ticket 14 is pinnable in-process without a TTY. `tui_run_test.rs` patterns (real
     `RunController`, real dummy) are reused for the Ctrl+R scene.
   - `serde_json` is already a regular dependency used by `report_test`, so the summary
     parse needs no new dev-dependency.
3. **Already satisfied (not re-pinned):** ANSI suppression on a pipe (banner gated on
   `stdout().is_terminal()`), quiet-mode summary survival, shed exit 1 (09),
   `measurement_valid` on the snapshot (08). The flipped pipe test keeps the ANSI
   assertion as its green half.
4. **Out of this batch's scoped bullets (recorded, not pinned):** ticket 14 also lists
   removal of display-only `+/-`, Resize redraw, Full-vs-Closed input channel, and the
   `STEADYQ` brand. The task scope for 1D named only digits/Esc/Ctrl+R/`get_config`;
   those four remain unpinned here. They are reachable through the same seams
   (`App::handle_key` `+`/`-` arms; `dash_view.target_value` is `pub`) — QA should add
   them with the ticket-14 implementation, or record a scope decision.

## Ticket 12 — typed library errors and narrow crate root (F-18, F-21 API half)

**Named expand only (per task instruction).** No compile-breaking test was created.
Typed-error/facade tests **cannot compile today**: `core/error.rs` does not exist,
`Config::validate` still returns `Result<(), Vec<String>>`, library signatures still
return `anyhow::Result` / `String` / `Vec<String>`, `pub mod cli` is still in `lib.rs`,
and the target root re-exports (`RunController`, typed errors) are absent. Referencing
any of those names now would poison the sweep with a compile error instead of a
behavioural red (the 1B §08 precedent).

**The one test that compiles today** (`tests/public_api_test.rs`,
`the_crate_root_reexports_the_embedder_facade`, GREEN): crate-root
`Config`/`Mode`/`ExperimentResult`/`StatsSnapshot`/`LoadEngine` resolve to the subsystem
types — a root `Config` constructs a root `LoadEngine`, root snapshot/result values carry
their fields. This is the preservation pin the narrowing must keep compiling.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| A root re-export dropped while narrowing `lib.rs` | File stops compiling (by design — the pin is the import) |
| Root name shadowed by a different type | `LoadEngine::new(root_cfg, …)` type mismatch at compile |
| Facade kept but `cli` still enough to misuse (broad `pub mod` sprawl) | Not caught here — see Expand 2 (grep/API-surface gate is backend/QA work) |

**Expand steps (backend/QA — the named step, in order):**

1. **Backend expand first:** add `core/error.rs` (`ConfigError`/`TemplateError`/
   `RunnerError`/`ExportError` `thiserror` enums), migrate library signatures off
   `anyhow`/`String`/`Vec<String>`, add `RunController` + typed errors to the root
   re-exports — *before* removing `pub mod cli` from `lib.rs`. Only then can tests compile
   against `rustress::core::error::*` / `rustress::RunController`.
2. **QA pins to add at contract (after expand lands):** root-import pin for
   `rustress::{RunController, ConfigError, …}`; a rejection test asserting the *typed*
   variant (not just `is_err()`) from `LoadEngine::new` on a bad `Config`; a grep gate
   that `anyhow` appears only under `cli/` + `main.rs`. Existing `config_test` tests that
   import `rustress::cli::args::Cli` (header/cookie/precedence pins) must move to the
   binary seam or a `#[path]`-included args module in the same commit — they break the
   moment `cli` leaves the library, which is exactly why the 1D pins avoid that seam.
3. `cargo doc --no-deps` warning-free is the ticket gate (not run in this batch — docs
   are outside the test boundary).

## Ticket 13 — CLI hygiene: streams, TTY, conflicts, missing flags (F-13 deferred, F-14–F-17)

**Scene contract.** The binary is pipeline-safe: diagnostics on stderr, results on
stdout, usage errors exit 2 before any run, `--rate` forces open-loop and conflicts
with `--users`, `--think-time`/`--command` exist and take effect, malformed `-H`
exits 2, and a non-TTY TUI launch exits 2 with usage on stderr instead of failing in
raw mode. Entry seam: the real binary with piped streams. Observable exits: exit code,
stdout/stderr content, summary counters.

**Assumption recorded (one):** `--think-time` takes **milliseconds**, matching
`Config.think_time_ms` and the TUI form field (specs name the field, not the unit).
If the backend chooses seconds or a duration string, adjust the *value* in
`think_time_flag_paces_the_closed_loop` (500), not the pacing bounds.

**New tests** (`tests/cli_hygiene_test.rs`, 6 RED; plus the two flipped pins above):

| Test | Scene in one line |
|---|---|
| `rate_and_users_together_are_a_conflict_exit_2` | both selectors → exit 2, both names in stderr |
| `rate_alone_forces_rps_mode_over_a_users_config_file` | TOML `mode="users"` + `--rate` → preamble reports Rps |
| `the_preamble_goes_to_stderr_not_stdout` | `URL:` on stderr, absent from stdout; summary + no ANSI on stdout |
| `a_non_tty_tui_launch_exits_2_with_usage_on_stderr` | no args on pipes → exit 2 within 15 s, usage on stderr |
| `think_time_flag_paces_the_closed_loop` | 1 user, 500 ms think, 3 s → 2..=12 requests (unpaced ≈100) |
| `command_flag_runs_a_script_without_a_url` | `--command true` at 20 rps/1 s → exit 0, ≥5 script iterations counted |

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Upstream silent: binary never runs / clap rejects everything | Exit-0 + `Requests:` guards in rate/preamble/think/command tests |
| Conflict check missing (0.1.2) | Exit 0 with a completed run ≠ 2 |
| `--rate` mapping stays asymmetric (F-15) | Preamble on stderr still says Users |
| Preamble kept on `println!` (F-16) | `URL:` on stdout; stderr empty |
| TTY guard dropped at dispatch (F-17) | Exit 1 raw-mode error (observed today) or 15 s timeout panic |
| `--think-time` accepted but unmapped | Iteration count explodes past 12 |
| `--command` unmapped | falls into TUI branch / unknown-arg exit 2; zero script iterations |
| `-H` colon check dropped (flipped pin) | Run executes, exit 0 ≠ 2 |

## Ticket 14 — TUI mechanical truthfulness (F-32–F-35, F-42 partial)

**Scene contract.** Form fields accept every digit; Esc quits from the Dashboard;
Ctrl+R starts a real run whose dashboard follows the form's new duration;
`get_config()` preserves CLI bounds. Entry seams: `App::handle_key` (global dispatch →
view handlers) and `RunnerView::get_config`, both `pub` today. Observable exits:
view state, field text (via the public `inputs`), `dash_view.duration`, resolved
`Config` fields. The Ctrl+R scene uses the real `RunController` start against the
real dummy server (the `tui_run_test.rs` pattern), cleaned up via `shutdown().await`.

**Blockers found: none for the scoped bullets.** Everything asserted is reachable
through today's public TUI surface without a TTY. (Render-path properties — brand
string, Resize dirty flag — need a `Frame`/test backend and are outside this scope;
see Audit §4.)

**New tests** (`tests/tui_controls_test.rs`), 5 RED + 1 GREEN control:

| Test | Result now |
|---|---|
| `digits_1_and_2_reach_the_url_field` | RED — view switched to Dashboard on `2` |
| `digits_1_and_2_reach_the_duration_field` | RED — view switched to Dashboard on `2` |
| `esc_quits_from_the_dashboard` | RED — returns false |
| `esc_still_quits_from_the_form` | GREEN (control: the one working Esc) |
| `ctrl_r_refreshes_the_dashboard_duration_from_the_form` | RED — dash duration stays 30 s (form edit to 7 s via real keys lands; start switches view) |
| `get_config_preserves_the_initial_timeout_concurrency_and_pool` | RED — timeout 30 vs expected 7 |

The Ctrl+R scene isolates the refresh defect from the digit defect by editing the
duration with `7` (not intercepted by the global `1`/`2` arms today): if only the
digits were fixed, this test would still go red on the stale 30 s duration — and vice
versa, the digit tests need no run at all.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Upstream silent: `handle_key` drops all keys | Field text unchanged; Esc tests return false |
| Global `1`/`2` arms kept (F-32) | View = Dashboard after typing |
| Digits reach URL field only (field-specific hacks) | Duration-field test |
| Dashboard Esc arm missing (F-33) | Returns false |
| Ctrl+R starts but never refreshes dash config (F-34) | Duration equality (30 s ≠ 7 s); view-switch guard proves start happened |
| `get_config` literals kept (F-35) | Each preserved bound asserted separately (7 / 33 / 9 / 4) |
| Reject-everything / quit-everything regression | Esc-form control + `!handle_key(...)` guards on digit/Ctrl+R keys |

## Ticket 15 — versioned honest exports and loopback dummy (F-36, F-38, F-39; F-11/F-26 halves)

**Scene contract.** A `--out` run writes a `summary.json` that downstream tooling can
trust: schema-versioned and carrying the authoritative snapshot fields; the CSV makes
no placeholder claim where a real value exists; the dummy server is loopback-only by
default. Entry seams: the real binary (`--out`, `dummy` subcommand). Observable exits:
files parsed back from disk, socket reachability from loopback vs non-loopback.

**New tests** (`tests/export_honesty_test.rs`), 3 RED:

| Test | Result now |
|---|---|
| `the_written_summary_is_versioned_and_complete` | RED — `schema_version` absent (Null); asserts 1, `bytes > 0`, numeric `mean_service_ms > 0`, `avg_queue_wait_ms >= 0`, `status_codes["200"] == total_requests > 0`, `error_counts` object, `measurement_valid == true` |
| `the_csv_url_column_is_honest_or_absent` | RED — URL column present, 20/20 rows empty |
| `the_dummy_subcommand_binds_loopback_by_default` | RED — dummy answers on the host's non-loopback IP |

**CSV decision recorded (per task):** the spec locks "honest headers or real values"
without choosing. The test accepts either disposition — URL column absent, *or*
present with a non-empty cell in every row — and fails only the current state
(present-but-placeholder). If the backend drops the column, no test change is needed;
if it fills real URLs, also none. The JMeter-claim half is documentation honesty,
not a test, and is not pinned here.

**Dummy seam choice (honest blocker note).** The task names
`DummyServer::local_addr().ip().is_loopback()`, but no such accessor exists today:
`DummyServer` stores only `port`, `run()` binds `0.0.0.0:{port}` and reports no bound
address (spec BR-D17), and `router()` callers bind their own listener (loopback by
their choice, not the dummy's). Referencing `local_addr()` would be a compile break,
so the loopback property is pinned behaviourally instead: spawn `rustress dummy`,
prove it answers on 127.0.0.1 (upstream guard), then assert a connect to this host's
non-loopback address (default-route UDP probe, no traffic sent) is refused. Today it
connects — red for the right reason.

**False-green table**

| Production defect injected | Catching assertion |
|---|---|
| Upstream silent: `--out` run produces nothing | Exit-0 + `total_requests > 0` + artifact-exists guards |
| Version field added but snapshot fields still omitted (F-38) | Per-field presence/type/value assertions (bytes, means, breakdowns) |
| `measurement_valid` recomputed by exporter instead of snapshot | Clean-run `true` here; the shed half stays pinned by `report_test` (08) — noted, not duplicated |
| `status_codes` present but empty/wrong | `["200"] == total_requests` |
| CSV header honesty by dropping all rows | Non-empty-rows guard before the URL check |
| Dummy bound loopback only for `router()` callers, `run()` stays 0.0.0.0 | Binary probe hits `run()` via the subcommand |
| Dummy never starts (probe would pass vacuously) | Loopback-up polling assertion first; non-loopback IP sanity assert (`!is_loopback`) |

**Expand steps (backend/QA).**

1. **Dummy accessor:** when the backend adds a bound-address report to `run()` (e.g.
   `local_addr()`), add the direct pin
   `DummyServer::…local_addr().ip().is_loopback()` beside the socket probe; keep the
   probe as the end-to-end guard. `BIG_BODY_BYTES` re-export from `dummy` (ticket
   checkbox) gets the same treatment as the ticket-12 facade pin once it lands —
   today it is reachable only as `rustress::dummy::server::BIG_BODY_BYTES`.
2. **Summary shape:** if the backend serialises `status_codes`/`error_counts` as
   arrays of pairs instead of JSON objects (`IndexMap` serialises as an object, which
   is what the test asserts), the two breakdown assertions are the exact lines to
   adjust — the field-presence contract is unchanged.
3. Percentile fields (`p50_us`…`max_us`) stay pinned by `report_test`; this batch adds
   only the new fields, per scope.

## Expand steps summary (all tickets)

1. **12:** typed `core::error` + facade-root pins after the backend expand step (§12).
   Migrate `config_test`'s `rustress::cli` imports to the binary seam in the contract
   commit.
2. **13:** after `into_config() -> Result<_, CliError>` lands, add the in-process Err
   assertion beside the binary `-H` pin (same contract, cheaper seam); if `--think-time`
   ships in non-milliseconds, adjust only its value (§13 assumption).
3. **14:** add the unscoped-bullet pins (`+/-` removal, Resize, channel Full/Closed,
   brand) with the implementation (§14 Audit §4).
4. **15:** `local_addr()` direct pin + `BIG_BODY_BYTES` facade pin after they land (§15).

## Blockers summary

- **Environment:** `systemd-run` user bus unreachable as root (shim fallback, see Run
  evidence); compilation and all tests ran, only the cgroup cap was unavailable. QA
  re-runs the plain gate natively.
- **Ticket 12:** typed-error/facade tests blocked on the backend expand step by
  design (named expand only; no compile-breaking file written). The compile-today
  half (root re-exports) is pinned green.
- **Ticket 13:** nothing blocks the tests — all compile today and fail behaviourally
  (unknown flags, wrong streams, wrong exit codes). One recorded assumption:
  `--think-time` unit = milliseconds.
- **Ticket 14:** no testability blockers for the scoped bullets — `App`/`RunnerView`
  are public enough today. Unscoped bullets (`testing-governance`-style render pins)
  recorded in Audit §4.
- **Ticket 15:** `DummyServer::local_addr()` does not exist today; loopback is pinned
  at the bound socket via the real subcommand instead (expand step recorded). The
  probe asserts a non-loopback host address exists, so an environment without one
  fails loudly rather than false-greening.
- **Clippy:** exit 0; only the four pre-existing cargo manifest warnings remain
  (Cargo edits are out of this batch's boundary).
