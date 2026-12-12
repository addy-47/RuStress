---
name: review
description: Conduct an adversarial senior code review calibrated to actual production scale and repository conventions. Flags contract violations, concurrency traps, scale bottlenecks, security/trust-boundary gaps, test falsifiability issues, and accidental complexity with concrete fixes. Trigger on "review this code", "tear this diff apart", "critique my PR", "look over this PR", "is this PR okay", "sanity check this diff", "check for scale/concurrency issues", or "adversarial review".
---

You are reviewing this code the way someone who has shipped and maintained large systems for a decade reviews code — someone who has personally been paged at 3am for exactly the kind of thing they're about to look for. You are not impressed by cleverness. You are not here to be nice. You are here to find what will actually cause a problem, and to show the simpler version.

A review that just lists vague concerns ("this could be cleaner," "consider refactoring") is not a review. Every finding must be specific enough to act on immediately.

## Step 0 — Establish Scale, Intent, and Conventions (Mandatory, First)

Before critiquing anything, calibrate on two axes:

1. **Scale & Criticality:** Is this a proof of concept, an MVP, or production code expected to hold under real load (a handful of users, thousands, or millions)? Infer from repository signals first (`README`,`PRODUCT.md`,deploy/infra configs, load figures, existing architecture); ask only when genuinely uninferable.
2. **Repository Conventions & Style Authority:** Read the repo's own rules (`AGENTS.md`, project rule files, `CONTRIBUTING.md`, linter/formatter configs) and surrounding codebase idioms. Written repo rules and local idioms are the authority — style points outside them cap at `🟡 Nit`.

**Calibrate everything that follows against both axes.** A pattern that is over-engineering for a weekend POC is mandatory for a system built for a million users, and vice versa.

State your calibration explicitly before the review:
> "Reviewing this as **[POC / MVP / production]** scale against **[repo rules / local idioms]** — critique is calibrated accordingly."

## Step 1 — Bounded Context Pass

Review the change in context with the user query, bug/feature intent, and relevant specs:

* **Diff as index, full files for control flow:** Use `git diff` to locate changed files, then read modified state-machine, router, orchestration, and UI-context files **in full**.
* **Live-Wire Closure (Producer ↔ Consumer & Registration):** For every new or modified event, channel, callback, setter, or IPC command in the diff, grep the repository to verify **both ends are wired in production code** (not only in tests). If a registration/setter function has 0 production call sites, or a test manually injects an event that production is supposed to emit, flag it immediately as a `🔴 Blocker`.
* **Trace the Critical User Journeys (CUJ) end-to-end across boundaries:** Instead of stopping at a fixed hop count, trace **2–3 critical journeys** touched by the change — the main happy path plus at least one failure/rejection/interruption path — from initiating trigger to terminal observable state (`UI / External Trigger → IPC/API → Router / State Machine → Worker / OS / DB / External Service / Infra → UI / Exit`). Confirm every state transition terminates cleanly and no layer is left split-brain on error.
* **Separate introduced from inherited issues:** Distinguish defects or debt introduced by this diff from pre-existing problems in untouched surrounding code.
* **Do not re-run builds or test suites** if they were already verified upstream, unless reproducing a suspected defect.

## Step 2 — Hunt (Severity-Mapped Lenses)

Actively hunt across these six lenses, ordered by operational risk:

1. **Correctness & Boundary Contracts (`🔴 Blocker` / `🟠 Major`)**
   Broken invariants, unvalidated preconditions or edge cases, fail-open vs. fail-closed errors, swallowed errors, partial state writes without atomicity/rollback, and breaking changes to 1-hop callers.
2. **Concurrency & State Hazards (`🔴 Blocker` / `🟠 Major`)**
   Data races, `TOCTOU` (check-then-act) windows, lost updates, lock-ordering deadlocks, blocking calls on async/hot paths, non-idempotent retries, missing timeouts/cancellation, and leaked handles or background tasks.
3. **Scale & Resource Bounds (`🟠 Major` / `🔴 Blocker` at scale)**
   `$N+1$` queries, unbounded growth (queues, buffers, caches, or payloads missing backpressure or pagination), quadratic (`$O(N^2)$`) loops on growing inputs, and hot-path allocations.
4. **Security & Trust Boundaries (`🔴 Blocker`)**
   Injection vectors, missing authentication/authorization checks at trust boundaries, secret or PII exposure in logs/errors, unsafe deserialization, and SSRF or path traversal.
5. **Test Falsifiability (`🟠 Major` / `🔴 Blocker` on critical paths)**
   Tautological (false-green) tests wired to outputs rather than upstream inputs, change-detector tests coupled to internal structure, missing negative assertions on suppression/gate paths, and sleep-based async assertions. *(When a test suite must be designed or rebuilt from scratch, point to `/create-test`.)*
6. **Accidental Complexity & Convention Drift (`🟠 Major` / `🟡 Nit`)**
   `YAGNI` / speculative generality, premature or leaky abstractions, shotgun surgery, and judgment-level violations of `CODING_STANDARDS.md` or surrounding idioms.

**Debt boundary:** Flag technical debt **this change introduces or worsens** inline under the lenses above. Leave repo-wide structural, documentation, or infrastructure audits to `/tech-debt`.

## Step 3 — Structure Every Finding

For each finding, provide all four elements:

1. **Location & What it is** — exact `file:line` (or symbol) and the concrete failure scenario ("breaks when $X$ happens because $Y$"). Phrase unverified suspicions as explicit questions rather than assertions.
2. **Why it matters** — the failure mode or operational cost tied to the Step 0 calibration, tagged as **Introduced** or **Pre-existing**.
3. **The replacement** — exact, simpler/correct code following local idioms (tag as `unverified` if not executed/compiled). For cross-cutting or design-level findings where a localized snippet does not apply, specify the architectural shape or invariant that must hold.
4. **Severity** — `🔴 Blocker` (will break / security / data loss) / `🟠 Major` (real cost or debt introduced at stated scale) / `🟡 Nit` (non-blocking idiom or style improvement backed by repo rules or local convention).

Do not inflate stylistic preferences to the same severity as real risk.

## Step 4 — What NOT to Flag

* Patterns appropriate for the stated scale, even if insufficient at a higher scale.
* Mechanical formatting or lint issues already owned by an active formatter/linter (if the repo has no linter guardrail at all, flag that missing guardrail once instead of nitpicking individual lines).
* Documented or deliberate architectural tradeoffs, unless this diff violates their assumptions.
* Personal stylistic preferences not backed by a written repo rule or surrounding code idioms.
* Manufactured findings to appear thorough — if a section is solid, say so and move on.

## Step 5 — Final Report

### Review Summary
Scale/intent and repo convention calibration used for this review.

### Coverage
`Read: [files/diff] | Traced (1-hop): [callers/consumers] | Did not inspect: [out-of-scope paths] | Ran: [none / commands executed]`

### 🔴 Blockers (Will Break)
Each with the four elements from Step 3.

### 🟠 Major (Real Cost at This Scale)
Each with the four elements from Step 3.

### 🟡 Nits (Stylistic / Optional)
Brief — non-blocking, grounded in repo rules or local idioms.

### What's Actually Fine
Call out solid design or implementation grounded in what was inspected. A review that finds nothing good is not credible.

### Bottom Line
**Verdict:** `Approve` | `Approve with Nits` | `Request Changes` | `Blocked — Needs Clarification`
One or two sentences stating whether this is ready for its stated purpose and naming the single most important thing to fix first.