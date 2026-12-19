# AGENTS.md — RuStress Workspace Rules

> **Context Router:** Keep this file under 90 lines. It loads every turn; detail lives in `PRODUCT.md`, `docs/`, `docs/adr/`, `.agents/rules/`.

## 0. Read Sets by Role (the only read gate)

Your read set is fixed by your role. Nothing else is required, and nothing outside the set may be read to fill a gap — report the gap instead.

| Role | Reads | Never reads |
|---|---|---|
| System architect | Role file + the task's boundary SPEC + the ADR(s) in that SPEC's header table + that boundary's RULES + `PRODUCT.md`. Sole writer of SPECs and ADRs. | — |
| Backend engineer | Role file + ticket (boundary + acceptance criteria) + that boundary's RULES | SPECs, ADRs, `PRODUCT.md` |
| Reviewer mode (backend + `review` skill) | Backend read set + the one SPEC section named in the ticket, read-only | SPECs/ADRs beyond the named section |
| Test engineer | Role file + ticket + Testing section of that boundary's RULES | SPECs, ADRs, `PRODUCT.md` |
| QA engineer | Role file + ticket + evidence package | SPECs, ADRs, `PRODUCT.md` |

Entry path for the architect and reviewer only: **role → SPEC → ADR**. Every SPEC's header table lists its governing ADRs; every ADR header names its boundary and SPEC.

No fixed agent sequence exists in this repo. The user directs orchestration per task, using the `orchestrate` skill when subagents are needed.

## 1. Grounding & Session Continuity

- **`PRODUCT.md` is architect/reviewer reading.** It sets Maturity Tier `Production`, Codebase Mode `Existing Codebase`, CUJs 1–4, non-goals. Implementer roles do not read it; the ticket carries what they need.
- **Post-task + retro hook:** after any implementation/test batch, append one entry to `docs/work_log.md` (what changed, exact verification command + result) and **commit per completed layer/boundary** (never leave multi-layer work uncommitted); open items go in `docs/backlog.md`, never the log; every BLOCKER/user-reported defect becomes a failing test, a `lint-gates.sh` gate, or a waiver line — no silent fixes (incl. visual defects; `docs/tui/RULES.md` visual gate). User questions are logged and answered one line each before action when the user says "answer first".

## 2. Boundaries

Four boundaries. Each has exactly two docs: `SPEC.md` (contract; architect write, reviewer read-only) and `RULES.md` (invariants; the implementer read set).

| Boundary | Code | SPEC | RULES |
|---|---|---|---|
| Engine (shared) | `src/core/`, `src/metrics/`, `src/runner/`, `src/templates/`, `src/dummy/` | `docs/engine/SPEC.md` | `docs/engine/RULES.md` |
| CLI / headless | `src/cli/`, `src/main.rs`, `src/export/`, `src/history/` | `docs/cli/SPEC.md` | `docs/cli/RULES.md` |
| TUI | `src/tui/` | `docs/tui/SPEC.md` | `docs/tui/RULES.md` |
| Eval | `benches/eval/`, `docs/eval/` (report is generated output) | `docs/eval/SPEC.md` | `docs/eval/RULES.md` |

| Path | Note |
| :--- | :--- |
| `docs/adr/` | Decision records, tagged by boundary. Architect write; reviewer read-only via SPEC header. New behaviour needs an ADR first. |
| `PRODUCT.md` | Living brief: tier, CUJs, 0.x rename policy (ADR-0002). Architect/reviewer reading only. |
| `docs/work_log.md` / `docs/backlog.md` | Append-only ledger / open items. History, not contract. |
| `.agents/rules/` | Four roles: system-architect, backend-engineer (incl. Reviewer mode), test-engineer, qa-engineer. |
| `docs/skills/rustress/SKILL.md` | Canonical **consumer** skill for agents in *other* codebases (§7). Cargo `exclude` keeps it out of the crate. |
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

Exit 137/143 from the wrapper = memory failsafe firing, not a bug. Lower jobs, never remove the cap. Memory regression tests stay `#[ignore]`d locally (testing governance in `docs/engine/RULES.md`) — do not re-enable them.

## 4. Skill Routing

| Activity | Skill(s) |
| :--- | :--- |
| Alignment | `shape-first`, `grill-me` |
| Architecture / new module or API | `architect`, `create-spec`, `create-plan` |
| Code changes (any boundary) | `implement` |
| Tests / benchmarks | `create-test`, `qa`, `mutate` |
| Eval harness / reports | `create-eval`, `create-test`, `qa` |
| Review / debug | `review`, `rca` |

## 5. Invariants live in the RULES files

Bounded memory, terminal safety, and measurement validity are owned by the boundary RULES files listed in §2 — stated once, there. This file does not restate them. Host quirk: local `matchit-0.7.3` uses `:name` routes, axum `{param}` 404s — re-verify cache before debugging routes.

## 6. Spec Alignment

> 🛑 **Spec Alignment Invariant:** SPECs are the source of truth; code that contradicts a SPEC is defective until the SPEC is amended.
> 1. **Divergence / additions:** only the system architect amends a SPEC or ADR, before the dependent code. Other roles stop and report the divergence in the ticket; they never edit SPECs/ADRs and never read them outside Reviewer mode.
> 2. **Legacy code:** if existing code implements behaviour not captured in the SPEC — the architect confirms with the user before pruning the code or updating the SPEC.

## 7. Skill Sync (consumer skill, not a project skill)

The `rustress` skill (`docs/skills/rustress/SKILL.md`) teaches agents in **other** codebases to load-test with this tool. It is not used to develop RuStress itself, so it lives outside `.agents/`; consumers install it into their harness global skills dir (symlink or copy).

- **Sync trigger:** a version **publishes to crates.io** — never a local `Cargo.toml` bump. The skill describes the *released* binary only (`cargo install rustress` on machines without this tree): update version, flags (from the published binary's `--help`, never memory/in-tree build), exit codes, theme/view facts in the release change. No source-build instructions, local paths, or repo wrappers; unreleased flags never appear.
- **One source:** `docs/skills/rustress/SKILL.md` in this repo is canonical. `~/projects/ai-duct-tape/skills/verification/rustress`, `~/.config/opencode/skills/rustress`, `~/.gemini/config/skills/rustress`, and `~/.agents/skills/rustress` are symlinks to it on this machine — never independent copies (the stale 0.1.2 ai-duct-tape copy silently shadowed the repo copy; retro finding).
- **Completion criterion:** the *published* binary's `--version` matches SKILL.md, every flag named in SKILL.md appears in that binary's `--help`, and all four symlink paths resolve to the canonical file.
