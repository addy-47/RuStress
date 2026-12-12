# Test baseline — tech-lead blockers B1–B10 (fixes1)

Role: Test Engineer. Tests first; no production code changed.
Files: `tests/file_cache_limits_test.rs`, `tests/executor_capture_test.rs`,
`tests/literal_file_templates_test.rs`, `tests/tui_draining_test.rs`,
`tests/binary_blockers_test.rs` (22 new tests: 12 red, 10 green controls).

Every test carries a `SCENE / SEAM / ASSERTS / MUTANT` intent block
(create-test Phase 2b). Positive controls are paired with each cap/gate test
(testing-governance positive-control rule); payload sizes cross the 2 KB
capture threshold (realistic-payload rule).

## Gates run

- `PATH=/tmp/opencode/shim:$PATH ./scripts/safe-cargo.sh fmt -- <new files>` — clean.
- Targeted: `./scripts/safe-cargo.sh test --no-fail-fast --test <5 new targets>`
  (shim PATH; plain invocation failed on the session bus, shim fixed it).
- Clippy: `./scripts/safe-cargo.sh clippy --all-targets -- -D warnings` — clean.
- One full sweep: `./scripts/safe-cargo.sh test --all-targets --no-fail-fast`.
  Result: **only the 5 new targets failed** (cargo's failed-target list is
  exactly those five); every pre-existing target passed. Memory `#[ignore]`s
  untouched.

## Per-finding outcome

| Finding | Verdict | Evidence |
|---|---|---|
| B1a positive control | **RED** | `CacheByteLimit { cap: 67108864, bytes: 99000000 }` for a 3.0 MB file of 30k×100-byte lines. `lines_reserve` charges len×33, so >~1.94 MiB rejects before read. Honest charge is ~5 MB. |
| B1b negative control | GREEN | 2M one-char lines still refused with "byte limit" (honest charge ~130 MB must stay refused after any B1 fix). |
| B2 | **RED** (200 case) / GREEN (500 control) | 4 KB 200 retained `Some(2063)` (2048+marker) on every result; bytes==4096 proves the wire path. 4 KB 500 retains exactly cap+marker — control green. Note: this contradicts the in-src F-26 unit test that expects truncated-2xx retention; backend must reconcile that test when removing the allocation. |
| B3 | **RED** | 2 s @ 50 rps, fixed-100 ms target: Requests 100, Success 96, Failed 4, Errors `4 cancelled`. Last-period in-flight requests cancelled by the headless monitor's unconditional post-loop `cancel.cancel()` (`src/cli/commands/headless.rs:134`). CSV carries the same rows. Exit was 0 (failures don't invalidate), so the cancelled/total_fail assertions are the red signal. |
| B4 | **RED** at frame seam / GREEN control | `frames_after_the_run_ends_transition_draining_to_finished`: repeated `Terminal::draw → App::render` frames leave status `"DRAINING"`. Control: a late `handle_stats` does transition to FINISHED (green), proving the wedge is the missing tick re-check, not the transition itself. |
| B5a | GREEN | Second SIGINT during drain exits 130 in <10 s. Caveat below. |
| B5b | BLOCKER (control green) | App-level Ctrl+C-while-draining control green. Raw-mode byte during `run_tui` shutdown unreachable without a TTY — see Expand. |
| B6a | GREEN (sequential) / race BLOCKED | Sequential clear postcondition + concurrent hammer green. In-flight-load resurrection race not deterministically reachable — see Expand. |
| B6b | **RED** ×3 / GREEN control | Missing literal `read_file`/`random_line` in body, URL, and header all construct OK today (fail only at render). Existing-literal control constructs and renders correctly. |
| B7 | BLOCKER (no test) | No reachable seam; expand step below. No compile-breaking test written, per instructions. |
| B8a | **RED** | `{{- userID -}}` renders `"u="` (empty); plain `{{ userID }}` renders `user-42` (control in same test). Scanner trims inner text but not `-` whitespace-control dashes. |
| B8b | GREEN | parse→execute ≡ execute_str byte-identical for deterministic template. |
| B8c | BLOCKER (bench-only) | Expand step below. |
| B9 | GREEN (integration control) / bench BLOCKER | All-500 run counts exact (fail==requests, status_codes[500]==requests, ring len==requests). Merge-allocation/lock half is bench-only — Expand. |
| B10a | **RED** (empty case) / GREEN controls | Under a PTY (`script`): unset→ESC present, `NO_COLOR=1`→ESC absent, `NO_COLOR=""`→ESC absent today (`ansi_allowed` uses `var_os().is_none()`). Contract pinned: empty = unset. Verified manually with pipe vs PTY probes before writing (pipe strips for everyone; PTY distinguishes). |
| B10b | **RED** | `Exported:` lines on **stdout** (headless `println!`); files really exported (control). |
| B10c | **RED** | Users-mode static run: every CSV row threadName `""` (row shown in failure). Static requests skip user-id allocation, result user_id empty. |
| B10d | **RED** | Current label is `Latencies (µs):` over the `elapsed` (= service_time) column; no "Service Time" text. P50==2000 control (elapsed median) green. |

Red count: B1a, B2(200), B3, B4, B6b×3, B8a, B10a(empty), B10b, B10c, B10d = 12.
Green controls: B1b, B2(500), B5a, B5b(App), B6a×2, B6b-positive, B8b, B9, B4-control = 10.

## False-green audit (summary; full MUTANT lines are in each test)

| If this silently broke… | …and whether the test would still pass |
|---|---|
| Upstream producer silent (engine never runs) | No — every run test asserts requests > 0 (B3 ≥40, B9 ≥10) before asserting the property. |
| Capture removed for all statuses | No — B2 500-control asserts cap+marker body. |
| Reserve widened to payload-only | No — B1b one-char-lines refusal stays red. |
| FINISHED transition deleted from `handle_stats` | No — B4 late-snapshot control goes red. |
| Preload rejects all literal files | No — B6b existing-file control goes red. |
| PTY path emits no colour ever | No — B10a unset control requires ESC present. |

## Expand steps / blockers (exact)

- **B4**: Tests pin `App::render` (the only pub per-tick App entry) via
  ratatui `TestBackend`. If the backend instead adds `App::tick()` (or
  checks in the `run_tui` loop's 10 ms fall-through — note the loop only
  redraws when `dirty`, so a render-only check also needs the loop to keep
  ticking while draining), move the drive to that seam and delete the
  render-frame drive. `run_tui` itself needs a TTY and cannot be the
  integration seam.
- **B5a caveat**: green today because the executor is cancellation-aware —
  the first SIGINT cancels in-flight exchanges and the drain finishes
  promptly without any second-signal force-quit in the headless path
  (headless `await engine_handle` has no signal race; only the TUI path
  has `drain_signals`). The wall-clock pin (<10 s, exit 130) is the
  contract; if drain-blocking work is ever added to the headless path,
  the backend must add the TUI-style second-signal race or this test
  goes red by construction (60 s-stalled target).
- **B5b**: `run_tui` shutdown cancels `event_task` and races only process
  signals (`ShutdownSignals`), never a second Ctrl+C key event
  (`src/tui/app.rs:436-466`). A raw-mode byte during shutdown is
  unreachable from integration tests (no PTY harness in dev-deps;
  `TerminalGuard::enter` needs a TTY). Expand: add a PTY test harness
  (dev-dependency) driving the real binary under a pty — the B10a
  `script`-based PTY pattern in `binary_blockers_test.rs` is a stopgap
  that could be extended to send `\x03` during drain — or expose an
  App-level shutdown-entry seam.
- **B6a**: `FileCache::clear()` (`src/templates/cache.rs:293`) takes only
  `inner.write()`, not `load_lock`; a miss in flight inserts via
  `settle_reservation` after the clear and resurrects the entry. Not
  deterministically reachable: pausing a loader mid-read needs a hook
  that doesn't exist (a FIFO-path trick deadlocks against the likeliest
  fix — `clear()` acquiring `load_lock` — so it was rejected). Expand:
  generation-counter fix in `clear()`/insert, then pin with a
  loader-blocking hook or an injected loader. Sequential pin + hammer
  control are in `file_cache_limits_test.rs` meanwhile.
- **B6b mechanism note**: "first build does no file IO" is not pinned
  (unobservable without timing/strace and `??`-flagged in the brief).
  Pinned contract: missing/unreadable literal path in `read_file` /
  `random_line` fails `LoadEngine::new`/`PreparedRequest::new` for URL,
  body, and headers, naming the file. Preload-via-cache or literal scan
  are both acceptable mechanisms.
- **B7**: `tui_mode::run_tui` (`src/cli/commands/tui_mode.rs`) ignores
  `cfg.out_prefix` entirely — no export exists to pin, and `run_tui`
  returns only `Option<Arc<RunStats>>`. Expand (backend): carry
  stats+prefix (return type change) or export inside `run_tui` on exit;
  then pin: TUI-launched run with `out_prefix` writes csv/json/summary.
- **B8c**: already-compiled `execute_str` fast path is observable only
  via allocation counts — bench-only. Expand: add a stage to
  `benches/hot_path_bench.rs` asserting allocs/request for repeated
  `execute_str` on one template does not recompile (compile count via
  `compiled_template_count()` is the cheap proxy if a bench stage is
  unwanted).
- **B9 bench half**: histogram merge allocation + samples-lock cost.
  Expand: stages in `benches/hot_path_bench.rs` (snapshot under
  error-heavy recording) or `benches/aggregation_bench.rs`, asserting
  allocation ceilings per snapshot/sample-lock hold. Integration
  exact-count control is in `executor_capture_test.rs`.
- **B10a portability**: the PTY drive uses host `script` (util-linux),
  present here and on typical Linux CI. If CI lacks it, replace with a
  pty dev-dependency harness; probe confirmed pipe-vs-PTY difference
  (pipe strips ANSI regardless of `NO_COLOR`).

## Notes for backend

- B2's fix contradicts the existing src unit test
  `read_response_caps_draining_and_marks_truncated_success_capture`
  (expects truncated-2xx retention, F-26). That test mirrors the old
  behaviour and must be updated with the fix; the new integration pin is
  the contract.
- B3 fix direction (backend's choice): don't cancel the shared token on
  natural expiry — split dispatch-stop from request-cancel, or make the
  headless monitor distinguish signalled vs natural loop exit before
  cancelling. Library-seam runs already drain cleanly; only the binary
  monitor cancels.
- B10d: CSV branch feeds `elapsed` into the percentile vec and labels it
  "Latencies"; JSON branch already uses `service_time`. Both branches
  must say Service Time.
