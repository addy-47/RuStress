# 01: Process-signal shutdown restores terminal and drains

**Type:** build

**What to build:** SIGINT/SIGTERM (not only the Ctrl+C key event) breaks the TUI loop and races the headless monitor: join input, drain via controller shutdown, restore terminal via guard Drop, exit 130. Headless prints partial summary after drain.

**Layer:** runner/tui/cli lifecycle

**Blocked by:** None (can start immediately)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-01, F-12 (130 path); `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** `./scripts/safe-cargo.sh test --all-targets` green; structural grep finds one shared `shutdown_signal()` helper used by both loops; new seam test proves cancellation-token proxy path drains. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] Shared async signal helper races TUI and headless loops
- [x] TerminalGuard Drop remains the only teardown
- [x] Exit 130 after drain; no raw-mode leak on signal path
