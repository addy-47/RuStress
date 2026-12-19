# ADR-0002 — Flags may be renamed to industry-standard terminology

- **Boundary:** cli. **Spec:** docs/cli/SPEC.md.

- **Status:** Accepted (2026-12-12, owner decision; updated 2026-12-19 for 0.2.0 lock; amended 2026-12-19 doc-sync: shipped flag is repeatable `--stage`, specs corrected to match). Spec: `docs/cli/SPEC.md`.
- **Context:** RuStress is pre-1.0 with Production-tier ceremony and 0.x semver freedom. Its flag vocabulary diverged from cross-tool norms: bare-second durations (k6/wrk/hey/vegeta use Go-style `30s`/`2m`), `--users` where k6 says VUs and the model is closed, `--rate` where k6 says arrival rate. The owner chose rename freedom with visible deprecation aliases over additive-only.

## Decision

0.2.0 locks the industry-aligned CLI contract under strict compatibility rules:

1. **Canonical load-model & duration names:**
   - Duration flags accept Go-style durations (`30s`, `2m`, `1h30m`, `500ms`) with bare-number seconds retained for back-compat.
   - `--vus` is the canonical closed-model flag (visible alias `--users`/`-n`).
   - `--arrival-rate` is the canonical open-model flag (visible alias `--rate`/`-r`).
   - `--duration` keeps meaning steady-state duration (documented vs. total incl. ramps).
2. **No silent breaks & no ambiguous duplicates:**
   - Every renamed flag keeps its old name as a *visible* clap alias for at least one minor release, with a deprecation note in `--help` and `CHANGELOG.md`. Config-file keys keep `#[serde(alias)]`.
   - One canonical field per knob. Passing both a canonical flag and its deprecated alias is a **conflict error (exit `2`)** naming both — never last-one-wins.
   - Test-type enums (`--type load|stress`) remain rejected — intent is expressed through rate/VUs + ramp/stages + duration (`docs/engine/RULES.md`, Load-testing domain §2).
3. **Every `Config` bound is CLI-exposed:**
   - Includes `--think-time` (duration-parsed) and `--command`. Every bound flag documents default, maximum, and memory consequence.
4. **0.2.0 additive CLI surface:**
   - Sandbox flags: `--max-rss-mb <N>`, `--max-cpu-secs <N>`, `--cpus <N>`, `--sandbox=auto|strict|off` (ADR-0001).
   - Threshold gates: repeatable `--threshold <metric><op><value>` (exit `1` on breach, exit `2` on malformed).
   - Machine output: `--json` (single JSON document on stdout).
   - TLS & protocol controls: `--insecure`, `--cacert <PATH>`, `--http2` (removing unconditional `danger_accept_invalid_certs(true)` from the default contract).
   - Multi-stage ramps: repeatable `--stage <dur>:<target>` (e.g. `--stage 10s:50 --stage 30s:250`), pure-function schedule. Conflicts with `--duration`/`--ramp-up`/`--ramp-down` and closed-loop flags (exit `2`).
   - Precedence tier: `CLI > env > file > defaults`.

## Consequences

- (+) Scripts written against k6/wrk/hey/vegeta habits work on RuStress; `--help` teaches the domain vocabulary.
- (−) One release of dual-name surface. Accepted deliberately over a permanent private vocabulary.
- A future 1.0 may drop deprecated aliases with its own changelog entry.
