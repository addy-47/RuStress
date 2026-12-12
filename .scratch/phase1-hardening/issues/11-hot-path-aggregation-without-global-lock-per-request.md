# 11: Hot-path aggregation without global-lock-per-request

**Type:** build

**What to build:** At 50k+ RPS the generator no longer serializes on one histogram mutex and ring lock per request: `ResultLog` exists only when exporting, status codes use a lock-free array for 100–599, histograms shard and merge at snapshot. Proven by release benches, not opinion.

**Layer:** metrics + runner stats

**Blocked by:** 08, 10

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-23, source-review bug 3, lead bottleneck 1; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** `aggregation_bench` + `hot_path_bench` before/after in `--release`: throughput up or allocs/locks per request measurably down; totals identical to pre-change counters on a fixed workload. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `Option<ResultLog>` allocated only with `--out` (or explicit retention constructor)
- [x] Atomic `[AtomicU64; 500]` + cold fallback for non-HTTP codes
- [x] Sharded histograms merged on snapshot tick
