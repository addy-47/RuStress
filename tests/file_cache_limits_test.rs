//! ============================================================================
//! file_cache_limits_test — tech-lead blockers B1 (reserve) and B6a (clear)
//! ============================================================================
//! Category     : Integration Test
//! Component    : `templates::FileCache` public seam, `TemplateEngine`
//!                `random_line` function
//! Prerequisites: real tempfile files
//! Execution    : cargo test --test file_cache_limits_test
//! ============================================================================
//!
//! B1: the pre-read `lines_reserve` charges the worst case (one-char lines)
//! for every byte, so any lines file above ~1.94 MiB is refused before it is
//! read, however long its lines are. The honest charge of a 3 MB file of
//! 100-byte lines is ~5 MB against the 64 MiB aggregate cap, so it must load;
//! a file of 2M one-char lines honestly charges ~130 MB and must stay refused.
//!
//! B6a: `clear()` takes only the inner write lock, not the single-loader
//! lock, so a load in flight while `clear()` runs can insert after the clear
//! and resurrect the entry. That interleaving is not deterministically
//! reachable through the public seam without a loader hook (see
//! `.scratch/test-baseline-fixes1.md`, B6 expand step), so this file pins the
//! sequential clear postcondition plus a concurrent clear/load hammer whose
//! final sequential clear must still empty the cache observably.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use rustress::templates::{FileCache, TemplateContext, TemplateEngine};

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
