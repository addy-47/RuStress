# Specifications

Behavioural contracts for RuStress. Naming: `<concept>-spec.md`, by concept (architecture, tui, cli, core-config, …); release versions live in `CHANGELOG.md` and `Cargo.toml`. A spec is written before the plan (`create-spec` → `create-plan` → `create-tickets`); code that contradicts a spec is defective until the spec is amended.

## Specs (Source of Truth)

Each spec states the active **0.1.3 baseline** contract and marks locked **0.2.0 target** additions (scheduled for 0.1.5–0.1.9) explicitly so there is no ambiguity between shipped code and upcoming contract.

| Spec | Covers | Status |
| :--- | :--- | :--- |
| [architecture-spec.md](architecture-spec.md) | Module map, dependency flow, runtime flow, cross-seam contracts | Active |
| [core-config-spec.md](core-config-spec.md) | `Config`, named constants, `validate()`, serde shape, env tier & `origin` plan | Active + 0.2.0 planned |
| [runner-scheduling-spec.md](runner-scheduling-spec.md) | Engine, executor, client, TLS default, ramp/stages, lazy capture, `Notify` drain | Active + 0.2.0 planned |
| [metrics-telemetry-spec.md](metrics-telemetry-spec.md) | Collector, `service_time` + `latency` histograms, `p99.9`/`min`, validity | Active + 0.2.0 planned |
| [templates-spec.md](templates-spec.md) | Template engine, directives, file cache, lazy compilation | Active |
| [cli-spec.md](cli-spec.md) | Flags, aliases, precedence, `--threshold`, `--json`, TLS, sandbox, exit codes | Active + 0.2.0 planned |
| [tui-spec.md](tui-spec.md) | `TerminalGuard`, 3 views, Quick Guide modal, history store, themes, keys | Active + 0.2.0 planned |
| [export-dummy-spec.md](export-dummy-spec.md) | `_summary.json` v1→v2, CSV v2 hygiene, `origin` plan, dummy routes | Active + 0.2.0 planned |

## Supporting Contracts & Decisions

- [`../../DESIGN.md`](../../DESIGN.md) — TUI theme token contract (`rustress`, `rustress-light`, `terminal`, `mono`), WCAG AA >= 4.5:1 checks, branding, typography.
- [`../cli-and-sandbox-spec.md`](../cli-and-sandbox-spec.md) — Consolidated 0.2.0 contract for CLI terminology, native OS sandbox, thresholds, TLS, and `--json`.
- [`../adr/`](../adr/) — Architecture Decision Records (`0001`–`0009`).
