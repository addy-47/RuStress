# ADR-0001 — Resource ceiling: OS-enforced sandbox on a child worker

- **Status:** Accepted (2026-12-12, owner decision). Implementation: 0.1.3, per `docs/future/cli-and-sandbox-spec.md`. Not yet implemented.
- **Context:** RuStress bounds *planned* work (concurrency semaphore, pool caps, ring, capture caps), but nothing enforces a hard ceiling at runtime. Peak RSS is a clean linear function of `--max-concurrency` × per-connection read buffer (≈750KB/in-flight on 8MB bodies; 1000 in-flight ≈ 750MB measured). A misconfigured or hostile run can still pressure the host. The owner proposed OS `rlimit` self-limits; that mechanism as a pure in-process limit is unsafe here (below).

## Decision

Enforce ceilings with OS limits applied to a **child worker process** spawned by the binary:

1. The binary re-execs itself as a worker child (hidden internal subcommand) when a sandbox ceiling is configured (or always, per spec default). The parent **supervisor** owns the terminal (`TerminalGuard`), signals, and exit code; the child owns the load engine.
2. The supervisor applies `RLIMIT_AS` (virtual memory) and `RLIMIT_CPU` to the child before exec completes the run. `RLIMIT_RSS` is **not** used: the Linux kernel does not enforce it (since 2.6.24).
3. On child death by limit (SIGKILL/SIGXCPU/alloc abort), the supervisor restores the terminal, prints an actionable abort message on stderr ("resource ceiling reached at X; lower --max-concurrency/--rate or raise --max-rss"), exits non-zero, and marks any partial export invalid.
4. Library embedders (no binary supervisor) use the in-process watchdog path instead: RSS sampling at the stats cadence that cancels the run via `CancellationToken` past `--max-rss-mb`. Same flag, same semantics, different mechanism — documented in `--help`.

## Why not pure in-process `rlimit`

- `RLIMIT_AS` inside the terminal-owning process turns memory pressure into allocation failure → Rust abort → `Drop` skipped → terminal left in raw mode. That violates the P0 terminal invariant (`cli-and-tui.md` §5) to satisfy the P0 memory invariant. Unacceptable trade.
- A killed process writes no summary: the operator gets a corpse, not a measurement-invalid verdict.

## Amendment (2026-12-12, tech-lead review) — `RLIMIT_AS` row superseded

`RLIMIT_AS` caps virtual address space, not RSS. A threaded Rust/Tokio binary reserves large virtual arenas (glibc per-thread arenas, Tokio stacks) before touching physical pages, so mapping `--max-rss-mb` to `RLIMIT_AS` via a fudge factor either fails child startup with `ENOMEM` at low RSS or protects nothing. Amended mechanism for Phase 2: cgroup v2 `memory.max`/`cpu.max` via `systemd-run --user --scope` (the `scripts/safe-cargo.sh` mechanism) as the Linux primary; in-process RSS watchdog (`/proc/self/statm` on Linux, `mach_task_basic_info` on macOS) with graceful cancel + drain as the library fallback, hard abort as backstop; `RLIMIT_CPU` retained on the child. Host protection (this ADR) stays separate from target protection (error/latency circuit breaker). The supervisor/child split and terminal invariants above are unchanged. Phase 1 (0.1.3 hardening) implements none of this; it is Phase 2.

## Consequences

- (+) Hard OS ceiling; terminal safety preserved under kill; portable to non-Unix via the watchdog fallback.
- (−) Process supervision complexity: signal forwarding, child stdio/report hand-off, Windows divergence. Mitigated by keeping the supervisor thin (spawn, limits, wait, forward exit).
- The existing design bounds remain the primary defence. The sandbox is the backstop, sized from them (`--max-rss-mb` default derived from `max_concurrency`), never a substitute.
