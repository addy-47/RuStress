# 04: Template cache aggregate byte cap and zero-clone reads

**Type:** build

**What to build:** Template file cache cannot grow to 32 GiB worst case: one shared entry cap (256) and one aggregate byte cap (64 MiB) across both maps; cache hits return `Arc` handles with zero per-request clone; compiled-template registries cap at 256. File IO happens outside locks.

**Layer:** templates

**Blocked by:** None (can start immediately)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-02, F-03, F-08 (cache half), source-review bug 2; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Tests prove aggregate cap, `Arc` identity on hit (no deep clone), and compiled-cap eviction/rejection; 10k-line `random_line` does one allocation total. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] Single `CacheInner` with `total_bytes` accounting
- [x] Reads: size check, read outside lock, insert under lock
- [x] Public `execute_str`/`parse` bounded by the same caps
