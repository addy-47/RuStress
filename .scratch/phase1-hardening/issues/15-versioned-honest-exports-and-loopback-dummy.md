# 15: Versioned honest exports and loopback dummy

**Type:** build

**What to build:** `summary.json` is schema-versioned and complete (bytes, means, status/error breakdowns, `measurement_valid` from snapshot); CSV stops claiming JMeter compatibility with placeholder columns; dummy binds loopback by default; `/random` doc ghost deleted everywhere.

**Layer:** export + dummy

**Blocked by:** 08 (snapshot fields), 12 (typed errors)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-11 (export half), F-26 (report half), F-36, F-38, F-39; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Report tests parse summary.json and assert every field; dummy default-bind test asserts loopback. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `schema_version: 1` in summary; honest CSV headers/values
- [x] `BIG_BODY_BYTES` re-exported from `dummy`
