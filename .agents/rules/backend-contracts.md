---
description: Library, CLI, config-file, and report contracts for RuStress (a Rust client, not a web API). Overrides generic upstream backend-contracts API-envelope rules. Read before changing public API, Config serde shape, exit codes, or report formats.
---

# RuStress — Backend (Library) Contracts

Upstream `backend-contracts.md` assumes a server: versioned `/api/<service>/v1` routes, JSON response envelopes, middleware pipelines, pagination, ORM transactions. **None of that applies here.** RuStress is an HTTP *client* (load generator) plus a dummy target server. This file is the calibrated replacement; where upstream clauses conflict with this file, this file wins.

## 1. Public library contract

- The crate publishes `rustress::` (lib) + `rustress` (bin). Public surface = `src/lib.rs` re-exports (`Config`, `Mode`, `ExperimentResult`, `StatsSnapshot`, `LoadEngine`) plus documented subsystem modules.
- Constructors validate: `LoadEngine::new` runs `Config::validate`. Library embedders must not be able to bypass bounds. `Config::default()` stays valid-or-rejected at construction; `total_duration()` uses checked or saturating arithmetic, never bare `+` on untrusted `u64`.
- Errors are typed (`thiserror`) at the library boundary; `anyhow` context is CLI-layer only. No `.unwrap()`/`.expect()` in production paths except invariants enforced at construction from compile-time constants. No `let _ = fallible()`.

## 2. Config contract

- `Config` is the wire shape for TOML config files (serde) with `#[serde(deny_unknown_fields)]`. A typo key fails loudly; silent defaults are a defect. Field renames/removals need `#[serde(alias)]` and a changelog entry — user config files are a persisted contract.
- Precedence: CLI > env > config file > defaults (`cli-and-tui.md` §3). A named-but-unreadable config file is a hard error, never silent defaults.
- Every bounds-bearing field has a named constant, a justified value, and a `validate()` rule (`architecture-invariants.md` §3).
- **Static-input validation is owned by `Config::validate()` (0.1.3 retro).** Header names/values, HTTP method tokens, and cookie syntax are *static* inputs: they are fully knowable before any worker spawns. `validate()` rejects them (library embedders get the same rejection as CLI users), `main.rs` maps `RunnerError::Config` → exit `2`, and the CLI parser's `CliError` path also exits `2` without echoing the raw value. A static-input defect reaching per-request rendering — or exiting `1` as a runtime failure — is a contract breach. Parse errors name the flag and the reason, never the credential (see `infra-and-security.md` §4; mechanical gate in `lint-gates.sh`).

## 3. Report contract

- Outputs: `<prefix>_<timestamp>.csv` (sample window from the bounded ring), `.json`, and `_summary.json` (authoritative `StatsSnapshot` counters + `dropped_scheduled`, `results_evicted_from_ring`, `measurement_valid`, `schema_version: 1`, bytes, means, status and error breakdowns). `measurement_valid` lives on `StatsSnapshot`; exporters read it, never recompute it.
- Totals come from counters, never from the ring (`telemetry-seams.md` §1). Schema changes are versioned and announced; adding fields is compatible, renaming/removing is breaking.

## 4. Dummy server contract

`src/dummy/` is production code: a real axum server tests stand up on real sockets. Routes: `/fast`, `/medium`, `/slow`, `/spike`, `/error`, `/big`, `/big-ok`, `/sized?bytes=N` (query parameter, not path — host `matchit` cache quirk, see `docs/work_log.md`). `/random` does not exist; remove it from docs on sight. Dummy binds loopback by default; a non-loopback bind needs an explicit opt-in flag. Missing fixture behaviour ⇒ add a real route, never a mock (`testing-governance.md`).

## 5. Breaking changes

Pre-1.0 semver: breaking public-API or flag changes are allowed in a minor bump **only** with visible aliases kept at least one minor release, a deprecation note in `--help`, a changelog entry, and an ADR (ADR-0002 rule — every rename, not only architectural ones). Silent contract changes are banned regardless of version. A contract change propagates in the same change to: TUI, exporters, `tests/`, examples, README flag table.
