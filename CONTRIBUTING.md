# Contributing to RuStress

Thank you for considering a contribution. This document describes how to set up a development environment, run the verification gates, and structure a change so it can be reviewed and merged.

## Ground rules

RuStress is a load generator that must never endanger the host it runs on. Two properties are architectural and override convenience:

1. **Bounded memory.** No state may grow with request count. Every new bound needs a named constant in `src/core/constants.rs`, a `validate()` rule where it is user-configurable, and a crash-safety test that goes red if the bound is removed.
2. **Honest measurement.** Open-loop mode drops and counts when saturated; it never queues silently. `service_time` and `latency` are never conflated, and bytes are counted from the response stream, never from `content_length()`.

`PRODUCT.md` states the product brief, tier, and non-goals. Behavioural contracts live in `docs/<engine|cli|tui|eval>/SPEC.md` and are the source of truth: code that contradicts a spec is defective until the spec is amended. Decisions live in `docs/adr/`; new behaviour needs an ADR first. Implementer invariants live in the matching boundary `RULES.md` — read sets by role are in `AGENTS.md` §0.

## Setup

Requires Rust 1.88 or later (edition 2024, pinned by `rust-toolchain.toml`).

```bash
git clone https://github.com/addy-47/RuStress.git
cd RuStress
```

**Every cargo invocation goes through the wrapper:**

```bash
./scripts/safe-cargo.sh build --release
```

`scripts/safe-cargo.sh` runs cargo under a cgroup v2 `MemoryMax` (6 GB default) with jobs pinned to 2. An uncapped build of this dependency tree has OOM-killed a 15 GB host twice. Do not raise the cap or the job count; exit 137/143 from the wrapper means the failsafe fired, not that the code is broken. Never run a build, a benchmark, and the load generator concurrently — verification is sequential.

## Verification gates

All gates, sequential, before opening a pull request (or run `make check`, which runs the same set including `doc`, examples, and the eval-grader tests):

```bash
./scripts/lint-gates.sh
./scripts/safe-cargo.sh fmt --check
./scripts/safe-cargo.sh clippy --all-targets -- -D warnings
./scripts/safe-cargo.sh test --all-targets
./scripts/safe-cargo.sh test --doc
./scripts/safe-cargo.sh build --examples
```

Before publishing, `cargo doc --no-deps` (via the wrapper) must also be warning-free. Zero `#[allow(...)]` suppressions: fix the lint, do not silence it. Benchmarks and performance work always run with `--release`.

## Testing

- **Zero mocks.** Tests stand up the real `DummyServer` (production axum code) on real sockets, or a real in-test axum/`TcpListener` server when a fixture needs a shape the dummy server does not have. Missing fixture behaviour means adding a real dummy route.
- Tests assert on observable exits at the production seam (engine → real socket → `StatsSnapshot` / report files / exit code), never on private state or call counts.
- Memory regression tests that allocate hundreds of megabytes stay `#[ignore]`d locally; run them explicitly with `./scripts/safe-cargo.sh test --test memory_bound_test -- --ignored`. Do not remove the `#[ignore]`.
- Every bound ships with a crash-safety test, and new crash-safety tests are mutation-checked: seed the defect, confirm the test goes red, revert, confirm green.
- Never lower a threshold to get green. A failing assertion is a finding about production code.

## Making a change

1. **Size it.** Keep changes surgical and in the right layer (`core` is a leaf with no subsystem knowledge; `cli` is a thin shell over the library; the runner hot path decides once at construction and takes a permit before spawning).
2. **Write the test first** where behaviour changes: a failing seam test against the spec, then the implementation.
3. **One logical change per commit.** Commit messages use Conventional Commits (`feat:`, `fix:`, `docs:`, `test:`, `refactor:`) with a scope where helpful, e.g. `fix(runner): enforce drain cap in read_response`.
4. **Propagate contract changes completely.** A flag, config, report-schema, or return-code change lands together with its spec section, `CHANGELOG.md` entry, README flag table, and tests. Renames keep a visible alias for one minor release with a changelog entry and an ADR (ADR-0002).
5. **Append to `docs/work_log.md`** — one entry per completed batch: what changed, the exact verification command and result, and any open blockers.

## Reporting bugs

Open an issue with: the exact command line and config file, RuStress version (`rustress --version` or the git commit), target type, and the observed vs expected behaviour. For measurement disputes, include the summary output — including the dropped/evicted counts — since a saturated-generator run is expected to look different from a valid one.
