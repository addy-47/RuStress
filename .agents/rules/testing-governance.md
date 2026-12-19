---
description: Test and benchmark governance for RuStress — zero mocks, real targets, crash-safety tests, mutation validation. Calibrated from upstream testing-governance and the retired testing-style-guide. Read before writing/running tests or benchmarks.
---

# RuStress — Testing Governance

## 1. The zero-mock rule (hard)

No hand-written mocks for production interfaces: no `MockHttpClient`, fake transport, stub responder, or `#[cfg(test)]` production branches that exist only for tests. The `dummy` axum server is **production code on a real socket** — using it is integration testing, not mocking.

| Need | Real mechanism |
|---|---|
| HTTP target | `rustress::dummy::DummyServer` on an ephemeral port |
| Specific status/latency/body | Real in-test axum `Router` bound to port 0; `tokio::time::sleep` in a handler |
| Malformed/truncated response | Real `TcpListener` writing raw bytes then closing |
| File templates | Real `tempfile` files |

Missing fixture behaviour ⇒ add a route to the dummy server. It improves the product.

## 2. Taxonomy and placement

| Category | Location | Command |
|---|---|---|
| Unit | `#[cfg(test)] mod tests` in target file | `cargo test --lib` (via safe-cargo) |
| Integration | `tests/<feature>_test.rs`, public API only | `cargo test --test <name>` |
| Benchmark | `benches/<feature>_bench.rs`, `harness = false`, refuse under `debug_assertions` | `cargo bench` |
| Example | `examples/<name>.rs`, public API only | `cargo run --release --example <name>` |

**Direction check:** assert on the observable exit of the production entry seam (engine → real socket → `StatsSnapshot`), never on a downstream consumer of a value or a leaf helper in disguise.

## 3. Crash-safety tests (mandatory, never delete)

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

## 4. Execution discipline

- Always through `./scripts/safe-cargo.sh`; sequential only (contention invalidates timing/RSS); benchmarks/perf always `--release`.
- **Test-data isolation (retro S4, session `b2a4314e`):** tests never write to the developer's real data dir. Anything touching the history store sets `RUSTRESS_DATA_DIR` (or `XDG_DATA_HOME`) to a fresh tempdir first; a test run that leaves files in `~/.local/share/rustress/runs/` is a failing test, not residue to clean up later.
- Exit code 0 is not evidence. State expected values first; check semantics (p99 ordering, `dropped_scheduled`, bytes on chunked responses), not just "completed".
- External-target tests are `#[ignore]`d opt-in. Never lower a threshold to get green — a failing assertion is a finding about production.

## 5. Lifecycle: `/create-test` → `/qa` → `/mutate`

Construction (`create-test` skill: entry seam + False-Green table) → execution (`qa` skill: evidence against pre-stated criteria) → mutation proof (`mutate` skill: seed the defect, suite goes red, revert, green). Seven mutations seeded so far all went red (percentile scale, `content_length`, unbounded ring, dropped `validate()`, config erasure, error-key budget, always-truncate). An unmutated crash-safety test is a comment, not a guard.

Roles: Test Engineer produces evidence; QA Engineer audits and gates. Neither approves its own work (`.agents/roles/`).

## 6. Phase 1 test-first pipeline (retro, 2026-12-12)

Per ticket: Test Engineer audits existing tests against `create-test`, fixes false-greens, writes new seam tests, publishes baseline → Backend Engineer implements → Reviewer signs off → Architect verifies. **Loop-back rule:** when the Backend Engineer introduces a new heuristic, formula, or concurrency branch that the pre-written tests do not cover, the ticket returns to the Test Engineer for targeted adversarial edge-case tests before Architect sign-off. Test Engineer never edits `src/`; Backend Engineer never edits `tests/` in the same ticket. One incremental commit per ticket, made by the subagent that owns the change. **Retro loop-back (retro S8):** every BLOCKER or user-reported defect becomes a new failing test, a new `lint-gates.sh` gate, or an explicit waiver line in `docs/work_log.md` — no silent fixes, including visual/TUI defects (see `cli-and-tui.md` §7). A test that mirrored 0.1.2 broken behaviour (e.g. exit `0` on shed runs, `Latency` label on service time) is rewritten against the Phase 1 spec, not deleted to get green.

## 7. Eval harness and forced-drain signal governance (0.1.3 retro)

`benches/eval/` is an evaluation harness, not a benchmark theatre. It runs under the same lifecycle as tests, with `create-eval` owning the Eval Card:

- **Grader changes follow `/create-test` → `/qa` → `/mutate`.** Every grader check starts from a false-green table (what wrong input would this grader wrongly pass?), ships with a unit test at the grader seam (`tests/eval_grader_test.rs`, run by `make check` via the `eval-grader` target), and is mutation-proven: seed the false-green, grader test goes red, revert, green. A grader with no failing-before test is a comment, not a gate.
- **Deterministic graders only.** No blended score, no LLM judge (Eval Card, `docs/eval/eval-card.md`). A scenario that cannot be graded from observable exits (counters, exit codes, server-side ground truth) is `skip` with a named reason in the report — never pass-by-default, never silently counted.
- **Reports regenerate or tag unverified.** `docs/eval/` claims come from a named `benches/eval` run (exact command + tier in the report) or carry an explicit unverified marker. Hand-editing a report into truth is a defect.
- **Forced-drain signal tests are mandatory, per path.** Graceful first-signal drain is not enough: tests must also force the drain to expire — second SIGINT force-quit, drain-cap expiry under a hung target — in *both* headless and TUI paths, asserting terminal restoration and the `130`/`1` precedence (`cli-and-tui.md` §5). A signal test that only ever sends one polite SIGINT proves the happy path twice. **SIGKILL case (0.3.0 retro S1):** a sandboxed TUI worker killed by cgroup `MemoryMax` (SIGKILL) skips `Drop` in the child; a PTY test must assert the supervisor restores the terminal (ADR-0001 amendment) — SIGINT-only forced-drain tests do not cover this path.
- **Eval parity & regression rules (0.3.0 retro S3; ADR-0012).** (1) *Metric parity:* Compare tables pair matching definitions — RuStress end-to-end `latency` vs competitor end-to-end; `service_time` reported separately, never slotted as latency; byte definitions match (body-only vs wire). (2) *Workload parity:* every `Tier::Compare` scenario specifies an explicit concurrency cap and request timeout for every tool; no tool-default ceilings. Open-loop adapters must use true open-loop executors (k6 `constant-arrival-rate`) or return `skipped-not-applicable` — never silent closed-loop substitution. (3) *Oracle hygiene:* every `benches/eval/target.rs` route must drain the request-body stream to EOF (the S17 keep-alive poison). (4) *Baseline regression gate:* ship gate defaults baseline to the latest published crates.io release and enforces a baseline-relative check on CPU µs/success and peak RSS (fail above +15% unless an explicit waiver is recorded). (5) *Skip-gate pin:* any all-skipped scenario (e.g. S18 pre-TLS-oracle) has a grader test pinning its ship-gate outcome — empty denominators must not silently break or silently pass a Full campaign.
