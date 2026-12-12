# Architecture Spec — RuStress 0.1.2 (current-state)

- **Status:** Accepted as-is description of the 0.1.2 codebase (2026-12-12). Code is the source of truth; seam specs hold the detail.
- **Seam specs:** `core-config-spec.md`, `runner-scheduling-spec.md`, `metrics-telemetry-spec.md`, `templates-spec.md`, `cli-spec.md`, `tui-spec.md`, `export-dummy-spec.md`.
- **Decisions:** `docs/adr/0.1.2-adr-*.md`. Future work: ADR-0001/0002 + `cli-and-sandbox-spec.md`.

## 1. Intent and scope

RuStress is one crate publishing a library (`rustress`) and a binary (`rustress`). The binary is a thin shell; the library is the product. This spec fixes the module shape, dependency direction, and cross-seam contracts that the seam specs assume.

Out of scope: any 0.1.3 behaviour (sandbox, renames, thresholds). Where 0.1.2 code contradicts a rule in `.agents/rules/`, the seam spec records the code and the audit report (`docs/0.1.2-spec-vs-rules-audit.md`) flags it.

## 2. Module map and dependency direction

```text
main.rs ──► cli/ (args, commands) ──► runner/ ──► templates/
                │                        │  └────► metrics/ ──► core/
                ├─► tui/ (via controller)│         ▲
                └─► export/ ◄────────────┘  runner/stats.rs
dummy/ (standalone axum target; used by tests and the `dummy` subcommand)
core/  = leaf. Imports nothing from other crate modules except its own files.
```

| Module | Role | May depend on |
|---|---|---|
| `core` | `Config`, `Mode`, named constants, `ExperimentResult`, `StatsSnapshot` | std, serde, indexmap only |
| `metrics` | `StatsCollector`, HDR histogram, `PercentileExt` | `core` types |
| `templates` | minijinja engine, bounded file cache | `core` constants |
| `runner` | scheduling, execution, client, ramp, ring, controller, stats glue | `core`, `metrics`, `templates` |
| `tui` | configurator + dashboard, `TerminalGuard` | `core`, `runner` (controller + snapshot), never executor internals |
| `export` | CSV/JSON/summary writers | `core`, `runner::result_log` |
| `dummy` | production axum target server | axum, `core` constants |
| `cli` | clap parsing, dispatch, headless/report/dummy/tui modes | all of the above (entry layer) |

Rules: Entry (`main`, `cli`) → Feature (`runner`, `tui`, `export`, `templates`) → Leaf (`core`, `metrics`). No feature reaches into another feature's internals; the TUI talks to `RunController` and `StatsSnapshot`, never to `LoadEngine` internals. `lib.rs` re-exports only: `Config`, `Mode`, `ExperimentResult`, `StatsSnapshot`, `LoadEngine`.

## 3. Runtime flow (both run modes)

```text
Cli::parse ─► into_config (CLI over TOML over defaults; process::exit(2) on bad config file/cookie)
  ├─ dummy subcommand ─► DummyServer::run
  ├─ report subcommand ─► export readers
  ├─ url empty + no command ─► tui_mode ─► RunController ─► LoadEngine ─► TerminalGuard + ratatui loop
  └─ otherwise ─► headless ─► LoadEngine::new (validate) ─► run ─► summary ─► export files
```

Engine flow: `LoadEngine::new` validates and pre-builds client + `PreparedRequest` + `TemplateEngine`. Open loop ticks on wall-clock and dispatches through a `try_acquire_owned` semaphore *before* spawn; saturated dispatches increment `dropped_scheduled`. Closed loop spawns `num_users` workers (semaphore unused). Each request: build (clone `PreparedRequest`, render templates if templated) → execute (stream body, count bytes, cap capture) → `StatsCollector::add` + ring push → snapshot frames on a bounded channel (newest wins). End of schedule: drain barrier waits for admitted in-flight work (30s grace), then summaries read `StatsSnapshot` counters directly.

## 4. Cross-seam contracts

1. **Config is the only input contract.** Every bound lives in `core/constants.rs` with a `validate()` rule (observed exceptions: audit F-04, F-07).
2. **Snapshot is the only output contract.** `StatsSnapshot` fields source the TUI, the headless summary, and `summary.json`. The retention ring feeds only per-request export files. (Observed trap: direct `StatsCollector::snapshot` zeroes run fields — audit F-09.)
3. **Cancellation is the only stop mechanism.** `CancellationToken` checked at loop boundaries; TUI quit cancels then drains before teardown.
4. **Target data is untrusted everywhere.** Bodies streamed/capped, error keys bounded, template paths unconfined (observed — audit F-08).
5. **Terminal state has exactly one owner.** `TerminalGuard` in `tui/guard.rs`; no other module touches raw mode/alternate screen/mouse capture (structural test enforces).

## 5. Decisions embodied (see ADRs)

Single-crate domain modules (ADR `0.1.2-adr-single-crate-domain-modules`); bounded memory by construction (ADR `0.1.2-adr-bounded-memory`); measurement validity over apparent success (ADR `0.1.2-adr-measurement-validity`); RAII terminal guard (ADR `0.1.2-adr-terminal-guard-raii`); zero-mock testing against the real dummy server (ADR `0.1.2-adr-zero-mock-testing`).

## 6. Known structural tensions (detail in audit report)

- Bounds declared but not wired (`MAX_IDLE_CONNS`, `MAX_CONNS_PER_HOST`, `MAX_DRAINED_BODY_BYTES`, `DEFAULT_THINK_TIME_MS`).
- One public API (`execute_str`, collector `snapshot`) can bypass the bounded/authoritative paths the engine uses.
- The TUI observes the engine (`RunController`) but cannot steer it (`+/-` is display-only); the headless path can steer nothing at runtime either.
- Error typing is aspirational: `anyhow`/`String`/`Vec<String>` cross the library boundary today.
