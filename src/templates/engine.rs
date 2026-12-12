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

/// Pre-parsed template ready for execution.
pub type ParsedTemplate = Arc<String>;

/// An eagerly compiled template handle.
///
/// `name` is the registered name in the compiling engine's environment;
/// cloning the handle costs two `Arc` refcounts, so a request plan can
/// store one handle per templated part and render it per request without
/// re-preprocessing or re-hashing the source. `source` (the processed
/// text) is retained only so rendering against a *different* engine —
/// where `name` does not exist — can compile-once there instead of
/// failing; the production path always renders on the compiling engine.
#[derive(Debug, Clone)]
pub struct CompiledTemplate {
    source: Arc<str>,
    name: Arc<str>,
}

impl CompiledTemplate {
    /// The name this template is registered under in its compiling engine.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Render this compiled template with `ctx`.
    pub fn render(&self, engine: &TemplateEngine, ctx: &TemplateContext) -> anyhow::Result<String> {
        engine.render_compiled(&self.name, &self.source, ctx)
    }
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
/// Go-style aliases with any inner whitespace (`{{userID}}`, `{{ userID }}`,
/// `{{uuid}}`, `{{ uuid }}`, `{{requestID}}`, `{{ requestID }}`) are
/// rewritten once, at compile time.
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
    /// Source templates registered by `parse`, by caller-chosen name.
    templates: RwLock<HashMap<String, ParsedTemplate>>,
    /// Disambiguates generated template names.
    next_id: AtomicU64,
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
            templates: RwLock::new(HashMap::new()),
            next_id: AtomicU64::new(0),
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
    /// themselves return explicit render errors for those.
    pub fn compile(&self, raw: &str) -> anyhow::Result<CompiledTemplate> {
        let processed = Self::preprocess(raw);
        Self::validate_literals(&processed)?;
        let name = self.compile_once(&processed)?;
        Ok(CompiledTemplate {
            source: Arc::from(processed.as_ref()),
            name,
        })
    }

    /// Render by registered name, falling back to compile-once by source
    /// when the name is absent in this engine (see [`CompiledTemplate`]).
    fn render_compiled(
        &self,
        name: &str,
        source: &str,
        ctx: &TemplateContext,
    ) -> anyhow::Result<String> {
        {
            let env = self.env.read();
            if let Ok(tmpl) = env.get_template(name) {
                return tmpl
                    .render(minijinja::context! {
                        user_id => &ctx.user_id,
                    })
                    .map_err(|e| anyhow::anyhow!("failed to render template: {e}"));
            }
        }
        let registered = self.compile_once(source)?;
        self.render_named(&registered, ctx)
    }

    /// Compile `source` into the environment if it is not already compiled, and
    /// return the name it is registered under.
    fn compile_once(&self, source: &str) -> anyhow::Result<Arc<str>> {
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
            anyhow::bail!(
                "compiled template registry is full ({MAX_COMPILED_TEMPLATES} templates); \
                 refusing a new distinct template"
            );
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
            .map_err(|e| anyhow::anyhow!("failed to parse template: {e}"))?;

        compiled.insert(source.to_string(), Arc::clone(&name));

        Ok(name)
    }

    /// Render an already-compiled template.
    fn render_named(&self, name: &str, ctx: &TemplateContext) -> anyhow::Result<String> {
        let env = self.env.read();
        let tmpl = env
            .get_template(name)
            .map_err(|e| anyhow::anyhow!("failed to get template: {e}"))?;

        tmpl.render(minijinja::context! {
            user_id => &ctx.user_id,
        })
        .map_err(|e| anyhow::anyhow!("failed to render template: {e}"))
    }

    /// Parse and store a template by name.
    pub fn parse(&self, name: &str, text: &str) -> anyhow::Result<ParsedTemplate> {
        // Preprocess once (same pass as `compile`), then validate literals.
        let processed = Self::preprocess(text).into_owned();
        Self::validate_literals(&processed)?;

        // Hold the templates write lock across registration so the cap
        // check, the environment entry, and the map entry stay in step.
        // Replacing an existing name is not a new entry and stays allowed.
        let mut templates = self.templates.write();
        if !templates.contains_key(name) && templates.len() >= MAX_COMPILED_TEMPLATES {
            anyhow::bail!(
                "parsed template registry is full ({MAX_COMPILED_TEMPLATES} templates); \
                 refusing '{name}'"
            );
        }

        self.env
            .write()
            .add_template_owned(name.to_string(), processed.clone())
            .map_err(|e| anyhow::anyhow!("failed to parse template '{name}': {e}"))?;

        let tpl = Arc::new(processed);
        templates.insert(name.to_string(), Arc::clone(&tpl));
        Ok(tpl)
    }

    /// Execute a pre-parsed template with the given context.
    /// Note: only `user_id` is passed as a variable; `uuid` is always produced
    /// by the `uuid()` function, so passing it here would shadow the function
    /// with a string.
    ///
    /// Retained public API delegates to the one compile+render path, so a
    /// hand-built `ParsedTemplate` gets the same alias rewriting and literal
    /// validation as every other entry point. The runner itself renders
    /// precompiled [`CompiledTemplate`] handles and never calls this.
    pub fn execute(
        &self,
        template: &ParsedTemplate,
        ctx: &TemplateContext,
    ) -> anyhow::Result<String> {
        self.compile(template.as_str())?.render(self, ctx)
    }

    /// Execute a template string directly (convenience method).
    ///
    /// Retained public API for benches, examples, and embedders outside the
    /// runner; it delegates to [`compile`](Self::compile) plus render, the
    /// same single path the runner uses with precompiled handles. Prefer
    /// `compile` once and render many times on any hot path.
    pub fn execute_str(&self, text: &str, ctx: &TemplateContext) -> anyhow::Result<String> {
        self.compile(text)?.render(self, ctx)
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
                let lines = fc1.get_lines(&path).map_err(template_file_error)?;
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
                Ok(lines[idx].clone())
            },
        );

        let fc2 = Arc::clone(&file_cache);
        env.add_function(
            "read_file",
            move |path: String| -> Result<Arc<str>, minijinja::Error> {
                fc2.get_raw(&path).map_err(template_file_error)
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
    /// Anything else (filters, calls like `uuid()`, string literals) is
    /// left verbatim. Returns a borrow when no alias is present, so the
    /// common template pays no allocation at compile time.
    fn preprocess(input: &str) -> Cow<'_, str> {
        let mut output: Option<String> = None;
        let mut copied_up_to = 0usize;
        let mut search_from = 0usize;
        while let Some(rel) = input[search_from..].find("{{") {
            let start = search_from + rel;
            let Some(end_rel) = input[start + 2..].find("}}") else {
                break;
            };
            let end = start + 2 + end_rel;
            let replacement = match input[start + 2..end].trim() {
                "userID" => Some("{{ user_id }}"),
                "uuid" | "requestID" => Some("{{ uuid() }}"),
                _ => None,
            };
            if let Some(replacement) = replacement {
                let buf = output.get_or_insert_with(|| String::with_capacity(input.len()));
                buf.push_str(&input[copied_up_to..start]);
                buf.push_str(replacement);
                copied_up_to = end + 2;
            }
            search_from = end + 2;
        }
        match output {
            Some(mut buf) => {
                buf.push_str(&input[copied_up_to..]);
                Cow::Owned(buf)
            }
            None => Cow::Borrowed(input),
        }
    }

    /// Reject literal degenerate directive arguments at compile time:
    /// `random_int(min, max)` with integer literals and `min >= max`, and
    /// `random_choice([])` with an empty list literal.
    ///
    /// Mechanism: a source scan, not the minijinja AST. The AST lives
    /// behind minijinja's `unstable_machinery` feature, which this crate
    /// does not enable and this ticket must not change (`Cargo.toml` is
    /// out of bounds). The scan only looks inside `{{ ... }}` / `{% ... %}`
    /// blocks, skips quoted strings, and only judges arguments that are
    /// plain integer / empty-list literals; every other form is left to
    /// the render-time errors in the registered functions.
    fn validate_literals(source: &str) -> anyhow::Result<()> {
        let bytes = source.as_bytes();
        let mut i = 0usize;
        // Closing delimiter of the block we are inside: `}}` or `%}`.
        let mut close: Option<[u8; 2]> = None;
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            let Some(delim) = close else {
                if bytes[i] == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    close = Some(*b"}}");
                    i += 2;
                } else if bytes[i] == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'%' {
                    close = Some(*b"%}");
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            };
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
                close = None;
                i += 2;
                continue;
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
                match &source[start..i] {
                    "random_int" => Self::check_random_int_literal(bytes, i)?,
                    "random_choice" => Self::check_random_choice_literal(bytes, i)?,
                    _ => {}
                }
                continue;
            }
            i += 1;
        }
        Ok(())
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
        // Reject floats and glued identifiers: `5.0`, `5x` are not literals.
        if i < bytes.len()
            && (bytes[i] == b'.' || bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_')
        {
            return None;
        }
        Some((if negative { -value } else { value }, i))
    }

    /// Bail when a `random_int` call has two integer-literal args and
    /// `min >= max`. `after_name` is just past the function name.
    fn check_random_int_literal(bytes: &[u8], after_name: usize) -> anyhow::Result<()> {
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
            anyhow::bail!("random_int requires min < max, got literal min={min}, max={max}");
        }
        Ok(())
    }

    /// Bail when a `random_choice` call has an empty list literal.
    /// `after_name` is just past the function name.
    fn check_random_choice_literal(bytes: &[u8], after_name: usize) -> anyhow::Result<()> {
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
            anyhow::bail!("random_choice requires a non-empty list, got literal []");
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
fn template_file_error(err: anyhow::Error) -> minijinja::Error {
    minijinja::Error::new(minijinja::ErrorKind::InvalidOperation, err.to_string())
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
}
