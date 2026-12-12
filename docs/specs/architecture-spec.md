# Architecture Spec — RuStress 0.1.3 Phase 1 target

> **Phase 1 target (0.1.3) — source of truth.** This spec is amended from the 0.1.2 current-state description. Locked structure: keep the single crate and 8 domains; `cli` becomes binary-only (`mod cli` in `main.rs`); `lib.rs` is a narrow facade (`Config`, `Mode`, `LoadEngine`, `RunController`, `StatsSnapshot`, typed errors from new `core/error.rs`); internals default `pub(crate)`; target additions are `core/error.rs`, `runner/scheduler.rs` (open/closed split), authoritative `core/snapshot.rs` with `measurement_valid`. Sections below that describe 0.1.2 traps (zeroing collector snapshot, `pub mod cli`, unwired constants) are defect descriptions tickets must remove, not accepted design.

- **Status:** Phase 1 target contract (2026-12-12 retro). Spec is the source of truth; seam specs hold per-seam detail.
- **Seam specs:** `core-config-spec.md`, `runner-scheduling-spec.md`, `metrics-telemetry-spec.md`, `templates-spec.md`, `cli-spec.md`, `tui-spec.md`, `export-dummy-spec.md`.
- **Decisions:** `docs/adr/0.1.2-adr-*.md` plus ADR-0001 amendment (cgroup v2). Phase 2 future work: ADR-0001/0002 + `docs/future/cli-and-sandbox-spec.md`.

## 1. Intent and scope

RuStress is one crate publishing a library (`rustress`) and a binary (`rustress`). The binary is a thin shell; the library is the product. This spec fixes the module shape, dependency direction, and cross-seam contracts that the seam specs assume.

Out of scope for Phase 1 (0.1.3): sandbox enforcement, flag renames, thresholds, `--json` — all Phase 2 per `docs/future/cli-and-sandbox-spec.md`. In scope: every F-01–F-44 defect the two tech-lead reports mark Phase 1, plus the five source-review bugs (low-RPS cancellation hang, `random_line` full-file clone, unconditional `ResultLog`, per-request header re-parse, contradictory pool help/dead headless loop). Where 0.1.2 code contradicts a rule, the audit flags it and Phase 1 tickets close it; specs no longer record defects as accepted behaviour.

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

Rules: Entry (`main`, `cli`) → Feature (`runner`, `tui`, `export`, `templates`) → Leaf (`core`, `metrics`). No feature reaches into another feature's internals; the TUI talks to `RunController` and `StatsSnapshot`, never to `LoadEngine` internals. `lib.rs` re-exports only: `Config`, `Mode`, `ExperimentResult`, `StatsSnapshot`, `LoadEngine`, `RunController`, typed errors. `cli` is declared in `main.rs` only; `StatsCollector` is `pub(crate)`; `core/error.rs` holds `thiserror` enums (`ConfigError`, `TemplateError`, `RunnerError`, `ExportError`).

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

## 6. Phase 1 structural targets (supersedes 0.1.2 tensions)

- Zero dead constants: every bound in `core/constants.rs` is wired with a `validate()` rule and a crash-safety test, or deleted (`MAX_IDLE_CONNS`, `MAX_CONNS_PER_HOST`, `DEFAULT_THINK_TIME_MS` deleted; `MAX_DRAINED_BODY_BYTES` enforced in the executor).
- No bypass APIs: `execute_str` is bounded by the compiled-template cap; collector `snapshot()` is `pub(crate)` and never zeroes run fields.
- TUI controls tell the truth or are removed (`+/-`, global `1`/`2` removed in Phase 1; real steering is Phase 2).
- Typed `thiserror` errors cross the library boundary; `anyhow` stays in `cli/` and `main.rs` only.
- Hot path: `Arc<PreparedRequest>` + `bytes::Bytes`, eager template compile, optional `ResultLog`, lock-minimal aggregation (sharded histograms / atomic status array) proven by `--release` benches.
