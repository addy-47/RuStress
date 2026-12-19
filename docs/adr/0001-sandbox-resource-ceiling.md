# ADR-0001 — Resource ceiling: native OS-enforced sandbox on a child worker

- **Boundary:** cli. **Spec:** docs/cli/SPEC.md.

- **Status:** Accepted (2026-12-12, owner decision; amended 2026-12-12 and 2026-12-19). Implementation: 0.1.5–0.1.9 → 0.2.0; contract in `docs/cli/SPEC.md` ("Native sandbox ceiling" section; folded from the former sandbox spec 2026-12-19).
- **Context:** RuStress bounds *planned* work (concurrency semaphore, pool caps, ring, capture caps), but nothing enforces a hard ceiling at runtime. Peak RSS is a clean linear function of `--max-concurrency` × per-connection read buffer (≈750 KB/in-flight on 8 MB bodies; 1000 in-flight ≈ 750 MB measured). A misconfigured or hostile run can still pressure the host.

## Decision

Enforce ceilings with **always-on native OS limits** applied to a **child worker process** spawned by the binary:

1. **Supervisor / worker split:** The binary re-execs itself as a worker child (hidden internal subcommand) when sandbox enforcement is active. The parent **supervisor** owns the terminal (`TerminalGuard`), signals, and exit code; the child owns the load engine.
2. **CLI surface:** `--max-rss-mb <N>`, `--max-cpu-secs <N>`, `--cpus <N>`, and `--sandbox=auto|strict|off`.
   - `auto` (default): best-effort native ceiling. On Linux with cgroup v2 user scope available, uses `systemd-run --user --scope` with `MemoryMax` (`--max-rss-mb`), `CPUQuota` / cpuset (`--cpus`), and `RLIMIT_CPU` (`--max-cpu-secs`). On macOS, Windows, or Linux without cgroup v2 user scopes, falls back to the in-process RSS watchdog + Tokio worker cap (`--cpus`) and prints a warning on stderr.
   - `strict`: requires hard OS isolation; fails fast (exit `2` if unavailable before start, or exit `1` if scope setup fails at launch) instead of degrading to the watchdog.
   - `off`: disables the supervisor sandbox; existing `Config` bounds and caps still apply.
3. **Never use `RLIMIT_RSS` or `RLIMIT_AS`:**
   - `RLIMIT_RSS` is not enforced by the Linux kernel (since 2.6.24).
   - `RLIMIT_AS` caps virtual address space, not RSS. A threaded Rust/Tokio binary reserves large virtual arenas before touching physical pages, so mapping `--max-rss-mb` to `RLIMIT_AS` either aborts startup with `ENOMEM` at low RSS or protects nothing.
4. **On ceiling breach:** The supervisor restores the terminal, prints an actionable abort message on stderr naming the ceiling hit ("resource ceiling reached at X; lower --max-concurrency/--arrival-rate or raise --max-rss-mb"), exits `1`, and marks any partial export invalid.
5. **Library embedders (no binary supervisor):** Use the in-process RSS watchdog (`/proc/self/statm` on Linux, `mach_task_basic_info` on macOS) sampling at the stats cadence and cancelling the run via `CancellationToken` past `--max-rss-mb`, followed by graceful drain.

## Why not Docker

- **Daemon requirement:** requires a running container daemon and permissions many developer laptops and CI runners lack.
- **Latency distortion:** container bridge/NAT networking adds jitter and overhead to measured latencies and socket counts.
- **Distribution friction:** breaks single-binary `cargo install rustress` distribution.

## Why not pure in-process `rlimit`

- `rlimit` inside the terminal-owning process turns memory pressure into allocation failure → Rust abort → `Drop` skipped → terminal left in raw mode. That violates the P0 terminal invariant (`docs/tui/RULES.md` §5).
- A killed process writes no summary: the operator gets a corpse, not a measurement-invalid verdict.

## Consequences

- (+) Hard native OS ceiling on Linux cgroup v2; zero Docker dependency; terminal safety preserved under kill; portable fallback elsewhere.
- (−) Process supervision complexity: signal forwarding, child stdio/report hand-off, platform divergence. Mitigated by keeping the supervisor thin (spawn, limits, wait, forward exit).
- Existing design bounds remain the primary defence. The sandbox is the backstop, never a substitute. Host protection (this ADR) stays separate from target protection (error/latency circuit breaker).

## Amendment (2026-12-19, doc-hardening retro)

- **Correction:** Decision §5 names `/proc/self/statm`; shipped code samples `VmRSS` from `/proc/self/status` (`src/runner/engine.rs`). The shipped source wins; this note corrects the record.
- **Terminal-safety enforcement:** `TerminalGuard` must stay in the parent supervisor process, never in the sandboxed child. Known 0.2.0 gap: `run_tui` executes inside the worker, so a cgroup SIGKILL skips `Drop` and leaves the terminal in raw mode (watchdog path restores correctly). Closing this (supervisor-owned tty or supervisor-side restore on child kill) is required 0.3.0 work with a PTY SIGKILL test (`docs/eval/RULES.md`); until then this ADR's terminal-safety consequence "(+) terminal safety preserved under kill" holds only for the watchdog path, not cgroup kills.
