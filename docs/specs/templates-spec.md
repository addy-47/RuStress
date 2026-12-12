# Templates Spec — RuStress

## Intent and scope

Templates inject per-request values into URLs, bodies, and headers, and supply file-backed data (`random_line`, `read_file`). Compilation is eager; file access is bounded and preloaded when literal; rendering never silently degrades on bad input.

## User stories

- **US-T1** As an operator, I want bad templates to fail at startup, so a run never discovers a typo at request 50,000.
- **US-T2** As an operator, I want credential/payload files served from a bounded cache, so a multi-megabyte wordlist works without unbounded memory.
- **US-T3** As an engineer, I want per-request rendering allocation-free of engine construction, so templating does not become the throughput ceiling.

## Behaviour rules

### Compilation and rendering

- **TP-1 (MUST)** Templates compile once at construction (`PreparedRequest::new`, script command at engine build). Render paths (`execute`, `execute_str`, runner rendering) share one compile+render path; `execute_str`/`execute` fast-path an already-compiled registration without re-preprocessing on an exact-text hit, and via a bounded raw→name map for alias forms.
- **TP-2 (MUST)** A `CompiledTemplate` handle is bound to its owning engine. Rendering on a foreign engine compiles the stored source there; a name collision never renders another engine's template.
- **TP-3 (MUST)** A `ParsedTemplate` handle renders its own source. If its name was re-parsed with different source, the handle recompiles its stored source instead of trusting the name.
- **TP-4 (MUST)** Compiled registries are capped at 256 entries each refusal past the cap is an explicit error, never silent eviction of in-use templates. Past the cap, new alias mappings stop being recorded and calls fall through to the preprocess path.
- **TP-5 (MUST)** Alias rewrite covers `userID`, `uuid`, `requestID` with any inner whitespace and optional `-` whitespace-control markers (`{{- userID -}}` renders `user_id` with trim semantics preserved).

### Directives

- **TP-6 (MUST)** `random_int(min, max)` with literal `min >= max`, and literal `random_choice([])`, are rejected at compile time. Non-literal arguments (expressions, variables) compile and fail explicitly at render. No directive ever degrades silently to `min`, `""`, or an empty pick.
- **TP-7 (MUST)** `random_line` on an empty/blank-only file is an explicit render error.
- **TP-8 (MUST)** `read_file` on a missing file is an explicit error naming the path.

### File cache

- **TP-9 (MUST)** One cache owner holds both maps under one accounting: at most 256 entries total and 64 MiB aggregate retained bytes, whichever binds first. Per-file ceiling is 64 MiB.
- **TP-10 (MUST)** Line charging is honest retained-memory accounting: per kept line, `2 × size_of::<String>() + 16 + max(len, 24)` (Vec slot, overallocation headroom, allocator chunk rounding). Charging streams as lines arrive and aborts the load the moment the running charge would exceed the remaining budget; no pre-reservation multiplier.
- **TP-11 (MUST)** File reads happen outside the cache lock (metadata size check, bounded streamed read with a hard `take(limit+1)`), serialised by one loader lock so at most one miss materialises at a time. Cache hits return `Arc` handles — zero per-request clone.
- **TP-12 (MUST)** `clear()` takes the loader lock before the cache lock: no in-flight load can resurrect a cleared entry.
- **TP-13 (MUST)** Literal `read_file`/`random_line` paths (plain string-literal arguments) preload through the cache at construction; a missing literal file fails construction. Dynamic paths load at render under the same caps.
- **TP-14 (MUST)** Blank lines are dropped from `random_line` pools, as before.

## Vocabulary

- **Templated request** — URL, body, any header value, or script command contains a directive; detection happens once at construction.
- **Literal path** — a plain quoted string argument to `read_file`/`random_line`, knowable and preloadable at construction.

## Decisions

- Eager compile over lazy first-render: failures surface at startup when the operator can fix them. Rejected: per-request compile (re-preprocess + re-hash per request).
- Rejection past registry caps over eviction: in-use templates are never silently replaced under a live run.
- Streaming charge-as-you-read over reserve-then-read: reservations based on file size misjudge both directions (the 33× defect).

## Verification

- Startup rejection tests (syntax, literal degenerates in URL/body/header/script).
- Cache bound tests: realistic mid-range workload (multi-MB wordlist of 100-byte lines) MUST load; adversarial many-short-lines file MUST refuse; aggregate cap spans both maps; clear-under-load postcondition.
- Alias rendering tests including whitespace-control forms; cross-engine handle test; stale parsed-handle test.

## Open questions

- Dynamic-path cache misses still perform file IO on the loader path at render; `spawn_blocking` offload is unexplored.
- A line-offset representation (single buffer + offsets) would cut per-line overhead structurally; Phase 2 candidate.
