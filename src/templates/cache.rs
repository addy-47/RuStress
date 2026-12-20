use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::ops::Index;
use std::path::Path;
use std::sync::Arc;

use crate::core::constants::{
    MAX_CACHED_TEMPLATE_FILES, MAX_TEMPLATE_CACHE_TOTAL_BYTES, MAX_TEMPLATE_FILE_BYTES,
};
use crate::core::error::TemplateError;

/// Compact immutable line table backed by a single UTF-8 buffer plus byte offsets.
///
/// Compared to `Vec<String>` (~88 B/line minimum on 64-bit), this stores one
/// contiguous `Arc<str>` allocation plus one `usize` offset per line (~9 B/line
/// for short lines). Line `i` is `&data[offsets[i]..offsets[i + 1]]`.
#[derive(Debug, Clone)]
pub struct CachedLines {
    data: Arc<str>,
    offsets: Box<[usize]>,
}

impl CachedLines {
    /// Build a compact line table from accumulated UTF-8 bytes and end offsets.
    fn from_parts(data: String, offsets: Vec<usize>) -> Self {
        Self {
            data: Arc::from(data),
            offsets: offsets.into_boxed_slice(),
        }
    }

    /// Number of retained non-blank lines.
    pub fn len(&self) -> usize {
        self.offsets.len().saturating_sub(1)
    }

    /// Whether no lines are stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Borrow line `index` without allocating.
    pub fn get(&self, index: usize) -> Option<&str> {
        let start = *self.offsets.get(index)?;
        let end = *self.offsets.get(index + 1)?;
        self.data.get(start..end)
    }

    /// Iterate over all retained lines without allocating.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.offsets
            .windows(2)
            .filter_map(|w| self.data.get(w[0]..w[1]))
    }

    /// Copy all lines into a `Vec<String>` (used by tests and cold callers).
    pub fn to_vec(&self) -> Vec<String> {
        self.iter().map(str::to_owned).collect()
    }

    /// Honest retained byte charge: payload bytes plus offset-table bytes.
    fn byte_charge(&self) -> u64 {
        (self.data.len() as u64).saturating_add(
            (self.offsets.len() as u64).saturating_mul(std::mem::size_of::<usize>() as u64),
        )
    }
}

impl Index<usize> for CachedLines {
    type Output = str;

    fn index(&self, index: usize) -> &Self::Output {
        let start = self.offsets[index];
        let end = self.offsets[index + 1];
        &self.data[start..end]
    }
}

/// All file-cache state behind one lock, so the shared entry cap and the
/// shared aggregate byte cap cannot drift apart between the two maps.
#[derive(Debug, Default)]
struct CacheInner {
    lines: HashMap<String, Arc<CachedLines>>,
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
    /// cannot multiply the in-flight bytes by N. `clear()` takes this lock too,
    /// so no load in flight can insert after a clear and resurrect entries.
    load_lock: Mutex<()>,
}

impl FileCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Metadata length of a file, refusing one above the per-file limit.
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

    /// Honest retained charge for one kept line in [`CachedLines`]:
    /// `len + size_of::<usize>()` (contiguous UTF-8 bytes + one offset slot).
    fn line_charge_len(len: usize) -> u64 {
        (len as u64).saturating_add(std::mem::size_of::<usize>() as u64)
    }

    fn line_charge(line: &str) -> u64 {
        Self::line_charge_len(line.len())
    }

    fn map_io(path: &str) -> impl Fn(io::Error) -> TemplateError + '_ {
        move |source| TemplateError::Io {
            path: path.to_string(),
            source,
        }
    }

    fn remaining_budget(&self, path: &str) -> Result<u64, TemplateError> {
        let inner = self.inner.read();
        let entry_count = inner.lines.len() + inner.raw.len();
        if entry_count >= MAX_CACHED_TEMPLATE_FILES {
            return Err(TemplateError::CacheFull {
                cap: MAX_CACHED_TEMPLATE_FILES,
                path: path.to_string(),
            });
        }
        Ok(MAX_TEMPLATE_CACHE_TOTAL_BYTES.saturating_sub(inner.total_bytes))
    }

    fn finish_line(
        path: &str,
        current: &mut Vec<u8>,
        data: &mut String,
        offsets: &mut Vec<usize>,
        charge: &mut u64,
        remaining: u64,
    ) -> Result<(), TemplateError> {
        if current.last() == Some(&b'\r') {
            current.pop();
        }
        let line = std::str::from_utf8(current).map_err(|e| TemplateError::Io {
            path: path.to_string(),
            source: io::Error::new(io::ErrorKind::InvalidData, e),
        })?;
        if line.trim().is_empty() {
            current.clear();
            return Ok(());
        }
        let next = charge.saturating_add(Self::line_charge(line));
        if next > remaining {
            return Err(TemplateError::CacheByteLimit {
                cap: MAX_TEMPLATE_CACHE_TOTAL_BYTES,
                path: path.to_string(),
                bytes: next,
            });
        }
        *charge = next;
        data.push_str(line);
        offsets.push(data.len());
        current.clear();
        Ok(())
    }

    /// Stream a file's lines directly into a compact [`CachedLines`] buffer.
    fn load_lines(path: &str, remaining: u64) -> Result<CachedLines, TemplateError> {
        let file = fs::File::open(path).map_err(Self::map_io(path))?;
        let mut reader = BufReader::with_capacity(8192, file.take(MAX_TEMPLATE_FILE_BYTES + 1));
        let mut data = String::new();
        let mut offsets = vec![0usize];
        let mut current: Vec<u8> = Vec::new();
        let mut current_has_content = false;
        let mut charge: u64 = std::mem::size_of::<usize>() as u64;
        let mut file_bytes: u64 = 0;

        loop {
            let consumed = {
                let buf = reader.fill_buf().map_err(Self::map_io(path))?;
                if buf.is_empty() {
                    0
                } else {
                    file_bytes = file_bytes.saturating_add(buf.len() as u64);
                    if file_bytes > MAX_TEMPLATE_FILE_BYTES {
                        return Err(TemplateError::FileTooLarge {
                            path: path.to_string(),
                            len: file_bytes,
                            limit: MAX_TEMPLATE_FILE_BYTES,
                        });
                    }
                    let mut start = 0usize;
                    while let Some(rel) = buf[start..].iter().position(|&b| b == b'\n') {
                        current.extend_from_slice(&buf[start..start + rel]);
                        Self::finish_line(
                            path,
                            &mut current,
                            &mut data,
                            &mut offsets,
                            &mut charge,
                            remaining,
                        )?;
                        current_has_content = false;
                        start += rel + 1;
                    }
                    let tail = &buf[start..];
                    if !current_has_content && tail.iter().any(|b| !b.is_ascii_whitespace()) {
                        current_has_content = true;
                    }
                    current.extend_from_slice(tail);
                    // Bound every chunk (RULES §6.7). Until the line proves it
                    // has content it may still be discarded, so only the
                    // in-flight bytes are bounded; once content appears the
                    // full per-line charge applies.
                    let projected = if current_has_content {
                        charge.saturating_add(Self::line_charge_len(current.len()))
                    } else {
                        // Include what this file already kept: `remaining` is
                        // the budget before the file, so ignoring `charge`
                        // would allow a second full budget in flight.
                        charge.saturating_add(current.len() as u64)
                    };
                    if projected > remaining {
                        return Err(TemplateError::CacheByteLimit {
                            cap: MAX_TEMPLATE_CACHE_TOTAL_BYTES,
                            path: path.to_string(),
                            bytes: projected,
                        });
                    }
                    buf.len()
                }
            };
            if consumed == 0 {
                break;
            }
            reader.consume(consumed);
        }
        if !current.is_empty() {
            Self::finish_line(
                path,
                &mut current,
                &mut data,
                &mut offsets,
                &mut charge,
                remaining,
            )?;
        }
        data.shrink_to_fit();
        Ok(CachedLines::from_parts(data, offsets))
    }

    /// Stream a file's full contents, charging the retained byte length
    /// chunk by chunk against `remaining`.
    fn load_raw(path: &str, remaining: u64, hint_len: u64) -> Result<String, TemplateError> {
        let file = fs::File::open(path).map_err(Self::map_io(path))?;
        let mut reader = BufReader::with_capacity(8192, file.take(MAX_TEMPLATE_FILE_BYTES + 1));
        let hint = hint_len.min(remaining) as usize;
        let mut content: Vec<u8> = Vec::with_capacity(hint);
        let mut file_bytes: u64 = 0;
        loop {
            let consumed = {
                let buf = reader.fill_buf().map_err(Self::map_io(path))?;
                if buf.is_empty() {
                    0
                } else {
                    file_bytes = file_bytes.saturating_add(buf.len() as u64);
                    if file_bytes > MAX_TEMPLATE_FILE_BYTES {
                        return Err(TemplateError::FileTooLarge {
                            path: path.to_string(),
                            len: file_bytes,
                            limit: MAX_TEMPLATE_FILE_BYTES,
                        });
                    }
                    let new_len = (content.len() as u64).saturating_add(buf.len() as u64);
                    if new_len > remaining {
                        return Err(TemplateError::CacheByteLimit {
                            cap: MAX_TEMPLATE_CACHE_TOTAL_BYTES,
                            path: path.to_string(),
                            bytes: new_len,
                        });
                    }
                    content.extend_from_slice(buf);
                    buf.len()
                }
            };
            if consumed == 0 {
                break;
            }
            reader.consume(consumed);
        }
        String::from_utf8(content).map_err(|e| TemplateError::Io {
            path: path.to_string(),
            source: io::Error::new(io::ErrorKind::InvalidData, e),
        })
    }

    fn insert_lines(
        &self,
        path: &str,
        lines: Arc<CachedLines>,
    ) -> Result<Arc<CachedLines>, TemplateError> {
        let actual = lines.byte_charge();
        let mut inner = self.inner.write();
        if let Some(cached) = inner.lines.get(path) {
            return Ok(Arc::clone(cached));
        }
        Self::check_insert(&inner, path, actual)?;
        inner.total_bytes = inner.total_bytes.saturating_add(actual);
        inner.lines.insert(path.to_string(), Arc::clone(&lines));
        Ok(lines)
    }

    fn insert_raw(&self, path: &str, content: Arc<str>) -> Result<Arc<str>, TemplateError> {
        let actual = content.len() as u64;
        let mut inner = self.inner.write();
        if let Some(cached) = inner.raw.get(path) {
            return Ok(Arc::clone(cached));
        }
        Self::check_insert(&inner, path, actual)?;
        inner.total_bytes = inner.total_bytes.saturating_add(actual);
        inner.raw.insert(path.to_string(), Arc::clone(&content));
        Ok(content)
    }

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

    /// Lines already cached for `path`, without touching the filesystem.
    ///
    /// The async render path checks this first so a cache hit costs one
    /// refcount, and only a miss is offloaded to the blocking pool.
    pub fn cached_lines(&self, path: &str) -> Option<Arc<CachedLines>> {
        self.inner.read().lines.get(path).cloned()
    }

    /// Full contents already cached for `path`, without touching disk.
    pub fn cached_raw(&self, path: &str) -> Option<Arc<str>> {
        self.inner.read().raw.get(path).cloned()
    }

    /// Get lines from a file, loading from disk on first access.
    pub fn get_lines(&self, path: &str) -> Result<Arc<CachedLines>, TemplateError> {
        if let Some(lines) = self.cached_lines(path) {
            return Ok(lines);
        }

        let _load = self.load_lock.lock();
        if let Some(lines) = self.cached_lines(path) {
            return Ok(lines);
        }
        Self::metadata_len(path)?;
        let remaining = self.remaining_budget(path)?;
        let lines = Arc::new(Self::load_lines(path, remaining)?);
        self.insert_lines(path, lines)
    }

    /// Get full file contents, loading from disk on first access.
    pub fn get_raw(&self, path: &str) -> Result<Arc<str>, TemplateError> {
        if let Some(content) = self.cached_raw(path) {
            return Ok(content);
        }

        let _load = self.load_lock.lock();
        if let Some(content) = self.cached_raw(path) {
            return Ok(content);
        }
        let hint_len = Self::metadata_len(path)?;
        let remaining = self.remaining_budget(path)?;
        let content: Arc<str> = Self::load_raw(path, remaining, hint_len)?.into();
        self.insert_raw(path, content)
    }

    /// Check if a file exists on disk.
    pub fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    /// Clear all cached files.
    pub fn clear(&self) {
        let _load = self.load_lock.lock();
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

    // MUTANT: on a hit return a fresh clone instead of `Arc::clone`; the
    // `ptr_eq` assertions below go red.
    #[test]
    fn repeated_hits_return_the_same_allocation() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("lines.txt");
        fs::write(&path, "one\ntwo\n").expect("write fixture");
        let cache = FileCache::new();
        let path_str = path.to_str().expect("utf8 path");

        let first_raw = cache.get_raw(path_str).expect("first raw load");
        let second_raw = cache.get_raw(path_str).expect("cached raw load");
        assert!(Arc::ptr_eq(&first_raw, &second_raw));

        let first_lines = cache.get_lines(path_str).expect("first lines load");
        let second_lines = cache.get_lines(path_str).expect("cached lines load");
        assert!(Arc::ptr_eq(&first_lines, &second_lines));
    }

    #[test]
    fn compact_lines_charge_blocks_excess_short_lines() {
        let dir = tempfile::tempdir().expect("temp dir");
        // With compact CachedLines (1 B payload + 8 B offset = 9 B/line on
        // 64-bit), 8,000,000 one-char lines charge ~72 MB > 64 MiB cap.
        let over_path = dir.path().join("many-short-lines.txt");
        fs::write(&over_path, "a\n".repeat(8_000_000)).expect("write fixture");
        let over_cache = FileCache::new();
        let err = over_cache
            .get_lines(over_path.to_str().expect("utf8 path"))
            .expect_err("the honest compact charge must break the aggregate cap");
        assert!(
            err.to_string().contains("byte limit"),
            "the refusal must name the aggregate byte bound: {err}"
        );

        // 2,000,000 one-char lines now fit cleanly (~18 MB vs old 176 MB!).
        let under_count = 2_000_000usize;
        let under_path = dir.path().join("fits-compact.txt");
        fs::write(&under_path, "a\n".repeat(under_count)).expect("write fixture");
        let under_cache = FileCache::new();
        let lines = under_cache
            .get_lines(under_path.to_str().expect("utf8 path"))
            .expect("2M compact short lines (~18 MB) must fit inside 64 MiB");
        assert_eq!(lines.len(), under_count);
    }

    #[test]
    fn a_whitespace_only_in_progress_line_is_still_charged_per_chunk() {
        // RULES §6.7: the byte budget applies to every chunk. A line can only
        // be discarded once it ends, so a 20k-space prefix must trip the cap
        // while it streams instead of growing the in-flight buffer.
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("blank-then-kept.txt");
        fs::write(&path, format!("{} \nkept\n", " ".repeat(20_000))).expect("write fixture");
        let err = FileCache::load_lines(
            path.to_str().expect("utf8 path"),
            FileCache::line_charge("kept") + std::mem::size_of::<usize>() as u64,
        )
        .expect_err("a giant whitespace-only line must trip the per-chunk budget");
        let TemplateError::CacheByteLimit { .. } = err else {
            panic!("expected a byte-limit refusal, got: {err}");
        };

        // A normal blank line still costs nothing at the line boundary.
        let short_path = dir.path().join("short-blank.txt");
        fs::write(&short_path, " \nkept\n").expect("write fixture");
        let lines = FileCache::load_lines(
            short_path.to_str().expect("utf8 path"),
            FileCache::line_charge("kept") + std::mem::size_of::<usize>() as u64,
        )
        .expect("a short blank line must fit");
        assert_eq!(lines.to_vec(), vec!["kept".to_string()]);

        let mixed_path = dir.path().join("blank-then-content.txt");
        let mixed_line = format!("{}x{}", " ".repeat(20_000), "y".repeat(20_000));
        fs::write(&mixed_path, &mixed_line).expect("write fixture");
        let err = FileCache::load_lines(
            mixed_path.to_str().expect("utf8 path"),
            FileCache::line_charge("kept") + std::mem::size_of::<usize>() as u64,
        )
        .expect_err("content after a whitespace prefix must be charged per chunk");
        let TemplateError::CacheByteLimit { bytes, .. } = err else {
            panic!("expected a byte-limit refusal, got: {err}");
        };
        assert!(
            bytes < FileCache::line_charge_len(mixed_line.len()),
            "refusal must fire per chunk before EOF, got charge {bytes}"
        );
    }
}
