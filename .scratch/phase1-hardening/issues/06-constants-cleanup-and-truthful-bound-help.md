# 06: Constants cleanup and truthful bound help

**Type:** build

**What to build:** Dead constants deleted, missing bounds named, and `--help` stops contradicting measured memory behaviour: `max_concurrency` is the dominant memory term; pool idle is not. Every bound flag states default, maximum, and memory consequence.

**Layer:** core constants + cli args

**Blocked by:** None (can start immediately)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-04 (dead default), F-17, F-22; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Grep: zero dead constants in `core/constants.rs`; `--help` output asserted in test. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] Delete `MAX_IDLE_CONNS`, `MAX_CONNS_PER_HOST`, `DEFAULT_THINK_TIME_MS`
- [x] Add `MAX_THINK_TIME_MS`, `MAX_COMPILED_TEMPLATES`, `MAX_TEMPLATE_CACHE_TOTAL_BYTES`, `MAX_SAMPLE_CHARS` wiring
