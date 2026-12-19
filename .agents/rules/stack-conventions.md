---
description: RuStress Rust stack conventions — edition/MSRV, traits, clippy/rustfmt gates, hot-path rules, banned antipatterns. Only conventions not fully enforced by tooling belong here. Read before writing Rust in src/, tests/, benches/, or examples/.
---

# RuStress — Rust Stack Conventions

Ground truth: Rust **edition 2024, MSRV 1.88** (`Cargo.toml`, `rust-toolchain.toml`), `rustfmt.toml`, single crate (lib + bin). Verified 2026-12-12. Do not raise MSRV or job counts casually (`infra-and-security.md` §1).

## 1. Verification gates (canonical list: `AGENTS.md` §3 / `make check`; sequential, via safe-cargo)

```bash
./scripts/safe-cargo.sh fmt --check
./scripts/safe-cargo.sh clippy --all-targets -- -D warnings
./scripts/safe-cargo.sh test --all-targets
./scripts/safe-cargo.sh test --doc
```

Plus `cargo doc --no-deps` warning-free before publishing. **Zero `#[allow(...)]` suppressions in `src/`** — fix the lint, don't silence it (recorded exception: `benches/eval/` `too_many_arguments` allows). Zero warnings left unreviewed.

## 2. Traits and types

- Traits are defined at the **consumer** and exist only for real substitutability: today exactly one (`metrics::PercentileExt` over the histogram). A trait whose only second impl would be a test mock is banned (`testing-governance.md` §1).
- Prefer concrete structs + free pure functions (`runner/ramp.rs`) for testable logic. Newtype/validated construction at boundaries (URL scheme, header names, cookie pairs) over raw `String` plumbing.
- Derives by need: `Debug` everywhere; `Clone` on a per-request type is a cost decision — justify it. Failures are `thiserror` enums in the library, `anyhow` only in `cli/`.

## 3. Hot path (per-request rules)

Decide once at construction (`PreparedRequest::new`): method parsing, header validation/lowercasing, `content-type` detection, `@file` loading, template **compilation**. Per request: render, never recompile, never re-`preprocess`, never re-hash template text (F-28). One shared `Environment` per engine (landed); eager compile in `PreparedRequest::new` stores a lightweight compiled-template handle for O(1) lookup (Phase 1, F-08/F-28). Static headers store pre-parsed `(HeaderName, HeaderValue)` pairs; static bodies store `bytes::Bytes`; the engine holds `Arc<PreparedRequest>` — per-request work clones a refcount, never strings or vectors (F-41). Capture `Instant::now()` once per request for `latency` and `service_time` so `latency == queue_wait + service_time` holds. `ResultLog` allocates only when exporting; `--out` unset means zero ring locks on the hot path.

- Banned in the executor: `Response::bytes()`/`text()` (stream with `chunk()`), `content_length()` for byte counts, `to_lowercase()`/`format!` unless the value is genuinely per-request-unique.
- Semaphore permit acquired **before** `tokio::spawn`. Blocking work via `spawn_blocking`, never on a runtime worker. File reads happen **outside** locks: check size, read to a buffer, then take the write lock only to insert (F-08). `parking_lot` locks: small state only, never across `.await`, no nesting in the hot path — drop `status_codes`/`error_counts` guards before locking `response_samples` (F-23). Shard or batch histogram updates merged on the snapshot tick; one global histogram mutex per request is a known 50k+ RPS bottleneck.

## 4. Banned antipatterns (from the retired backend-style-guide, still law)

- Unbounded collection keyed/grown by request count or target-supplied text; unbounded channel on a per-request path.
- `panic = "abort"` in any profile (breaks terminal `Drop` restore).
- Silent fallbacks: invalid method→GET, dropped malformed header, swallowed errors (`let _ =`), config-file erasure by unconditional `Option` assignment.
- Step-comment sequences, toggle functions, >5 positional args where a struct carries the value (`StatsCollector::add` takes one `ExperimentResult`).
- File named after its parent module; catch-all modules (`utils`, `models`, `helpers`).
- `unsafe` outside `tui/guard.rs` without an ADR; `println!` diagnostics in library code (use `tracing`).

## 5. Mechanical review gates

Mechanical checks live in `scripts/lint-gates.sh` (wired into `make check` and CI), not in reviewer memory. Run it on every diff; a FAIL needs a fix or a written, ticketed exception in the script header. The script encodes the old grep table (executor `expect(`, swallowed joins, cache clones, `pub mod cli`, `anyhow` leakage, dead constants, unguarded sleeps, `content_length()`, latency mislabels) plus the 0.1.3 gates: no raw `-H`/`--cookie` interpolation in `CliError` formats (credential leak), no bare `+` on ramp stage durations, and deadline-bounded `sleep_until` calls — extend the script, never a prose checklist, when a new mechanical class appears. Each new gate is proven red-on-seeded-defect and green-on-fix in a scratch copy before it lands.

Reviewer judgment (what scripts cannot check), per `.agents/roles/reviewer.md`:
1. Bound arithmetic: plug realistic production inputs into every new cap formula (would a 5 MiB file pass? what does the constant claim vs actually retain?).
2. Cross-boundary lifecycle trace: start → steady → natural end → signal/cancel → teardown, across caller and callee.
3. Hot-path payload sweep: run the diff mentally on 64 B, 4 KB, and 8 MB responses, success and error.
4. Complexity budget: challenge any new >80-line custom parser/scanner/state machine; prefer platform features.

## 6. File grammar

`use` (std → external → `crate::` → `super::`) → constants → types → `impl` → helpers → `#[cfg(test)] mod tests`. One responsibility per file; >~600 lines needs justification. Tests/benches/examples carry the standard header block (filename, category, component, prerequisites, exact execution command) — see any file in `tests/`.
