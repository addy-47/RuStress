# 10: Eager templates and zero-copy PreparedRequest

**Type:** build

**What to build:** Requests render from eagerly compiled templates held behind `Arc`, with `Bytes` bodies and pre-parsed headers: no per-request preprocess/hash, no string/vector clones, no re-parsed `HeaderValue`, no template context allocation for static requests. Invalid directives are template errors at startup.

**Layer:** templates + runner request/engine

**Blocked by:** 04, 05

**Non-goals:** No Phase 2 features (sandbox, renames, thresholds, `--json`, TUI visual overhaul). No scope beyond this ticket.

**Invariants touched:** F-08, F-28, F-29, F-30, F-41, source-review bug 4; `.agents/rules/` (matching file); `docs/specs/` Phase 1 target block.

**Verify:** Benches (release) show allocs/request down on static and templated paths; startup rejects bad `random_int`/`random_choice`/`random_line` and broken templates before first request. Plus per-ticket pipeline: Test Engineer baseline → Backend implement → Reviewer sign-off → one incremental commit.

**Status:** done (0.1.3 Phase 1)

- [x] `CompiledTemplate(Arc<str>)` + `compile()` with double-checked locking
- [x] Whitespace-tolerant alias rewrite; one render path
- [x] Empty `@file` ⇒ `(None, None)`, no Content-Type
- [x] Static headers `(HeaderName, HeaderValue)`; body `Option<Bytes>`
