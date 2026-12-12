# Specifications

Behavioural contracts for RuStress. Naming: `<concept>-spec.md`, by concept (architecture, tui, cli, core-config, …); specs carry no version; release versions live in `CHANGELOG.md` and `Cargo.toml`. A spec is written before the plan (`create-spec` → `create-plan` → `create-tickets`); code that contradicts a spec is defective until the spec is amended.

## Specs (source of truth)

Each spec states the current behavioural contract in one voice. Code that contradicts a spec is defective until the spec is amended (see Spec Alignment Invariant in `AGENTS.md`). Pre-rewrite audit history is preserved in git history and `docs/work_log.md`.

| Spec | Covers |
| :--- | :--- |
| [architecture-spec.md](architecture-spec.md) | Module map, dependency flow, runtime flow, cross-seam contracts |
| [core-config-spec.md](core-config-spec.md) | `Config`, named constants, `validate()`, serde shape |
| [runner-scheduling-spec.md](runner-scheduling-spec.md) | Engine, executor, client, ramp, ring, drain, saturation |
| [metrics-telemetry-spec.md](metrics-telemetry-spec.md) | Collector, histograms, percentiles, snapshot, validity |
| [templates-spec.md](templates-spec.md) | Template engine, directives, file cache, lazy compilation |
| [cli-spec.md](cli-spec.md) | Flags, precedence, dispatch, exit paths (`0/1/2/130`), headless output |
| [tui-spec.md](tui-spec.md) | TerminalGuard, form, dashboard, keys, redraw, drain on quit |
| [export-dummy-spec.md](export-dummy-spec.md) | CSV/JSON/summary writers, dummy routes, public library surface |

## Future work (not specs of current code)

Phase 2 feature documents (sandbox ceiling, flag renames, thresholds, `--json`) live in `docs/`, never here. `docs/specs/` holds only current contracts. The future spec governs Phase 2 work; its `RLIMIT_AS` row is superseded by the ADR-0001 amendment (cgroup v2 primary).
