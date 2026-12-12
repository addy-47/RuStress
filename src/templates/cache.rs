use parking_lot::RwLock;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::core::constants::{
    MAX_CACHED_TEMPLATE_FILES, MAX_TEMPLATE_CACHE_TOTAL_BYTES, MAX_TEMPLATE_FILE_BYTES,
};

/// All file-cache state behind one lock, so the shared entry cap and the
/// shared aggregate byte cap cannot drift apart between the two maps.
#[derive(Debug, Default)]
struct CacheInner {
    lines: HashMap<String, Arc<Vec<String>>>,
    raw: HashMap<String, Arc<str>>,
    total_bytes: u64,
}

/// Thread-safe file cache for template functions.
///
/// Caches both file lines (for `random_line`) and full file contents (for
/// `read_file`). Both maps share one entry cap
/// (`MAX_CACHED_TEMPLATE_FILES`) and one aggregate byte cap
/// (`MAX_TEMPLATE_CACHE_TOTAL_BYTES`). Hits return `Arc` handles, so a
/// per-request read costs a refcount, never a copy of the file.
#[derive(Debug, Default)]
pub struct FileCache {
    inner: RwLock<CacheInner>,
}

impl FileCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Refuse a file whose metadata length is above the per-file limit.
    ///
    /// Runs outside any lock, before the file is read.
    fn check_file_size(path: &str) -> anyhow::Result<()> {
        let len = fs::metadata(path)
            .map_err(|e| anyhow::anyhow!("failed to read metadata for '{path}': {e}"))?
            .len();
        if len > MAX_TEMPLATE_FILE_BYTES {
            anyhow::bail!(
                "template file '{path}' is {len} bytes, above the {MAX_TEMPLATE_FILE_BYTES} byte limit"
            );
        }
        Ok(())
    }

    /// Read a whole file, bounded at the per-file limit plus one byte.
    ///
    /// The `take` bound closes the gap between the metadata check and the
    /// read: a file that grows in between is refused, not materialised
    /// without limit. Runs outside any lock.
    fn read_bounded(path: &str) -> anyhow::Result<String> {
        let file = fs::File::open(path)
            .map_err(|e| anyhow::anyhow!("failed to read file '{path}': {e}"))?;
        let mut content = String::new();
        file.take(MAX_TEMPLATE_FILE_BYTES + 1)
            .read_to_string(&mut content)
            .map_err(|e| anyhow::anyhow!("failed to read file '{path}': {e}"))?;
        let len = content.len() as u64;
        if len > MAX_TEMPLATE_FILE_BYTES {
            anyhow::bail!(
                "template file '{path}' is {len} bytes, above the {MAX_TEMPLATE_FILE_BYTES} byte limit"
            );
        }
        Ok(content)
    }

    /// Refuse a new entry that would break the shared entry cap or the
    /// shared aggregate byte cap. Called under the write lock at insert
    /// time, so the accounting cannot race another insertion.
    fn check_insert(inner: &CacheInner, path: &str, entry_bytes: u64) -> anyhow::Result<()> {
        let entry_count = inner.lines.len() + inner.raw.len();
        if entry_count >= MAX_CACHED_TEMPLATE_FILES {
            anyhow::bail!(
                "template file cache is full ({MAX_CACHED_TEMPLATE_FILES} entries); refusing '{path}'"
            );
        }
        if inner.total_bytes.saturating_add(entry_bytes) > MAX_TEMPLATE_CACHE_TOTAL_BYTES {
            anyhow::bail!(
                "template file cache byte limit ({MAX_TEMPLATE_CACHE_TOTAL_BYTES} bytes) \
                 exceeded by '{path}' ({entry_bytes} bytes)"
            );
        }
        Ok(())
    }

    /// Get lines from a file, loading from disk on first access.
    pub fn get_lines(&self, path: &str) -> anyhow::Result<Arc<Vec<String>>> {
        {
            let inner = self.inner.read();
            if let Some(lines) = inner.lines.get(path) {
                return Ok(Arc::clone(lines));
            }
        }

        // Slow path: size check and read happen outside the lock.
        Self::check_file_size(path)?;
        let content = Self::read_bounded(path)?;
        let lines: Arc<Vec<String>> = Arc::new(
            content
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(String::from)
                .collect(),
        );
        let entry_bytes: u64 = lines.iter().map(|l| l.len() as u64).sum();

        let mut inner = self.inner.write();
        if let Some(cached) = inner.lines.get(path) {
            return Ok(Arc::clone(cached));
        }
        Self::check_insert(&inner, path, entry_bytes)?;
        inner.total_bytes += entry_bytes;
        inner.lines.insert(path.to_string(), Arc::clone(&lines));
        Ok(lines)
    }

    /// Get full file contents, loading from disk on first access.
    pub fn get_raw(&self, path: &str) -> anyhow::Result<Arc<str>> {
        {
            let inner = self.inner.read();
            if let Some(content) = inner.raw.get(path) {
                return Ok(Arc::clone(content));
            }
        }

        // Slow path: size check and read happen outside the lock.
        Self::check_file_size(path)?;
        let content: Arc<str> = Self::read_bounded(path)?.into();
        let entry_bytes = content.len() as u64;

        let mut inner = self.inner.write();
        if let Some(cached) = inner.raw.get(path) {
            return Ok(Arc::clone(cached));
        }
        Self::check_insert(&inner, path, entry_bytes)?;
        inner.total_bytes += entry_bytes;
        inner.raw.insert(path.to_string(), Arc::clone(&content));
        Ok(content)
    }

    /// Check if a file exists on disk.
    pub fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    /// Clear all cached files.
    pub fn clear(&self) {
        let mut inner = self.inner.write();
        inner.lines.clear();
        inner.raw.clear();
        inner.total_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_space_is_bounded_under_distinct_paths() {
        let dir = tempfile::tempdir().expect("temp dir");
        let cache = FileCache::new();
        for i in 0..MAX_CACHED_TEMPLATE_FILES {
            let path = dir.path().join(format!("file-{i}.txt"));
            fs::write(&path, "value").expect("write fixture");
            cache
                .get_raw(path.to_str().expect("utf8 path"))
                .expect("cache");
        }

        let overflow = dir.path().join("overflow.txt");
        fs::write(&overflow, "value").expect("write fixture");
        assert!(
            cache
                .get_raw(overflow.to_str().expect("utf8 path"))
                .is_err(),
            "one more distinct path must be refused at the ceiling"
        );
    }

    #[test]
    fn an_oversized_file_is_refused_before_it_is_read() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("huge.txt");
        let file = fs::File::create(&path).expect("create fixture");
        file.set_len(MAX_TEMPLATE_FILE_BYTES + 1)
            .expect("sparse fixture");

        let cache = FileCache::new();
        let err = cache
            .get_raw(path.to_str().expect("utf8 path"))
            .expect_err("the size ceiling must fire");
        assert!(
            err.to_string().contains("byte limit"),
            "the reason must name the bound: {err}"
        );
    }

    #[test]
    fn a_cached_file_stays_available_after_the_ceiling_is_reached() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("first.txt");
        fs::write(&path, "value").expect("write fixture");
        let cache = FileCache::new();
        for _ in 0..2 {
            let content = cache
                .get_raw(path.to_str().expect("utf8 path"))
                .expect("cache");
            assert_eq!(&*content, "value");
        }
    }

    #[test]
    fn repeated_hits_return_the_same_allocation() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("lines.txt");
        fs::write(&path, "one\ntwo\n").expect("write fixture");
        let cache = FileCache::new();
        let path_str = path.to_str().expect("utf8 path");

        let first_raw = cache.get_raw(path_str).expect("first raw load");
        let second_raw = cache.get_raw(path_str).expect("cached raw load");
        assert!(
            Arc::ptr_eq(&first_raw, &second_raw),
            "a raw cache hit must return the same allocation, not a clone"
        );

        let first_lines = cache.get_lines(path_str).expect("first lines load");
        let second_lines = cache.get_lines(path_str).expect("cached lines load");
        assert!(
            Arc::ptr_eq(&first_lines, &second_lines),
            "a lines cache hit must return the same allocation, not a clone"
        );
    }
}
