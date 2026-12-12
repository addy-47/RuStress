---
name: implement
description: Steer an agent while it writes or changes code, after a plan or spec exists or for small tasks that need none. Sizes the task, checks whether it already exists, enforces clean boundaries and zero silent changes, and moves in verified increments. Use for ANY code change (feature, refactor, fix, config), even small ones, whenever you are about to write or edit code. If the cause of a bug is unknown, a test fails, or a fix attempt already failed once, switch to the rca skill.
---

Planning and spec skills decide what to build; This skill governs the doing: build the least that fully works, in the right layer, in verified steps.

The ladder in §3 is adapted from ponytail (DietrichGebert/ponytail, MIT).

## 1. Size the task first

Open with one line: `Tier: small | medium | hard, because <reason>`.
Judge by four signals: blast radius (callers and files touched); reversibility; familiarity with the area; and how fast you can observe the result.

- **Small** (local, clear, observable in seconds): read the relevant code once, change it, run the check.
- **Medium** (several files, unfamiliar API, or behavior you cannot predict by reading): trace code paths, callers, and repo conventions first. State assumptions in 2–3 lines, then build in increments.
- **Hard** (unknown cause, cross-cutting, hard to reverse, data or security involved): stop building. Hand off to `/shape-first`, `/grill-me`, or `/create-plan`, or ask the user what you need.

If the signals change mid-task (a "small" fix touches six callers), re-tier and say so.

| Tier       | §2 Scope & Layer                            | §3 Ladder                             | §4 Execution                |
| ---------- | ------------------------------------------- | ------------------------------------- | --------------------------- |
| **Small**  | Callers, tests, and target layer (one line) | Rungs 1–4 as a glance                 | Direct edit + fastest check |
| **Medium** | Full trace + layer justification            | Full, including rung 5 if applicable  | Verified increments         |
| **Hard**   | Full                                        | Do not climb until user/plan unblocks | Halt and escalate           |

## 2. Scope & layer before editing

- **Blast radius:** List every place the change reaches: callers, tests, fixtures, config, exports, and required docs. Check what it could break for users (data loss, exposure, broken callers). For bug fixes, grep every caller and fix the root cause once in shared code.
- **Right layer:** State which layer owns the change and why it is the narrowest place for it. Check the repo's `AGENTS.md` and `.agents/rules/` rather than assuming. If the right layer is unclear, treat as Medium and trace callers first.
- **No silent changes:** Never cut scope, leave TODOs/stubs, change the requested approach, or touch code outside the task (drive-by refactors, renames, formatting) without saying so first.

## 3. Climb the ladder: take the first rung that fully works

Run the ladder after understanding the problem, not instead of it. Rungs 1–4 and 6–7 are a reflex; rung 5 is researched on purpose.

1. **Does it need to exist?** Skip unrequested features, options, and flexibility, and name them in one line.
2. **Already in this codebase?** Grep before writing. Reuse existing helpers, components, services, and patterns the way surrounding code does.
3. **Standard library or platform/framework feature?** Use it, unless the project has its own house primitive.
4. **An installed dependency?** Use it. Never add a dependency for a few lines.
5. **An external library or service?** Only for substantial capabilities (parsing, codecs, protocols, crypto, model inference) — skip for fixes and small edits. Check maintenance, license, footprint, stack fit, security, and current docs. Present 1–2 candidates with a build-vs-buy recommendation; adding a dependency requires user confirmation.
6. **Can it be one clear line?** One line a reader gets at a glance (not dense code golf).
7. **Otherwise:** The minimum code that works.

**Rules for every rung:**

- **Minimal solution, complete change:** Finish every caller, test, and fixture your change breaks.
- **Clean-cut replacement (no compatibility shims):** When replacing internal code, update all callers atomically and delete dead code. Never leave backward-compatibility shims or dual-path wrappers unless a public external API mandates it.
- **Preserve invariants:** Never remove or weaken existing behavior, validation, or error handling without showing the explicit diff and calling it out. Code you move or merge keeps its validation and error handling.
- **Edge cases & comments:** Between equal-size options, pick the one correct on edge cases. Comment only the _why_ code cannot show, in one line.
- **Self-checks vs. test suites:** For new non-trivial logic, leave a minimal assert/self-check unless the repo routes formal tests through `/create-test` → `/qa` (in which case do not author the verification suite yourself).
- **Explicit shortcuts:** Any deliberate shortcut with a known limit gets a comment: `shortcut: <the limit>, <when to upgrade>`, and must be listed in your close-out.

**Never cut, at any size:** validation at trust boundaries; error handling that prevents data loss; security; accessibility; hardware calibration; anything the user explicitly asked for; and the repo's stated invariants.

## 4. Blockers & runtime reality

- **Blockers stop the task:** Never bypass a blocker with mocks, stubs, skipped steps, swapped dependencies, or partial completion.
- **Find out instead of guessing:** When behavior depends on runtime state, timing, or an external system and reading has not revealed the cause, add a targeted log or run the reproduction. When only the user can observe it (UI, device, credentials), ask for one specific command, value, or screen check.
- **Switch to `/rca`:** After one failed fix, two failed attempts without a new hypothesis, or three tool calls with no new information, stop editing and follow `/rca`.
- **Plan mismatch:** If reality contradicts the plan or spec, report the mismatch before adapting.

## 5. Move in verified increments

Change one logical unit, run the fastest relevant check, then continue; unverified edits do not stack. Read large sections at once, search once, then act.

- **Batch First, Compile Once:** In compiled languages (Rust, C++, Go), a logical unit is the complete batch across interrelated files. Never run incremental compilations per file or per line edit.
- **Test Runner Economy:** Run the target test suite or binary in a single command. Never loop individual subtests sequentially.
