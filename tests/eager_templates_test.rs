//! ============================================================================
//! eager_templates_test — templates compile and validate at startup (ticket 10)
//! ============================================================================
//! Category     : Integration Test
//! Component    : `runner::LoadEngine` / `runner::request::PreparedRequest`
//!                construction, template rendering, `@file` bodies
//! Prerequisites: real axum capture server on an ephemeral port for the
//!                wire-level tests; no server for construction/render tests
//! Execution    : cargo test --test eager_templates_test
//! ============================================================================
//!
//! Ticket 10 (F-08, F-28, F-29, F-30, F-41, source-review bug 4): a request is
//! built from eagerly compiled templates. Invalid directives and broken
//! syntax fail at construction, not on the first request. Whitespace forms
//! of the Go-style aliases render. An empty `@file` body means no body and
//! no injected Content-Type. Static behaviour is unchanged.

mod common;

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

/// The construction rejection reason, or a panic naming the accepted case.
fn construction_error(cfg: Config, why: &str) -> String {
    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    match LoadEngine::new(cfg, tx) {
        Ok(_) => panic!("{why}: LoadEngine::new accepted a template it must reject at startup"),
        Err(e) => {
            let msg = e.to_string();
            assert!(
                !msg.trim().is_empty(),
                "{why}: the startup rejection must name a reason"
            );
            msg
        }
    }
}

/// Independent UUID v4 shape oracle (36 chars, version/variant nibbles).
fn is_uuid_v4(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b[14] == b'4'
        && matches!(b[19], b'8' | b'9' | b'a' | b'b')
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 8 | 13 | 18 | 23) || c.is_ascii_hexdigit())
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

// SCENE:   operator configures a body drawing random_int with equal bounds
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: `random_int(5, 5)` is rejected at startup, not silently rendered
// MUTANT:  keep the `min >= max` silent fallback (return min); construction
//          succeeds and this test goes red (F-28, ticket 10)
#[test]
fn random_int_with_equal_bounds_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ random_int(5, 5) }}".to_string());
    construction_error(cfg, "random_int(5, 5) has an empty range");
}

// SCENE:   operator configures a body drawing random_int with inverted bounds
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: `random_int(10, 2)` is rejected at startup
// MUTANT:  keep the silent fallback for `min >= max`; construction succeeds
//          and this test goes red (F-28, ticket 10)
#[test]
fn random_int_with_inverted_bounds_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ random_int(10, 2) }}".to_string());
    construction_error(cfg, "random_int(10, 2) has an inverted range");
}

// SCENE:   operator configures a body choosing from an empty list
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: `random_choice([])` is rejected at startup, not rendered as ""
// MUTANT:  keep the empty-list silent fallback (return ""); construction
//          succeeds and this test goes red (F-29, ticket 10)
#[test]
fn random_choice_with_empty_list_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ random_choice([]) }}".to_string());
    construction_error(cfg, "random_choice([]) has nothing to choose from");
}

// SCENE:   operator configures a URL with broken template syntax
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: an unclosed directive in the URL fails construction
// MUTANT:  defer compilation to first render (0.1.2 lazy path); construction
//          succeeds and the error surfaces per request instead (F-30)
#[test]
fn broken_template_syntax_in_url_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.url = "http://127.0.0.1:9/{{ user_id }".to_string();
    construction_error(cfg, "an unclosed directive in the url");
}

// SCENE:   operator configures a body with broken template syntax
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: an unclosed directive in the body fails construction
// MUTANT:  compile bodies lazily at first render; construction succeeds and
//          this test goes red (F-30, ticket 10)
#[test]
fn broken_template_syntax_in_body_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    cfg.body = Some("{{ user_id }".to_string());
    construction_error(cfg, "an unclosed directive in the body");
}

// SCENE:   operator configures a header value with broken template syntax
// SEAM:    LoadEngine::new (construction) -> Err before any request is sent
// ASSERTS: an unclosed directive in a header value fails construction
// MUTANT:  validate only URL/body templates eagerly; construction succeeds
//          and this test goes red (F-30, ticket 10)
#[test]
fn broken_template_syntax_in_header_is_rejected_at_startup() {
    let mut cfg = base_cfg();
    let mut headers = IndexMap::new();
    headers.insert("X-Broken".to_string(), "{{ user_id }".to_string());
    cfg.headers = headers;
    construction_error(cfg, "an unclosed directive in a header value");
}

// SCENE:   operator configures valid templates in every part
// SEAM:    LoadEngine::new (construction) -> Ok
// ASSERTS: valid URL/body/header templates (including in-range random_int
//          and a non-empty random_choice) are accepted at startup
// MUTANT:  reject every templated part at construction; this control goes
//          red on the Ok arm
#[test]
fn valid_templates_in_url_body_and_header_are_accepted_at_startup() {
    let mut cfg = base_cfg();
    cfg.url = "http://127.0.0.1:9/{{ user_id }}".to_string();
    cfg.body = Some("n={{ random_int(1, 10) }} c={{ random_choice(['a', 'b']) }}".to_string());
    let mut headers = IndexMap::new();
    headers.insert("X-Num".to_string(), "{{ random_int(0, 100) }}".to_string());
    cfg.headers = headers;

    let (tx, _rx) = mpsc::channel(STATS_CHANNEL_CAPACITY);
    assert!(
        LoadEngine::new(cfg, tx).is_ok(),
        "valid templates in every part must be accepted at startup"
    );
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

// SCENE:   operator writes the spaced uuid alias in the URL
// SEAM:    PreparedRequest::new -> build -> rendered request URL
// ASSERTS: `{{ uuid }}` renders a fresh UUID v4 in the URL path
// MUTANT:  rewrite only the no-space `{{uuid}}` form (0.1.2); the spaced
//          form renders empty and this test goes red (F-41)
#[test]
fn spaced_uuid_alias_renders_a_fresh_uuid() {
    let mut cfg = base_cfg();
    cfg.url = "http://127.0.0.1:9/u/{{ uuid }}".to_string();
    let first = build_request(&cfg, "user-42");
    let segment = first
        .url()
        .as_str()
        .strip_prefix("http://127.0.0.1:9/u/")
        .expect("rendered url keeps its static prefix");
    assert!(
        is_uuid_v4(segment),
        "the spaced uuid alias must render a UUID v4, got {segment:?}"
    );
    let second = build_request(&cfg, "user-42");
    let segment2 = second
        .url()
        .as_str()
        .strip_prefix("http://127.0.0.1:9/u/")
        .expect("rendered url keeps its static prefix");
    assert_ne!(segment, segment2, "each render must draw a fresh uuid");
}

// SCENE:   operator writes the spaced requestID alias in a header
// SEAM:    PreparedRequest::new -> build -> rendered header value
// ASSERTS: `{{ requestID }}` renders a fresh UUID v4 as the header value
// MUTANT:  rewrite only the no-space `{{requestID}}` form (0.1.2); the
//          spaced form renders empty and this test goes red (F-41)
#[test]
fn spaced_request_id_alias_renders_a_fresh_uuid() {
    let mut cfg = base_cfg();
    let mut headers = IndexMap::new();
    headers.insert("X-Request-Id".to_string(), "{{ requestID }}".to_string());
    cfg.headers = headers;
    let request = build_request(&cfg, "user-42");
    let value = request
        .headers()
        .get("x-request-id")
        .expect("the templated header must be present")
        .to_str()
        .expect("header value is text");
    assert!(
        is_uuid_v4(value),
        "the spaced requestID alias must render a UUID v4, got {value:?}"
    );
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
