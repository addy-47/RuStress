# Specifications

Behavioural contracts for RuStress. Naming: `<concept>-spec.md`, by concept (architecture, tui, cli, core-config, …); the version a spec describes lives in its header, not its filename. A spec is written before the plan (`create-spec` → `create-plan` → `create-tickets`); code that contradicts a spec is defective until the spec is amended.

## Current-state specs (describe 0.1.2 code, code as SSOT)

| Spec | Covers |
| :--- | :--- |
| [architecture-spec.md](architecture-spec.md) | Module map, dependency flow, runtime flow, cross-seam contracts |
| [core-config-spec.md](core-config-spec.md) | `Config`, named constants, `validate()`, serde shape |
| [runner-scheduling-spec.md](runner-scheduling-spec.md) | Engine, executor, client, ramp, ring, drain, saturation |
| [metrics-telemetry-spec.md](metrics-telemetry-spec.md) | Collector, histograms, percentiles, snapshot, validity |
| [templates-spec.md](templates-spec.md) | Template engine, directives, file cache, lazy compilation |
| [cli-spec.md](cli-spec.md) | Flags, precedence as implemented, dispatch, exit paths, headless output |
| [tui-spec.md](tui-spec.md) | TerminalGuard, form, dashboard, keys, redraw, drain on quit |
| [export-dummy-spec.md](export-dummy-spec.md) | CSV/JSON/summary writers, dummy routes, public library surface |

Audit of these specs against `.agents/rules/`: [`../0.1.2-spec-vs-rules-audit.md`](../0.1.2-spec-vs-rules-audit.md) (F-01…F-44).

## Future work (not specs of current code)

Future-behaviour documents live in `docs/future/`, never here. `docs/specs/` holds only behaviour present in code.
