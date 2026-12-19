# ADR-0007 — Zero-mock testing against the real dummy server

- **Boundary:** engine. **Spec:** docs/engine/SPEC.md.

- **Status:** Accepted (retroactive record, 2026-12-12).
- **Context:** A test that substitutes a fake HTTP client for a load generator tests the fake. The defects that matter here (percentile scale, saturation honesty, truncation, drain) only manifest across real sockets, real bodies, and real cancellation.

## Decision

No hand-written mocks for production interfaces in `tests/` or `benches/`. The `dummy` axum server is production code; tests stand it up on real sockets (ephemeral ports), add real in-test routers for specific statuses/latencies, use a raw `TcpListener` for malformed responses, and real tempfiles for file-backed templates. Missing fixture behaviour ⇒ add a route to `dummy`. Every memory bound carries a crash-safety test, mutation-validated (seed the defect → suite goes red → revert → green). Heavy memory tests (`/big` route) are `#[ignore]`d locally by design and run explicitly in CI on a disposable runner, because they allocate hundreds of MB on the developer's machine.

## Rejected alternatives

- Trait-based mock transports (`MockHttpClient`, stub responders).
- Un-ignored heavy memory tests in the default suite (took down the desktop session repeatedly).
- Snapshot/golden tests of internal calls instead of observable behaviour.

## Consequences

Tests are slower and need production seams (`DummyServer::router()` for port-0 binding, `/sized?bytes=N` for exact-boundary fixtures, public `TRUNCATION_MARKER`). The public library API is therefore also the test surface. Governance: `docs/engine/RULES.md` (Testing section).
