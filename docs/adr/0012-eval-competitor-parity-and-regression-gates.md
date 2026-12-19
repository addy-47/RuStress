# ADR-0012 — Eval competitor parity and baseline regression gates

- **Boundary:** eval. **Spec:** docs/eval/SPEC.md.

- **Status:** Accepted (2026-12-19, hardening retro on `.scratch/report2.md` evidence). Implementation: 0.3.0 eval tickets. Specs to lock: `docs/eval/SPEC.md`, `docs/eval/RULES.md` (rules added 2026-12-19).
- **Context:** The Layer-2 eval harness compares RuStress against k6/oha/vegeta/wrk2, but the 2026-12-19 audit found the comparison structurally unfair and the ship gate blind to regressions: RuStress latency slots carry `service_time` while competitors report end-to-end; k6 runs closed-loop-capped at a default 50 VUs with no timeout generated; uncapped scenarios leave oha/vegeta at tool defaults and wrk2 at an invented `(rate/10).clamp(10,500)` ceiling; S17's oracle never drains POST bodies; the ship gate has no CPU grade at all and gates RSS only absolutely, so +35% CPU or joint +35% RSS regressions pass; the default baseline is 0.1.2, not the latest release; S18 (HTTPS) is permanently skipped with no ship-gate pin. Locust is absent with no recorded rationale.

## Decision

1. **Metric parity:** latency slots compare matching definitions — RuStress end-to-end `latency` vs competitor end-to-end; `service_time` reported as its own line, never slotted as latency. Byte comparisons use one definition (body bytes) for every tool, or compare wire bytes for every tool — spec locks which.
2. **Workload parity:** every Compare scenario specifies explicit concurrency cap + request timeout for every tool (no tool defaults, no invented formulas). Open-loop adapters use true open-loop executors (k6 `constant-arrival-rate`, vegeta rate mode with `-workers/-max-workers` pinned, wrk2 `-R` with explicit `-c`) or return `skipped-not-applicable` with a named reason. Silent closed-loop substitution is a grader failure, not a note.
3. **Oracle hygiene:** every `target.rs` route drains the request-body stream before responding (S17 fix class; applies to `/noop`, `/chunked`, `/infinite*`, `/error-mix` uniformly).
4. **Locust: excluded from the automated Compare tier** (rationale now recorded): closed-loop spawn-rate model with no constant-arrival executor; it does not fit the open-loop parity contract above. It may appear as a manual, clearly-labelled closed-loop-only comparison if ever wanted — never silently in Compare.
5. **S18 TLS oracle:** add a local self-signed TLS oracle to `target.rs` (dev cert, no network CA) and `--insecure`/`--cacert` plumbing through `RunCtx`/adapters, so HTTPS ceiling and `--http2` behaviour are measured. Until it lands, S18's ship-gate outcome is pinned by a grader test (no silent empty-denominator block or pass).
6. **Baseline regression gate:** ship gate defaults baseline to the **latest published crates.io release** (binary fetched/recorded at campaign start, never a stale `/tmp` path) and enforces baseline-relative bounds on CPU µs/success and peak RSS — fail above +15% vs baseline median unless an explicit waiver with reason is recorded in the report. Absolute bounds (plateau, slope pair) remain.
7. **Compare expansion:** promotion candidates S03 (saturation honesty) and S21 (concurrency/big-body RSS) join Compare once parity rules 1–2 hold for them; held-out scenarios (S28/S29 class) stay rustress-only by design.

## Consequences

- (+) Compare wins/losses become attributable to the tools, not the adapters; regressions in CPU/RSS cannot ship silently.
- (+) S18 stops being permanently unverified; TLS + HTTP/2 memory claims become measurable.
- (−) Stricter gates will fail campaigns that previously passed (k6 capped scenarios, joint-RSS drift) — that is the intent; waivers are the escape hatch, recorded in-report.
- (−) Parity pinning (explicit caps everywhere) makes adapter maintenance stricter: a competitor CLI change that drops a flag now fails loudly instead of silently changing the workload.
