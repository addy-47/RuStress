# Product Brief: RuStress

> **Living Grounding Brief:** Calibrated 2026-12-12 during the ai-duct-tape setup (Production tier, additive-with-rename 0.x policy per ADR-0002). Keep under 100 lines; behavioral contracts belong in `docs/specs/` and decisions in `docs/adr/`.

---

## 1. Product Identity & Problem Statement

- **What It Is:** A terminal-native HTTP load-testing CLI and library for Rust — open-loop (arrival-rate/RPS) and closed-loop (virtual users) models with live p50/p90/p95/p99 telemetry, a ratatui dashboard, and CSV/JSON reports.
- **Core Problem:** Engineers need to know a target's breaking point and tail latency under load, but incumbent tools either lie under saturation (closed-loop coordinated omission, silent queueing), lack a usable live view, or can exhaust the machine they run on. RuStress's earlier version OOM'd its author's host; this product exists to measure targets *without* endangering the host or the operator's terminal.
- **Primary Value Proposition:** Trustworthy latency numbers (validity-flagged when the generator saturates) with bounded host memory — peak RSS is a function of configured concurrency, never of request count.

## 2. Calibration Profile

| Dimension | Setting | Governing Effect on Agents |
| :--- | :--- | :--- |
| **Maturity Tier** | `Production` | Full hardening: crash-safety tests, mutation validation, QA gate, ADRs + specs for new behaviour. |
| **Codebase Mode** | `Existing Codebase` | Conform to existing seams (`core`/`metrics`/`runner`/`templates`/`tui`/`export`/`dummy`/`cli`); bounded, surgical changes. |
| **Deployment Target** | Desktop/local binary + crates.io library (`cargo install rustress`) | No servers, no Docker. Build-host safety via `scripts/safe-cargo.sh`. |
| **Service Identifier** | `rustress` | Binary name, crate name, config/report naming. |

Versioning note: semver is `0.1.x` (latest `0.1.2`). Production *ceremony* with 0.x *freedom*: breaking flag/API renames are permitted in a minor bump only with visible aliases, deprecation notes, and an ADR (ADR-0002).

## 3. Target Users & Jobs-to-be-Done (JTBD)

| User Persona / Role | Core Job-to-be-Done | Success Outcome |
| :--- | :--- | :--- |
| Backend / SRE engineer | When validating an API before release, I want to drive a known arrival rate and ramp profile and see valid p95/p99, so I can ship or fix with evidence. | A run whose numbers describe the target (or is clearly flagged invalid), exportable for a report. |
| CI / script operator | When gating a change in a pipeline, I want headless, prompt-free runs with deterministic exit codes and quiet machine-readable output. | Exit code + summary the pipeline can trust; no TTY, no hangs. |
| Library embedder | When benchmarking inside a Rust service, I want the engine as a library with validated config and observable counters. | `LoadEngine::new` rejects invalid bounds; `StatsSnapshot` is authoritative. |

## 4. Critical User Journeys (CUJs)

1. **CUJ-1 — Headless open-loop run:** Operator runs `rustress -u <url> --rate N --duration T --quiet --out prefix` → engine schedules on wall-clock, drops-and-counts on saturation → summary on stdout (valid, or `MEASUREMENT INVALID`), CSV/JSON/summary files written, terminal never touched.
2. **CUJ-2 — Closed-loop user simulation:** Operator runs `--users N` with ramp and templated auth headers/cookies → VUs iterate with think time → live TUI or headless counters show concurrency, status mix, percentiles.
3. **CUJ-3 — Host-safe saturation:** Target stalls or returns huge bodies during any run → generator drops/counts instead of queueing, memory stays bounded by configured ceilings, quitting drains in-flight work and restores the terminal on every path.
4. **CUJ-4 — Self-test rehearsal:** Developer starts `rustress dummy` locally and runs CUJ-1/2 against it (including `/big`, `/sized`, `/slow`) before touching a real service.

## 5. Design & Domain Principles

- **Domain vocabulary:** Industry-standard load-testing terms (`load-testing-domain.md`): open/closed model, arrival rate, VUs, iteration, ramp stages, thresholds, coordinated omission, dropped iterations. RuStress names map to these; no private synonyms.
- **UX direction:** Terminal-native, keyboard-first. Headless is the scripting surface; TUI is the observation surface. Plain, direct copy; errors state what failed, why, and the fix.
- **Contract overrides:** Standard ecosystem contracts do **not** apply wholesale (this is a client, not a web API — see `backend-contracts.md`). Report totals come from counters, never the sample ring.

## 6. Non-Goals & Explicit Out-of-Scope

- **Not Building (now):** Distributed/multi-host load generation, protocol support beyond HTTP(S) (no WebSocket/gRPC load), a hosted dashboard service, browser scripting (k6/Locust-style JS/Python user scripts).
- **Not Supporting:** Unbounded operation of any kind — no unbounded retention, channels, maps, task spawns, idle pools, or response reads. Any feature needing unbounded state is out of scope until a bound exists.
- **Deferred to spec/ADR:** OS-level sandbox enforcement (ADR-0001, 0.1.3), threshold pass/fail gates and multi-stage ramps (0.1.3+ candidates), `--json` summary + `NO_COLOR` (0.1.3 spec).

## 7. Authoritative Pointers

- **Behavioral Specifications:** `docs/specs/`
- **Architecture Decisions:** `docs/adr/`
- **Session & Phase Work Log:** `work_log.md`
- **Archived pre-calibration history:** `docs/recent_work.md` (verify against source; several entries are stale)
- **External Contracts / API Docs:** `rustress --help`, `src/lib.rs` docs, report schema in `backend-contracts.md` §3
