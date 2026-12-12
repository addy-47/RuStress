//! ============================================================================
//! template_bounds_test — the template cache has one shared, byte-bounded cap
//! ============================================================================
//! Category     : Integration Test
//! Component    : `templates::FileCache`, `templates::TemplateEngine`
//! Prerequisites: none (real tempfile files, sparse where size matters)
//! Execution    : cargo test --test template_bounds_test
//! ============================================================================
//!
//! Ticket 04 / F-02, F-03, F-08 (cache half): today each of the two cache
//! maps independently allows 256 entries x 64 MiB (32 GiB worst case) and
//! the compiled-template registry grows without bound. The Phase 1 contract
//! is one shared 256-entry cap, one 64 MiB aggregate byte cap across both
//! maps, and compiled templates capped at 256.
//!
//! NOTE (expand step): the zero-clone `Arc` return types
//! (`get_lines -> Arc<Vec<String>>`, `get_raw -> Arc<str>`) need a signature
//! change, so they are deliberately not asserted here. These tests assert
//! only cap behaviour through the current `is_ok()`/`is_err()` surface,
//! which survives the `Arc` change unchanged; an `Arc::ptr_eq` identity
//! assertion belongs in the expand step once the signatures land.

use std::fs;
use std::path::{Path, PathBuf};

use rustress::templates::{FileCache, TemplateContext, TemplateEngine};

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
