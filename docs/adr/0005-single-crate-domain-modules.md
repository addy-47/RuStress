# ADR-0005 — Single crate, domain modules, thin binary

- **Boundary:** engine. **Spec:** docs/engine/SPEC.md.

- **Status:** Accepted (retroactive record, 2026-12-12).
- **Context:** The project began as an 8-crate workspace. Cross-crate boundaries added friction without adding a second consumer; every subsystem ships together in one binary and one library.

## Decision

One `Cargo.toml` publishes lib `rustress` + bin `rustress`. Code is organised by domain (`core`, `metrics`, `templates`, `runner`, `tui`, `export`, `dummy`, `cli`) with one-way dependency flow Entry → Feature → Leaf (see `docs/engine/SPEC.md` §2). `core` is a leaf with no subsystem knowledge. The binary (`main.rs` + `cli/`) only parses and dispatches; all behaviour lives in the library so embedders and tests drive the same code paths.

## Rejected alternatives

- Workspace of per-subsystem crates (rejected: no independent versioning consumers; import churn).
- Logic in the binary with library tests shelling out (rejected: subprocess-only testing cannot observe counters, drain, or eviction).

## Consequences

Visibility discipline carries the boundary weight (`pub(crate)` by default; `lib.rs` re-exports are the public API). Traits are rare by design — one today (`PercentileExt`) — because zero-mock testing forbids test-only trait impls; a trait must earn a second production implementation.
