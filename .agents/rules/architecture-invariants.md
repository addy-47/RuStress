---
description: Structural invariants for RuStress — acyclic module flow, facades, trait seams, constant hierarchy. Calibrated from upstream architecture-invariants. Read before creating/restructuring modules or changing public API.
---

# RuStress — Architecture Invariants

Single crate, lib + bin, no workspace. Check `PRODUCT.md` (Production tier) before applying depth.

## 1. Dependency flow: Entry → Feature → Leaf

| Layer | Modules | Rule |
|---|---|---|
| Entry | `src/main.rs`, `src/cli/` | Wiring and dispatch only. No domain logic. |
| Feature | `src/runner/`, `src/tui/`, `src/export/`, `src/templates/` | Own workflows; call downward only. Never reach into another feature's internals. |
| Leaf | `src/core/`, `src/metrics/` | Shared primitives, constants, snapshot types. Import nothing upward. `core` has zero subsystem knowledge. |

Sibling imports: `super::` inside a domain, `crate::<domain>::` across domains. A leaf importing a feature is a defect.

## 2. Facades and trait seams

- Each subsystem exposes a small front door (`src/runner/mod.rs`, `LoadEngine`, `Config`). Helpers stay `pub(crate)` by default; `pub` requires a published-API reason.
- **Define traits at the consumer.** RuStress today has exactly one trait (`PercentileExt`). New seams (transport, clock, sampler) are added only when a real second implementation or a zero-mock test need exists — never speculative trait-for-mock.[^1]
- Construct through validating constructors (`LoadEngine::new` runs `Config::validate`). No mutable globals, no module-level `static` black boxes.

[^1]: Load-bearing tension, recorded honestly: the zero-mock rule (`testing-governance.md`) forbids test-only trait impls, so traits here earn their place via production substitutability (e.g. a second HTTP transport), not testability alone.

## 3. Constants hierarchy

Every tunable/bound gets a name in `src/core/constants.rs` with a comment justifying the value, grouped by concern (capture limits, retention, scheduling ceilings, defaults, pool, cadence, histogram bounds). A bound is not finished until it has a validation rule in `Config::validate` and a crash-safety test.

## 4. Clean cuts

One canonical path per operation. When replacing an interface, delete the old path in the same change — no fallback chains, no compatibility shims inside the crate (public-API breaking changes follow `backend-contracts.md` §5). Split files by boundary/domain, never by Rust construct (`models.rs`, `utils.rs` banned).

## 5. The two architectural properties

1. **Bounded memory is architectural.** Any design letting state grow with request count is wrong at design stage regardless of implementation.
2. **Measurement validity is architectural.** Any design that can emit latency numbers not describing the target is defective even if the code is correct.

See `load-testing-domain.md` and `telemetry-seams.md`.

## 6. Phase 1 structural gates (2026-12-12 retro)

The Phase 1 audit (F-01–F-44, recorded in `docs/work_log.md`) plus source review found defects that prose rules alone missed. These gates are checkable:

1. **Aggregate bounds, not per-entry bounds.** Every cache or registry states entry cap **and** aggregate byte cap. Worst case = entries × max entry × maps. State that number in the constant comment. Template cache: one 256-entry cap and one 64 MiB aggregate cap shared across both maps; compiled templates cap at 256.
2. **Zero dead constants.** Every constant in `core/constants.rs` is wired or deleted in the same change. Review greps each constant name in `src/`.
3. **Narrow crate surface.** `cli` is binary-only (`mod cli` in `main.rs`, never `pub mod cli` in `lib.rs`). Internals default `pub(crate)`; `pub` needs a published-API reason. `StatsCollector` is `pub(crate)`.
4. **One snapshot owner.** Run counters (`inflight`, `dropped_scheduled`, `dropped_results`) and `measurement_valid` live with the collector that produces `StatsSnapshot`. No public method returns zeroed run fields.
5. **No split-brain validity.** Validity is computed once, stored on the snapshot, and read by TUI, headless, and exporters.
6. **Scheduler split before growth.** Open-loop and closed-loop scheduling split (`runner/scheduler.rs`) before new modes are added.
7. **Charge per chunk, not per line (0.1.3 retro).** A streaming loader enforces its byte budget on every chunk as it arrives: reject when `charge + line_charge(current.len()) > remaining`, not only when a `\n` or EOF completes a line. A file with one giant newline-free line must trip the cap while it streams; checking only at line boundaries lets the in-flight buffer grow to the per-file limit regardless of the aggregate cap. The same applies to any buffered reader whose retained charge is computed from completed units.

Completion criterion: each gate has a grep, a test, or a compile-time shape proving it. Prose alone fails this section.
