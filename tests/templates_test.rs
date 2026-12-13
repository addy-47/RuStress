//! templates_test — template rendering and file-cache bounds
//!
//! Category     : Integration Test
//! Component    : `templates::{TemplateEngine, FileCache}` and
//!                `runner::request::PreparedRequest` rendering
//! Prerequisites: real tempfile files
//! Execution    : cargo test --test templates_test

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::mpsc;

use rustress::LoadEngine;
use rustress::core::config::Config;
use rustress::core::constants::STATS_CHANNEL_CAPACITY;
use rustress::runner::request::PreparedRequest;
use rustress::templates::{FileCache, TemplateContext, TemplateEngine};

fn base_cfg() -> Config {
    Config {
        url: "http://127.0.0.1:9/x".to_string(),
        steady_dur_secs: 1,
        ..Default::default()
    }
}

/// Try to build one request through the production PreparedRequest path.
fn try_build_request(cfg: &Config, user_id: &str) -> Result<reqwest::Request, String> {
    let engine = TemplateEngine::new();
    let prepared = PreparedRequest::new(cfg, &engine).expect("request plan decomposes");
    let client = reqwest::Client::new();
    let ctx = TemplateContext::new(user_id.to_string());
    prepared
        .build(&client, &engine, &ctx)
        .map_err(|e| e.to_string())?
        .build()
        .map_err(|e| e.to_string())
}

/// Build one request through the production PreparedRequest path and return it.
fn build_request(cfg: &Config, user_id: &str) -> reqwest::Request {
    try_build_request(cfg, user_id).expect("build must succeed")
}

const MIB: u64 = 1024 * 1024;

/// Create a sparse file of exactly `len` bytes (reads back as zero bytes).
fn sparse_file(dir: &std::path::Path, name: &str, len: u64) -> PathBuf {
    let path = dir.join(name);
    let file = fs::File::create(&path).expect("create fixture");
    file.set_len(len).expect("sparse fixture");
    path
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("utf8 fixture path")
}

/// Write `count` lines of exactly `line_len` visible bytes each (plus `\n`).
fn write_long_lines(path: &Path, count: usize, line_len: usize) {
    let mut file = std::fs::File::create(path).expect("create fixture");
    let mut buf = String::with_capacity((line_len + 1) * 1024);
    for i in 0..count {
        let mut line = format!("line-{i:05}-");
        line.push_str(&"x".repeat(line_len - line.len()));
        assert_eq!(line.len(), line_len, "fixture line length");
        buf.push_str(&line);
        buf.push('\n');
        if buf.len() >= 64 * 1024 {
            file.write_all(buf.as_bytes()).expect("write fixture");
            buf.clear();
        }
    }
    file.write_all(buf.as_bytes()).expect("write fixture");
}

// SCENE:   operator writes the spaced userID alias in the URL
// SEAM:    PreparedRequest::new -> build -> rendered request URL
// ASSERTS: `{{ userID }}` renders the current user id verbatim
// MUTANT:  rewrite only the no-space `{{userID}}` form (0.1.2); the spaced
//          form renders empty/undefined and this test goes red (F-41)
#[test]
fn spaced_user_id_alias_renders_the_user_id() {
    let mut cfg = base_cfg();
    cfg.url = "http://127.0.0.1:9/u/{{ userID }}".to_string();
    let request = build_request(&cfg, "user-42");
    assert_eq!(request.url().as_str(), "http://127.0.0.1:9/u/user-42");
}

// SCENE:   operator draws a random line from an empty file in the URL
// SEAM:    PreparedRequest::new (compiles) -> build (render) -> Err
// ASSERTS: `random_line` on a file with no non-blank lines is an explicit
//          render error naming random_line, never a silently empty render
// MUTANT:  return "" when the file has no lines (0.1.2 silent fallback);
//          build succeeds with an empty segment and this test goes red.
//          Deferred from ticket 10 (test-baseline-1c §10 Expand 3): the
//          backend rejects at render, not startup, because the path may
//          be built per request.
#[test]
fn random_line_on_an_empty_file_is_a_render_error_not_an_empty_render() {
    let empty = tempfile::NamedTempFile::new().expect("empty fixture");
    let mut cfg = base_cfg();
    cfg.url = format!(
        "http://127.0.0.1:9/lines/{{{{ random_line('{}') }}}}",
        empty.path().display()
    );
    let err = try_build_request(&cfg, "user-42")
        .expect_err("random_line on an empty file must be a render error, not \"\"");
    assert!(
        err.contains("random_line"),
        "the render error must name the failing directive: {err}"
    );
}

// SCENE:   operator draws a random line from a file that has lines
// SEAM:    PreparedRequest::new -> build -> rendered request URL
// ASSERTS: the rendered segment is exactly one of the file's non-blank
//          lines; this is the positive control proving the capture above
//          can distinguish a real line from an empty render
// MUTANT:  error on every random_line call (or render ""); the segment
//          assertion goes red and the empty-file test above would be
//          vacuous
#[test]
fn random_line_on_a_nonempty_file_renders_a_line_from_that_file() {
    use std::io::Write;
    let mut fixture = tempfile::NamedTempFile::new().expect("lines fixture");
    writeln!(fixture, "alpha").expect("write fixture line");
    writeln!(fixture, "beta").expect("write fixture line");
    let mut cfg = base_cfg();
    cfg.url = format!(
        "http://127.0.0.1:9/lines/{{{{ random_line('{}') }}}}",
        fixture.path().display()
    );
    let request = build_request(&cfg, "user-42");
    let segment = request
        .url()
        .as_str()
        .strip_prefix("http://127.0.0.1:9/lines/")
        .expect("rendered url keeps its static prefix");
    assert!(
        segment == "alpha" || segment == "beta",
        "random_line must render a line from the file, got {segment:?}"
    );
}

// SCENE:   templates name large files through both cache maps
// SEAM:    FileCache::get_raw / get_lines on real tempfiles
// ASSERTS: 40 MiB raw + 40 MiB lines exceeds the one 64 MiB aggregate cap,
//          so the second load is refused even though each file alone and
//          each map alone is within its old per-entry bound
// MUTANT:  drop the aggregate byte accounting (keep only per-file and
//          per-map entry checks); both loads succeed and this test goes red
#[test]
fn the_aggregate_byte_cap_spans_both_cache_maps() {
    let dir = tempfile::tempdir().expect("temp dir");
    let cache = FileCache::new();

    let raw_path = sparse_file(dir.path(), "raw.bin", 40 * MIB);
    assert!(
        cache.get_raw(path_str(&raw_path)).is_ok(),
        "a first 40 MiB raw entry is inside the 64 MiB aggregate cap"
    );

    let lines_path = sparse_file(dir.path(), "lines.bin", 40 * MIB);
    assert!(
        cache.get_lines(path_str(&lines_path)).is_err(),
        "40 MiB raw + 40 MiB lines = 80 MiB exceeds the single 64 MiB \
         aggregate cap across both maps; accepting it keeps the old \
         32 GiB per-cache worst case (F-02)"
    );
}

// SCENE:   templates name many distinct small files through both maps
// SEAM:    FileCache::get_raw / get_lines on real tempfiles
// ASSERTS: one shared 256-entry cap: filling the raw map to 256 entries
//          refuses a new lines entry, and vice versa — not 256 per map
// MUTANT:  keep an entry check per map; the cross-map load below succeeds
//          (257th distinct entry overall) and this test goes red
#[test]
fn the_entry_cap_is_shared_across_both_cache_maps() {
    let dir = tempfile::tempdir().expect("temp dir");

    let cache = FileCache::new();
    for i in 0..256 {
        let path = dir.path().join(format!("raw-{i}.txt"));
        fs::write(&path, "value").expect("write fixture");
        assert!(
            cache.get_raw(path_str(&path)).is_ok(),
            "raw entry {i} is inside the shared 256-entry cap"
        );
    }
    let lines_path = dir.path().join("lines-overflow.txt");
    fs::write(&lines_path, "value\n").expect("write fixture");
    assert!(
        cache.get_lines(path_str(&lines_path)).is_err(),
        "with 256 raw entries cached, a new lines entry must be refused by \
         the one shared entry cap, not accepted into a second 256 (F-02)"
    );

    let cache = FileCache::new();
    for i in 0..256 {
        let path = dir.path().join(format!("lines-{i}.txt"));
        fs::write(&path, "value\n").expect("write fixture");
        assert!(
            cache.get_lines(path_str(&path)).is_ok(),
            "lines entry {i} is inside the shared 256-entry cap"
        );
    }
    let raw_path = dir.path().join("raw-overflow.txt");
    fs::write(&raw_path, "value").expect("write fixture");
    assert!(
        cache.get_raw(path_str(&raw_path)).is_err(),
        "with 256 lines entries cached, a new raw entry must be refused by \
         the one shared entry cap (F-02)"
    );
}

// SCENE:   embedder renders many distinct template texts through one engine
// SEAM:    TemplateEngine::execute_str -> compiled_template_count()
// ASSERTS: after 300 distinct texts the compiled registry holds at most 256
//          entries (eviction or rejection both satisfy this), and the first
//          template still renders correctly afterwards
// MUTANT:  remove the compiled-registry cap; the count reaches 300 and the
//          `<= 256` assertion goes red (F-03)
#[test]
fn the_compiled_template_registry_is_capped_at_256() {
    let engine = TemplateEngine::new();
    let ctx = TemplateContext::new("user-1".to_string());

    for i in 0..300 {
        let text = format!("value-{i}-{{{{ user_id }}}}");
        // Eviction and rejection are both acceptable cap policies; only the
        // registry size below is contractual here.
        let _ = engine.execute_str(&text, &ctx);
    }

    assert!(
        engine.compiled_template_count() <= 256,
        "the compiled registry must cap at 256 distinct templates, holds {}",
        engine.compiled_template_count()
    );

    let first = engine
        .execute_str("value-0-{{ user_id }}", &ctx)
        .expect("the first template must still render after the cap churns");
    assert_eq!(first, "value-0-user-1");
}

// SCENE:   operator points random_line at a ~3 MB file of 100-byte lines
// SEAM:    FileCache::get_lines (public) -> retained lines; and
//          TemplateEngine::execute_str("{{ random_line('<path>') }}")
// ASSERTS: the file loads (30k lines retained, each 99 bytes) and
//          random_line serves a line from it. Positive control for the
//          aggregate cap: an ordinary mid-size file must succeed.
// MUTANT:  keep the worst-case lines_reserve (len*33) as the admission
//          check; the 3 MB file's ~99 MB reservation breaks the 64 MiB
//          cap and get_lines errs though its honest charge is ~5 MB (B1)
#[test]
fn a_three_mb_file_of_hundred_byte_lines_loads_and_serves() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("long-lines.txt");
    write_long_lines(&path, 30_000, 99);
    let bytes = std::fs::metadata(&path).expect("fixture metadata").len();
    assert!(
        (2_900_000..=3_100_000).contains(&bytes),
        "fixture must be ~3 MB (30k lines x 100 bytes), got {bytes}"
    );

    let cache = FileCache::new();
    let lines = cache
        .get_lines(path_str(&path))
        .expect("a 3 MB file of 100-byte lines honestly charges ~5 MB and must load");
    assert_eq!(lines.len(), 30_000);
    assert!(
        lines.iter().all(|l| l.len() == 99),
        "every retained line must keep its full 99 bytes"
    );

    let engine = TemplateEngine::new();
    let ctx = TemplateContext::new("user-1".to_string());
    let rendered = engine
        .execute_str(
            &format!("{{{{ random_line('{}') }}}}", path_str(&path)),
            &ctx,
        )
        .expect("random_line must serve a line from the loaded file");
    assert_eq!(rendered.len(), 99, "random_line served: {rendered:?}");
    assert!(
        lines.iter().any(|l| l == &rendered),
        "the served line must come from the file: {rendered:?}"
    );
}

// SCENE:   operator points random_line at a file of 2M one-char lines
// SEAM:    FileCache::get_lines (public)
// ASSERTS: the load is still refused with the aggregate byte-limit reason:
//          2M lines honestly charge ~130 MB against the 64 MiB cap.
//          Negative control for B1: widening admission for long lines must
//          not admit many-short-lines files.
// MUTANT:  admit on payload bytes alone (4 MB < cap); get_lines succeeds
//          and retains ~130 MB of String overhead (B1 negative control)
#[test]
fn many_one_char_lines_over_the_honest_charge_are_still_refused() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("many-short-lines.txt");
    std::fs::write(&path, "a\n".repeat(2_000_000)).expect("write fixture");

    let cache = FileCache::new();
    let err = cache
        .get_lines(path_str(&path))
        .expect_err("2M one-char lines honestly charge ~130 MB and must be refused");
    assert!(
        err.to_string().contains("byte limit"),
        "the refusal must name the aggregate byte bound: {err}"
    );
}

// SCENE:   embedder loads a file, clears the cache, changes the file on
//          disk, and loads again (sequential clear postcondition, B6a)
// SEAM:    FileCache::get_lines -> clear() -> get_lines
// ASSERTS: after clear() the next load reads the new on-disk content, not
//          the pre-clear cached copy — for both lines and raw entries
// MUTANT:  clear the maps but leave total_bytes (or no-op clear); the
//          second load serves the stale cached allocation (B6a control)
#[test]
fn clear_empties_the_cache_so_the_next_load_reads_disk() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("lines.txt");
    std::fs::write(&path, "old-line\n").expect("write fixture");

    let cache = FileCache::new();
    let first = cache.get_lines(path_str(&path)).expect("first load");
    assert_eq!(first.as_slice(), ["old-line".to_string()]);
    let first_raw = cache.get_raw(path_str(&path)).expect("raw load");
    assert_eq!(&*first_raw, "old-line\n");

    cache.clear();

    std::fs::write(&path, "new-line\n").expect("rewrite fixture");
    let second = cache
        .get_lines(path_str(&path))
        .expect("reload after clear");
    assert_eq!(
        second.as_slice(),
        ["new-line".to_string()],
        "clear must drop the cached lines entry"
    );
    let second_raw = cache.get_raw(path_str(&path)).expect("raw reload");
    assert_eq!(
        &*second_raw, "new-line\n",
        "clear must drop the cached raw entry"
    );
}

// SCENE:   several threads hammer get_lines/clear concurrently (B6a stress)
// SEAM:    FileCache::get_lines + clear under std::thread::scope
// ASSERTS: every load of the unchanged file returns its exact content, and
//          after the hammer a final clear still empties the cache
//          observably (changed file content is re-read). This is the
//          reachable control; the in-flight-load resurrection race needs
//          a loader hook — see the baseline report expand step.
// MUTANT:  corrupt total_bytes accounting under concurrent
//          reserve/settle/clear so a later load is wrongly refused or
//          serves wrong content; an assertion goes red
#[test]
fn concurrent_clear_and_load_never_serves_wrong_content() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("shared.txt");
    std::fs::write(&path, "alpha\nbeta\n").expect("write fixture");
    let cache = Arc::new(FileCache::new());
    let path_string = path_str(&path).to_string();

    std::thread::scope(|scope| {
        for _ in 0..4 {
            let cache = Arc::clone(&cache);
            let path_string = path_string.clone();
            scope.spawn(move || {
                for _ in 0..25 {
                    let lines = cache
                        .get_lines(&path_string)
                        .expect("load under concurrent clear must succeed");
                    assert_eq!(
                        lines.as_slice(),
                        ["alpha".to_string(), "beta".to_string()],
                        "a load must never serve torn or wrong content"
                    );
                    cache.clear();
                }
            });
        }
    });

    cache.clear();
    std::fs::write(&path, "gamma\n").expect("rewrite fixture");
    let lines = cache.get_lines(path_str(&path)).expect("load after hammer");
    assert_eq!(
        lines.as_slice(),
        ["gamma".to_string()],
        "the final clear must empty the cache even after concurrent use"
    );
}

// SCENE:   operator's templates read literal files that exist
// SEAM:    PreparedRequest::new (construction) -> build -> rendered request
// ASSERTS: construction succeeds for literal read_file/random_line paths
//          that exist, and the built request carries the file content /
//          a line from the file. Positive control: preloading must not
//          reject readable files, and must not change rendering.
// MUTANT:  reject every literal file directive at construction; this
//          control goes red on the Ok arm (B6b)
#[test]
fn existing_literal_template_files_construct_and_render() {
    let dir = tempfile::tempdir().expect("temp dir");
    let raw_path = dir.path().join("token.txt");
    std::fs::write(&raw_path, "tok-123").expect("write fixture");
    let lines_path = dir.path().join("lines.txt");
    std::fs::write(&lines_path, "alpha\nbeta\n").expect("write fixture");

    let mut cfg = base_cfg();
    cfg.url = format!(
        "http://127.0.0.1:9/u/{{{{ read_file('{}') }}}}/{{{{ random_line('{}') }}}}",
        raw_path.display(),
        lines_path.display()
    );
    let engine = TemplateEngine::new();
    let prepared =
        PreparedRequest::new(&cfg, &engine).expect("existing literal files must construct");
    let client = reqwest::Client::new();
    let ctx = TemplateContext::new("user-1".to_string());
    let request = prepared
        .build(&client, &engine, &ctx)
        .expect("build must succeed")
        .build()
        .expect("request must assemble");

    let url = request.url().as_str();
    assert!(
        url.starts_with("http://127.0.0.1:9/u/tok-123/"),
        "read_file literal must render the file content: {url}"
    );
    let segment = url
        .strip_prefix("http://127.0.0.1:9/u/tok-123/")
        .expect("prefix checked above");
    assert!(
        segment == "alpha" || segment == "beta",
        "random_line literal must render a line from the file: {segment:?}"
    );

    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    assert!(
        LoadEngine::new(cfg, tx).is_ok(),
        "LoadEngine construction must also accept existing literal files"
    );
}

// SCENE:   operator writes the whitespace-control alias in a template
// SEAM:    TemplateEngine::execute_str -> rendered output
// ASSERTS: `{{- userID -}}` renders exactly the user id, like
//          `{{ userID }}` does (control in the same test)
// MUTANT:  scanner matches only the exact inner text "userID" without
//          stripping whitespace-control dashes; the dashed form renders
//          empty/undefined and this test goes red (B8a)
#[test]
fn whitespace_control_user_id_alias_renders_the_user_id() {
    let engine = TemplateEngine::new();
    let ctx = TemplateContext::new("user-42".to_string());

    let control = engine
        .execute_str("u={{ userID }}", &ctx)
        .expect("plain alias renders");
    assert_eq!(control, "u=user-42", "control: plain alias must render");

    let dashed = engine
        .execute_str("u={{- userID -}}", &ctx)
        .expect("whitespace-control alias must render");
    assert_eq!(
        dashed, "u=user-42",
        "the whitespace-control alias must render the user id like the plain form"
    );
}

// SCENE:   embedder renders the same template through both public paths
// SEAM:    TemplateEngine::parse -> execute(ParsedTemplate) vs execute_str
// ASSERTS: both paths render byte-identical output for the same template
//          (deterministic template: static text + user_id alias)
// MUTANT:  let one path skip alias preprocessing or literal validation;
//          the outputs diverge and this control goes red (B8b)
#[test]
fn parse_then_execute_and_execute_str_render_identically() {
    let engine = TemplateEngine::new();
    let ctx = TemplateContext::new("user-7".to_string());
    let template = "id={{ userID }} static";

    let parsed = engine
        .parse("greeting", template)
        .expect("parse must succeed");
    let via_parse = engine.execute(&parsed, &ctx).expect("execute parsed");
    let via_str = engine.execute_str(template, &ctx).expect("execute_str");

    assert_eq!(via_parse, "id=user-7 static");
    assert_eq!(
        via_parse, via_str,
        "parse-then-execute and execute_str must render identically"
    );
}

// SCENE:   template text holds the alias spelling inside a string literal
// SEAM:    TemplateEngine::execute_str -> rendered output
// ASSERTS: `{{ "{{ userID }}" }}` and a `{% set %}` string literal holding
//          `{{ userID }}` both render the literal text `{{ userID }}`
//          untouched, while the bare alias in the same engine still
//          renders the user id (control: preprocessing is alive)
// MUTANT:  run the alias rewrite without quote awareness; the `{% set %}`
//          literal is rewritten to `{{ user_id }}` inside the string and
//          renders that literal instead — this test goes red (ticket 02)
#[test]
fn string_literals_holding_the_alias_spelling_are_not_rewritten() {
    let engine = TemplateEngine::new();
    let ctx = TemplateContext::new("user-42".to_string());

    let bare = engine
        .execute_str("u={{ userID }}", &ctx)
        .expect("bare alias renders");
    assert_eq!(bare, "u=user-42", "control: the bare alias must rewrite");

    let printed_literal = engine
        .execute_str("{{ \"{{ userID }}\" }}", &ctx)
        .expect("string literal directive renders");
    assert_eq!(
        printed_literal, "{{ userID }}",
        "a string literal holding the alias spelling must stay verbatim"
    );

    let set_literal = engine
        .execute_str("{% set x = \"{{ userID }}\" %}{{ x }}", &ctx)
        .expect("set string literal renders");
    assert_eq!(
        set_literal, "{{ userID }}",
        "alias text inside a quoted string in a block tag must not be \
         rewritten to the user_id directive"
    );
}

// SCENE:   embedder registers a parsed template under the generated name
//          the compiler assigns its first compiled template
// SEAM:    TemplateEngine::execute_str (registers `__compiled_0`) ->
//          TemplateEngine::parse("__compiled_0", ..) -> execute_str
// ASSERTS: parse refuses the colliding `__compiled_0` name, the compiled
//          template still renders its own source afterwards, and a normal
//          parsed name still registers and renders (control)
// MUTANT:  let parse register `__compiled_0` in the shared environment
//          unchecked; the parsed source overwrites the compiled entry
//          and the re-render below returns parsed text — or the parse
//          itself succeeds — and this test goes red (ticket 02)
#[test]
fn a_parsed_template_named_like_a_compiled_template_is_rejected() {
    let engine = TemplateEngine::new();
    let ctx = TemplateContext::new("user-9".to_string());

    // First compiled template takes the generated name `__compiled_0`.
    let first = engine
        .execute_str("compiled {{ user_id }}", &ctx)
        .expect("first template compiles");
    assert_eq!(first, "compiled user-9");

    let collision = engine.parse("__compiled_0", "parsed {{ user_id }}");
    assert!(
        collision.is_err(),
        "parse must refuse the generated `__compiled_` name space: {collision:?}"
    );

    let after = engine
        .execute_str("compiled {{ user_id }}", &ctx)
        .expect("compiled template still renders after the refused parse");
    assert_eq!(
        after, "compiled user-9",
        "the refused parse must not have overwritten the compiled entry"
    );

    let parsed = engine
        .parse("greeting", "parsed {{ user_id }}")
        .expect("a normal parsed name must still register");
    let rendered = engine.execute(&parsed, &ctx).expect("parsed renders");
    assert_eq!(rendered, "parsed user-9");
}

// SCENE:   a single-line file (no newline until EOF) far exceeds the
//          cache budget left after a 60 MiB entry, and the writer holds
//          the file open after sending more than the remaining budget
// SEAM:    FileCache::get_lines on a real FIFO -> Err before EOF
// ASSERTS: get_lines returns a byte-limit error while the writer still
//          holds the FIFO open — the budget is charged per chunk
//          streamed, not only when a line completes at newline/EOF.
//          Positive control in the same test: a small single line loads.
// MUTANT:  charge the budget only in finish_line (newline/EOF); the
//          loader buffers the whole over-budget line and blocks for EOF
//          behind the held-open writer, the 3 s reply deadline expires,
//          and this test goes red (ticket 02)
#[cfg(unix)]
#[test]
fn a_single_line_over_the_remaining_budget_is_refused_before_eof() {
    use std::io::Write as _;
    use std::sync::mpsc;

    let dir = tempfile::tempdir().expect("temp dir");
    let cache = Arc::new(FileCache::new());

    // Positive control: an ordinary single line loads in a fresh cache.
    let small = dir.path().join("small.txt");
    std::fs::write(&small, "one-line-value").expect("write control fixture");
    let lines = cache
        .get_lines(path_str(&small))
        .expect("control: a small single line must load");
    assert_eq!(lines.as_slice(), ["one-line-value".to_string()]);

    // Leave ~4 MiB of the one 64 MiB aggregate budget.
    let prefill = sparse_file(dir.path(), "prefill.bin", 60 * MIB);
    cache
        .get_raw(path_str(&prefill))
        .expect("60 MiB prefill is inside the aggregate cap");

    let fifo = dir.path().join("single-line.fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(made.success(), "mkfifo must create the real FIFO fixture");

    // Real writer: stream 8 MiB with no newline (one line, over the ~4 MiB
    // remaining budget), then hold the FIFO open well past the deadline.
    let writer_path = fifo.clone();
    std::thread::spawn(move || {
        let mut writer = std::fs::OpenOptions::new()
            .write(true)
            .open(&writer_path)
            .expect("open FIFO for writing");
        let chunk = [b'a'; 8192];
        for _ in 0..1024 {
            if writer.write_all(&chunk).is_err() {
                break;
            }
        }
        let _ = writer.flush();
        std::thread::sleep(std::time::Duration::from_secs(6));
    });

    let (tx, rx) = mpsc::channel();
    let reader_cache = Arc::clone(&cache);
    let reader_path = fifo.to_str().expect("utf8 fixture path").to_string();
    std::thread::spawn(move || {
        let result = reader_cache
            .get_lines(&reader_path)
            .map(|_| ())
            .map_err(|e| e.to_string());
        let _ = tx.send(result);
    });

    let outcome = rx.recv_timeout(std::time::Duration::from_secs(3));
    let err = outcome
        .expect(
            "the loader must refuse before EOF; still blocked behind the \
             held-open writer means the budget is charged only at \
             newline/EOF, not per chunk streamed",
        )
        .expect_err("one line over the remaining aggregate budget must be refused");
    assert!(
        err.contains("byte limit"),
        "the refusal must name the aggregate byte bound: {err}"
    );
}

// SCENE:   a file that is one single 64 MiB line meets an empty cache
// SEAM:    FileCache::get_lines on a real tempfile
// ASSERTS: the load is refused with the aggregate byte-limit reason: the
//          honest charge of the line (payload + per-line overhead)
//          exceeds the one 64 MiB aggregate cap. Outcome pin for the
//          single-line case; the per-chunk streaming charge is pinned
//          separately by the FIFO test above (ticket 02/03).
// MUTANT:  drop the streaming/insert byte accounting; the 64 MiB line is
//          retained and this refusal goes red
#[test]
fn a_single_64mib_line_is_refused_by_the_aggregate_budget() {
    let dir = tempfile::tempdir().expect("temp dir");
    // Sparse zeros: one 64 MiB line with no newline anywhere.
    let path = sparse_file(dir.path(), "huge-single-line.bin", 64 * MIB);

    let cache = FileCache::new();
    let err = cache
        .get_lines(path_str(&path))
        .expect_err("one 64 MiB line plus its honest per-line charge must be refused");
    assert!(
        err.to_string().contains("byte limit"),
        "the refusal must name the aggregate byte bound: {err}"
    );
}
