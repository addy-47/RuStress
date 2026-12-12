# ADR-0002 — Flags may be renamed to industry-standard terminology

- **Status:** Accepted (2026-12-12, owner decision). Spec: `docs/cli-and-sandbox-spec.md`.
- **Context:** RuStress is pre-1.0 with Production-tier ceremony but 0.x semver freedom. Its flag vocabulary diverges from cross-tool norms: bare-second durations (k6/wrk/hey/vegeta use Go-style `30s`/`2m`), `--users` where k6 says VUs and the model is "closed", `--rate` where k6 says "arrival rate". The owner chose rename freedom over additive-only.

## Decision

A future release may rename toward industry terms, under strict compatibility rules:

1. **Canonical new names:** duration flags accept Go-style durations everywhere (`30s`, `2m`, `1h30m`); `--vus` is the canonical closed-model flag; `--arrival-rate` is the canonical open-model name. `--duration` keeps meaning steady-state duration (documented vs. total incl. ramps).
2. **No silent breaks:** every renamed flag keeps its old name as a *visible* clap alias for at least one minor release, with a deprecation note in `--help` and the changelog. Config-file keys keep `#[serde(alias)]`. Removal, if ever, is a later minor with its own changelog entry.
3. **No duplicate knobs:** a rename never creates two independently-settable values (one canonical field, aliases write to it). Test-type enums (`--type load|stress`) are rejected — intent is expressed by rate/VUs + ramp + duration (`load-testing-domain.md` §2).
4. **Every `Config` bound is CLI-exposed** (`think_time_ms` gap closed in Phase 1 hardening); every bound flag documents default, maximum, and memory consequence.
5. New behaviour in the same release — sandbox ceiling (ADR-0001), threshold gates, `--json` summary mode, `NO_COLOR` — ships per spec, additive only.

## Consequences

- (+) Scripts written against k6/wrk/hey/vegeta habits work on RuStress; `--help` teaches the domain vocabulary.
- (−) One release of dual-name surface. Accepted deliberately; the alternative (permanent private vocabulary) costs every new user.
- Breaking-change policy update: `backend-contracts.md` §5 now records this. A future 1.0 may drop deprecated aliases.
