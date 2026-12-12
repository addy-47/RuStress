---
name: setup-ai-duct-tape
description: Install and calibrate ai-duct-tape rules, roles, skills, and project templates (AGENTS.md, PRODUCT.md) into a target repository or global user harness. Runs a two-pass interactive discovery and calibration workflow (/grill-me) so installed rules adapt to the project's maturity tier (POC, MVP, Production), codebase mode (Greenfield vs. Existing), and stack. Trigger on "setup ai-duct-tape", "install duct tape", "calibrate repo rules", or "upgrade ai-duct-tape".
disable-model-invocation: true
---

Install and calibrate `ai-duct-tape` in two distinct passes: **Pass 1** installs the right library slices for the active agent harness; **Pass 2** inspects the target repository and calibrates `PRODUCT.md`, `AGENTS.md`, and stack conventions to reality. Never blindly dump uncalibrated templates into a project.

**Source repo:** `https://github.com/addy-47/ai-duct-tape`
**Install/update this skill:** `npx skills add addy-47/ai-duct-tape --skill setup-ai-duct-tape`

---

## Pass 0 — Harness & Manifest Discovery

Before asking questions, inspect the local workspace and user home directory:

1. **Detect Active Harness Paths:**
   - Project-level directories: `.agents/`, `.claude/`, `.opencode/`, `.cursor/` (default to `.agents/rules/` and `.agents/skills/` if none exist yet).
   - User-global config: `~/.gemini/GEMINI.md`, `~/.claude/CLAUDE.md`, `~/.config/opencode/`.
2. **Check Existing Installation:**
   - Look for `.agents/.duct-tape-manifest.json`. If present, switch to **Upgrade Mode** (see §Upgrade Protocol below).
3. **Locate `ai-duct-tape` Source:**
   - Check if the `ai-duct-tape` source files are already cached by `npx skills` or cloned locally; if only this skill was fetched, resolve the upstream repository files before copying.

---

## Pass 1 — Installation Interview (`/grill-me` Round 1)

Run a concise `/grill-me` pass (3 focused questions, each with a recommended default) before writing any files:

1. **Scope & Bundle Selection:**
   - *Scope:* Project-level install (`.agents/`) or user-global install?
   - *Bundle:* Which capability profile fits this repo?
     - **Full-Stack:** All `rules/` (`architecture-invariants`, `backend-contracts`, `telemetry-seams`, `frontend-architecture`, `cli-and-tui`, `infra-and-security`, `testing-governance`), core roles (`system-architect`, `backend-engineer`, `frontend-engineer`, `test-engineer`, `qa-engineer`), and `discovery`, `planning`, `execution`, `verification`, `meta` skills.
     - **Backend / Service:** `architecture-invariants`, `backend-contracts`, `telemetry-seams`, `infra-and-security`, `testing-governance` + backend/architect/test/qa roles + core SDLC skills.
     - **Frontend / UI:** `architecture-invariants`, `frontend-architecture`, `testing-governance` + frontend/architect/test/qa roles + core SDLC skills.
     - **CLI / TUI:** `architecture-invariants`, `cli-and-tui`, `infra-and-security`, `testing-governance` + backend/architect/test/qa roles + core SDLC skills.
     - **ML & Evaluation:** `architecture-invariants`, `infra-and-security`, `testing-governance` + `ml-research-engineer`, `test-engineer`, `qa-engineer` + `ml/`, `discovery/`, `planning/`, `verification/`, `meta/` skills.
     - **Custom:** User selects specific rule files, roles, and skill categories (`discovery`, `planning`, `execution`, `verification`, `ml`, `meta`).
2. **Global User Rules (`templates/GLOBAL_RULES.md`):**
   - Ask whether to install or merge `templates/GLOBAL_RULES.md` into `~/.gemini/GEMINI.md` or `~/.claude/CLAUDE.md` (if not already present). Never overwrite existing user global rules without showing a diff first.
3. **Installation Mode:**
   - **Copy (Default):** Standalone files committed to the repo (safe for teams and CI).
   - **Symlink:** Symlinked to a local `ai-duct-tape` clone (ideal for solo iteration across repos).

**Execute Pass 1:**
- Copy or symlink the selected `rules/*.md` and `roles/*.md` into `.agents/rules/` (or target harness equivalent) and selected `skills/<category>/<skill>/` into `.agents/skills/<skill>/`.
- Write `.agents/.duct-tape-manifest.json` recording `installed_at`, `source_version` / git SHA, `bundle`, and exact installed file paths.

---

## Pass 2 — Repository Calibration Interview (`/grill-me` Round 2)

Do not leave placeholder `<...>` tokens in the repository. Ground calibration in live code first:

1. **Inspect Live Repository Ground Truth:**
   - Read `README.md`, dependency manifests (`package.json`, `go.mod`, `pyproject.toml`, `Cargo.toml`), linter/formatter configs, `infra/`, and existing directory layout.
   - Extract real build, lint, format, and test commands directly from the repo (never guess commands).
2. **Ask Calibration Questions (Only What the Repo Cannot Answer):**
   - **Maturity Tier:** Is this a **POC** (fast validation, minimal ceremony), **MVP** (core contracts + seam tests), or **Production** (full middleware/telemetry, redaction, strict boundaries, QA/mutation gates)?
   - **Codebase Mode:** **Greenfield** (scaffold `docs/specs/` and `work_log.md`) or **Existing Codebase** (conform to existing seams and directory structure)?
   - **Product & Critical User Journeys:** Ask 2–3 targeted questions to capture the core problem, target users/JTBD, 2–4 Critical User Journeys (CUJs), explicit non-goals, and deployment target.
3. **Generate Calibrated Project Files:**
   - **`PRODUCT.md`:** Populate from `templates/PRODUCT.md` with the locked Maturity Tier, Codebase Mode, Deployment Target, CUJs, and Non-Goals.
   - **`AGENTS.md`:** Populate from `templates/AGENTS.md` (under 100 lines) with real repository paths, canonical verification commands, and routing pointers to `.agents/rules/`.
   - **`.agents/rules/stack-conventions.md` (Conditional):** Generate *only* if the codebase has concrete stack-specific conventions or tool quirks not already enforced by linters. Omit if redundant.
   - **`work_log.md`:** Initialize an empty session ledger if `PRODUCT.md` is `MVP` or `Production` (or if requested).

---

## Upgrade Protocol (`--update`)

When `.agents/.duct-tape-manifest.json` already exists:
1. Diff upstream `rules/`, `roles/`, and `skills/` against the installed manifest version.
2. Update library files cleanly and refresh `.agents/.duct-tape-manifest.json`.
3. **Never overwrite** the repository's calibrated `AGENTS.md`, `PRODUCT.md`, or `stack-conventions.md`—present a proposed diff if upstream template structure changed and apply only with user confirmation.

---

## Close-Out

Report: (1) installed bundle, harness paths, and manifest location; (2) calibrated `PRODUCT.md` tier/mode and `AGENTS.md` verification commands; and (3) any skipped global-rule merges or unverified commands.