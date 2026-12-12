# 14: TUI mechanical truthfulness

**Type:** build

**What to build:** Dashboard controls stop lying: `1`/`2` and `+/-` removed from global keys (form fields accept digits), `Esc` quits Dashboard, `Ctrl+R` refreshes config (drain timer follows the new run), resize redraws, full input channel drops one event, `get_config()` preserves CLI values, brand reads RUSTRESS.

**Layer:** tui

**Blocked by:** 01

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-32, F-33, F-34, F-35, F-42; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Key-handling tests per view; form accepts `1`/`2` in URL/port/duration; dashboard duration matches restarted run. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] No visual overhaul (Phase 2)
- [x] Channel Full vs Closed handled distinctly
