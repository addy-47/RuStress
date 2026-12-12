---
name: create-test
description: Pre-implementation reasoning protocol for constructing and auditing tests that catch real production bugs without breaking on valid refactors. Stack- and project-agnostic. Enforces black-box scene contracts, independent test oracles, environmental skew, quiescence proofs, and wiring parity before test code is written. Trigger on "write a test for", "create test case", "design integration test", "how should we test this component", "review this test", or "strengthen test coverage". Precedes /qa and /mutate.
---

A good test is a thin wire connecting a real **production seam** to a real observable exit under realistic environmental skew, such that if anything on that wire silently broke — dropped data, ignored flag, misrouted message, skipped state transition, or uncalibrated adaptation — the test fails. A good test contains no control-flow logic of its own; it wires up production components, invokes the entry seam, and asserts on the observable exit.

**The governing question:**
If the production logic or handoff between this test's entry seam and its observable exit silently broke, would this test fail — and if production is refactored without changing behavior, would this test stay green?

Hold this question throughout every phase. This skill is stack-agnostic; adapt build commands and language idioms to the codebase at hand while preserving the architectural gates and conventions below.

## Core Vocabulary & Failure-Mode Invariants

Every rule in this protocol guards against a named failure mode:

| Invariant (What to enforce) | Failure mode prevented | Why it matters | 
| ----- | ----- | ----- | 
| **Production seam entry** | Leaf bypass | A **production seam** here is the real upstream boundary where behavior enters production and production-owned state begins (not a mock-injection seam). Testing a downstream leaf skips routing, buffering, and state wiring. | 
| **Independent test oracle** | White-box anchoring | Expected outcomes come from the black-box contract before reading internals, and inputs inject real-world **skew** — never mirroring SUT defaults or hardcoded internal constants. | 
| **Observable exit assertions** | **Change-detector test** | Asserting only on external outputs/state preserves **resistance to refactoring**; asserting on private state, internal helpers, or call counts turns behavior-preserving refactors red. | 
| **Upstream-to-exit wiring** | **Tautological (vacuous) test** | A test wired to outputs or disconnected sinks still passes if production logic is deleted or bypassed. | 
| **Logic-free test bodies** | **Conditional test logic** & **mirror tests** | Branches (`if`/`for`/`match`) or reimplemented SUT logic inside test helpers mean the test verifies its own shadow code instead of production. | 
| **High-fidelity doubles** | **Testing the mock** | Assemble real production components via the **composition root**; any unavoidable external stub must honor real contracts, error modes, and async ordering rather than silently dropping messages. | 

## Phase 0 — Classify & Define Black-Box Scene Contract

Before reading implementation internals, classify the test level and lock the black-box contract from specifications or user-visible behavior:

* **Unit test**: pure algorithmic logic or isolated state machine with no upstream producer and no cross-boundary handoff. Calling the function directly is the entry seam.

* **Integration (seam) test**: behavior driven in production by an upstream actor, queue, channel, event router, request, or user action — not by calling a downstream handler directly.

* **End-to-end (scene) test**: verifies a complete user-visible workflow from external trigger through active states to terminal quiescence.

If difficulty reaching an integration boundary tempts a switch to an easier leaf function: that difficulty is a testability finding. Do not relocate the test to a leaf.

**Level scaling:** Unit tests define *Scene / Behavior*, *Entry Trigger*, *Parameter / Skew Independence*, and *Observable Terminal Exit*, and omit multi-stage trajectory, concurrency, and wiring fields.

Write the Black-Box Scene Contract before reading source code:

```
Scene / Behavior Under Test:
[User-visible or cross-component behavior being verified — not a function name]

Black-Box Entry Trigger:
[External stimulus that initiates this scene in production]

Expected State Trajectory: (Integration / E2E)
[Initial state] -> [Active / intermediate states] -> [Terminal quiescent state]

Environmental & Temporal Realism:
- Parameter / Skew Independence: [Real-world variance, offset, delay, or unaligned input forcing adaptation rather than echoing SUT defaults]
- Temporal Horizon: [Warm-up windows, debounce periods, decay timers, heartbeats, or timeouts the test must cross]
- Concurrency / Contention: [Overlapping events, cancellations, or mid-flight state changes if asynchronous]

Observable Terminal Exit:
[External side effect, emitted event, or persisted state proving completion to quiescence — not an intermediate stage]

```

## Phase 1 — Production Path & Wiring Parity Trace

Read the source code and trace the real production path before writing test code:

```
SUT (System Under Test):
[Connected production behavior being verified]

Composition Root / Wiring Reference: (Integration / E2E)
[Production bootstrap / supervisor function that wires these components together]

Production Entry Seam:
[Real boundary where behavior enters production and production-owned state begins]

Production Path: (Integration / E2E)
[upstream trigger: user action / API call / emitted event / stream input]
  -> [ingestion producer / dispatcher / router]
  -> [production-owned buffer / queue / channel / state]
  -> [worker / processor / state machine]
  -> [downstream sink / consumer]
  -> [observable terminal exit: event emitted, state persisted, side effect]

Wiring & Double Fidelity Check: (Integration / E2E)
[Confirm all downstream channels, callbacks, and feedback loops attached in production are wired here. Name any external-boundary test double and verify it preserves real contracts, errors, and ordering.]

Production functions called by the test:
- setup:   [production constructor, factory, or shared harness builder]
- entry:   [real upstream entry seam invocation]
- observe: [channel / event / callback / persisted state read at quiescence]

Test helpers:
[List each helper — valid only if replaceable by a direct call to an existing production function with zero changes to production code; otherwise it belongs in production or shared test infrastructure, never in the test file]

```

This trace is the specification for Phases 2–4. Nothing written in the test may contradict it.

## Phase 2 — Pre-Implementation Checkpoint

Both gates are mandatory before writing test code.

### 2a — Testability & Wiring Gate

* **Unit tests** must pass items **3** and **4**.

* **Integration (seam) and E2E (scene) tests** must pass all **5**:

1. Can the Production Entry Seam be invoked using its real production trigger (without calling internal downstream handlers directly)?

2. Can production-owned state and actor topologies be assembled via the composition root / real constructors rather than reconstructing state manually?

3. Can the required channels, queues, callbacks, or persisted state be observed at the boundary?

4. Is there a real observable exit proving the system reached quiescence rather than an intermediate stage?

5. Does the test enter before any central dispatcher, router, or bus that production uses, exercising real routing?

If any required answer is **No**, stop. Record what is blocked, why, and what production seam or hook would make a valid test constructible. Relocating the test to a more accessible leaf is not a resolution; it is a different test for a different behavior.

### 2b — False-Green Matrix & Intent Block

Identify 2–5 specific production defects that would make a weak test pass while production is broken. For Integration and E2E tests, the first row is mandatory to rule out a **tautological test**:

| Production defect injected | Catching assertion / Mutant edit | 
| ----- | ----- | 
| **\[upstream producer completely silent / removed\]** *(mandatory for seam/scene)* | \[Assertion that fails when entry seam is bypassed\] | 
| \[message / event dropped on path\] | \[Assertion + concrete one-line mutant edit\] | 
| \[wrong destination / mode routed\] | \[Assertion + concrete one-line mutant edit\] | 
| \[production buffer / state never populated\] | \[Assertion + concrete one-line mutant edit\] | 
| \[SUT-specific boundary / threshold / gate defect\] | \[Assertion + concrete one-line mutant edit\] | 

If any row would still pass — especially with the upstream producer removed — the test is wired to outputs rather than inputs (a **tautological test** by construction). Redesign before proceeding.

**Persist two durable artifacts:**

1. **Intent block** placed immediately above the test function (required for seam/scene tests and regression tests):

   ```
   // SCENE:   <user-visible or cross-boundary behavior under test>
   // SEAM:    <production entry seam -> observable terminal exit>
   // ASSERTS: <exact invariant(s) verified at quiescence>
   // MUTANT:  <concrete one-line silent behavioral defect in production that turns this test red>
   
   ```

   *(Per `/mutate`, `MUTANT` must produce silent wrong behavior — e.g., deleted side-effect call, flipped threshold operator, negated gate, or swapped route — never a panic, type error, or compile failure.)*

2. **Full False-Green table** recorded in the project's findings artifact whenever the seam has more than one row worth keeping.

## Phase 3 — Implementation

Write the test using Phase 1 as the spec and Phase 2 as the constraint:

* Assemble components via the composition root / real production constructors.

* Invoke the Production Entry Seam with real input at production granularity and operating mode.

* Keep test bodies linear and declarative: zero `if`, `for`, `while`, or `match` control-flow logic inside tests.

* Assert only on observable terminal exits (emitted events, persisted state, channel output, external side effects) — never internal state or intermediate call counts.

* **Do not patch production on test failure:** if the new test fails because production dropped data, misrouted a message, or skipped a transition, the test succeeded. Record the defect in the project's findings artifact and stop.

### Negative Assertions & Quiescence Proofs

**Negative assertions are mandatory for suppression, gate, and guard paths.** Any SUT with a suppression or filtering gate requires at least one test proving the gated output is absent when the gate is active.

Absence is provable only after **quiescence** is proven. Use, in order of preference:

1. A capture sink attached before the boundary;

2. A closed producer drained to disconnection;

3. A barrier or explicit acknowledgement proving the producer finished;

4. A storage count of zero after transaction/commit.

A `sleep` followed by a non-blocking poll/receive (e.g., `try_recv`) or "no event within $N\text{ ms}$" is banned — it conflates "has not happened yet" with "will never happen."

### Conventions & Layout

* **Shared infrastructure:** Helpers shared across test files live in the project's shared test-support module and must still satisfy the Phase 1 zero-mirror-test rule.

* **External dependencies:** Tests requiring live services or external credentials must carry the framework's explicit skip/ignore marker with a comment explaining how to run them manually.

* **Seam grouping:** One test binary/file per production seam, 10–20 subtests. Each subtest covers one scenario/operating mode and one invariant. Separate files belong to separate production boundaries, not different modes.

* **Naming:** `snake_case`, no `test_` prefix, pattern `<subject>_<scenario>_<outcome>` named for what it asserts rather than what it touches. Banned suffixes: `_matrix`, `_validation`, `_works`, `_basic`, `_sanity`.

* **Fold or prune (revamp step):** For every new or strengthened test, resolve overlapping legacy tests:

| Existing test | Action | 
| ----- | ----- | 
| Asserts a subset of the new test | Fold into the new subtest; delete the old function | 
| Asserts the same behavior through a weaker seam | Prune | 
| Name overstates what the body actually asserts | Rename, or strengthen the body | 
| Passes if production logic is deleted (tautological) | Delete, and record the finding | 
| Covers a distinct behavior nothing else covers | Keep; add the intent block | 

## Phase 4 — Circuit Breaker

Verify every item before running or submitting the test:

* \[ \] **Entry seam & path:** Test enters at the Phase 1 Production Entry Seam (not a downstream leaf) and traverses every node in the Production Path.

* \[ \] **Independent oracle:** Test inputs inject skew and never mirror hardcoded SUT defaults.

* \[ \] **Resistance to refactoring:** Assertions check observable terminal exits only (no coupling to private state or internal structure).

* \[ \] **No shadow logic:** Zero conditional control flow in the test body, zero mirror-test helpers, and high-fidelity doubles only.

* \[ \] **Negative coverage:** Every suppression/gate path has a quiescence-backed negative-assertion test.

* \[ \] **Intent block & mutant spec:** Intent block is present; every `ASSERTS` claim maps 1:1 to an assertion in the body; `MUTANT` is a concrete one-line silent behavioral defect.

Complete this sentence concretely before finishing:

> If **\[specific handoff X\]** in the production path silently broke, this test would fail because **\[specific assertion Y\]** would not receive **\[expected value Z\]**.

If you cannot fill in all three slots with real code and assertions, return to Phase 1.

## Handoff

1. **Execute under `/qa`:** Run the test. If it fails because a production boundary is broken or disconnected, do not patch production — record the defect in the project's findings artifact (test name, observed symptom, evidence, suspected `file:line`) and move to the next seam.

2. **Validate under `/mutate`:** Once seams are green under `/qa`, feed the **Phase 2b False-Green tables** and each test's **`MUTANT` line** into `/mutate` as a campaign batch across the modified seams, and record the resulting mutation scores.
