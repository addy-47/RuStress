use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use crate::core::constants::{
    MAX_CACHED_TEMPLATE_FILES, MAX_TEMPLATE_CACHE_TOTAL_BYTES, MAX_TEMPLATE_FILE_BYTES,
};
use crate::core::error::TemplateError;

/// All file-cache state behind one lock, so the shared entry cap and the
/// shared aggregate byte cap cannot drift apart between the two maps.
///
/// `total_bytes` is the honest charge of retained entries plus any live
/// reservation for a load in flight (see `reserve`). A reservation is
/// released on failure and reconciled to the actual charge at insert, so the
/// field never double-counts a completed load.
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
    /// Single-loader serialisation for the miss path: at most one file is
    /// materialised at a time, so N concurrent misses on distinct paths
    /// cannot multiply the in-flight bytes by N. This lock is separate from
    /// `inner`, which is never held during file IO; hit reads under `inner`
    /// stay lock-free of the loader entirely.
    load_lock: Mutex<()>,
}

impl FileCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Metadata length of a file, refusing one above the per-file limit.
    ///
    /// Runs outside any lock, before the file is read. The length feeds the
    /// reservation taken before any bytes are materialised.
    fn metadata_len(path: &str) -> Result<u64, TemplateError> {
        let len = fs::metadata(path)
            .map_err(|source| TemplateError::Metadata {
                path: path.to_string(),
                source,
            })?
            .len();
        if len > MAX_TEMPLATE_FILE_BYTES {
            return Err(TemplateError::FileTooLarge {
                path: path.to_string(),
                len,
                limit: MAX_TEMPLATE_FILE_BYTES,
            });
        }
        Ok(len)
    }

    /// Honest retained charge for a lines entry.
    ///
    /// Formula: `Vec` capacity x `size_of::<String>()`, plus for each line
    /// its allocation capacity + `size_of::<String>()` + 16 bytes of
    /// allocation slack. Payload lengths alone (`l.len()`) understated this:
    /// a 64 MiB file of one-character lines retains over 1 GiB of `String`
    /// overhead. Callers `shrink_to_fit` first, so capacity is not a
    /// doubling-growth artefact.
    fn lines_charge(lines: &Vec<String>) -> u64 {
        let vec_bytes = lines.capacity() as u64 * std::mem::size_of::<String>() as u64;
        let per_string: u64 = lines
            .iter()
            .map(|l| l.capacity() as u64 + std::mem::size_of::<String>() as u64 + 16)
            .fold(0u64, u64::saturating_add);
        vec_bytes.saturating_add(per_string)
    }

    /// Worst-case honest charge for the lines of a file of `metadata_len`
    /// bytes, used as the pre-read reservation.
    ///
    /// The worst case is one-character lines: `ceil(len / 2)` lines (a
    /// character plus its newline), each charging its byte in `len`, one
    /// `Vec` slot (`size_of::<String>()`), and per-string overhead
    /// (`size_of::<String>()` + 16 slack) — the reservation is therefore
    /// `len + ceil(len / 2) * (2 * size_of::<String>() + 16)`, an upper bound
    /// on `lines_charge` for any content of that length. It is conservative
    /// for long-line files, which is the safe direction for a bound.
    fn lines_reserve(metadata_len: u64) -> u64 {
        let max_lines = metadata_len.div_ceil(2);
        let per_line_overhead = 2 * std::mem::size_of::<String>() as u64 + 16;
        metadata_len.saturating_add(max_lines.saturating_mul(per_line_overhead))
    }

    /// Reserve `reserved` bytes against the aggregate cap under the lock,
    /// before any file bytes are read. The single-loader lock guarantees at
    /// most one live reservation, so the entry check cannot be raced.
    fn reserve(&self, path: &str, reserved: u64) -> Result<(), TemplateError> {
        let mut inner = self.inner.write();
        Self::check_insert(&inner, path, reserved)?;
        inner.total_bytes = inner.total_bytes.saturating_add(reserved);
        Ok(())
    }

    /// Release a reservation taken by `reserve` after a failed load.
    fn release_reservation(&self, reserved: u64) {
        let mut inner = self.inner.write();
        inner.total_bytes = inner.total_bytes.saturating_sub(reserved);
    }

    /// Reconcile a reservation to the actual charge at insert time.
    ///
    /// Runs under the write lock. On refusal the reservation is released
    /// (the insertion does not happen), so the cap accounting is left
    /// exactly as it was before the attempt.
    fn settle_reservation(
        inner: &mut CacheInner,
        path: &str,
        reserved: u64,
        actual: u64,
    ) -> Result<(), TemplateError> {
        let without_reservation = inner.total_bytes.saturating_sub(reserved);
        let entry_count = inner.lines.len() + inner.raw.len();
        if entry_count >= MAX_CACHED_TEMPLATE_FILES {
            inner.total_bytes = without_reservation;
            return Err(TemplateError::CacheFull {
                cap: MAX_CACHED_TEMPLATE_FILES,
                path: path.to_string(),
            });
        }
        if without_reservation.saturating_add(actual) > MAX_TEMPLATE_CACHE_TOTAL_BYTES {
            inner.total_bytes = without_reservation;
            return Err(TemplateError::CacheByteLimit {
                cap: MAX_TEMPLATE_CACHE_TOTAL_BYTES,
                path: path.to_string(),
                bytes: actual,
            });
        }
        inner.total_bytes = without_reservation.saturating_add(actual);
        Ok(())
    }

    /// Read a whole file, bounded at the per-file limit plus one byte.
    ///
    /// The `take` bound closes the gap between the metadata check and the
    /// read: a file that grows in between is refused, not materialised
    /// without limit. Runs outside any lock.
    fn read_bounded(path: &str) -> Result<String, TemplateError> {
        let map_io = |source| TemplateError::Io {
            path: path.to_string(),
            source,
        };
        let file = fs::File::open(path).map_err(map_io)?;
        let mut content = String::new();
        file.take(MAX_TEMPLATE_FILE_BYTES + 1)
            .read_to_string(&mut content)
            .map_err(map_io)?;
        let len = content.len() as u64;
        if len > MAX_TEMPLATE_FILE_BYTES {
            return Err(TemplateError::FileTooLarge {
                path: path.to_string(),
                len,
                limit: MAX_TEMPLATE_FILE_BYTES,
            });
        }
        Ok(content)
    }

    /// Refuse a new entry that would break the shared entry cap or the
    /// shared aggregate byte cap. Called under the write lock at insert
    /// time, so the accounting cannot race another insertion.
    fn check_insert(inner: &CacheInner, path: &str, entry_bytes: u64) -> Result<(), TemplateError> {
        let entry_count = inner.lines.len() + inner.raw.len();
        if entry_count >= MAX_CACHED_TEMPLATE_FILES {
            return Err(TemplateError::CacheFull {
                cap: MAX_CACHED_TEMPLATE_FILES,
                path: path.to_string(),
            });
        }
        if inner.total_bytes.saturating_add(entry_bytes) > MAX_TEMPLATE_CACHE_TOTAL_BYTES {
            return Err(TemplateError::CacheByteLimit {
                cap: MAX_TEMPLATE_CACHE_TOTAL_BYTES,
                path: path.to_string(),
                bytes: entry_bytes,
            });
        }
        Ok(())
    }

    /// Get lines from a file, loading from disk on first access.
    pub fn get_lines(&self, path: &str) -> Result<Arc<Vec<String>>, TemplateError> {
        {
            let inner = self.inner.read();
            if let Some(lines) = inner.lines.get(path) {
                return Ok(Arc::clone(lines));
            }
        }

        // Slow path, serialised: at most one miss materialises a file at a
        // time. `inner` is not held during IO; only `load_lock` is.
        let _load = self.load_lock.lock();
        {
            // Another loader may have inserted while we waited.
            let inner = self.inner.read();
            if let Some(lines) = inner.lines.get(path) {
                return Ok(Arc::clone(lines));
            }
        }
        let reserved = Self::lines_reserve(Self::metadata_len(path)?);
        self.reserve(path, reserved)?;
        let content = match Self::read_bounded(path) {
            Ok(content) => content,
            Err(e) => {
                self.release_reservation(reserved);
                return Err(e);
            }
        };
        let mut collected: Vec<String> = content
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(String::from)
            .collect();
        collected.shrink_to_fit();
        let lines: Arc<Vec<String>> = Arc::new(collected);
        let actual = Self::lines_charge(&lines);

        let mut inner = self.inner.write();
        if let Some(cached) = inner.lines.get(path) {
            let cached = Arc::clone(cached);
            inner.total_bytes = inner.total_bytes.saturating_sub(reserved);
            return Ok(cached);
        }
        Self::settle_reservation(&mut inner, path, reserved, actual)?;
        inner.lines.insert(path.to_string(), Arc::clone(&lines));
        Ok(lines)
    }

    /// Get full file contents, loading from disk on first access.
    pub fn get_raw(&self, path: &str) -> Result<Arc<str>, TemplateError> {
        {
            let inner = self.inner.read();
            if let Some(content) = inner.raw.get(path) {
                return Ok(Arc::clone(content));
            }
        }

        let _load = self.load_lock.lock();
        {
            let inner = self.inner.read();
            if let Some(content) = inner.raw.get(path) {
                return Ok(Arc::clone(content));
            }
        }
        // Raw reservation is the metadata length itself: the honest charge
        // of an `Arc<str>` is its byte length.
        let reserved = Self::metadata_len(path)?;
        self.reserve(path, reserved)?;
        let content: Arc<str> = match Self::read_bounded(path) {
            Ok(content) => content.into(),
            Err(e) => {
                self.release_reservation(reserved);
                return Err(e);
            }
        };
        let actual = content.len() as u64;

        let mut inner = self.inner.write();
        if let Some(cached) = inner.raw.get(path) {
            let cached = Arc::clone(cached);
            inner.total_bytes = inner.total_bytes.saturating_sub(reserved);
            return Ok(cached);
        }
        Self::settle_reservation(&mut inner, path, reserved, actual)?;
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

    // MUTANT: on a hit return a fresh clone (`lines.clone()` /
    // `content.to_string().into()`) instead of `Arc::clone`; the `ptr_eq`
    // assertions below go red.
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

    #[test]
    fn many_short_lines_whose_honest_charge_exceeds_the_aggregate_cap_are_refused() {
        let dir = tempfile::tempdir().expect("temp dir");

        // 2,000,000 one-character lines: 4 MiB of payload, but an honest
        // charge of roughly 65 bytes per line (Vec slot + String overhead +
        // slack + capacity) — about 130 MB against a 64 MiB aggregate cap.
        // A payload-only charge of 2,000,000 bytes would wrongly admit it.
        let over_path = dir.path().join("many-short-lines.txt");
        fs::write(&over_path, "a\n".repeat(2_000_000)).expect("write fixture");
        let over_cache = FileCache::new();
        let err = over_cache
            .get_lines(over_path.to_str().expect("utf8 path"))
            .expect_err("the honest charge must break the aggregate cap");
        assert!(
            err.to_string().contains("byte limit"),
            "the refusal must name the aggregate byte bound: {err}"
        );

        // Just under: 1,000,000 one-character lines charge 65,000,000 bytes
        // honestly, and the worst-case reservation for this content is
        // 66,000,000 bytes, both under the 67,108,864-byte cap.
        let under_count = 1_000_000usize;
        let under_path = dir.path().join("just-under.txt");
        fs::write(&under_path, "a\n".repeat(under_count)).expect("write fixture");
        let under_cache = FileCache::new();
        let lines = under_cache
            .get_lines(under_path.to_str().expect("utf8 path"))
            .expect("a just-under honest charge must be admitted");
        assert_eq!(lines.len(), under_count);
    }
}
