---
description: RuStress Rust stack conventions — edition/MSRV, traits, clippy/rustfmt gates, hot-path rules, banned antipatterns. Only conventions not fully enforced by tooling belong here. Read before writing Rust in src/, tests/, benches/, or examples/.
---

# RuStress — Rust Stack Conventions

Ground truth: Rust **edition 2024, MSRV 1.88** (`Cargo.toml`, `rust-toolchain.toml`), `rustfmt.toml`, single crate (lib + bin). Verified 2026-12-12. Do not raise MSRV or job counts casually (`infra-and-security.md` §1).

## 1. Verification gates (all four, sequential, via safe-cargo)

```bash
./scripts/safe-cargo.sh fmt --check
./scripts/safe-cargo.sh clippy --all-targets -- -D warnings
./scripts/safe-cargo.sh test --all-targets
./scripts/safe-cargo.sh test --doc
```

Plus `cargo doc --no-deps` warning-free before publishing. **Zero `#[allow(...)]` suppressions** — fix the lint, don't silence it. Zero warnings left unreviewed.

## 2. Traits and types

- Traits are defined at the **consumer** and exist only for real substitutability: today exactly one (`metrics::PercentileExt` over the histogram). A trait whose only second impl would be a test mock is banned (`testing-governance.md` §1).
- Prefer concrete structs + free pure functions (`runner/ramp.rs`) for testable logic. Newtype/validated construction at boundaries (URL scheme, header names, cookie pairs) over raw `String` plumbing.
- Derives by need: `Debug` everywhere; `Clone` on a per-request type is a cost decision — justify it. Failures are `thiserror` enums in the library, `anyhow` only in `cli/`.

## 3. Hot path (per-request rules)

Decide once at construction (`PreparedRequest::new`): method parsing, header validation/lowercasing, `content-type` detection, `@file` loading, template **compilation**. Per request: render, never recompile — no `minijinja::Environment::new()` per request (known P3 gap, bench keeps its ceiling honest about it).

- Banned in the executor: `Response::bytes()`/`text()` (stream with `chunk()`), `content_length()` for byte counts, `to_lowercase()`/`format!` unless the value is genuinely per-request-unique.
- Semaphore permit acquired **before** `tokio::spawn`. Blocking work via `spawn_blocking`, never on a runtime worker. `parking_lot` locks: small state only, never across `.await`, no nesting in the hot path.

## 4. Banned antipatterns (from the retired backend-style-guide, still law)

- Unbounded collection keyed/grown by request count or target-supplied text; unbounded channel on a per-request path.
- `panic = "abort"` in any profile (breaks terminal `Drop` restore).
- Silent fallbacks: invalid method→GET, dropped malformed header, swallowed errors (`let _ =`), config-file erasure by unconditional `Option` assignment.
- Step-comment sequences, toggle functions, >5 positional args where a struct carries the value (`StatsCollector::add` takes one `ExperimentResult`).
- File named after its parent module; catch-all modules (`utils`, `models`, `helpers`).
- `unsafe` outside `tui/guard.rs` without an ADR; `println!` diagnostics in library code (use `tracing`).

## 5. File grammar

`use` (std → external → `crate::` → `super::`) → constants → types → `impl` → helpers → `#[cfg(test)] mod tests`. One responsibility per file; >~600 lines needs justification. Tests/benches/examples carry the standard header block (filename, category, component, prerequisites, exact execution command) — see any file in `tests/`.
