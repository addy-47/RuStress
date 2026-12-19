# AGENTS.md — RuStress Workspace Rules

> **Context Router:** Keep this file under 90 lines. It loads every turn; detail lives in `PRODUCT.md`, `.agents/rules/`, `docs/adr/`, `docs/specs/`.

## 0. Mandatory Pre-Flight Read Gate

Before editing code, drafting tickets, or proposing design changes, **MUST** read: (1) `PRODUCT.md`, (2) the matching `.agents/rules/*.md` from §4, (3) the owning `docs/specs/*.md`, (4) any referenced `docs/adr/*.md`. State the exact files read at the top of your plan/brief. If a required doc was not read, stop.

## 1. Grounding & Session Continuity

- **Read `PRODUCT.md` first.** Maturity Tier `Production`, Codebase Mode `Existing Codebase`, CUJs 1–4, non-goals. This file replaces the pre-calibration 151-line changelog version (2026-12-12); history lives in `docs/work_log.md` — several older entries there are stale, verify against source.
- **Post-task + retro hook:** after any implementation/test batch, append one entry to `docs/work_log.md` (what changed, exact verification command + result); open items go in `docs/backlog.md`, never the log; every BLOCKER/user-reported defect becomes a failing test, a `lint-gates.sh` gate, or a waiver line — no silent fixes (incl. visual defects; `cli-and-tui.md` §7). User questions are logged and answered one line each before action when the user says "answer first".

## 2. Key Paths & Boundaries

| Path | Ownership & Invariants |
| :--- | :--- |
| `PRODUCT.md` | Living brief: tier, CUJs, 0.x rename policy (ADR-0002) |
| `docs/adr/` | Decisions. 0001 sandbox, 0002 flag terminology. New behaviour needs an ADR first. |
| `docs/specs/` | Behavioural contracts. Specs are the source of truth. Code conforms to specs. |
| `docs/work_log.md` | Append-only session ledger (history only — no open items) |
| `docs/backlog.md` | All open decisions, future work, follow-ups, unverified claims |
| `.agents/rules/` | Calibrated invariants (index: `rules/README.md`). Load matching file before acting. |
| `.agents/roles/` | Role ownership. |
| `docs/skills/rustress/SKILL.md` | Canonical **consumer** skill for agents in *other* codebases (not a project skill; §7). Cargo `exclude` keeps it out of the crate. Global harness copies are symlinks to it. |
| `src/templates/`, `src/export/`, `src/history/` | Template engine · CSV/JSON/summary writers · bounded local run-history store (ADR-0009). |
| `benches/eval/` | Layer-2 eval harness: oracle target, competitor adapters, deterministic graders. Governance: `testing-governance.md` §7. |
| `docs/eval/` | Eval card, shape, and generated reports. Claims here are regenerated from `benches/eval/` runs or tagged unverified — never hand-edited into truth. |
| `src/core/` | Leaf: `Config`, constants, `ExperimentResult`, `StatsSnapshot`. No subsystem knowledge. |
| `src/metrics/` | O(1) counters + HDR histograms. Bounded key spaces only. |
| `src/runner/` | **Hot path.** Decide once at construction; permit before spawn. |
| `src/tui/` | All terminal takeover behind `TerminalGuard` only. |
| `src/dummy/` | Production axum target. Tests stand it up for real; never mock. |
| `src/cli/` | Thin clap shell over the library. |
| `scripts/safe-cargo.sh` | **Mandatory** for every cargo call (cgroup `MemoryMax` 6G; jobs pinned 2). |

## 3. Canonical Verification Gates

Sequential only, never concurrent; benchmarks/perf always `--release`:

```bash
./scripts/lint-gates.sh
./scripts/safe-cargo.sh fmt --check
./scripts/safe-cargo.sh clippy --all-targets -- -D warnings
./scripts/safe-cargo.sh test --all-targets
./scripts/safe-cargo.sh test --doc
./scripts/safe-cargo.sh build --examples
# before publishing: ./scripts/safe-cargo.sh doc --no-deps must be warning-free
```

`make check` runs the full local set, including `doc`, `build --examples`, and the eval-grader tests (`tests/eval_grader_test.rs`).

Exit 137/143 from the wrapper = memory failsafe firing, not a bug. Lower jobs, never remove the cap. Memory regression tests stay `#[ignore]`d locally (`testing-governance.md` §3) — do not re-enable them.

## 4. Rule & Skill Routing

| Activity | Required Rule (`.agents/rules/`) | Primary Skill(s) |
| :--- | :--- | :--- |
| Alignment | `PRODUCT.md` | `shape-first`, `grill-me` |
| Architecture / new module or API | `architecture-invariants.md`, `backend-contracts.md` | `architect`, `create-spec`, `create-plan` |
| Load semantics, flags, reports | `load-testing-domain.md`, `backend-contracts.md` | `implement` |
| CLI / TUI work | `cli-and-tui.md` | `implement` |
| Metrics / export | `telemetry-seams.md` | `implement` |
| Build, CI, sandbox, secrets | `infra-and-security.md` | `implement` |
| Rust code (any) | `stack-conventions.md` + matching role in `.agents/roles/` | `implement` |
| Tests / benchmarks | `testing-governance.md` | `create-test`, `qa`, `mutate` |
| Eval harness / reports (`benches/eval/`, `docs/eval/`) | `testing-governance.md` §7 | `create-eval`, `create-test`, `qa` |
| Review / debug | Matching rule above | `review`, `rca` |
| Running the tool itself | — | `rustress` skill |

## 5. Project-Specific Invariants & Gotchas (detail owned by `.agents/rules/` — pointers only)

- **P0s:** bounded memory (constant + `validate()` + crash test; state worst-case RSS at 1M requests) → `architecture-invariants.md` §3/§6, ADR-0003 · terminal safety (guard-only takeover, `Drop` teardown, no `panic = "abort"`) → `cli-and-tui.md` §5, ADR-0006 · measurement validity (drop-never-queue past ADR-0008's 100 ms park; `service_time` ≠ `latency`; stream-counted bytes) → `telemetry-seams.md`, ADR-0004/0008.
- **Sandbox/host/testing:** sandbox shipped 0.2.0 (child worker only, never the terminal process; no `RLIMIT_RSS`/`RLIMIT_AS`) → ADR-0001 · host quirk: local `matchit-0.7.3` uses `:name` routes, axum `{param}` 404s — re-verify cache before debugging routes · zero mocks, real sockets/tempfiles → `testing-governance.md`.
- **Workflow:** test-first per ticket (Test → Backend → Reviewer → Architect; QA = release gate); one commit per ticket; parallel subagents disjoint files only, briefs list struct-literal consumers + forbidden files; post-bump palette/behaviour changes need an ADR note first. Specs are source of truth (mismatch = code defect until an ADR changes the spec). Mechanical gates → `stack-conventions.md` §5 (`scripts/lint-gates.sh`).

## 6. Spec Alignment

> 🛑 **Spec Alignment Invariant:** Every agent must adhere strictly to the approved specifications.
> 1. **Divergence / Additions:** If behavior, commands, or schemas diverge from or are absent from the relevant spec — STOP and ask for approval. If approved, update the spec FIRST (following `/create-spec`), then write code. Specs must never quietly drift from code.
> 2. **Legacy Code:** If existing code implements behavior not captured in the spec — confirm with the user before pruning the code or updating the spec.

## 7. Skill Sync (consumer skill, not a project skill)

The `rustress` skill (`docs/skills/rustress/SKILL.md`) teaches agents in **other** codebases to load-test with this tool. It is not used to develop RuStress itself, so it lives outside `.agents/`; consumers install it into their harness global skills dir (symlink or copy).

- **Sync trigger:** a version **publishes to crates.io** — never a local `Cargo.toml` bump. The skill describes the *released* binary only (`cargo install rustress` on machines without this tree): update version, flags (from the published binary's `--help`, never memory/in-tree build), exit codes, theme/view facts in the release change. No source-build instructions, local paths, or repo wrappers; unreleased flags never appear.
- **One source:** `docs/skills/rustress/SKILL.md` in this repo is canonical. `~/projects/ai-duct-tape/skills/verification/rustress`, `~/.config/opencode/skills/rustress`, `~/.gemini/config/skills/rustress`, and `~/.agents/skills/rustress` are symlinks to it on this machine — never independent copies (the stale 0.1.2 ai-duct-tape copy silently shadowed the repo copy; retro finding).
- **Completion criterion:** the *published* binary's `--version` matches SKILL.md, every flag named in SKILL.md appears in that binary's `--help`, and all four symlink paths resolve to the canonical file.
