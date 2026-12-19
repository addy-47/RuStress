---
description: Build-host safety, target threat model, secret handling, and resource sandboxing for RuStress. Calibrated from upstream infra-and-security (no Docker/cloud topology here). Read before changing build scripts, CI, sandbox limits, or anything that handles target-supplied data or credentials.
---

# RuStress — Infra, Build Safety & Security

There is no `infra/`, no Docker, no cloud deployment: the deployment target is a single desktop binary (`PRODUCT.md`). Upstream container/cloud clauses do not apply. The real "infrastructure" risks are the build host and the untrusted target.

## 1. Build memory safety (P0)

- **Every cargo invocation goes through `./scripts/safe-cargo.sh`** (cgroup v2 `MemoryMax`, 6G default). An uncapped release build OOM-killed this 15GB/8-core host twice. `.cargo/config.toml` pins `jobs = 2` — do not raise it.
- Exit 137/143 from the wrapper = the failsafe firing, not a bug. Lower jobs before raising memory; confirm headroom with `free -g` first. Never run a build, a benchmark, and the load generator concurrently — verification is sequential.
- This rule binds subagents too. No agent raises the cap or job count on its own initiative.

## 2. Threat model: the target is hostile by default

A load generator points at servers it does not control. Assume every response is adversarial:

| Surface | Rule |
|---|---|
| Response bodies | Streamed, counted, never materialised; capture capped (2KB) with explicit truncation marker; drain stops at `MAX_DRAINED_BODY_BYTES` (8 MiB) and drops the response, closing the keep-alive socket (F-06) |
| Error text | Key space capped (64) + overflow bucket; a unique string per request must not grow a map |
| Template files | Paths may be target-influenced (`{{ read_file(...) }}`); cache capped by **aggregate bytes** (256 entries shared, 64 MiB total across both maps — see `architecture-invariants.md` §6) |
| URLs/headers | Validated at construction; control characters rejected (`--cookie` parser is the model) |
| Anything per-request | Bounded by a named constant (§3 of `architecture-invariants.md`) or it does not ship |

## 3. Sandbox / resource ceiling

Design bounds (semaphores, pool caps, ring) limit *planned* work; they are not a runtime kill-switch. Shipped in 0.2.0 (ADR-0001, contract in `docs/specs/cli-spec.md` "Native sandbox ceiling"): a terminal-owning supervisor re-execs the load engine as a **child worker** under `systemd-run --user --scope` (`MemoryMax`/`CPUQuota`/`RLIMIT_CPU`) on Linux cgroup v2, with an in-process RSS watchdog fallback under `--sandbox=auto`. Hard invariants:

- A limit kill must never skip terminal restoration (`cli-and-tui.md` §5). Never `rlimit` the supervisor process itself.
- `RLIMIT_RSS` is unenforced on modern Linux. **`RLIMIT_AS` is not an RSS proxy:** it caps virtual address space, and a threaded Rust/Tokio binary reserves large virtual arenas at startup, so a fudge factor either panics the child with `ENOMEM` at ~20 MB RSS or protects nothing (tech-lead review of ADR-0001). Mechanism: cgroup v2 `MemoryMax`/`CPUQuota` via `systemd-run --user --scope` (the `safe-cargo.sh` mechanism) as primary; in-process RSS watchdog (`/proc/self/statm`, graceful cancel + drain) as library/fallback path; `RLIMIT_CPU` on the child (CPU limits are accurate).
- Host protection (above) and target protection (error-rate/latency circuit breaker, k6 `abortOnFail` style) are separate concepts. Never merge them into one flag.
- Library embedders get the in-process watchdog path; the supervisor pattern is a binary concern.

## 4. Secrets

- Header/cookie values are credentials (auth tokens, session cookies). Never log them, never include them in reports, errors, or `tracing` spans. Parse errors name the flag, not the value.
- No secret lives in the repo. Tokens used in examples are placeholders (`abc123`).

## 5. Release hygiene

`cargo publish` excludes `.agents/` and `/docs/skills` (see `exclude` in `Cargo.toml`); check that list when adding top-level paths. `cargo doc --no-deps` warning-free and clippy `-D warnings` clean before publishing (see `stack-conventions.md`).
