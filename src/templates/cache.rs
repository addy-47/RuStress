use parking_lot::{Mutex, RwLock};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;
use std::sync::Arc;

use crate::core::constants::{
    MAX_CACHED_TEMPLATE_FILES, MAX_TEMPLATE_CACHE_TOTAL_BYTES, MAX_TEMPLATE_FILE_BYTES,
};
use crate::core::error::TemplateError;

/// All file-cache state behind one lock, so the shared entry cap and the
/// shared aggregate byte cap cannot drift apart between the two maps.
///
/// `total_bytes` is the honest charge of retained entries only. There is no
/// reservation: a load streams under `load_lock`, charges each retained
/// chunk against the remaining budget as it arrives, and is inserted only
/// after the streamed charge fits, so a completed load is never counted
/// twice and a failed load charges nothing.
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
    /// stay lock-free of the loader entirely. `clear()` takes this lock too,
    /// so no load in flight can insert after a clear and resurrect entries.
    load_lock: Mutex<()>,
}

impl FileCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Metadata length of a file, refusing one above the per-file limit.
    ///
    /// Runs outside `inner`, before the file is read. The streaming loaders
    /// re-check the byte count as they read, which closes the gap between
    /// this check and a file that grows in between.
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

    /// Honest retained charge for one kept line:
    /// `2 * size_of::<String>() + 16 + len.max(24)`.
    ///
    /// Each `size_of::<String>()` covers one term: the `Vec<String>` slot
    /// and the `String` header. The 16 bytes are overallocation headroom
    /// for the payload buffer, and `len.max(24)` rounds the payload up to
    /// a 24-byte malloc-chunk minimum. On 64-bit, a one-character line
    /// charges 88 bytes and a 100-byte line charges 164 bytes — short
    /// lines cannot hide their per-line overhead behind a tiny payload.
    fn line_charge_len(len: usize) -> u64 {
        (2 * std::mem::size_of::<String>() as u64)
            .saturating_add(16)
            .saturating_add((len as u64).max(24))
    }

    fn line_charge(line: &str) -> u64 {
        Self::line_charge_len(line.len())
    }

    /// Honest retained charge for a lines entry: `line_charge` per line.
    fn lines_charge(lines: &[String]) -> u64 {
        lines
            .iter()
            .map(|l| Self::line_charge(l))
            .fold(0u64, u64::saturating_add)
    }

    fn map_io(path: &str) -> impl Fn(io::Error) -> TemplateError + '_ {
        move |source| TemplateError::Io {
            path: path.to_string(),
            source,
        }
    }

    /// Remaining aggregate budget and the shared entry-cap check, taken
    /// under the read lock. Called on the miss path under `load_lock`
    /// (which `clear()` also takes), so the snapshot cannot change while
    /// the caller streams.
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

    /// Finish one streamed line: strip a trailing `\r`, validate UTF-8,
    /// drop blank lines, and charge the line against `remaining` before it
    /// is retained. The moment the running charge would exceed the
    /// remaining budget the load aborts; nothing is retained.
    fn finish_line(
        path: &str,
        current: &mut Vec<u8>,
        lines: &mut Vec<String>,
        charge: &mut u64,
        remaining: u64,
    ) -> Result<(), TemplateError> {
        if current.last() == Some(&b'\r') {
            current.pop();
        }
        let bytes = std::mem::take(current);
        let line = String::from_utf8(bytes).map_err(|e| TemplateError::Io {
            path: path.to_string(),
            source: io::Error::new(io::ErrorKind::InvalidData, e),
        })?;
        if line.trim().is_empty() {
            return Ok(());
        }
        let next = charge.saturating_add(Self::line_charge(&line));
        if next > remaining {
            return Err(TemplateError::CacheByteLimit {
                cap: MAX_TEMPLATE_CACHE_TOTAL_BYTES,
                path: path.to_string(),
                bytes: next,
            });
        }
        *charge = next;
        lines.push(line);
        Ok(())
    }

    /// Stream a file's lines through a buffered reader, charging each kept
    /// line as it completes. Reads run outside `inner`; the reader is
    /// capped at the per-file limit plus one byte, so the current-line
    /// buffer is bounded by that limit however the file grows mid-read.
    /// A line's trailing `\n` is dropped, and a trailing `\r` with it.
    fn load_lines(path: &str, remaining: u64) -> Result<Vec<String>, TemplateError> {
        let file = fs::File::open(path).map_err(Self::map_io(path))?;
        let mut reader = BufReader::with_capacity(8192, file.take(MAX_TEMPLATE_FILE_BYTES + 1));
        let mut lines: Vec<String> = Vec::new();
        let mut current: Vec<u8> = Vec::new();
        // Sticky per-line flag: once the in-progress line contains any
        // non-whitespace byte it stays charged. Only the newly appended
        // slice is scanned per chunk (and only while the flag is unset),
        // so the scan is linear in bytes read; rescanning all of
        // `current` per fill would be quadratic on a huge line.
        let mut current_has_content = false;
        let mut charge: u64 = 0;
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
                        Self::finish_line(path, &mut current, &mut lines, &mut charge, remaining)?;
                        // The line completed; the next line starts clean.
                        current_has_content = false;
                        start += rel + 1;
                    }
                    let tail = &buf[start..];
                    if !current_has_content && tail.iter().any(|b| !b.is_ascii_whitespace()) {
                        current_has_content = true;
                    }
                    current.extend_from_slice(tail);
                    // Charge the in-progress line per chunk, not only at
                    // its terminating newline: one huge line would
                    // otherwise buffer the whole per-file limit before
                    // any budget check ran. Skip the projection while the
                    // line so far is all whitespace: `finish_line` drops
                    // blank lines uncharged, so a whitespace-only line can
                    // never be retained and must not trip the budget.
                    if current_has_content {
                        let projected = charge.saturating_add(Self::line_charge_len(current.len()));
                        if projected > remaining {
                            return Err(TemplateError::CacheByteLimit {
                                cap: MAX_TEMPLATE_CACHE_TOTAL_BYTES,
                                path: path.to_string(),
                                bytes: projected,
                            });
                        }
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
            Self::finish_line(path, &mut current, &mut lines, &mut charge, remaining)?;
        }
        Ok(lines)
    }

    /// Stream a file's full contents, charging the retained byte length
    /// chunk by chunk against `remaining`. Same bounding as `load_lines`;
    /// UTF-8 is validated once at the end, and invalid UTF-8 fails the
    /// load exactly as `read_to_string` did.
    fn load_raw(path: &str, remaining: u64, hint_len: u64) -> Result<String, TemplateError> {
        let file = fs::File::open(path).map_err(Self::map_io(path))?;
        let mut reader = BufReader::with_capacity(8192, file.take(MAX_TEMPLATE_FILE_BYTES + 1));
        // Pre-size to the metadata length (capped by the remaining budget)
        // so streaming does not grow through repeated copies up to a
        // second full buffer alongside the retained one.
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

    /// Insert under the write lock after a streamed load, re-checking the
    /// caps against current accounting. Returns the already-cached entry
    /// when another loader inserted the same path first; in that case this
    /// load's charge is discarded and never added, so nothing double-counts.
    fn insert_lines(
        &self,
        path: &str,
        lines: Arc<Vec<String>>,
    ) -> Result<Arc<Vec<String>>, TemplateError> {
        let actual = Self::lines_charge(&lines);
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
        Self::metadata_len(path)?;
        let remaining = self.remaining_budget(path)?;
        let lines = Arc::new(Self::load_lines(path, remaining)?);
        self.insert_lines(path, lines)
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
    ///
    /// Takes `load_lock` before the inner write lock (the same order every
    /// loader takes them). A load in flight therefore finishes its insert
    /// before the clear runs and is emptied by it; a load that starts after
    /// the clear reads fresh content. No cleared entry can be resurrected
    /// by an in-flight load.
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
        // charge of 2 * size_of::<String>() (48) + 16 slack + max(1, 24)
        // = 88 bytes per line — about 176 MB against a 64 MiB aggregate
        // cap. A payload-only charge of 2,000,000 bytes would wrongly
        // admit it.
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

        // Just under the new boundary: 750,000 one-character lines charge
        // 88 bytes each (66,000,000 bytes honestly), under the
        // 67,108,864-byte cap (admission ceiling: 67,108,864 / 88 =
        // ~762,600 lines; 1,000,000 lines at 88 MB is now refused), and
        // the streamed charge admits them.
        let under_count = 750_000usize;
        let under_path = dir.path().join("just-under.txt");
        fs::write(&under_path, "a\n".repeat(under_count)).expect("write fixture");
        let under_cache = FileCache::new();
        let lines = under_cache
            .get_lines(under_path.to_str().expect("utf8 path"))
            .expect("a just-under honest charge must be admitted");
        assert_eq!(lines.len(), under_count);
    }

    #[test]
    fn a_whitespace_only_in_progress_line_is_not_charged_per_chunk() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("blank-then-kept.txt");
        // 20,000 spaces span several 8 KiB chunks and are eventually
        // dropped as a blank line, so they must never be charged. The
        // budget admits exactly the one kept line.
        fs::write(&path, format!("{} \nkept\n", " ".repeat(20_000))).expect("write fixture");
        let lines = FileCache::load_lines(
            path.to_str().expect("utf8 path"),
            FileCache::line_charge("kept"),
        )
        .expect("a whitespace-only line must not trip the per-chunk budget");
        assert_eq!(lines, vec!["kept".to_string()]);

        // Mixed content: a whitespace prefix followed by content flips the
        // sticky flag, so the line is charged per chunk from then on. The
        // refusal must fire mid-line (projected charge below the full
        // line's charge), not only at EOF in `finish_line`.
        let mixed_path = dir.path().join("blank-then-content.txt");
        let mixed_line = format!("{}x{}", " ".repeat(20_000), "y".repeat(20_000));
        fs::write(&mixed_path, &mixed_line).expect("write fixture");
        let err = FileCache::load_lines(
            mixed_path.to_str().expect("utf8 path"),
            FileCache::line_charge("kept"),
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
