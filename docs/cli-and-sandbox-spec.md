# Spec — 0.2.0 Contract: CLI Terminology, Sandbox Ceiling, Thresholds & TLS

> **Release status (2026-12-19).** Locks the 0.2.0 target contracts implemented across 0.1.5–0.1.9. Active 0.1.3 baseline behaviour lives in `docs/specs/`. Never use `RLIMIT_AS` or `RLIMIT_RSS` as an RSS ceiling (ADR-0001).

- **Status:** Locked contract for 0.1.5–0.1.9 → 0.2.0. Decisions: ADR-0001 (native sandbox), ADR-0002 (terminology & flags), ADR-0009 (TUI views & history).
- **Tier:** Production (`PRODUCT.md`). Every behaviour below lands with tests per `testing-governance.md`.

## 1. Terminology, Flags & Precedence (ADR-0002)

| Behaviour | Requirement |
|---|---|
| Precedence | `CLI > env > file > defaults`. Unset CLI/env values never overwrite lower tiers. Explicit missing `--config` exits `2`. |
| Durations | All duration flags/timeouts accept Go-style durations (`30s`, `2m`, `1h30m`, `500ms`) **and** bare-number seconds for back-compat. Invalid unit ⇒ exit `2` naming flag and expected forms. Parsing is pure and unit-tested. |
| `--vus` | Canonical closed-model flag, writes `num_users`. `--users`/`-n` remain visible deprecated aliases. |
| `--arrival-rate` | Canonical open-model flag, writes `target_rps`. `--rate`/`-r` remain visible deprecated aliases. |
| `--think-time` | Duration-parsed CLI flag for `think_time_ms` (default `0`, max `300_000 ms`). |
| `--stages` | Multi-stage ramp profile (planned 0.1.8). Implemented as pure functions of elapsed time (`runner/ramp.rs`); mutually exclusive with conflicting single-stage flags (exit `2`). |
| Conflicts | Passing both a canonical flag and its deprecated alias (e.g. `--vus` and `--users`), or both open- and closed-model flags (`--arrival-rate`/`--rate` with `--vus`/`--users`), exits `2` naming both. Last-one-wins is banned. |
| TLS & HTTP/2 | Default client verifies TLS certificates (unconditional `danger_accept_invalid_certs(true)` removed from default contract). Opt-in flags: `--insecure`, `--cacert <PATH>`, `--http2`. |
| Help text | Every flag states load model (open/closed), default, maximum, and memory consequence where applicable. Domain terms defined inline (`load-testing-domain.md`). |

## 2. Native OS Sandbox Ceiling (ADR-0001)

Always-on native OS isolation — **not Docker** (avoids daemon requirement, NAT latency distortion, and `cargo install rustress` friction).

| Behaviour | Requirement |
|---|---|
| Flags | `--max-rss-mb <N>` (0 = off), `--max-cpu-secs <N>` (0 = off), `--cpus <N>` (0 = auto/unpinned), `--sandbox=auto|strict|off` (default `auto`). Bounds named in `core/constants.rs` and validated before launch. |
| `--sandbox=auto` | Best-effort native isolation. Linux with cgroup v2 user scope: supervisor re-execs worker child under `systemd-run --user --scope` with `MemoryMax`, `CPUQuota`/cpuset, and `RLIMIT_CPU`. macOS/Windows/fallback: in-process RSS watchdog + Tokio worker cap (`--cpus`) with a stderr warning. |
| `--sandbox=strict` | Requires hard OS isolation; fails fast (exit `2` if unavailable at preflight, exit `1` if scope setup fails) rather than degrading to watchdog fallback. |
| `--sandbox=off` | Disables supervisor sandbox; `Config` bounds and caps remain active. |
| Banned mechanisms | `RLIMIT_RSS` (unenforced on Linux since 2.6.24) and `RLIMIT_AS` (caps virtual arenas, not RSS) MUST NOT be used. |
| Breach handling | Supervisor forwards SIGINT/SIGTERM, waits, restores terminal, prints actionable stderr message naming the ceiling hit, marks partial export invalid, and exits `1`. |
| Library path | Watchdog samples RSS at stats cadence (`/proc/self/statm` Linux, `mach_task_basic_info` macOS), cancels via `CancellationToken`, drains, flags partial summary invalid, and returns normally. |

## 3. Thresholds (Pass/Fail Gates)

- Repeatable `--threshold <metric><op><value>` (e.g. `p95<500ms`, `errors<1%`, `dropped=0`) evaluated purely against post-drain `StatsSnapshot` (never the retention ring).
- Breach ⇒ exit `1`, each breach named on stderr.
- Malformed threshold ⇒ exit `2` at startup, before workers spawn.

## 4. Output Hygiene

- `--json`: prints final summary as one JSON document on stdout (`schema_version: 2` fields + `thresholds` results). Banner/progress stay stderr/TTY-only. `--quiet` with `--json` prints only the JSON.
- `NO_COLOR`: honoured everywhere ANSI is emitted (clap `--help`, banners, TUI fallback to `mono`). Empty `NO_COLOR=""` is treated as unset.
- Exit codes: `0` success & thresholds passed, `1` runtime failure / panic / measurement invalid / sandbox breach / threshold breach (distinct stderr headlines), `2` invalid flags / conflict / malformed config or threshold / unavailable `--sandbox=strict`, `130` SIGINT/SIGTERM after drain.

## 5. Out of Scope for 0.2.0

`--type` test-type enum, distributed load generation, Docker-based sandboxing, Windows supervisor parity beyond watchdog + Tokio worker cap.
