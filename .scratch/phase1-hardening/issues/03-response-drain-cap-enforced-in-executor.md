# 03: Response drain cap enforced in executor

**Type:** build

**What to build:** A target streaming an unbounded or >8 MiB body can no longer pin a permit until timeout: reading stops at `MAX_DRAINED_BODY_BYTES`, a drain-cap failure is recorded, and dropping the response closes the dirty keep-alive socket. Normal responses still reuse sockets.

**Layer:** runner executor

**Blocked by:** None (can start immediately)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-06, F-26; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Seam test against a real streaming route proves failure recorded and run completes fast; mutation (remove cap check) turns it red. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** ready-for-agent

- [ ] Cap enforced in `read_response`, constant already exists
- [ ] Truncated 2xx/3xx captures are visible (marker or explicit note)
- [ ] Socket dropped only past the cap
