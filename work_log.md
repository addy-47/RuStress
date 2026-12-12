# Work Log — RuStress

Append-only session ledger (Production tier). One entry per completed batch: what changed, exact verification command + result, open blockers.

## 2026-12-12 — CI trigger narrowed to version tags only

- `.github/workflows/ci.yml`: removed `branches: [master, main]` and `pull_request` triggers. Workflow now runs only on push of a `v*` tag (test matrix + release build + memory tests + publish gate). YAML validated locally; jobs unchanged.

## 2026-12-12 — Correction: future spec moved out of docs/specs/

- Owner instruction: `docs/specs/` must contain only behaviour present in code. `cli-and-sandbox-spec.md` (unbuilt 0.1.3 behaviour: sandbox, renames, thresholds, `--json`, `NO_COLOR`) moved to `docs/future/cli-and-sandbox-spec.md`; all references updated. It is a future-work document, not a current-state spec. ADR-0001/0002 unchanged (decisions, not specs).

## 2026-12-12 — Current-state specs + ADRs + audit (0.1.2, code as SSOT)

- **Specs:** seven seam subagents authored `docs/specs/{core-config,runner-scheduling,metrics-telemetry,templates,cli,tui,export-dummy}-spec.md` (3,244 lines) from code; auditor spot-verified load-bearing claims (collector zeroed snapshot fields, nested locks, unwired pool constants, guard signal absence, 8 dummy routes, unbounded template registries, headless stdout/exit-0). Plus `architecture-spec.md` (module map, Entry→Feature→Leaf flow, cross-seam contracts).
- **ADRs (version-named):** `docs/adr/0.1.2-adr-{bounded-memory,single-crate-domain-modules,measurement-validity,terminal-guard-raii,zero-mock-testing}.md` — retroactive records of shipped decisions. Existing ADR-0001 (sandbox) / ADR-0002 (renames) remain the 0.1.3 pair.
- **Audit:** `docs/0.1.2-spec-vs-rules-audit.md` — 44 findings (F-01…F-44): 3×P0 (no signal restoration F-01; template cache 16GiB/map worst case F-02; unbounded template registries F-03), 9×P1, 25×P2, 8×P3, plus 5 stale rule-text corrections (e.g. per-request `Environment::new()` is already fixed in code; `/random` route does not exist). Zero production code changed in this batch.
- **Open blockers:** P0/P1 fixes belong to the 0.1.3 plan (spec `cli-and-sandbox-spec.md` needs a signal-handling section added for F-01, per ADR-0001 supervisor design).

## 2026-12-12 — ai-duct-tape calibration (fresh setup)

- **Installed:** Backend/Service bundle, project-level copy mode, from `addy-47/ai-duct-tape@04e0818` (upstream `cli-and-tui` rule added and pushed separately as `408e039`). Global rules merge skipped per owner decision. Manifest: `.agents/.duct-tape-manifest.json`.
- **Calibrated fresh:** `PRODUCT.md` (Production / Existing Codebase), `AGENTS.md` rewritten 151 → <100 lines (old Section 5 archived verbatim to `docs/recent_work.md`), `.agents/rules/` rewritten (8 files incl. new `load-testing-domain.md`, `stack-conventions.md`; generic web-API upstream text explicitly overridden in `backend-contracts.md`), roles moved to `.agents/roles/` (frontend role dropped), skills flattened to `.agents/skills/<skill>/` (ml skills excluded; project `rustress` skill included).
- **Domain research:** k6 open/closed models, arrival rate, VUs, thresholds, coordinated omission; wrk/hey/vegeta flag conventions; Go-style durations — recorded in `load-testing-domain.md`.
- **Decisions recorded:** ADR-0001 sandbox = OS `rlimit` on child worker under supervisor (owner pick; in-process variant rejected with evidence), ADR-0002 0.1.3 may rename flags with alias/deprecation rules. Spec: `docs/future/cli-and-sandbox-spec.md` (terminology, `--max-rss-mb` sandbox, thresholds, `--json`/`NO_COLOR`).
- **Verification:** `AGENTS.md` 66 lines, `PRODUCT.md` 57 lines; placeholder scan clean (only intentional `<N>` notation and historical names in `docs/recent_work.md`); no `src/` changes. `cargo fmt --check` clean. `./scripts/safe-cargo.sh` cannot run in this sandbox (no D-Bus for `systemd-run`), so gates ran as plain cargo with repo-pinned `jobs = 2` on a 124G host: `clippy --all-targets -- -D warnings` passed, `test --all-targets` passed, `test --doc` passed (1 passed). Pre-existing manifest warnings from the newer toolchain: redundant `homepage`; `clap_complete`, `thiserror`, `tracing-subscriber` flagged unused — candidate cleanup for 0.1.3, not fixed here (docs-only batch).
- **Open blockers:** upstream push of `408e039` initially blocked on credentials in this environment, then pushed with owner-provided token (owner advised to rotate it — it was shared in chat). 0.1.3 implementation not started; spec is draft.
