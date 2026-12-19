# Architecture Spec — RuStress

## Intent and scope

RuStress is one crate publishing a library (`rustress`) and a binary (`rustress`). The binary is a thin shell; the library is the product. This spec fixes module shape, dependency direction, and cross-seam contracts. Per-seam behaviour lives in the seam specs.

Out of scope: sandbox resource ceilings, flag renames, thresholds, and machine-readable summary mode. Those are future work governed by ADRs and `docs/cli-and-sandbox-spec.md`.

## User stories

- **US-A1** As a library embedder, I want one validating constructor and typed errors, so that invalid bounds cannot reach the engine.
- **US-A2** As a maintainer, I want subsystem internals private by default, so refactoring internals cannot silently break embedders.
- **US-A3** As an operator, I want the binary to be a thin shell over the library, so CLI and library behaviour cannot diverge.

## Behaviour rules

- **AR-1 (MUST)** Dependencies flow Entry → Feature → Leaf. Entry is the binary and `cli/`; features are `runner`, `tui`, `export`, `templates`; leaves are `core` and `metrics`. A leaf MUST NOT import a feature. `core` holds zero subsystem knowledge.
- **AR-2 (MUST)** `cli` is binary-only, declared in `main.rs`. It MUST NOT appear in the library root. Subsystem internals default to `pub(crate)`; a `pub` item requires a published-API reason.
- **AR-3 (MUST)** The library root facade exposes only: `Config`, `Mode`, `LoadEngine`, `RunController`, `StatsSnapshot`, `ExperimentResult`, and the typed errors in `core::error`. Embedders reach subsystems through documented modules, never through binary code.
- **AR-4 (MUST)** Library boundaries return typed `thiserror` errors. `anyhow` appears only in `cli/` and `main.rs`. Enforced mechanically by `scripts/lint-gates.sh`.
- **AR-5 (MUST)** Every bound is a named constant in `core/constants.rs`, justified by its worst case, wired in code, validated where user-configurable, and covered by a crash-safety test. An unwired constant is a defect (lint gate).
- **AR-6 (MUST)** Every cache or registry states an entry cap **and** an aggregate byte cap. Worst-case retention is the product of entries, maximum entry size, and owner-map count, stated in the constant comment.
- **AR-7 (MUST)** One canonical path per operation. A replaced interface is deleted in the same change; no fallback chains inside the crate.
- **AR-8 (MUST)** Scheduling splits by model: `runner/scheduler.rs` owns both run loops; `runner/engine.rs` owns construction and spawn helpers; `runner/executor.rs` owns per-request execution. No loop logic in `cli/` or `tui/`.
- **AR-9 (MUST)** Terminal state has exactly one owner (`tui/guard.rs`). No other module touches raw mode, alternate screen, or mouse capture.
- **AR-10 (SHOULD)** Files split by domain boundary, never by Rust construct. A file over ~600 lines carries a written justification.

## Module map and dependency direction

| Module | Role | May depend on |
|---|---|---|
| `core` | `Config`, constants, typed errors, `ExperimentResult`, `StatsSnapshot` | std, serde, thiserror only |
| `metrics` | Collector, sharded HDR histograms | `core` |
| `templates` | Eager-compiled template engine, bounded file cache | `core` |
| `runner` | Scheduling, execution, client, ramp, retention ring, controller, stats glue | `core`, `metrics`, `templates` |
| `tui` | Configurator + dashboard, `TerminalGuard` | `core`, `runner` controller/snapshot only |
| `export` | CSV/JSON/summary writers | `core`, `runner` result types |
| `dummy` | Production axum target server | axum, `core` constants |
| `cli` | Binary-only clap shell and dispatch | library root and subsystem modules |

## Cross-seam contracts

1. **Config is the only input contract.** Every bound lives in `core/constants.rs` with a `validate()` rule.
2. **Snapshot is the only output contract.** `StatsSnapshot` sources the TUI, headless summary, and `summary.json`, with `measurement_valid` computed once by its single owner. The retention ring feeds only per-request export files.
3. **Cancellation is the only stop mechanism.** A `CancellationToken` stops scheduling; admitted in-flight work drains through the barrier. Process signals translate into cancellation plus drain, never into task abandonment as the normal path.
4. **Target data is untrusted everywhere.** Bodies are streamed and capped, error keys are budgeted, template file paths are bounded by aggregate cache caps and preloaded when literal.

## Decisions

- **Single crate, domain modules.** Reason: one binary plus library, no workspace build or memory overhead. Rejected: multi-crate workspace.
- **Bounded memory is architectural.** Any design whose state grows with request count is rejected at design stage.
- **Measurement validity is architectural.** Any design that can emit latency numbers not describing the target is defective even if the code is correct.
- **Facade over modules.** Reason: embedders get validated entry points; internals stay refactorable. Rejected: exposing every subsystem type.

Decision records: `docs/adr/0001-sandbox-resource-ceiling.md`, `0002-flag-terminology.md`, `0003-bounded-memory.md`, `0004-measurement-validity.md`, `0005-single-crate-domain-modules.md`, `0006-terminal-guard-raii.md`, `0007-zero-mock-testing.md`, `0008-bounded-permit-wait.md`, `0009-tui-views-and-history-store.md`.

## Verification

- Dependency direction and terminal ownership: structural tests plus `scripts/lint-gates.sh`.
- Facade behaviour: public-API tests at the library root.
- Bounds: crash-safety tests per bound (see `testing-governance.md`).

## Open questions

- Sandbox enforcement implementation (ADR-0001, locked for 0.1.5–0.1.9 → 0.2.0 in `docs/cli-and-sandbox-spec.md`).
- Real-time steering of a running load from the TUI (currently observation only).
