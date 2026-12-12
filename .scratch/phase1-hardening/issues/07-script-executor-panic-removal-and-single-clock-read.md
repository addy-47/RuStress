# 07: Script executor panic removal and single clock read

**Type:** build

**What to build:** Script mode never panics on piped stdio, never double-truncates capture (marker survives, UTF-8-safe byte cap), and propagates stdout-task errors. Every request path reads `Instant::now()` once so `latency == queue_wait + service_time`.

**Layer:** runner executor

**Blocked by:** 03 (same file, sequential)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-07, F-24 (marker half); `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Seam tests: script with large stderr keeps one marker and stays within cap; missing-stdout path errors instead of panicking. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `expect()` replaced with `io::Error::other` propagation
- [x] Redundant second truncation deleted
- [x] Single finished-instant per request in all three paths
