# 09: Panic propagation and deterministic exit codes

**Type:** build

**What to build:** Worker panics surface as logged errors (never swallowed), the headless monitor notices an early-finished engine, and exit codes gate pipelines: shed/invalid run exits 1, valid run 0, signal 130 (with 01).

**Layer:** runner engine/controller + cli headless

**Blocked by:** 08

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-12, F-25; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Seam tests: forced engine finish breaks monitor before timer; shed run exits 1; JoinError logged (assert via tracing capture seam or exit behaviour). Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `let _ = handle.await` replaced with `tracing::error!` logging
- [x] `engine_handle.is_finished()` breaks monitor loop
- [x] `!measurement_valid` ⇒ exit 1
