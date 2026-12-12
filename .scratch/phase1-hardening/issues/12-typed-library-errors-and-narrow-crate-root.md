# 12: Typed library errors and narrow crate root

**Type:** build

**What to build:** Library consumers get `thiserror` errors and a facade they cannot misuse: `cli` leaves `lib.rs`, internals go `pub(crate)`, `anyhow`/`String`/`Vec<String>` leave library signatures. One expand ticket, migrate call sites, contract.

**Layer:** core + lib.rs + main.rs

**Blocked by:** 05, 10 (wide refactor: expand–contract)

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-18, F-21 (API half); `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** `cargo doc --no-deps` warning-free; public-api test compiles against facade only; grep finds no `anyhow` in library modules. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `core/error.rs`: Config/Template/Runner/Export errors
- [x] Signatures migrate in one batch sequence, CI green at contract step
