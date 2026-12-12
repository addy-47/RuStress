# 02: Low-RPS open-loop sleep cancels immediately

**Type:** build

**What to build:** Cancelling a run parked in a long `sleep_until`/idle sleep (e.g. 0.05 RPS ramp-up) stops the scheduler at once instead of waiting out the period.

**Layer:** runner scheduling

**Blocked by:** 01 (shared cancellation plumbing)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** Source-review bug 1 (engine hang); `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Seam test: cancel during a 20s-period sleep returns in well under one period. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] Both `sleep_until` and the `target_rps <= 0.001` idle sleep select on `cancelled()`
- [x] No behaviour change at normal RPS
