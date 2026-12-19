# Rules

Stable, RuStress-calibrated contracts for agents. Load only the files that match the task. Every file here was rewritten fresh during the 2026-12-12 ai-duct-tape calibration — generic upstream text survives only where it matches this codebase. Hardened 2026-12-12 (Phase 1 retro) against the Phase 1 audit findings (F-01–F-44, recorded in `docs/work_log.md`) and the tech-lead source review: aggregate-byte bounds, mechanical grep gates (`stack-conventions.md` §5), signal-path P0, snapshot single-owner, `measurement_valid` on the snapshot, dead-constant ban, test-first pipeline (`testing-governance.md` §6).

## Rule Index

| Rule | Load when | Core focus |
| --- | --- | --- |
| [architecture-invariants.md](architecture-invariants.md) | Creating/restructuring modules, public API | Entry→Feature→Leaf flow, facades, consumer traits, constant hierarchy |
| [load-testing-domain.md](load-testing-domain.md) | Adding flags, modes, ramps, thresholds, report fields | Open/closed models, coordinated omission, test types, 0.1.3 rename map |
| [backend-contracts.md](backend-contracts.md) | Changing lib API, Config serde, reports, exit codes | Rust client contracts (overrides generic web-API rules) |
| [cli-and-tui.md](cli-and-tui.md) | Touching CLI parsing, subcommands, TUI screens | Stream separation, config precedence, TerminalGuard, CI mode |
| [telemetry-seams.md](telemetry-seams.md) | Touching metrics, stats, TUI data, exporters | Snapshot authority, validity signalling, honest accounting |
| [infra-and-security.md](infra-and-security.md) | Build scripts, CI, sandbox, target data, secrets | safe-cargo, hostile-target model, ADR-0001 sandbox |
| [testing-governance.md](testing-governance.md) | Writing/running tests or benchmarks | Zero mocks, crash-safety tests, mutation lifecycle |
| [stack-conventions.md](stack-conventions.md) | Writing Rust anywhere | MSRV 1.88, clippy `-D warnings`, hot path, banned antipatterns |

Roles live in `../roles/`; the canonical consumer `rustress` skill lives at `docs/skills/rustress/` in the repo root (source of truth for agents in *other* codebases load-testing with this tool; global harness copies are symlinks to it — see `AGENTS.md` §7). It is not a project skill. Rules define invariants. Skills define procedure. Roles define ownership.
