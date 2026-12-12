//! ============================================================================
//! literal_file_templates_test — tech-lead blockers B6b (preload) and B8
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::LoadEngine` / `runner::request::PreparedRequest`
//!                construction, `templates::TemplateEngine` parse/execute
//! Prerequisites: real tempfile files; no server needed
//! Execution    : cargo test --test literal_file_templates_test
//! ============================================================================
//!
//! B6b: a literal `read_file('/path')` / `random_line('/path')` in a URL,
//! header, or body is file IO on the worker hot path today: construction
//! compiles the template but never touches the file, so a missing literal
//! file sails through startup and fails per request mid-run. The contract
//! pinned here is construction-time: a missing/unreadable literal template
//! file fails `LoadEngine`/`PreparedRequest` construction (the backend
//! chooses the mechanism — preload via the file cache or literal scan).
//! "First build does no file IO" is not pinned: it is not observable
//! through a public seam without timing or strace, and a preload at
//! construction satisfies the user-visible contract (fail at startup).
//!
//! B8: the whitespace-control alias form `{{- userID -}}` must render the
//! user id; parse-then-execute and execute_str must agree exactly.

use indexmap::IndexMap;
use tokio::sync::mpsc;

use rustress::LoadEngine;
use rustress::core::config::Config;
use rustress::core::constants::STATS_CHANNEL_CAPACITY;
use rustress::runner::request::PreparedRequest;
use rustress::templates::{TemplateContext, TemplateEngine};

fn base_cfg() -> Config {
    Config {
        url: "http://127.0.0.1:9/x".to_string(),
        steady_dur_secs: 1,
        ..Default::default()
    }
}

fn construction_error(cfg: Config, why: &str) -> String {
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    match LoadEngine::new(cfg, tx) {
        Ok(_) => panic!("{why}: construction accepted a missing literal template file"),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                !msg.trim().is_empty(),
                "{why}: rejection must name a reason"
            );
            msg
        }
    }
}

// SCENE:   operator's body reads a literal file that does not exist
// SEAM:    LoadEngine::new (construction) -> Err before any request
// ASSERTS: `{{ read_file('/no/such/file') }}` in the body fails at
//          construction, naming the file — not at first render
// MUTANT:  compile-only validation (today); construction succeeds and the
//          missing file surfaces as per-request failures mid-run (B6b)
#[test]
fn a_missing_literal_read_file_fails_at_construction() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ read_file('/no/such/rustress-literal.txt') }}".to_string());
    let msg = construction_error(cfg, "body read_file of a missing literal file");
    assert!(
        msg.contains("rustress-literal.txt"),
        "the startup rejection must name the missing file: {msg}"
    );
}

// SCENE:   operator's URL draws a random line from a literal missing file
// SEAM:    LoadEngine::new (construction) -> Err before any request
// ASSERTS: `{{ random_line('/no/such/file') }}` in the URL fails at
//          construction, naming the file
// MUTANT:  compile-only validation (today); construction succeeds (B6b)
#[test]
fn a_missing_literal_random_line_fails_at_construction() {
    let mut cfg = base_cfg();
    cfg.url =
        "http://127.0.0.1:9/lines/{{ random_line('/no/such/rustress-lines.txt') }}".to_string();
    let msg = construction_error(cfg, "url random_line of a missing literal file");
    assert!(
        msg.contains("rustress-lines.txt"),
        "the startup rejection must name the missing file: {msg}"
    );
}

// SCENE:   operator's header reads a literal missing file
// SEAM:    LoadEngine::new (construction) -> Err before any request
// ASSERTS: `{{ read_file('/no/such/file') }}` in a header value fails at
//          construction — every templated part is preloaded, not just body
// MUTANT:  preload only URL/body literals; the header literal slips to
//          per-request render failures (B6b)
#[test]
fn a_missing_literal_read_file_in_a_header_fails_at_construction() {
    let mut cfg = base_cfg();
    let mut headers = IndexMap::new();
    headers.insert(
        "X-Data".to_string(),
        "{{ read_file('/no/such/rustress-header.txt') }}".to_string(),
    );
    cfg.headers = headers;
    let msg = construction_error(cfg, "header read_file of a missing literal file");
    assert!(
        msg.contains("rustress-header.txt"),
        "the startup rejection must name the missing file: {msg}"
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
