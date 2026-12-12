# 13: CLI hygiene: streams, TTY, conflicts, missing flags

**Type:** build

**What to build:** Headless output is pipeline-safe: banner/preamble on stderr, ANSI off when not TTY/`NO_COLOR`, TUI needs a TTY, `--rate`/`--users` conflict with `--rate` forcing RPS, `--think-time`/`--command` exist, malformed `-H` exits 2, parser returns errors instead of exiting deep inside.

**Layer:** cli + main

**Blocked by:** 12 (cli binary-only first)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-13 (deferred noted), F-14, F-15, F-16, F-17; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** CLI tests assert stderr/stdout separation, conflict exit 2, `-H` exit 2, help strings; non-TTY TUI launch exits 2 with usage on stderr. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `into_config() -> Result<_, CliError>`
- [x] Environment precedence tier: deferred to Phase 2, documented in spec
