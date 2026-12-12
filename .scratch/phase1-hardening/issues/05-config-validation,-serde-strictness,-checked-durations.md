# 05: Config validation, serde strictness, checked durations

**Type:** build

**What to build:** Invalid configs fail at construction: unknown TOML keys rejected, durations capped and overflow-safe, `think_time` bounded, headers/method/command/URL validated. `Config::default()` plus TOML round-trips stay sane.

**Layer:** core config

**Blocked by:** 06 (constants land first) — may run parallel with 03

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-04, F-05, F-19, F-20, F-21; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Unit + integration tests: typo key rejected, `u64` extremes saturate/reject, bare `http://` rejected, `Some("")` command rejected, >128 headers rejected. All red on 0.1.2 code. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `deny_unknown_fields`; `saturating_add`; `MAX_DURATION_SECS` on each stage and total
- [x] Empty `@file` body later maps to `(None, None)` here or in 10 (see ticket 10)
