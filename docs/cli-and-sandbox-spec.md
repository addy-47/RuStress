# Spec — Phase 2: CLI terminology, sandbox ceiling, thresholds

> **Phase split (2026-12-12).** Version 0.1.3 is Phase 1 hardening only (specs in `docs/specs/`, tickets in `.scratch/phase1-hardening/`). Everything in this document is Phase 2 (post-0.1.3). The `RLIMIT_AS` sandbox row in §2 is superseded by the ADR-0001 amendment: cgroup v2 primary, RSS watchdog fallback. `NO_COLOR` stripping moves into Phase 1; `--json` and thresholds stay Phase 2.

- **Status:** Draft for Phase 2 implementation (calibrated 2026-12-12; amended 2026-12-12). Decisions: ADR-0001 as amended (sandbox), ADR-0002 (renames).
- **Tier:** Production (`PRODUCT.md`). Every behaviour below lands with tests per `testing-governance.md`; sandbox + rename paths are `create-test` → `qa` → `mutate` mandatory.

## 1. Terminology and flags (ADR-0002)

| Behaviour | Requirement |
|---|---|
| Durations | All duration flags/timeouts accept `30s`, `2m`, `1h30m` **and** bare seconds (back-compat). Invalid unit ⇒ exit `2`, message names the flag and expected forms. Parsing lives in `core` (leaf) or `cli`? — decide in plan; must be unit-tested pure. |
| `--vus` | Canonical closed-model flag, writes `num_users`. `--users`/`-n` remain visible aliases with deprecation note. |
| `--arrival-rate` | Canonical open-model flag, writes `target_rps`. `--rate`/`-r` remain visible aliases. |
| `--think-time` | New CLI flag for `think_time_ms` (duration-parsed; config key unchanged). |
| Help text | Every flag states model (open/closed), default, and bound consequence where applicable. Domain terms defined inline (`load-testing-domain.md`). |

Conflict rule: passing both a flag and its alias — last one wins is **banned** (ambiguous). Prefer: error exit `2` naming both. Decide explicitly in plan; either way, test it.

## 2. Sandbox ceiling (ADR-0001)

| Behaviour | Requirement |
|---|---|
| Flags | `--max-rss-mb <N>` (0 = off), `--max-cpu-secs <N>` (0 = off). Validate: bounds named in `constants.rs`, `validate()` rules, maxima documented. |
| Binary path | Supervisor re-execs worker child under cgroup v2 `memory.max`/`cpu.max` (`systemd-run --user --scope`); `RLIMIT_CPU` on the child. `RLIMIT_AS` is **not** used as an RSS proxy (ADR-0001 amendment). Supervisor forwards SIGINT/SIGTERM, waits, restores terminal, maps child death to exit `1` with stderr message naming the ceiling hit. |
| Library path | Watchdog samples RSS each stats tick; past ceiling ⇒ cancel token ⇒ drain ⇒ partial summary flagged invalid; `LoadEngine::run` returns normally so embedders decide exit codes. |
| Tests | Real dummy target + `/big`: run with ceiling below steady RSS ⇒ run aborts before host pressure, terminal-guard structural test still green, exit code asserted. Positive control: same run with ceiling off completes. `#[ignore]` the heavy variant per hazard rule. Non-Unix: watchdog-only test path. |

## 3. Thresholds (k6-style pass/fail gates)

- Flags/config: repeatable `--threshold <metric><op><value>` (e.g. `p95<500ms`, `errors<1%`, `dropped=0`) on `StatsSnapshot` after drain. Breach ⇒ exit `1`, each breach named on stderr. Malformed threshold ⇒ exit `2` at startup, before workers spawn.
- Evaluation is pure and unit-tested; no threshold may read the retention ring.

## 4. Output hygiene

- `--json`: final summary as one JSON document on stdout (schema = `_summary.json` fields + `thresholds` results); banner/progress stay stderr/TTY-only. `--quiet` with `--json` prints only the JSON.
- `NO_COLOR`: honoured everywhere ANSI is emitted, including `--help` banner (clap colour control) and TUI theme fallbacks. Non-TTY stdout disables colour/spinners (verify existing auto-suppression; close gaps).
- Exit codes per `cli-and-tui.md` §2 table; sandbox abort and threshold breach both `1` but with distinct stderr headlines tests can match.

## 5. Out of scope for 0.1.3

Multi-stage ramps, `--type` test-type enum, distributed generation, Windows supervisor parity beyond watchdog fallback.
