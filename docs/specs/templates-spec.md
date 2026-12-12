# RuStress Templates — Current-State Specification

> **Phase 1 target (0.1.3) — source of truth.** The block below supersedes 0.1.2 descriptions where they conflict. Locked decisions: eager compile in `PreparedRequest::new` via `CompiledTemplate(Arc<str>)` + `TemplateEngine::compile()` (preprocess once, whitespace-tolerant aliases `{{ userID }}`/`{{ uuid }}`/`{{ requestID }}`); one shared cache cap — 256 entries and `MAX_TEMPLATE_CACHE_TOTAL_BYTES` (64 MiB) aggregate across both maps; compiled templates capped at `MAX_COMPILED_TEMPLATES` (256) in both registries; `get_lines` returns `Arc<Vec<String>>`, `get_raw` returns `Arc<str>` (zero per-request clone); file reads happen outside the write lock; `random_int(min >= max)`, `random_choice([])`, and empty `random_line` files are explicit template errors, never silent fallbacks.


## 1. Header

| Item | Value |
| :--- | :--- |
| Version | 0.1.2 (`Cargo.toml:3`) |
| Status | Current-state (as-is). Code is the source of truth. |
| Seam | Templates (`src/templates/`), plus the `PreparedRequest` integration in `src/runner/request.rs` |
| Source files | `src/templates/engine.rs`, `src/templates/cache.rs`, `src/templates/context.rs`, `src/templates/mod.rs`, `src/runner/request.rs` (integration only), `src/core/constants.rs:36-48` |

This document states what the code does today.
This document flags every point where code and rules or docs disagree.
This document does not propose a target design.

## 2. Intent and Scope

The seam renders per-request dynamic values into a request URL, header values, and body.
The seam reads whole files for two directives.
The seam caches file content for the life of one engine instance.

In scope:

- The five custom functions the engine registers.
- The one context variable the engine passes.
- The Go-style alias rewriting the engine performs.
- Template compilation and caching inside `TemplateEngine`.
- File caching, file-size refusal, and cache-full refusal inside `FileCache`.
- The `PreparedRequest` detection and render integration (full runner contract lives in the runner spec).

Out of scope:

- Scheduling, permits, cancellation, and result recording. The runner spec owns these.
- Script (non-HTTP) command rendering. `src/runner/executor.rs:180-196` also calls `execute_str`. This spec cross-references that call only.
- CLI flags and config-file parsing. The CLI spec owns these.
- Any minijinja built-in filter or statement semantics. The engine exposes the full minijinja language. This spec does not enumerate built-ins.

## 3. Vocabulary

- **Template directive**: a `{{ ... }}` expression in a string. The runner detects a directive by one test only: the string contains `{{` (`src/runner/request.rs:143-145`).
- **Templated request**: a `PreparedRequest` where the URL, the body, or at least one header value contains `{{`. The test is `is_templated()` (`src/runner/request.rs:94-98`).
- **Static part**: a URL, body, or header value with no `{{`. The code sends it verbatim and never renders it.
- **Templated part**: a URL, body, or header value with `{{`. The code renders it on every request build.
- **File cache**: the entry-counted, size-counted store inside `FileCache`. It holds file lines and raw file text in two separate maps (`src/templates/cache.rs:12-17`).
- **Compiled template**: a template source already registered in the shared minijinja `Environment` under a generated name (`__compiled_N`).
- **Engine**: one `TemplateEngine` instance. One engine owns one `Environment`, one file cache, and two template maps (`src/templates/engine.rs:38-51`).

## 4. User Stories

- TP-1: As a load-test operator, I inject a fresh UUID into each request. The template calls `{{ uuid() }}`.
- TP-2: As a load-test operator, I inject the current virtual-user identity. The template reads `{{ user_id }}` or the exact alias `{{userID}}`.
- TP-3: As a load-test operator, I inject a random integer. The template calls `{{ random_int(min, max) }}`.
- TP-4: As a load-test operator, I pick one value from a list. The template calls `{{ random_choice([...]) }}`.
- TP-5: As a load-test operator, I pick one line from a credential or data file. The template calls `{{ random_line(path) }}`.
- TP-6: As a load-test operator, I inject whole file content. The template calls `{{ read_file(path) }}`.
- TP-7: As a library embedder, I reuse one engine for a whole run. Compilation happens once per distinct template text.
- TP-8: As an operator, I see a failed result when rendering fails. The run does not send a half-rendered request.
- TP-9: As an operator, I keep host memory bounded when templates name many files. The file cache refuses new entries at its ceiling.

## 5. Behaviour Rules

### 4.1 Environment Construction and Compilation Timing

- TP-B01: `TemplateEngine::new()` MUST construct exactly one minijinja `Environment` (`src/templates/engine.rs:54-66`).
- TP-B02: `TemplateEngine::new()` MUST register the five custom functions once, at construction (`src/templates/engine.rs:57`, `src/templates/engine.rs:166-211`).
- TP-B03: The production path MUST share one engine. `LoadEngine::new` creates one `Arc<TemplateEngine>` and passes it to `PreparedRequest::new` (`src/runner/engine.rs:57-60`).
- TP-B04: Each virtual-user task MUST clone the same `Arc<TemplateEngine>` (`src/runner/engine.rs:151`). Each scheduled open-loop task MUST clone the same `Arc<TemplateEngine>` (`src/runner/engine.rs:274`).
- TP-B05: No production code path MUST construct a new `Environment` per request. A search of `src/` finds `Environment::new()` only in `TemplateEngine::new` (`src/templates/engine.rs:56`).
- TP-B06: Compilation MUST be lazy. `PreparedRequest::new` MUST NOT compile or validate any template (`src/runner/request.rs:40-91`). The first render of a distinct processed text MUST compile it (`src/templates/engine.rs:70-92`, `src/templates/engine.rs:143-147`).
- TP-B07: After the first compile, identical processed text MUST resolve to the registered name without a second compile (`src/templates/engine.rs:71-73`). The lookup key is the processed source string (`src/templates/engine.rs:46-48`, `src/templates/engine.rs:87-89`).
- TP-B08: `execute_str` MUST preprocess, then compile-once, then render (`src/templates/engine.rs:143-147`). `PreparedRequest::build` calls `execute_str` once per templated part per request (`src/runner/request.rs:111-132`, `src/runner/request.rs:166-169`).
- TP-B09: `execute` (the `ParsedTemplate` path) MUST compile-once and render. `execute` MUST NOT preprocess (`src/templates/engine.rs:128-135`).
- TP-B10: `parse` MUST preprocess, register the source under the caller name, and store the processed source (`src/templates/engine.rs:108-122`). No code in `src/` calls `parse` or `execute`. Both are public API only.
- TP-B11: Rendering MUST hold the environment read lock during `tmpl.render(...)` (`src/templates/engine.rs:95-105`). Compilation MUST take the environment write lock (`src/templates/engine.rs:82-85`).
- TP-B12: `compile_once` MUST allocate each generated name from one atomic counter (`src/templates/engine.rs:77-80`). The counter starts at 0 per engine (`src/templates/engine.rs:64`).

### 4.2 Detection: What Counts as Templated

- TP-B13: Detection MUST be the substring test `contains("{{")` (`src/runner/request.rs:143-145`). The code checks no closing marker and no directive validity.
- TP-B14: `PreparedRequest::new` MUST classify the URL once, at construction (`src/runner/request.rs:44`).
- TP-B15: `PreparedRequest::new` MUST classify each header value once. Static headers and templated headers go into two separate vectors (`src/runner/request.rs:63-76`).
- TP-B16: `PreparedRequest::new` MUST classify the inline body once, and the `@file` body after loading it (`src/runner/request.rs:46-57`, `src/runner/request.rs:152-158`). A body is either wholly static or wholly templated. The code does not split a body into segments.
- TP-B17: `is_templated()` MUST return true when the URL template is present, the body template is present, or `templated_headers` is non-empty (`src/runner/request.rs:94-98`).
- TP-B18: Header names and the HTTP method MUST never be templated. The code validates them as static values (`src/runner/request.rs:41-42`, `src/runner/request.rs:66-67`).
- TP-B19: A part with only `{% ... %}` syntax and no `{{` MUST stay static in the runner path. The code sends it verbatim.
- TP-B20: A static part MUST be sent verbatim on every request. `build` renders only the templated parts (`src/runner/request.rs:111-132`).

### 4.3 Context Variables

- TP-B21: The engine MUST pass exactly one context variable: `user_id` (`src/templates/engine.rs:101-103`).
- TP-B22: `TemplateContext` MUST carry only `user_id: String` (`src/templates/context.rs:3-11`).
- TP-B23: No other context variable MUST be passed. In particular, the code passes no `uuid` variable, because that name is reserved for the `uuid()` function (`src/templates/engine.rs:124-127`).
- TP-B24: In closed-loop mode, `user_id` MUST be one fresh UUID v4 string per virtual-user task, reused for every iteration of that task (`src/runner/engine.rs:154`, `src/runner/engine.rs:163`).
- TP-B25: In open-loop mode, `user_id` MUST be one fresh UUID v4 string per scheduled request (`src/runner/engine.rs:278`).
- TP-B26: An empty `user_id` MUST be accepted. It renders as an empty string (`src/templates/context.rs:2`, `src/runner/request.rs:383-397` test).

### 4.4 Directives

#### `{{ user_id }}` and `{{userID}}`

- TP-B27: `{{ user_id }}` MUST render the `user_id` context value verbatim (`src/templates/engine.rs:101-103`).
- TP-B28: The exact string `{{userID}}` MUST be rewritten to `{{ user_id }}` before compilation (`src/templates/engine.rs:220`).
- TP-B29: Only the exact no-space form is rewritten. `{{ userID }}` with spaces is not rewritten. The code replaces three literal strings only (`src/templates/engine.rs:218-224`). See Open Questions.

#### `{{ uuid() }}`, `{{uuid}}`, `{{requestID}}`

- TP-B30: `uuid()` MUST return a new UUID v4 string on each evaluation (`src/templates/engine.rs:177`).
- TP-B31: The exact strings `{{uuid}}` and `{{requestID}}` MUST be rewritten to `{{ uuid() }}` before compilation (`src/templates/engine.rs:221-222`). Each rewritten occurrence evaluates `uuid()` separately.
- TP-B32: Spaced variants such as `{{ uuid }}` are not rewritten by the preprocessor. See Open Questions.

#### `{{ random_int(min, max) }}`

- TP-B33: `random_int` MUST take two `i64` arguments (`src/templates/engine.rs:169`).
- TP-B34: When `min < max`, the result MUST lie in `[min, max)`. The upper bound is exclusive (`src/templates/engine.rs:173`).
- TP-B35: When `min >= max`, the function MUST return `min`. It MUST NOT error (`src/templates/engine.rs:170-171`).
- TP-B36: No test pins TP-B34 or TP-B35. See Section 9.

#### `{{ random_choice([...]) }}`

- TP-B37: `random_choice` MUST take one `Vec<String>` argument (`src/templates/engine.rs:179`).
- TP-B38: For a non-empty list, the function MUST return one element chosen by index in `0..len` (`src/templates/engine.rs:182-185`).
- TP-B39: For an empty list, the function MUST return an empty string. It MUST NOT error (`src/templates/engine.rs:180-181`).
- TP-B40: The engine doc comment shows a variadic form `random_choice(a, b, c)` (`src/templates/engine.rs:35`). The registered signature takes one list. The README shows the list form (`README.md:222`). See Deviations.

#### `{{ random_line(path) }}`

- TP-B41: `random_line` MUST load lines through `FileCache::get_lines` (`src/templates/engine.rs:188-199`).
- TP-B42: The line cache MUST drop blank lines. A line whose trimmed form is empty is dropped. Kept lines are stored untrimmed (`src/templates/cache.rs:66-70`).
- TP-B43: For a non-empty line list, the function MUST return one line chosen by index in `0..len` (`src/templates/engine.rs:196-197`).
- TP-B44: For an empty line list (empty file, or a file of blank lines only), the function MUST return an empty string. It MUST NOT error (`src/templates/engine.rs:193-195`).
- TP-B45: A missing, oversized, or cache-refused file MUST fail the render. The function maps the cache error to a minijinja `InvalidOperation` error (`src/templates/engine.rs:192`, `src/templates/engine.rs:237-239`).
- TP-B46: The returned line MUST NOT be re-rendered as a template. The engine renders the outer template once.

#### `{{ read_file(path) }}`

- TP-B47: `read_file` MUST load content through `FileCache::get_raw` (`src/templates/engine.rs:201-207`).
- TP-B48: The raw cache MUST store the whole file as text. Loading uses `fs::read_to_string` (`src/templates/cache.rs:94-95`). Invalid UTF-8 therefore fails the load.
- TP-B49: The returned content MUST NOT be re-rendered as a template.
- TP-B50: A missing, oversized, or cache-refused file MUST fail the render with an `InvalidOperation` template error (`src/templates/engine.rs:205`, `src/templates/engine.rs:237-239`).
- TP-B51: The path argument MUST be used exactly as written. The code performs no canonicalisation, no allowlist check, and no confinement (`src/templates/cache.rs:46`, `src/templates/cache.rs:77`).

#### Preprocessing (Go-style aliases)

- TP-B52: `preprocess` MUST perform exactly three literal replacements: `{{userID}}` → `{{ user_id }}`, `{{uuid}}` → `{{ uuid() }}`, `{{requestID}}` → `{{ uuid() }}` (`src/templates/engine.rs:218-224`).
- TP-B53: Replacement MUST be a plain substring replacement over the whole source. The code does not parse the template before replacement.
- TP-B54: `execute_str` MUST preprocess on every call (`src/templates/engine.rs:144`). `parse` MUST preprocess at parse time (`src/templates/engine.rs:110`). `execute` MUST NOT preprocess (`src/templates/engine.rs:133`).

### 4.5 File Cache

- TP-B55: `FileCache` MUST hold two independent maps: lines and raw text (`src/templates/cache.rs:12-17`).
- TP-B56: Each map MUST refuse a new entry when its entry count reaches `MAX_CACHED_TEMPLATE_FILES` (256) (`src/templates/cache.rs:28-33`, `src/core/constants.rs:42`).
- TP-B57: The count check MUST run before the size check, and only for a key that is not already cached (`src/templates/cache.rs:61`, `src/templates/cache.rs:92`).
- TP-B58: A new file MUST be refused when its metadata length exceeds `MAX_TEMPLATE_FILE_BYTES` (64 MiB) (`src/templates/cache.rs:34-41`, `src/core/constants.rs:48`). A file of exactly 64 MiB passes the check.
- TP-B59: The cache MUST key entries by the exact path string given. Different spellings of one file are different entries (`src/templates/cache.rs:50`, `src/templates/cache.rs:72`, `src/templates/cache.rs:97`).
- TP-B60: A cache hit MUST return without re-reading the file and without re-checking size or count (`src/templates/cache.rs:48-53`, `src/templates/cache.rs:78-84`).
- TP-B61: Cached content MUST stay stale for the life of the cache. Only `clear()` empties both maps (`src/templates/cache.rs:107-110`). No code in `src/` calls `clear()` or `exists()` (`src/templates/cache.rs:102-104`).
- TP-B62: A cache miss MUST read the file while holding that map's write lock (`src/templates/cache.rs:56-73`, `src/templates/cache.rs:87-98`).
- TP-B63: Each map MUST enforce the 256-entry bound separately. The combined ceiling is therefore 512 entries. See Deviations.
- TP-B64: No aggregate byte bound exists across entries. Each entry alone is bounded by TP-B58.

### 4.6 `@file` Body Integration

- TP-B65: A body starting with `@` MUST be loaded once, in `PreparedRequest::new`, through `engine.file_cache().get_raw(path)` (`src/runner/request.rs:48-54`).
- TP-B66: A missing, oversized, or refused `@file` body MUST fail `PreparedRequest::new`. The error text is `failed to load body file '{path}': {e}` (`src/runner/request.rs:52-53`).
- TP-B67: Loaded `@file` content MUST then pass the same `{{` classification as an inline body (`src/runner/request.rs:54`). Templated file content renders per request. Static file content is sent verbatim.
- TP-B68: The `@` path MUST NOT be spliced into a template literal. The code loads the file first, then classifies its content (`src/runner/request.rs:35-39`).

## 6. Interface Shape

Module re-exports (`src/templates/mod.rs:3-9`): `cache`, `context`, `engine` stay public. `FileCache`, `TemplateContext`, `TemplateEngine` are re-exported at `rustress::templates::`.

| Type | Signature | Meaning |
| :--- | :--- | :--- |
| `TemplateEngine` | `pub struct TemplateEngine` (`src/templates/engine.rs:38`) | Shared renderer. Owns the one `Environment`, the file cache, the compiled-name map, the parsed-template map, and the name counter. |
| `TemplateEngine::new` | `pub fn new() -> Self` (`src/templates/engine.rs:54`) | Builds the file cache and the one `Environment`. Registers the five functions. |
| `TemplateEngine::parse` | `pub fn parse(&self, name: &str, text: &str) -> anyhow::Result<ParsedTemplate>` (`src/templates/engine.rs:108`) | Preprocesses, registers under `name`, stores the processed source, returns it as `Arc<String>`. No internal caller exists. |
| `TemplateEngine::execute` | `pub fn execute(&self, template: &ParsedTemplate, ctx: &TemplateContext) -> anyhow::Result<String>` (`src/templates/engine.rs:128`) | Compiles by source text, then renders. No preprocessing. No internal caller exists. |
| `TemplateEngine::execute_str` | `pub fn execute_str(&self, text: &str, ctx: &TemplateContext) -> anyhow::Result<String>` (`src/templates/engine.rs:143`) | The production render path. Preprocesses every call, compiles once per distinct processed text, renders. |
| `TemplateEngine::compiled_template_count` | `pub fn compiled_template_count(&self) -> usize` (`src/templates/engine.rs:153`) | Returns the compiled-map length. It does not count `parse` registrations. |
| `TemplateEngine::file_cache` | `pub fn file_cache(&self) -> &Arc<FileCache>` (`src/templates/engine.rs:158`) | Exposes the cache. `PreparedRequest::new` uses it for `@file` bodies. |
| `ParsedTemplate` | `pub type ParsedTemplate = Arc<String>` (`src/templates/engine.rs:12`) | Processed source text. It is not a compiled-template handle. |
| `TemplateContext` | `pub struct TemplateContext { pub user_id: String }` (`src/templates/context.rs:3-6`) | The only per-render input. `user_id` is public and unvalidated. |
| `TemplateContext::new` | `pub fn new(user_id: String) -> Self` (`src/templates/context.rs:9`) | Constructs the context. Also derives `Default` (empty `user_id`). |
| `FileCache::get_lines` | `pub fn get_lines(&self, path: &str) -> anyhow::Result<Vec<String>>` (`src/templates/cache.rs:46`) | Returns cached non-blank lines, or loads them under the write lock. Returns a clone. |
| `FileCache::get_raw` | `pub fn get_raw(&self, path: &str) -> anyhow::Result<String>` (`src/templates/cache.rs:77`) | Returns cached file text, or loads it under the write lock. Returns a clone. |
| `FileCache::exists` | `pub fn exists(&self, path: &str) -> bool` (`src/templates/cache.rs:102`) | Disk existence check. No internal caller exists. |
| `FileCache::clear` | `pub fn clear(&self)` (`src/templates/cache.rs:107`) | Empties both maps. No internal caller exists. |
| `PreparedRequest::new` | `pub fn new(cfg: &Config, engine: &TemplateEngine) -> anyhow::Result<Self>` (`src/runner/request.rs:40`) |input classifies URL, headers, body. Loads `@file` bodies. Never compiles templates. |
| `PreparedRequest::is_templated` | `pub fn is_templated(&self) -> bool` (`src/runner/request.rs:94`) | True when any part needs rendering. |
| `PreparedRequest::build` | `pub fn build(&self, client: &Client, engine: &TemplateEngine, ctx: &TemplateContext) -> Result<RequestBuilder, String>` (`src/runner/request.rs:105`) | Renders templated parts, then builds the request. Render failure returns `Err(String)`. |

## 7. Constants and Bounds

| Name | Value | Why (per code comment) | Location |
| :--- | :--- | :--- | :--- |
| `MAX_CACHED_TEMPLATE_FILES` | `256` | Bounds distinct paths per cache map. A template path may embed a per-request UUID (`src/core/constants.rs:36-42`). | `src/core/constants.rs:42` |
| `MAX_TEMPLATE_FILE_BYTES` | `64 * 1024 * 1024` (64 MiB) | Largest file the cache reads into memory. Paths may be target- or user-supplied (`src/core/constants.rs:44-48`). | `src/core/constants.rs:48` |

Observed absences (no named constant exists):

- No bound on the compiled-template map (`src/templates/engine.rs:46`). No bound on the environment template registry.
- No bound on the `templates` map written by `parse` (`src/templates/engine.rs:48`).
- No aggregate byte bound across cache entries (TP-B64).
- No bound on template source length.

## 8. Errors and Failure Paths

Parse and render errors:

- TP-E01: A syntax error at compile time MUST return `failed to parse template: {e}` from `compile_once` (`src/templates/engine.rs:84-85`), or `failed to parse template '{name}': {e}` from `parse` (`src/templates/engine.rs:115`).
- TP-E02: A failed compile MUST NOT insert into the compiled map. The next call retries with a new generated name (`src/templates/engine.rs:77-89`).
- TP-E03: A missing compiled name at render time MUST return `failed to get template: {e}` (`src/templates/engine.rs:97-99`).
- TP-E04: A render evaluation error MUST return `failed to render template: {e}` (`src/templates/engine.rs:104`).

File errors:

- TP-E05: A cache-full refusal MUST name the bound and the path: `template file cache is full (256 entries); refusing '{path}'` (`src/templates/cache.rs:30-32`).
- TP-E06: An oversized refusal MUST name the actual length and the limit (`src/templates/cache.rs:38-40`).
- TP-E07: A metadata failure MUST return `failed to read metadata for '{path}': {e}` (`src/templates/cache.rs:35`).
- TP-E08: A read failure MUST return `failed to read file '{path}': {e}` (`src/templates/cache.rs:64`, `src/templates/cache.rs:95`).
- TP-E09: Inside a template, each file error MUST surface as a render error, not an empty string. The mapping uses minijinja `InvalidOperation` (`src/templates/engine.rs:237-239`).

Effect on the request:

- TP-E10: Template parse errors MUST NOT fail `PreparedRequest::new`. They surface at first `build`, per TP-B06.
- TP-E11: In `PreparedRequest::build`, the first failing part MUST abort the build. Order is: URL, templated headers in order, body (`src/runner/request.rs:111-132`). The error string is `template render failed: {e}` (`src/runner/request.rs:166-168`).
- TP-E12: A failed build MUST send no HTTP request. The executor records one failed outcome with status 0, zero bytes, and the error message, then returns (`src/runner/executor.rs:45-58`). The run continues.
- TP-E13: An `@file` load failure MUST fail construction, before any request (`src/runner/request.rs:52-53`, TP-B66). This is the one template-adjacent failure that stops the run at startup.
- TP-E14: An empty rendered URL MUST fail the build: `request url is empty` (`src/runner/request.rs:115-117`).
- TP-E15: An empty rendered header value MUST NOT fail the build (`src/runner/request.rs:383-397` test).
- TP-E16: In script mode, a render failure MUST record a failed script outcome and MUST NOT run the raw command (`src/runner/executor.rs:180-196`). The runner spec owns the full script contract.

## 9. Verification: Existing Test Coverage

Unit tests inside the seam:

| Test | Pins | Location |
| :--- | :--- | :--- |
| `repeated_renders_do_not_recompile_the_template` | 100 identical `execute_str` calls keep `compiled_template_count` constant (single thread) | `src/templates/engine.rs:246-263` |
| `a_missing_template_file_is_an_error_not_an_empty_body` | `read_file` on a missing path returns `Err` | `src/templates/engine.rs:266-275` |
| `the_key_space_is_bounded_under_distinct_paths` | 256 distinct raw entries accepted; the 257th is refused | `src/templates/cache.rs:118-137` |
| `an_oversized_file_is_refused_before_it_is_read` | A sparse file of `MAX_TEMPLATE_FILE_BYTES + 1` is refused; the message contains `byte limit` | `src/templates/cache.rs:140-155` |
| `a_cached_file_stays_available_after_the_ceiling_is_reached` | The same file reads back twice. Note: the body never fills the ceiling, despite the name. | `src/templates/cache.rs:158-171` |

Integration-side tests in `src/runner/request.rs` (template-relevant):

- Static request needs no rendering: `src/runner/request.rs:196-198`.
- Templated URL and templated header detection: `src/runner/request.rs:201-212`.
- `@file` body with directives renders per request (classification only): `src/runner/request.rs:233-246`.
- Static `@file` body sent verbatim: `src/runner/request.rs:249-258`.
- Missing `@file` body rejected at construction: `src/runner/request.rs:261-268`.
- Body path containing a quote does not break parsing: `src/runner/request.rs:271-281`.
- Inline templated body classified as templated (rendered output not asserted): `src/runner/request.rs:284-289`.
- `build` renders a `user_id` URL template to the exact URL: `src/runner/request.rs:320-329`.
- Static and templated headers are separated: `src/runner/request.rs:357-371`.
- Templated header rendering to empty still builds: `src/runner/request.rs:383-397`.
- Empty `@file` body still counts as carrying a body (characterisation test): `src/runner/request.rs:406-418`.

Search of `tests/` for template usage (observed):

- `tests/config_test.rs:246` and `tests/config_test.rs:426` use `{{ uuid() }}` only as a config-body string. The tests assert the body survives config loading. They do not render it and do not send it.
- No test under `tests/` renders a template, calls `TemplateEngine`, or exercises a directive end to end.
- Non-test coverage exists outside `tests/`: `examples/templated_payload.rs:30-33` renders directly and runs a templated load; `benches/hot_path_bench.rs:257-333` measures templated `build` and `execute_str` against an allocation ceiling of 32 (`benches/hot_path_bench.rs:138-142`).

Coverage gaps (no test found):

- `uuid()` uniqueness or format.
- `random_int` bounds, and the `min >= max` case (TP-B34, TP-B35).
- `random_choice` non-empty pick, and the empty-list case (TP-B37–TP-B39).
- `random_line` success pick, blank-line filtering, empty-file case, and missing-file case (TP-B41–TP-B45).
- `read_file` success content (only the missing case is tested).
- All three alias rewrites, and spaced variants (TP-B52, TP-B54).
- `parse` / `execute` API (TP-B10).
- Template syntax error through `PreparedRequest::build` (TP-E01, TP-E10, TP-E11).
- Line-cache ceiling and oversized refusal (cache tests cover `get_raw` only).
- Concurrent first-render compile race (TP-B07 under threads).
- Rendered body and rendered header output values (only the rendered URL and the empty header are asserted).

## 10. Observed Deviations from Rules and Docs

Each item states the rule or doc claim, then the code fact. File and line give the evidence.

1. **Lazy compilation vs compile-at-construction.** `stack-conventions.md` §3 requires template compilation decided once at construction. Code compiles on first render per distinct text (TP-B06). Parse errors therefore surface per request, not at startup (TP-E10).
2. **Stale rule text on `Environment::new`.** `stack-conventions.md` §3 calls the per-request `Environment::new()` a known open gap, and `docs/recent_work.md:27,39` repeats it. Code fixed it: one `Environment` per engine, created at construction (TP-B01, TP-B05). The gap text is stale; the lazy-compile part of the rule (item 1) is not met.
3. **Unbounded compiled registry.** `architecture-invariants.md` §1 and §5 require every per-request-grown state to be bounded by a named constant. The `compiled` map and the environment registry grow by one entry per distinct template text, with no constant, no eviction, and no clear method (`src/templates/engine.rs:46`, `src/templates/engine.rs:82-89`). The `templates` map from `parse` is likewise unbounded (`src/templates/engine.rs:48`, `src/templates/engine.rs:118-120`). In the production runner path the distinct-text count is bounded by the config (one URL, one body, N headers), but the public `execute_str` API accepts arbitrary text per call.
4. **Cache bound is per map, not per cache.** `infra-and-security.md` §2 states the template cache is capped at 256 files. Code caps each of the two maps at 256 separately (TP-B63), permitting 512 retained entries. The worst case also contradicts `src/core/constants.rs:40-41`, which claims the 256 cap keeps the worst case at a few megabytes: 256 entries × 64 MiB = 16 GiB per map at the per-file limit, with no aggregate byte bound (TP-B64).
5. **File IO under locks, on runtime workers.** `stack-conventions.md` §3 requires blocking work on `spawn_blocking` and `parking_lot` locks held only for small state. Code reads files and stats metadata while holding the map write lock (`src/templates/cache.rs:56-73`, `src/templates/cache.rs:87-98`), and renders (including file IO) while holding the environment read lock (`src/templates/engine.rs:96-104`). Rendering runs synchronously inside async executor tasks.
6. **Error type rule.** `stack-conventions.md` §2 requires `thiserror` enums in the library and `anyhow` only in `cli/`. The seam returns `anyhow::Result` throughout (`src/templates/engine.rs:108`, `src/templates/engine.rs:128`, `src/templates/engine.rs:143`, `src/templates/cache.rs:46`, `src/templates/cache.rs:77`) and `String` errors at the request boundary (`src/runner/request.rs:110`).
7. **Bound not finished per `architecture-invariants.md` §3.** §3 states a bound is not finished until it has a rule in `Config::validate` and a crash-safety test. The two template constants have no `Config::validate` rule (no reference exists in `src/core/config.rs`) and no test under `tests/` (see Section 9). Unit crash-safety-style tests exist in `src/templates/cache.rs:118-155`.
8. **Silent degraded returns.** `stack-conventions.md` §4 bans silent fallbacks. Three directives degrade silently instead of erroring: `random_int` with `min >= max` returns `min` (TP-B35), `random_choice([])` returns `""` (TP-B39), and `random_line` on an empty or all-blank file returns `""` (TP-B44). By contrast, missing files do error (TP-B45, TP-B50).
9. **Directive form mismatches in docs.** The engine doc comment lists `random_choice(a, b, c)` (`src/templates/engine.rs:35`); the signature takes one `Vec<String>` (TP-B37). The README calls `{{ userID }}` the current worker ID with example `user-42` (`README.md:219`); the runner passes a UUID string (TP-B24, TP-B25). The README does not state that `random_int` excludes its upper bound (TP-B34).
10. **Two render paths diverge.** `architecture-invariants.md` §4 requires one canonical path per operation. `execute_str` preprocesses; `execute` does not (TP-B09, TP-B54). A hand-built `ParsedTemplate` containing `{{userID}}` reaches compilation unrewritten through `execute`, but rewritten to `{{ user_id }}` through `execute_str`. `parse` + `execute` re-registers the source under a `__compiled_N` name, duplicating the `parse` registration (TP-B10).
11. **Alias rewrite covers exact strings only.** The README documents `{{ userID }}` (`README.md:219`). Only `{{userID}}` without spaces is rewritten (TP-B28, TP-B52). Spaced forms fall through to minijinja undefined-variable handling, which no code or test pins (see Open Questions).
12. **`current-state` note on body classification.** `docs/recent_work.md` is archived and partly stale per `PRODUCT.md`. Items 2 and 9 above were verified against current source, not against that file.

## 11. Open Questions

Each question is open. This spec does not guess an answer.

- OQ-1: What does an undefined variable render as? `Environment::new()` sets no undefined behaviour (`src/templates/engine.rs:56`). No test pins spaced alias forms such as `{{ userID }}` (TP-B28).
- OQ-2: Does minijinja autoescape output? Generated names (`__compiled_N`) carry no extension (`src/templates/engine.rs:77-80`). Caller names through `parse` may carry one. No code sets an autoescape policy and no test pins the result.
- OQ-3: Does variadic `random_choice(a, b, c)` fail at render time? The doc comment shows it (`src/templates/engine.rs:35`); the signature takes one list (TP-B37). No test covers either form.
- OQ-4: Is lazy first-render compilation intended, or should `PreparedRequest::new` compile and validate eagerly? The rule requires eager (Deviation 1). The code is lazy (TP-B06).
- OQ-5: Should the compiled registry and the `parse` map gain a bound? No constant exists (Deviation 3). What bound and eviction policy would the product choose?
- OQ-6: Should the file-cache byte bound be aggregate as well as per file? No aggregate bound exists (TP-B64, Deviation 4).
- OQ-7: Should template file paths be confined to an allowlist or base directory? The code applies no confinement (TP-B51). `infra-and-security.md` §2 notes paths may be target-influenced. No ADR records a decision for this seam.
- OQ-8: Are the three silent degraded returns (Deviation 8) intended product semantics, or should they be render errors?
- OQ-9: What happens at integer extremes in `random_int`, for example `max = i64::MAX`? The code passes the range directly to `rand` (`src/templates/engine.rs:173`). No test covers extremes.
- OQ-10: The size check reads metadata before the file read, under the same write lock (`src/templates/cache.rs:34-36`, `src/templates/cache.rs:63`). A file that grows between check and read is not re-checked. Is this accepted?
- OQ-11: Two threads racing a first render of one text can both compile it (check-then-insert is not atomic, `src/templates/engine.rs:71-89`). Is the duplicate registration accepted? No test covers concurrency.

## 12. Appendix: Candidate ADRs Embodied in This Seam

- ADR candidate — Compile-once shared environment: one minijinja `Environment` per engine, behind `RwLock`, compiled by source text, shared via `Arc` for a whole run (TP-B01–TP-B08). The code comments record the rejected per-request construction (`src/templates/engine.rs:16-29`).
- ADR candidate — Bounded file cache: 256 entries per map and 64 MiB per file, refuse don't evict, stale-forever until `clear()` (TP-B55–TP-B64). The unbounded compiled registry beside it needs its own decision (Deviation 3, OQ-5).
- ADR candidate — Go-style alias surface: three exact-string rewrites bridge Go-template habits (`{{userID}}`, `{{uuid}}`, `{{requestID}}`) onto minijinja functions (TP-B52). Whether the full minijinja language stays exposed, and whether detection stays `{{`-only (TP-B13), is undecided in any ADR.
