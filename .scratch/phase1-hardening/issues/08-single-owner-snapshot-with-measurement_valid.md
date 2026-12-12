# 08: Single-owner snapshot with measurement_valid

**Type:** build

**What to build:** One owner produces the authoritative snapshot: collector holds run counters, `snapshot()` is `pub(crate)` and never zeroes fields, `measurement_valid` lives on `StatsSnapshot`, success derives defensively, locks never nest, samples truncate with marker.

**Layer:** metrics + runner stats + core snapshot

**Blocked by:** None (can start immediately); blocks 09, 11

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-09, F-10, F-11, F-23, F-24; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Tests call every public snapshot path and assert identical run fields; success+error result counts as failure; snapshot percentiles read under one lock. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] Move `inflight`/`dropped_scheduled` atomics into collector
- [x] `status_codes`/`response_samples` guard drop ordering fixed
