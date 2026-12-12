# Specifications

Behavioural contracts for RuStress. Naming: `<concept>-spec.md`, by concept (architecture, tui, cli, core-config, …); the version a spec describes lives in its header, not its filename. A spec is written before the plan (`create-spec` → `create-plan` → `create-tickets`); code that contradicts a spec is defective until the spec is amended.

## Phase 1 target specs (0.1.3, spec as SSOT)

Status flipped 2026-12-12 by the Phase 1 retro: these specs described 0.1.2 code (`docs/0.1.2-spec-vs-rules-audit.md`, F-01–F-44). Each seam spec now opens with a **Phase 1 target** block; where block and body conflict, the block wins and the body text is a defect ticket. Specs are the source of truth for 0.1.3 hardening; code conforms to them. When a ticket lands, its spec body sections that described the old defect are updated in the same ticket where feasible, and always before the 0.1.3 release gate.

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

Audit of these specs against `.agents/rules/`: [`../0.1.2-spec-vs-rules-audit.md`](../0.1.2-spec-vs-rules-audit.md) (F-01…F-44).

## Future work (not specs of current code)

Phase 2 feature documents (sandbox ceiling, flag renames, thresholds, `--json`) live in `docs/future/`, never here. `docs/specs/` holds the Phase 1 target contract plus the still-accurate body of each seam spec. The future spec governs post-0.1.3 work; its `RLIMIT_AS` row is superseded by the ADR-0001 amendment (cgroup v2 primary).
