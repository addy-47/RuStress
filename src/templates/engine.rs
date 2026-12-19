use minijinja::Environment;
use parking_lot::RwLock;
use rand::Rng;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::cache::FileCache;
use super::context::TemplateContext;
use crate::core::constants::MAX_COMPILED_TEMPLATES;
use crate::core::error::TemplateError;

/// A template registered by caller-chosen name via [`TemplateEngine::parse`].
///
/// Stores the name it is registered under in the parsing engine (plus the
/// processed source and that engine's identity), so `execute` renders by
/// name directly instead of re-registering the source under a generated
/// `__compiled_N` name on every call. On a foreign engine the name is
/// never trusted (it may name a different template there); the source is
/// compiled once into that engine instead, mirroring [`CompiledTemplate`].
#[derive(Debug, Clone)]
pub struct ParsedTemplate {
    name: Arc<str>,
    source: Arc<str>,
    engine_id: u64,
}

impl ParsedTemplate {
    /// The name this template is registered under in its parsing engine.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Next per-engine identity, handed out once at `TemplateEngine::new`.
static NEXT_ENGINE_ID: AtomicU64 = AtomicU64::new(1);

/// An eagerly compiled template handle.
///
/// `name` is the registered name in the compiling engine's environment;
/// cloning the handle costs two `Arc` refcounts, so a request plan can
/// store one handle per templated part and render it per request without
/// re-preprocessing or re-hashing the source. `source` (the processed
/// text) and `engine_id` are retained so rendering against a *different*
/// engine can compile-once there instead of trusting `name`: names are
/// per-engine counters (`__compiled_0`, …), so engine B may have a
/// different template under the same name. The production path always
/// renders on the compiling engine.
#[derive(Debug, Clone)]
pub struct CompiledTemplate {
    source: Arc<str>,
    name: Arc<str>,
    engine_id: u64,
}

impl CompiledTemplate {
    /// The name this template is registered under in its compiling engine.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Render this compiled template with `ctx`.
    ///
    /// On the owning engine the registered name is trusted. On a foreign
    /// engine the name is never trusted (it may name a different template
    /// there); the source is compiled once into that engine instead.
    pub fn render(
        &self,
        engine: &TemplateEngine,
        ctx: &TemplateContext,
    ) -> Result<String, TemplateError> {
        if self.engine_id == engine.engine_id {
            engine.render_compiled(&self.name, &self.source, ctx)
        } else {
            let registered = engine.compile_once(&self.source)?;
            engine.render_named(&registered, ctx)
        }
    }
}

/// Which file-cache map a literal template-file argument preloads into.
#[derive(Debug, Clone, Copy)]
enum LiteralFileKind {
    /// `random_line("...")` preloads through `get_lines`.
    Lines,
    /// `read_file("...")` preloads through `get_raw`.
    Raw,
}

/// One literal `read_file` / `random_line` path found by scanning a
/// compiled template's source.
#[derive(Debug)]
struct LiteralFileRef {
    kind: LiteralFileKind,
    path: String,
}

/// Template engine with custom functions and file caching.
///
/// # Compilation happens once
///
/// A minijinja `Environment` is built once, in `new`, and every template is
/// compiled into it exactly once via `add_template_owned`. The engine is
/// `Arc`-shared and the environment sits behind a `RwLock`, so compiling is a
/// write-lock acquisition and rendering is a read-lock plus a compiled-template
/// lookup.
///
/// This was previously the single most expensive mistake available in the
/// codebase: `execute_str` constructed a `Environment`, registered six
/// functions and re-parsed the template on *every* call, and it is the path
/// the executor takes per request for a templated URL, header or body.
/// Rendering a templated request cost a full parse. `benches/hot_path_bench.rs`
/// reports allocs/request so a reintroduced parse is visible.
///
/// Supports the following custom functions:
/// - `{{ random_int(min, max) }}` — random integer in range [min, max)
/// - `{{ uuid() }}` — generates a new UUID v4
/// - `{{ user_id }}` — the current user ID, provided as a context variable
/// - `{{ random_choice([...]) }}` — picks one value randomly
/// - `{{ random_line(path) }}` — picks a random line from a file
/// - `{{ read_file(path) }}` — reads entire file content
///
/// Go-style aliases with any inner whitespace and optional
/// whitespace-control dashes (`{{userID}}`, `{{ userID }}`,
/// `{{- userID -}}`, `{{uuid}}`, `{{ uuid }}`,
/// `{{requestID}}`, `{{ requestID }}`) are rewritten once, at compile time.
pub struct TemplateEngine {
    file_cache: Arc<FileCache>,
    /// The single environment every template is compiled into.
    env: RwLock<Environment<'static>>,
    /// Processed template source -> the name it is registered under.
    ///
    /// Keyed by source so the legacy text-render entry points still resolve
    /// to the already-compiled template. The production request path stores
    /// a [`CompiledTemplate`] handle instead and never looks up by text.
    compiled: RwLock<HashMap<String, Arc<str>>>,
    /// Raw (unpreprocessed) text -> the name it is registered under.
    ///
    /// `compiled` is keyed by *processed* text, so an alias form such as
    /// `{{- userID -}}` never probes hit there and would pay preprocess
    /// per `execute_str` call. This parallel map, capped at
    /// `MAX_COMPILED_TEMPLATES` entries (past the cap new mappings are
    /// skipped and callers fall through to the preprocess path), lets
    /// `execute_str` resolve a previously seen raw text directly.
    raw_names: RwLock<HashMap<String, Arc<str>>>,
    /// `execute_str` raw-map hits. A test seam proving the alias fast
    /// path is taken, instead of merely producing identical output.
    raw_hits: AtomicU64,
    /// Source templates registered by `parse`, by caller-chosen name.
    templates: RwLock<HashMap<String, ParsedTemplate>>,
    /// Disambiguates generated template names.
    next_id: AtomicU64,
    /// This engine's identity, stamped into every handle it compiles.
    engine_id: u64,
}

impl TemplateEngine {
    pub fn new() -> Self {
        let file_cache = Arc::new(FileCache::new());
        let mut env = Environment::new();
        Self::register_functions(&mut env, Arc::clone(&file_cache));

        Self {
            file_cache,
            env: RwLock::new(env),
            compiled: RwLock::new(HashMap::new()),
            raw_names: RwLock::new(HashMap::new()),
            raw_hits: AtomicU64::new(0),
            templates: RwLock::new(HashMap::new()),
            next_id: AtomicU64::new(0),
            engine_id: NEXT_ENGINE_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// Eagerly compile `raw`: preprocess aliases once, validate literal
    /// directive arguments, and register the result in the shared
    /// environment. Identical processed text reuses the existing entry
    /// (double-checked locking) and still counts once against the cap.
    ///
    /// Broken syntax and literal `random_int(min >= max)` /
    /// `random_choice([])` fail here, at startup, never at first render.
    /// Non-literal arguments cannot be judged here; the functions
    /// themselves return explicit render errors for those. Expression
    /// (`random_int(5, 5+0)`) and variable (`random_int(a, a)`) arguments
    /// are likewise left to the render-time function errors.
    pub fn compile(&self, raw: &str) -> Result<CompiledTemplate, TemplateError> {
        let processed = Self::preprocess(raw);
        let name = self.compile_name(&processed)?;
        self.remember_raw(raw, &name);
        Ok(CompiledTemplate {
            source: Arc::from(processed.as_ref()),
            name,
            engine_id: self.engine_id,
        })
    }

    /// Name of the already-registered template for `processed`, or validate
    /// literal arguments and compile it once. Already-compiled text skips
    /// the literal scan: it passed that scan when first compiled.
    fn compile_name(&self, processed: &str) -> Result<Arc<str>, TemplateError> {
        if let Some(name) = self.compiled.read().get(processed) {
            return Ok(Arc::clone(name));
        }
        Self::validate_literals(processed)?;
        self.compile_once(processed)
    }

    /// Record a raw-text -> registered-name mapping for `execute_str`.
    ///
    /// Bounded at `MAX_COMPILED_TEMPLATES` total entries: past the cap a
    /// new mapping is skipped and later calls fall through to the
    /// preprocess path (which still hits `compiled` by processed text).
    /// An existing mapping is never replaced: preprocessing is
    /// deterministic, so one raw text always maps to one name.
    fn remember_raw(&self, raw: &str, name: &Arc<str>) {
        let mut names = self.raw_names.write();
        if names.len() >= MAX_COMPILED_TEMPLATES && !names.contains_key(raw) {
            return;
        }
        names
            .entry(raw.to_string())
            .or_insert_with(|| Arc::clone(name));
    }

    /// How many `execute_str` calls resolved through the raw->name map.
    ///
    /// A test seam: alias forms (`{{- userID -}}`) produce identical
    /// output through the preprocess path, so only this counter proves
    /// the fast path — no preprocess, validation, or allocation — ran.
    #[cfg(test)]
    pub(crate) fn execute_str_raw_hit_count(&self) -> u64 {
        self.raw_hits.load(Ordering::Relaxed)
    }

    /// Load every literal file path named by `read_file("...")` /
    /// `random_line("...")` in `template` through this engine's file
    /// cache, once, at construction time.
    ///
    /// A missing or unreadable literal file is a construction error here,
    /// never a per-request render failure mid-run. Only a plain
    /// string-literal single argument counts; a dynamic argument (a
    /// variable, an expression, a concatenation) keeps its render-time
    /// behaviour, because its path may be built per request. Rendering
    /// itself is unchanged: the render-time functions hit the cache this
    /// preload filled.
    pub fn preload_literal_files(&self, template: &CompiledTemplate) -> Result<(), TemplateError> {
        for file_ref in Self::literal_file_refs(&template.source) {
            match file_ref.kind {
                LiteralFileKind::Lines => {
                    self.file_cache.get_lines(&file_ref.path)?;
                }
                LiteralFileKind::Raw => {
                    self.file_cache.get_raw(&file_ref.path)?;
                }
            }
        }
        Ok(())
    }

    /// Render by registered name, falling back to compile-once by source
    /// when the name is absent in this engine (see [`CompiledTemplate`]).
    fn render_compiled(
        &self,
        name: &str,
        source: &str,
        ctx: &TemplateContext,
    ) -> Result<String, TemplateError> {
        {
            let env = self.env.read();
            if let Ok(tmpl) = env.get_template(name) {
                return tmpl
                    .render(minijinja::context! {
                        user_id => &ctx.user_id,
                    })
                    .map_err(|e| TemplateError::Render(e.to_string()));
            }
        }
        let registered = self.compile_once(source)?;
        self.render_named(&registered, ctx)
    }

    /// Compile `source` into the environment if it is not already compiled, and
    /// return the name it is registered under.
    fn compile_once(&self, source: &str) -> Result<Arc<str>, TemplateError> {
        if let Some(name) = self.compiled.read().get(source) {
            return Ok(Arc::clone(name));
        }

        // Hold the compiled write lock across registration so concurrent
        // first-compiles cannot both pass the cap check and overshoot it.
        let mut compiled = self.compiled.write();
        if let Some(name) = compiled.get(source) {
            return Ok(Arc::clone(name));
        }
        if compiled.len() >= MAX_COMPILED_TEMPLATES {
            return Err(TemplateError::CompiledFull {
                cap: MAX_COMPILED_TEMPLATES,
            });
        }

        // The environment is `Environment<'static>`, so both the name and the
        // source must be owned -- a borrowed `&str` cannot be stored in it.
        let name: Arc<str> = format!(
            "__compiled_{}",
            self.next_id.fetch_add(1, Ordering::Relaxed)
        )
        .into();

        self.env
            .write()
            .add_template_owned(name.to_string(), source.to_string())
            .map_err(|e| TemplateError::Parse(e.to_string()))?;

        compiled.insert(source.to_string(), Arc::clone(&name));

        Ok(name)
    }

    /// Render an already-compiled template.
    fn render_named(&self, name: &str, ctx: &TemplateContext) -> Result<String, TemplateError> {
        let env = self.env.read();
        let tmpl = env
            .get_template(name)
            .map_err(|e| TemplateError::Get(e.to_string()))?;

        tmpl.render(minijinja::context! {
            user_id => &ctx.user_id,
        })
        .map_err(|e| TemplateError::Render(e.to_string()))
    }

    /// Parse and store a template by name.
    ///
    /// Names starting with `__compiled_` are rejected: that prefix is the
    /// generated-name namespace `compile_once` registers under, so a
    /// caller-chosen name there would collide with (and silently replace)
    /// a compiled template in the shared environment.
    pub fn parse(&self, name: &str, text: &str) -> Result<ParsedTemplate, TemplateError> {
        if name.starts_with("__compiled_") {
            return Err(TemplateError::ParseNamed {
                name: name.to_string(),
                message: "names starting with '__compiled_' are reserved".to_string(),
            });
        }
        // Preprocess once (same pass as `compile`), then validate literals.
        let processed = Self::preprocess(text).into_owned();
        Self::validate_literals(&processed)?;

        // Hold the templates write lock across registration so the cap
        // check, the environment entry, and the map entry stay in step.
        // Replacing an existing name is not a new entry and stays allowed.
        let mut templates = self.templates.write();
        if !templates.contains_key(name) && templates.len() >= MAX_COMPILED_TEMPLATES {
            return Err(TemplateError::ParsedFull {
                cap: MAX_COMPILED_TEMPLATES,
                name: name.to_string(),
            });
        }

        self.env
            .write()
            .add_template_owned(name.to_string(), processed.clone())
            .map_err(|e| TemplateError::ParseNamed {
                name: name.to_string(),
                message: e.to_string(),
            })?;

        let tpl = ParsedTemplate {
            name: Arc::from(name),
            source: Arc::from(processed.as_str()),
            engine_id: self.engine_id,
        };
        templates.insert(name.to_string(), tpl.clone());
        Ok(tpl)
    }

    /// Execute a pre-parsed template with the given context.
    /// Note: only `user_id` is passed as a variable; `uuid` is always produced
    /// by the `uuid()` function, so passing it here would shadow the function
    /// with a string.
    ///
    /// Renders by the name `parse` registered the template under, so no
    /// second generated registration is made per execute. On a foreign
    /// engine the name is never trusted; the stored source (already
    /// preprocessed and validated by `parse` on its own engine) is
    /// compiled once there instead. The runner itself renders precompiled
    /// [`CompiledTemplate`] handles and never calls this.
    pub fn execute(
        &self,
        template: &ParsedTemplate,
        ctx: &TemplateContext,
    ) -> Result<String, TemplateError> {
        if template.engine_id == self.engine_id {
            // `parse` allows replacing a name, so a stale handle's name
            // may now point at different source in the environment.
            // Trust the name only while the registry entry for it still
            // carries this handle's source; on mismatch (or absence)
            // compile the handle's own source once instead of silently
            // rendering the replacement text.
            let current = self
                .templates
                .read()
                .get(template.name.as_ref())
                .map(|entry| entry.source == template.source)
                .unwrap_or(false);
            if current {
                self.render_named(&template.name, ctx)
            } else {
                let name = self.compile_once(&template.source)?;
                self.render_named(&name, ctx)
            }
        } else {
            let name = self.compile_once(&template.source)?;
            self.render_named(&name, ctx)
        }
    }

    /// Execute a template string directly (convenience method).
    ///
    /// Retained public API for benches, examples, and embedders outside the
    /// runner; it shares the one compile path with the runner. A raw-map
    /// hit (`raw_names`, keyed by the text exactly as passed in) renders
    /// by name directly: no preprocess, no re-validation, no source
    /// allocation — this is also the path alias forms such as
    /// `{{- userID -}}` take, since `compiled` is keyed by processed
    /// text and would never match the raw alias. A processed-text hit in
    /// `compiled` renders directly too. Only a miss runs preprocess,
    /// literal validation, and compile-once, and records the raw mapping
    /// for the next call (bounded; see `remember_raw`). Prefer `compile`
    /// once and render many times on any hot path.
    pub fn execute_str(&self, text: &str, ctx: &TemplateContext) -> Result<String, TemplateError> {
        let raw_hit = self.raw_names.read().get(text).cloned();
        if let Some(name) = raw_hit {
            self.raw_hits.fetch_add(1, Ordering::Relaxed);
            return self.render_named(&name, ctx);
        }
        let hit = self.compiled.read().get(text).cloned();
        if let Some(name) = hit {
            self.remember_raw(text, &name);
            return self.render_named(&name, ctx);
        }
        let processed = Self::preprocess(text);
        let name = self.compile_name(&processed)?;
        self.remember_raw(text, &name);
        self.render_named(&name, ctx)
    }

    /// How many distinct templates have been compiled into the environment.
    ///
    /// A test seam: a per-request recompile shows up here as a count that
    /// grows with the number of renders.
    pub fn compiled_template_count(&self) -> usize {
        self.compiled.read().len()
    }

    /// Get the file cache for testing.
    pub fn file_cache(&self) -> &Arc<FileCache> {
        &self.file_cache
    }

    /// Add custom functions to a minijinja environment.
    ///
    /// Called exactly once, from `new`. Registering these per request was part
    /// of the per-request `Environment` cost this engine no longer pays.
    fn register_functions(env: &mut Environment<'static>, file_cache: Arc<FileCache>) {
        let file_cache = Arc::clone(&file_cache);

        env.add_function(
            "random_int",
            |min: i64, max: i64| -> Result<i64, minijinja::Error> {
                // Explicit error, never a silent fallback: a degenerate
                // range renders the request invalid instead of quietly
                // sending `min` as if it were a random draw.
                if min >= max {
                    return Err(minijinja::Error::new(
                        minijinja::ErrorKind::InvalidOperation,
                        format!("random_int requires min < max, got min={min}, max={max}"),
                    ));
                }
                Ok(rand::thread_rng().gen_range(min..max))
            },
        );

        env.add_function("uuid", || -> String { uuid::Uuid::new_v4().to_string() });

        env.add_function(
            "random_choice",
            |values: Vec<String>| -> Result<String, minijinja::Error> {
                if values.is_empty() {
                    return Err(minijinja::Error::new(
                        minijinja::ErrorKind::InvalidOperation,
                        "random_choice requires a non-empty list",
                    ));
                }
                let idx = rand::thread_rng().gen_range(0..values.len());
                Ok(values[idx].clone())
            },
        );

        let fc1 = Arc::clone(&file_cache);
        env.add_function(
            "random_line",
            move |path: String| -> Result<String, minijinja::Error> {
                // A hit is a refcount; only a miss touches disk, and it does
                // so on the blocking pool instead of this runtime worker.
                let lines = match fc1.cached_lines(&path) {
                    Some(lines) => lines,
                    None => {
                        let cache = Arc::clone(&fc1);
                        let load_path = path.clone();
                        load_off_thread(move || cache.get_lines(&load_path))
                            .map_err(template_file_error)?
                    }
                };
                // Render-time error by design: the path may be built per
                // request, so emptiness is only knowable when the file is
                // read. It must still fail loudly, never render "".
                if lines.is_empty() {
                    return Err(minijinja::Error::new(
                        minijinja::ErrorKind::InvalidOperation,
                        format!("random_line: file '{path}' has no non-blank lines"),
                    ));
                }
                let idx = rand::thread_rng().gen_range(0..lines.len());
                Ok(lines[idx].to_string())
            },
        );

        let fc2 = Arc::clone(&file_cache);
        env.add_function(
            "read_file",
            move |path: String| -> Result<Arc<str>, minijinja::Error> {
                match fc2.cached_raw(&path) {
                    Some(content) => Ok(content),
                    None => {
                        let cache = Arc::clone(&fc2);
                        let load_path = path.clone();
                        load_off_thread(move || cache.get_raw(&load_path))
                            .map_err(template_file_error)
                    }
                }
            },
        );

        // printf-style formatting using minijinja's built-in format filter
        // (not needed as a custom function — minijinja supports {{ "%s"|format(val) }})
    }

    /// Preprocess template text to support Go-style syntax.
    ///
    /// Rewrites a whole `{{ ... }}` directive whose trimmed inner text is
    /// exactly `userID`, `uuid`, or `requestID`, whatever the inner
    /// whitespace:
    /// - `{{ userID }}` → `{{ user_id }}`
    /// - `{{ uuid }}` / `{{ requestID }}` → `{{ uuid() }}`
    ///
    /// Whitespace-control dashes (`{{- userID -}}`) are recognised the
    /// same way and preserved in the rewrite, so the surrounding
    /// whitespace trimming still applies.
    ///
    /// Anything else (filters, calls like `uuid()`, string literals) is
    /// left verbatim. Returns a borrow when no alias is present, so the
    /// common template pays no allocation at compile time.
    fn preprocess(input: &str) -> Cow<'_, str> {
        let bytes = input.as_bytes();
        let mut output: Option<String> = None;
        let mut copied_up_to = 0usize;
        let mut search_from = 0usize;
        while search_from < bytes.len() {
            let Some(rel) = input[search_from..].find('{') else {
                break;
            };
            let start = search_from + rel;
            match bytes.get(start + 1) {
                Some(b'#') => {
                    // Comment: contents are not directives, never rewritten.
                    match Self::find_subslice(bytes, b"#}", start + 2) {
                        Some(end) => search_from = end + 2,
                        None => break,
                    }
                }
                Some(b'%') => {
                    if let Some(after_raw) = Self::tag_keyword_end(bytes, start, b"raw") {
                        // Raw block: contents are literal text, never rewritten.
                        match Self::find_endraw_end(bytes, after_raw) {
                            Some(end) => search_from = end,
                            None => break,
                        }
                    } else {
                        // Skip the whole tag quote-aware: a `{{` inside a
                        // `{% ... %}` string literal is text, not a directive.
                        match Self::find_directive_close(bytes, start + 2, *b"%}") {
                            Some(end) => search_from = end + 2,
                            None => break,
                        }
                    }
                }
                Some(b'{') => {
                    // Quote-aware close: a `}}` inside a string literal does
                    // not end the directive, and an alias-shaped string
                    // inside one is never rewritten.
                    let Some(end) = Self::find_directive_close(bytes, start + 2, *b"}}") else {
                        break;
                    };
                    // Optional whitespace-control dashes and inner
                    // whitespace around the alias are not part of the
                    // alias; a matched rewrite preserves the dashes.
                    let inner = input[start + 2..end].trim();
                    let (lead_dash, inner) = match inner.strip_prefix('-') {
                        Some(rest) => (true, rest.trim()),
                        None => (false, inner),
                    };
                    let (trail_dash, core) = match inner.strip_suffix('-') {
                        Some(rest) => (true, rest.trim()),
                        None => (false, inner),
                    };
                    let replacement = match core {
                        "userID" => Some("user_id"),
                        "uuid" | "requestID" => Some("uuid()"),
                        _ => None,
                    }
                    .map(|expr| {
                        let open = if lead_dash { "{{-" } else { "{{" };
                        let close = if trail_dash { "-}}" } else { "}}" };
                        format!("{open} {expr} {close}")
                    });
                    if let Some(replacement) = replacement {
                        let buf = output.get_or_insert_with(|| String::with_capacity(input.len()));
                        buf.push_str(&input[copied_up_to..start]);
                        buf.push_str(&replacement);
                        copied_up_to = end + 2;
                    }
                    search_from = end + 2;
                }
                _ => search_from = start + 1,
            }
        }
        match output {
            Some(mut buf) => {
                buf.push_str(&input[copied_up_to..]);
                Cow::Owned(buf)
            }
            None => Cow::Borrowed(input),
        }
    }

    /// Find a directive closing delimiter at or after `from`, skipping
    /// single- and double-quoted string literals (with backslash escapes).
    /// Returns the delimiter's start index. Quotes are ASCII, so scanning
    /// bytes cannot split a multi-byte UTF-8 character.
    fn find_directive_close(bytes: &[u8], from: usize, delim: [u8; 2]) -> Option<usize> {
        let mut quote: Option<u8> = None;
        let mut i = from;
        while i < bytes.len() {
            if let Some(q) = quote {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if bytes[i] == delim[0] && i + 1 < bytes.len() && bytes[i + 1] == delim[1] {
                return Some(i);
            }
            if bytes[i] == b'\'' || bytes[i] == b'"' {
                quote = Some(bytes[i]);
            }
            i += 1;
        }
        None
    }

    /// Find `needle` in `bytes` at or after `from`; returns its start index.
    fn find_subslice(bytes: &[u8], needle: &[u8; 2], from: usize) -> Option<usize> {
        if from >= bytes.len() {
            return None;
        }
        bytes[from..]
            .windows(2)
            .position(|w| w == needle)
            .map(|rel| from + rel)
    }

    /// If the `{% ... %}` tag at `tag_start` is exactly `keyword`
    /// (whitespace-control dashes and inner whitespace allowed), return the
    /// index just past its closing `%}`.
    fn tag_keyword_end(bytes: &[u8], tag_start: usize, keyword: &[u8]) -> Option<usize> {
        let mut pos = tag_start + 2;
        if pos < bytes.len() && bytes[pos] == b'-' {
            pos += 1;
        }
        pos = Self::skip_inline_ws(bytes, pos);
        let start = pos;
        while pos < bytes.len() && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_') {
            pos += 1;
        }
        if &bytes[start..pos] != keyword {
            return None;
        }
        pos = Self::skip_inline_ws(bytes, pos);
        if pos < bytes.len() && bytes[pos] == b'-' {
            pos += 1;
            pos = Self::skip_inline_ws(bytes, pos);
        }
        if pos + 1 < bytes.len() && bytes[pos] == b'%' && bytes[pos + 1] == b'}' {
            Some(pos + 2)
        } else {
            None
        }
    }

    /// Find the `{% endraw %}` closing a raw block opened before `from`;
    /// returns the index just past its closing `%}`.
    fn find_endraw_end(bytes: &[u8], from: usize) -> Option<usize> {
        let mut pos = from;
        while let Some(start) = Self::find_subslice(bytes, b"{%", pos) {
            if let Some(end) = Self::tag_keyword_end(bytes, start, b"endraw") {
                return Some(end);
            }
            pos = start + 2;
        }
        None
    }

    /// Reject literal degenerate directive arguments at compile time:
    /// `random_int(min, max)` with integer literals and `min >= max`, and
    /// `random_choice([])` with an empty list literal.
    ///
    /// Mechanism: a source scan, not the minijinja AST. The AST lives
    /// behind minijinja's `unstable_machinery` feature, which this crate
    /// does not enable and this ticket must not change (`Cargo.toml` is
    /// out of bounds). The scan only looks inside `{{ ... }}` / `{% ... %}`
    /// blocks, skips quoted strings, `{# ... #}` comments and
    /// `{% raw %}...{% endraw %}` blocks, ignores identifiers preceded by
    /// `.` or an identifier character, and only judges arguments that are
    /// plain integer / empty-list literals; every other form is left to
    /// the render-time errors in the registered functions.
    fn validate_literals(source: &str) -> Result<(), TemplateError> {
        let bytes = source.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'{' || i + 1 >= bytes.len() {
                i += 1;
                continue;
            }
            match bytes[i + 1] {
                b'#' => {
                    // Comment: contents are not judged.
                    match Self::find_subslice(bytes, b"#}", i + 2) {
                        Some(end) => i = end + 2,
                        None => break,
                    }
                }
                b'%' => {
                    if let Some(after_raw) = Self::tag_keyword_end(bytes, i, b"raw") {
                        // Raw block: contents are literal text, not judged.
                        match Self::find_endraw_end(bytes, after_raw) {
                            Some(end) => i = end,
                            None => break,
                        }
                    } else {
                        let mut unused_refs = Vec::new();
                        i = Self::scan_block(source, i + 2, *b"%}", &mut unused_refs)?;
                    }
                }
                b'{' => {
                    let mut unused_refs = Vec::new();
                    i = Self::scan_block(source, i + 2, *b"}}", &mut unused_refs)?;
                }
                _ => i += 1,
            }
        }
        Ok(())
    }

    /// Collect the literal file arguments of `read_file("...")` and
    /// `random_line("...")` calls in `source`, under the same block rules
    /// as `validate_literals`: only inside `{{ ... }}` / `{% ... %}`
    /// blocks, quoted strings and raw/comment contents are not judged,
    /// and an identifier preceded by `.` or an identifier character is
    /// not the global function.
    fn literal_file_refs(source: &str) -> Vec<LiteralFileRef> {
        let bytes = source.as_bytes();
        let mut refs = Vec::new();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] != b'{' || i + 1 >= bytes.len() {
                i += 1;
                continue;
            }
            match bytes[i + 1] {
                b'#' => match Self::find_subslice(bytes, b"#}", i + 2) {
                    Some(end) => i = end + 2,
                    None => break,
                },
                b'%' => {
                    if let Some(after_raw) = Self::tag_keyword_end(bytes, i, b"raw") {
                        match Self::find_endraw_end(bytes, after_raw) {
                            Some(end) => i = end,
                            None => break,
                        }
                    } else {
                        match Self::scan_block(source, i + 2, *b"%}", &mut refs) {
                            Ok(next) => i = next,
                            // A degenerate literal elsewhere in the block
                            // is a compile error already reported by
                            // `validate_literals`; collection stops here.
                            Err(_) => break,
                        }
                    }
                }
                b'{' => match Self::scan_block(source, i + 2, *b"}}", &mut refs) {
                    Ok(next) => i = next,
                    Err(_) => break,
                },
                _ => i += 1,
            }
        }
        refs
    }

    /// The plain string-literal path of a call whose name ends at
    /// `after_name`: `( <ws> '...' <ws> )` or the double-quoted form.
    /// `None` means the argument is not a plain literal (a variable, an
    /// expression, a concatenation, extra arguments), so the call keeps
    /// its render-time behaviour. Simple escapes (`\n`, `\t`, `\r`,
    /// `\\`, `\'`, `\"`) are decoded; any other escaped byte stands for
    /// itself.
    fn literal_string_arg(source: &str, after_name: usize) -> Option<String> {
        let bytes = source.as_bytes();
        let mut pos = Self::skip_inline_ws(bytes, after_name);
        if pos >= bytes.len() || bytes[pos] != b'(' {
            return None;
        }
        pos = Self::skip_inline_ws(bytes, pos + 1);
        if pos >= bytes.len() || (bytes[pos] != b'\'' && bytes[pos] != b'"') {
            return None;
        }
        let quote = bytes[pos];
        let mut decoded: Vec<u8> = Vec::new();
        let mut j = pos + 1;
        let end = loop {
            if j >= bytes.len() {
                return None;
            }
            match bytes[j] {
                b'\\' => {
                    let escaped = *bytes.get(j + 1)?;
                    decoded.push(match escaped {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'r' => b'\r',
                        other => other,
                    });
                    j += 2;
                }
                b if b == quote => break j,
                b => {
                    decoded.push(b);
                    j += 1;
                }
            }
        };
        let after = Self::skip_inline_ws(bytes, end + 1);
        if after >= bytes.len() || bytes[after] != b')' {
            return None;
        }
        String::from_utf8(decoded).ok()
    }

    /// Scan one `{{ ... }}` / `{% ... %}` block starting at `start`, judging
    /// literal `random_int` / `random_choice` calls and collecting literal
    /// `read_file` / `random_line` path arguments into `refs`. Returns the
    /// index just past the closing delimiter (or the end of input if
    /// unterminated, in which case the template parse in `compile_once`
    /// reports the error).
    ///
    /// An identifier preceded by `.` or an identifier character is not the
    /// global function (e.g. `ns.random_int(...)` method-style or glued
    /// text), so it is not judged here.
    fn scan_block(
        source: &str,
        mut i: usize,
        delim: [u8; 2],
        refs: &mut Vec<LiteralFileRef>,
    ) -> Result<usize, TemplateError> {
        let bytes = source.as_bytes();
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            if let Some(q) = quote {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    quote = None;
                }
                i += 1;
                continue;
            }
            if bytes[i] == delim[0] && i + 1 < bytes.len() && bytes[i + 1] == delim[1] {
                return Ok(i + 2);
            }
            if bytes[i] == b'\'' || bytes[i] == b'"' {
                quote = Some(bytes[i]);
                i += 1;
                continue;
            }
            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let preceded = start > 0
                    && (bytes[start - 1] == b'.'
                        || bytes[start - 1].is_ascii_alphanumeric()
                        || bytes[start - 1] == b'_');
                if !preceded {
                    match &source[start..i] {
                        "random_int" => Self::check_random_int_literal(bytes, i)?,
                        "random_choice" => Self::check_random_choice_literal(bytes, i)?,
                        "read_file" => {
                            if let Some(path) = Self::literal_string_arg(source, i) {
                                refs.push(LiteralFileRef {
                                    kind: LiteralFileKind::Raw,
                                    path,
                                });
                            }
                        }
                        "random_line" => {
                            if let Some(path) = Self::literal_string_arg(source, i) {
                                refs.push(LiteralFileRef {
                                    kind: LiteralFileKind::Lines,
                                    path,
                                });
                            }
                        }
                        _ => {}
                    }
                }
                continue;
            }
            i += 1;
        }
        Ok(bytes.len())
    }

    /// Skip ASCII whitespace starting at `pos`.
    fn skip_inline_ws(bytes: &[u8], mut pos: usize) -> usize {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        pos
    }

    /// Parse an integer literal at `pos`; `None` means the argument is not
    /// a plain integer literal (identifier, expression, float, ...).
    ///
    /// A literal counts only when the character after the digits (after
    /// optional whitespace) is `,` or `)`. Anything else, e.g. `5+1` or
    /// `5.0`, is an expression, not a literal, and is not judged here.
    fn int_literal_at(bytes: &[u8], pos: usize) -> Option<(i128, usize)> {
        let mut i = Self::skip_inline_ws(bytes, pos);
        let negative = i < bytes.len() && bytes[i] == b'-';
        if negative {
            i += 1;
        }
        let digits_start = i;
        let mut value: i128 = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            value = value
                .saturating_mul(10)
                .saturating_add(i128::from(bytes[i] - b'0'));
            i += 1;
        }
        if i == digits_start {
            return None;
        }
        // Only `,` or `)` (after optional whitespace) proves the digits are
        // a whole argument: `5+1`, `5.0`, `5x` are expressions, not literals.
        let after = Self::skip_inline_ws(bytes, i);
        if after >= bytes.len() || (bytes[after] != b',' && bytes[after] != b')') {
            return None;
        }
        Some((if negative { -value } else { value }, i))
    }

    /// Bail when a `random_int` call has two integer-literal args and
    /// `min >= max`. `after_name` is just past the function name.
    fn check_random_int_literal(bytes: &[u8], after_name: usize) -> Result<(), TemplateError> {
        let mut pos = Self::skip_inline_ws(bytes, after_name);
        if pos >= bytes.len() || bytes[pos] != b'(' {
            return Ok(());
        }
        pos += 1;
        let Some((min, after_min)) = Self::int_literal_at(bytes, pos) else {
            return Ok(());
        };
        pos = Self::skip_inline_ws(bytes, after_min);
        if pos >= bytes.len() || bytes[pos] != b',' {
            return Ok(());
        }
        let Some((max, _)) = Self::int_literal_at(bytes, pos + 1) else {
            return Ok(());
        };
        if min >= max {
            return Err(TemplateError::InvalidLiteral(format!(
                "random_int requires min < max, got literal min={min}, max={max}"
            )));
        }
        Ok(())
    }

    /// Bail when a `random_choice` call has an empty list literal.
    /// `after_name` is just past the function name.
    fn check_random_choice_literal(bytes: &[u8], after_name: usize) -> Result<(), TemplateError> {
        let mut pos = Self::skip_inline_ws(bytes, after_name);
        if pos >= bytes.len() || bytes[pos] != b'(' {
            return Ok(());
        }
        pos = Self::skip_inline_ws(bytes, pos + 1);
        if pos >= bytes.len() || bytes[pos] != b'[' {
            return Ok(());
        }
        pos = Self::skip_inline_ws(bytes, pos + 1);
        if pos < bytes.len() && bytes[pos] == b']' {
            return Err(TemplateError::InvalidLiteral(
                "random_choice requires a non-empty list, got literal []".to_string(),
            ));
        }
        Ok(())
    }
}

impl Default for TemplateEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Surface a file-cache failure as a template error, not an empty string.
///
/// Swallowing it would send a body missing its data while the run reports a
/// clean result — the silent-fallback class the style guide forbids.
fn template_file_error(err: TemplateError) -> minijinja::Error {
    minijinja::Error::new(minijinja::ErrorKind::InvalidOperation, err.to_string())
}

/// Run a template-file load without parking a Tokio worker.
///
/// minijinja function closures are synchronous, so the render path cannot
/// await. On a multi-threaded runtime the load moves to the blocking pool with
/// [`tokio::task::spawn_blocking`] and this thread parks with
/// [`tokio::task::block_in_place`]; off-runtime callers (unit tests) and
/// current-thread runtimes run it inline. Cache hits never reach here.
fn load_off_thread<T, F>(load: F) -> Result<T, TemplateError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, TemplateError> + Send + 'static,
{
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return load();
    };
    if handle.runtime_flavor() != tokio::runtime::RuntimeFlavor::MultiThread {
        return load();
    }
    tokio::task::block_in_place(|| {
        handle.block_on(async move {
            tokio::task::spawn_blocking(load)
                .await
                .map_err(|e| TemplateError::Render(format!("template file load aborted: {e}")))?
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_renders_do_not_recompile_the_template() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-1".to_string());
        engine
            .execute_str("{{ user_id }}", &ctx)
            .expect("first render");
        let compiled = engine.compiled_template_count();
        for _ in 0..100 {
            engine
                .execute_str("{{ user_id }}", &ctx)
                .expect("cached render");
        }
        assert_eq!(
            engine.compiled_template_count(),
            compiled,
            "a repeated render must reuse the compiled template"
        );
    }

    #[test]
    fn spaced_aliases_compile_and_render() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-9".to_string());
        let by_id = engine.compile("{{  userID\t}}").expect("compile alias");
        assert_eq!(by_id.render(&engine, &ctx).expect("render"), "user-9");
        let by_uuid = engine
            .compile("{{ uuid }}")
            .expect("compile uuid alias")
            .render(&engine, &ctx)
            .expect("render uuid alias");
        assert_eq!(by_uuid.len(), 36, "uuid alias renders a uuid: {by_uuid}");
    }

    #[test]
    fn whitespace_control_aliases_compile_and_render() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-9".to_string());

        let by_id = engine
            .compile("a  {{- userID -}}  b")
            .expect("compile dashed userID alias")
            .render(&engine, &ctx)
            .expect("render dashed userID alias");
        assert_eq!(
            by_id, "auser-9b",
            "dashes keep trimming the surrounding whitespace"
        );

        for text in [
            "{{- uuid -}}",
            "{{-  uuid\t-}}",
            "{{- requestID -}}",
            "{{-requestID-}}",
        ] {
            let rendered = engine
                .compile(text)
                .expect("compile dashed uuid alias")
                .render(&engine, &ctx)
                .expect("render dashed uuid alias");
            assert_eq!(rendered.len(), 36, "{text} renders a uuid: {rendered}");
        }
    }

    #[test]
    fn repeated_execute_str_and_parsed_execute_do_not_recompile() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-1".to_string());
        engine
            .execute_str("{{- userID -}}", &ctx)
            .expect("first render");
        let compiled = engine.compiled_template_count();
        // The alias form never keys `compiled` (processed text), so
        // identical output alone cannot prove the fast path. The raw-hit
        // counter is the observable: after the first (miss) render, every
        // repeat must resolve through the raw->name map.
        let hits_before = engine.execute_str_raw_hit_count();
        for _ in 0..100 {
            assert_eq!(
                engine
                    .execute_str("{{- userID -}}", &ctx)
                    .expect("cached render"),
                "user-1"
            );
        }
        assert_eq!(
            engine.execute_str_raw_hit_count() - hits_before,
            100,
            "every repeat of the alias form must hit the raw->name fast path"
        );
        assert_eq!(engine.compiled_template_count(), compiled);

        let parsed = engine.parse("greeting", "id={{ userID }}").expect("parse");
        assert_eq!(parsed.name(), "greeting");
        let before = engine.compiled_template_count();
        for _ in 0..10 {
            assert_eq!(
                engine.execute(&parsed, &ctx).expect("execute parsed"),
                "id=user-1"
            );
        }
        assert_eq!(
            engine.compiled_template_count(),
            before,
            "execute(parsed) renders by registered name, never re-registers"
        );
    }

    /// `parse` may replace a name; the earlier handle must still render
    /// its own source, never the replacement registered under its name.
    #[test]
    fn a_stale_parsed_handle_renders_its_own_source_after_name_replacement() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-1".to_string());

        let handle_a = engine
            .parse("greeting", "A:{{ user_id }}")
            .expect("parse A");
        let handle_b = engine
            .parse("greeting", "B:{{ user_id }}")
            .expect("re-parse replaces the name");

        assert_eq!(
            engine
                .execute(&handle_a, &ctx)
                .expect("execute stale handle"),
            "A:user-1",
            "a stale handle renders its own source, not the replacement"
        );
        assert_eq!(
            engine
                .execute(&handle_b, &ctx)
                .expect("execute current handle"),
            "B:user-1"
        );
    }

    #[test]
    fn expression_and_variable_random_int_args_fail_at_render_not_compile() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-9".to_string());
        let expr = engine
            .compile("{{ random_int(5, 5+0) }}")
            .expect("expression args are not judged at compile");
        assert!(
            expr.render(&engine, &ctx).is_err(),
            "degenerate expression range fails at render"
        );
        let var = engine
            .compile("{% set a = 5 %}{{ random_int(a, a) }}")
            .expect("variable args are not judged at compile");
        assert!(
            var.render(&engine, &ctx).is_err(),
            "degenerate variable range fails at render"
        );
        // A valid whitespace-control form is not falsely rejected.
        let dashed = engine
            .compile("{{- random_int(1, 5) -}}")
            .expect("valid dashed call compiles")
            .render(&engine, &ctx)
            .expect("valid dashed call renders");
        assert_eq!(dashed.len(), 1, "renders one digit: {dashed}");
    }

    #[test]
    fn literal_degenerate_arguments_are_rejected_at_compile() {
        let engine = TemplateEngine::new();
        assert!(engine.compile("{{ random_int(5, 5) }}").is_err());
        assert!(engine.compile("{{ random_int( 10 , 2 ) }}").is_err());
        assert!(engine.compile("{{ random_choice([]) }}").is_err());
        assert!(engine.compile("{{ random_choice( [ ] ) }}").is_err());
        assert!(engine.compile("{{ user_id }").is_err());
        // Non-literal arguments compile; they fail explicitly at render.
        let dynamic = engine
            .compile("{{ random_int(user_id, 5) }}")
            .expect("non-literal args are not judged at compile");
        let ctx = TemplateContext::new("user-9".to_string());
        assert!(dynamic.render(&engine, &ctx).is_err());
    }

    /// Names are per-engine counters: engine B's `__compiled_0` is a
    /// different template than engine A's. Rendering A's handle on B must
    /// return A's text, never B's template silently.
    #[test]
    fn a_handle_rendered_on_a_foreign_engine_uses_its_own_source() {
        let engine_a = TemplateEngine::new();
        let engine_b = TemplateEngine::new();
        let ctx = TemplateContext::new("user-1".to_string());

        let from_a = engine_a.compile("A:{{ user_id }}").expect("compile on A");
        // B compiles a different template first, taking the same name.
        let from_b = engine_b.compile("B:{{ user_id }}").expect("compile on B");
        assert_eq!(from_a.name(), from_b.name(), "names collide by design");

        assert_eq!(from_a.render(&engine_b, &ctx).expect("render"), "A:user-1");
        assert_eq!(from_b.render(&engine_a, &ctx).expect("render"), "B:user-1");
        // Owning-engine rendering is unchanged.
        assert_eq!(from_a.render(&engine_a, &ctx).expect("render"), "A:user-1");
    }

    #[test]
    fn raw_and_comment_contents_are_not_judged_or_rewritten() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-9".to_string());

        let raw = engine
            .compile("{% raw %}{{ random_int(5, 5) }}{% endraw %}")
            .expect("degenerate call inside raw is literal text");
        assert_eq!(
            raw.render(&engine, &ctx).expect("render"),
            "{{ random_int(5, 5) }}"
        );

        // The alias inside raw stays literal; the one after is rewritten.
        let mixed = engine
            .compile("{% raw %}{{ userID }}{% endraw %}{{ userID }}")
            .expect("compile raw plus alias");
        assert_eq!(
            mixed.render(&engine, &ctx).expect("render"),
            "{{ userID }}user-9"
        );

        let commented = engine
            .compile("{# {{ random_int(5, 5) }} {{ userID }} #}ok")
            .expect("degenerate call inside a comment is not judged");
        assert_eq!(commented.render(&engine, &ctx).expect("render"), "ok");
    }

    #[test]
    fn qualified_and_expression_arguments_are_not_judged_as_literals() {
        let engine = TemplateEngine::new();
        // Method-style call: the name is preceded by `.`, not the global fn.
        assert!(engine.compile("{{ ns.random_int(5, 5) }}").is_ok());
        // `5+1` is an expression, not a literal max: not rejected.
        assert!(engine.compile("{{ random_int(5, 5+1) }}").is_ok());
        // The plain literal form is still rejected.
        assert!(engine.compile("{{ random_int(5, 5) }}").is_err());
    }

    #[test]
    fn a_missing_template_file_is_an_error_not_an_empty_body() {
        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-1".to_string());
        assert!(
            engine
                .execute_str("{{ read_file('/does/not/exist') }}", &ctx)
                .is_err(),
            "a missing file must fail the request visibly"
        );
    }

    /// On a multi-threaded runtime a dynamic-path cache miss is loaded through
    /// the blocking pool: the render must succeed and must not panic the
    /// worker by calling `block_in_place` in the wrong context.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_dynamic_file_miss_renders_off_the_runtime_worker() {
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("data.txt"), "payload").expect("write fixture");
        let dir_str = dir.path().to_str().expect("utf8 tempdir");

        let engine = TemplateEngine::new();
        let ctx = TemplateContext::new("user-1".to_string());
        let text = format!("{{{{ read_file('{dir_str}' ~ '/data.txt') }}}}");

        let rendered = tokio::spawn(async move { engine.execute_str(&text, &ctx) })
            .await
            .expect("the render task must not panic")
            .expect("a dynamic path miss must still render");
        assert_eq!(rendered, "payload");
    }
}
