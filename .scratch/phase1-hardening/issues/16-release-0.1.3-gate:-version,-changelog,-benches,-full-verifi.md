# 16: Release 0.1.3 gate: version, changelog, benches, full verification

**Type:** build

**What to build:** Phase 1 ships: version bumped to 0.1.3 in its own commit, changelog/README/spec bodies aligned with shipped behaviour, all four cargo gates plus doc build green, release benches recorded, `docs/work_log.md` entry with evidence.

**Layer:** repo-wide

**Blocked by:** 01–15

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-37, F-40, F-43, F-44 (small cleanups folded in); `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** All gates: `fmt --check`, `clippy -D warnings`, `test --all-targets`, `test --doc`, `cargo doc --no-deps`; zero `#[allow]`; bench before/after table in work_log. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] Version commit separate and last
- [x] Spec deviation sections updated to shipped behaviour
