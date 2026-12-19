//! Bounded local run history store (ADR-0009, TU-23/TU-24).
//!
//! Stores JSON run summaries under `$XDG_DATA_HOME/rustress/runs/`
//! (fallback `~/.local/share/rustress/runs/`, test override via
//! `RUSTRESS_DATA_DIR`). Automatic oldest-first pruning on write keeps
//! the store within [`MAX_HISTORY_ENTRIES`] and [`MAX_HISTORY_TOTAL_BYTES`].

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use indexmap::IndexMap;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::core::config::{Config, Mode};
use crate::core::constants::{
    MAX_HISTORY_ENTRIES, MAX_HISTORY_ENTRY_BYTES, MAX_HISTORY_SPARKLINE_POINTS,
    MAX_HISTORY_TOTAL_BYTES,
};
use crate::core::persist::atomic_write;
use crate::core::snapshot::StatsSnapshot;

/// Validate a history entry id so it can never escape the store directory
/// or inject path separators when building filenames.
pub fn validate_id(id: &str) -> std::io::Result<&str> {
    if !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Ok(id)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("invalid history entry id: {id:?}"),
        ))
    }
}

/// Persisted summary for one completed load-test run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp: u64,
    pub url: String,
    pub method: String,
    pub load_model: String,
    pub target: u32,
    pub duration_secs: u64,
    #[serde(default)]
    pub ramp_up_secs: u64,
    #[serde(default)]
    pub steady_dur_secs: u64,
    #[serde(default)]
    pub ramp_down_secs: u64,
    #[serde(default)]
    pub think_time_ms: u64,
    pub requests: u64,
    pub success: u64,
    pub fail: u64,
    pub bytes: u64,
    pub p50_service_ms: f64,
    pub p90_service_ms: f64,
    pub p95_service_ms: f64,
    pub p99_service_ms: f64,
    pub max_service_ms: f64,
    pub mean_service_ms: f64,
    pub avg_queue_wait_ms: f64,
    pub dropped_scheduled: u64,
    /// Copied directly from `StatsSnapshot::measurement_valid`; never recomputed.
    pub measurement_valid: bool,
    #[serde(default)]
    pub status_codes: IndexMap<u16, u64>,
    #[serde(default)]
    pub error_counts: IndexMap<String, u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_breach_mb: Option<u64>,
    /// Bounded replay series for live RPS samples (max `MAX_HISTORY_SPARKLINE_POINTS`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sparkline_rps: Vec<u64>,
    /// Bounded replay series for p99 service-time ms samples (max `MAX_HISTORY_SPARKLINE_POINTS`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sparkline_p99_ms: Vec<u64>,
}

/// Downsample a sparkline series to at most [`MAX_HISTORY_SPARKLINE_POINTS`] points.
///
/// Keeps the full series verbatim when already within the bound; otherwise
/// averages contiguous buckets so overall curve shape survives without
/// unbounded retention.
pub fn downsample_sparkline(samples: &[u64]) -> Vec<u64> {
    if samples.len() <= MAX_HISTORY_SPARKLINE_POINTS {
        return samples.to_vec();
    }
    let out_len = MAX_HISTORY_SPARKLINE_POINTS;
    let total = samples.len();
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let start = i * total / out_len;
        let end = ((i + 1) * total / out_len).max(start + 1).min(total);
        let sum: u128 = samples[start..end].iter().map(|&v| u128::from(v)).sum();
        let avg = sum / ((end - start) as u128);
        out.push(avg.min(u128::from(u64::MAX)) as u64);
    }
    out
}

impl HistoryEntry {
    /// Build a history entry from a run's `Config` and final `StatsSnapshot`.
    pub fn from_run(cfg: &Config, snap: &StatsSnapshot) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let timestamp = now.as_secs();
        let id = format!("{timestamp}-{:09}", now.subsec_nanos());
        let (load_model, target) = match cfg.mode {
            Mode::Rps => ("rps".to_string(), cfg.target_rps),
            Mode::Users => ("users".to_string(), cfg.num_users),
        };
        Self {
            id,
            timestamp,
            url: cfg.url.clone(),
            method: cfg.method.clone(),
            load_model,
            target,
            duration_secs: cfg.total_duration().as_secs(),
            ramp_up_secs: cfg.ramp_up_secs,
            steady_dur_secs: cfg.steady_dur_secs,
            ramp_down_secs: cfg.ramp_down_secs,
            think_time_ms: cfg.think_time_ms,
            requests: snap.requests,
            success: snap.success,
            fail: snap.fail,
            bytes: snap.bytes,
            p50_service_ms: snap.p50_service_ms,
            p90_service_ms: snap.p90_service_ms,
            p95_service_ms: snap.p95_service_ms,
            p99_service_ms: snap.p99_service_ms,
            max_service_ms: snap.max_service_ms,
            mean_service_ms: snap.mean_service_ms,
            avg_queue_wait_ms: snap.avg_queue_wait_ms,
            dropped_scheduled: snap.dropped_scheduled,
            measurement_valid: snap.measurement_valid,
            status_codes: snap.status_codes.clone(),
            error_counts: snap.error_counts.clone(),
            rss_breach_mb: snap.rss_breach_mb,
            sparkline_rps: Vec::new(),
            sparkline_p99_ms: Vec::new(),
        }
    }

    /// Attach bounded replay sparkline series (each capped at
    /// [`MAX_HISTORY_SPARKLINE_POINTS`]).
    pub fn with_sparklines(mut self, rps: &[u64], p99_ms: &[u64]) -> Self {
        self.sparkline_rps = downsample_sparkline(rps);
        self.sparkline_p99_ms = downsample_sparkline(p99_ms);
        self
    }

    /// Convert this history entry back into a runnable `Config`, preserving
    /// non-form fields (TLS, sandbox, pool, concurrency, timeout) from `base`.
    pub fn to_config(&self, base: &Config) -> Config {
        let mut cfg = base.clone();
        cfg.url = self.url.clone();
        cfg.method = self.method.clone();
        cfg.ramp_up_secs = self.ramp_up_secs;
        cfg.steady_dur_secs = if self.steady_dur_secs > 0 {
            self.steady_dur_secs
        } else {
            self.duration_secs.max(1)
        };
        cfg.ramp_down_secs = self.ramp_down_secs;
        cfg.think_time_ms = self.think_time_ms;
        if self.load_model == "users" {
            cfg.mode = Mode::Users;
            cfg.num_users = self.target;
        } else {
            cfg.mode = Mode::Rps;
            cfg.target_rps = self.target;
        }
        cfg
    }
}

/// Resolve the history runs directory from environment variables.
pub fn history_dir_from(
    data_override: Option<&str>,
    xdg_data: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = data_override.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir).join("runs"));
    }
    if let Some(xdg) = xdg_data.filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("rustress").join("runs"));
    }
    home.filter(|v| !v.is_empty())
        .map(|h| PathBuf::from(h).join(".local/share/rustress/runs"))
}

/// Resolve the live history directory from process environment.
pub fn default_history_dir() -> Option<PathBuf> {
    history_dir_from(
        std::env::var("RUSTRESS_DATA_DIR").ok().as_deref(),
        std::env::var("XDG_DATA_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
    )
}

/// Bounded on-disk store of JSON run summaries.
#[derive(Debug, Clone)]
pub struct HistoryStore {
    dir: PathBuf,
    max_entries: usize,
    max_total_bytes: u64,
    /// Last parsed listing plus the file signature it was parsed from.
    ///
    /// Every tab switch used to re-read and re-parse every JSON file. The
    /// signature (name, length, mtime) is cheap to rebuild; only a real file
    /// change invalidates the parsed entries.
    cache: Arc<Mutex<Option<CachedHistory>>>,
}

#[derive(Debug)]
struct CachedHistory {
    signature: Vec<(String, u64, u128)>,
    entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    /// Open a store backed by `dir` using the crate-level ADR-0009 bounds.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            max_entries: MAX_HISTORY_ENTRIES,
            max_total_bytes: MAX_HISTORY_TOTAL_BYTES,
            cache: Arc::new(Mutex::new(None)),
        }
    }

    /// Open a store with custom bounds (for deterministic pruning tests).
    pub fn with_bounds(dir: PathBuf, max_entries: usize, max_total_bytes: u64) -> Self {
        Self {
            dir,
            max_entries,
            max_total_bytes,
            cache: Arc::new(Mutex::new(None)),
        }
    }

    /// Open the default XDG-backed store, if a home/data directory is known.
    pub fn default_location() -> Option<Self> {
        default_history_dir().map(Self::new)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn entry_path(&self, id: &str) -> std::io::Result<PathBuf> {
        let valid = validate_id(id)?;
        Ok(self.dir.join(format!("{valid}.json")))
    }

    /// Persist `entry` as JSON atomically (temp file + rename) and prune
    /// oldest entries if either bound is exceeded.
    pub fn save(&self, entry: &HistoryEntry) -> std::io::Result<PathBuf> {
        if self.max_entries == 0 || self.max_total_bytes == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "history store bounds must be greater than zero",
            ));
        }
        let valid_id = validate_id(&entry.id)?;
        let bytes = serde_json::to_vec_pretty(entry)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let byte_len = bytes.len() as u64;
        if byte_len > MAX_HISTORY_ENTRY_BYTES || byte_len > self.max_total_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("history entry exceeds size limit ({byte_len} bytes)"),
            ));
        }
        let path = self.entry_path(valid_id)?;
        atomic_write(&path, &bytes, true)?;
        let _removed = self.prune()?;
        Ok(path)
    }

    /// Signature of the store's JSON files: name, length, mtime (nanos).
    ///
    /// Rebuilt on every [`Self::list`] call; it costs one `stat` per file and
    /// keeps a parsed listing valid until a file actually changes.
    fn store_signature(&self) -> Vec<(String, u64, u128)> {
        let Ok(read_dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut signature = Vec::new();
        for item in read_dir.flatten() {
            if !item.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(metadata) = item.metadata() else {
                continue;
            };
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_nanos())
                .unwrap_or(0);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            signature.push((name, metadata.len(), modified));
        }
        signature.sort();
        signature
    }

    /// Load valid regular-file history entries (bounded per-file read),
    /// sorted newest first and capped at `self.max_entries`.
    ///
    /// The parsed result is cached against the file signature, so switching
    /// to the History tab does not synchronously re-parse every JSON file.
    pub fn list(&self) -> Vec<HistoryEntry> {
        let signature = self.store_signature();
        let cached = self
            .cache
            .lock()
            .as_ref()
            .filter(|cached| cached.signature == signature)
            .map(|cached| cached.entries.clone());
        if let Some(entries) = cached {
            return entries;
        }

        let entries = self.load_entries();
        *self.cache.lock() = Some(CachedHistory {
            signature,
            entries: entries.clone(),
        });
        entries
    }

    /// Parse the store from disk (the uncached half of [`Self::list`]).
    fn load_entries(&self) -> Vec<HistoryEntry> {
        let Ok(read_dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for item in read_dir.flatten() {
            if !item.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(file) = std::fs::File::open(&path) else {
                continue;
            };
            let mut buf = Vec::new();
            if file
                .take(MAX_HISTORY_ENTRY_BYTES.saturating_add(1))
                .read_to_end(&mut buf)
                .is_err()
            {
                continue;
            }
            if buf.len() as u64 > MAX_HISTORY_ENTRY_BYTES {
                continue;
            }
            if let Ok(entry) = serde_json::from_slice::<HistoryEntry>(&buf) {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| b.id.cmp(&a.id)));
        entries.truncate(self.max_entries);
        entries
    }

    /// Remove an entry by validated id.
    pub fn delete(&self, id: &str) -> std::io::Result<()> {
        let path = self.entry_path(id)?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    /// Export one history entry as pretty JSON to `dest`.
    ///
    /// The destination is an ordinary user-readable file, so URL userinfo is
    /// stripped first. The stored entry (written 0600) keeps the full URL.
    pub fn export_entry(&self, entry: &HistoryEntry, dest: &Path) -> std::io::Result<()> {
        let _valid = validate_id(&entry.id)?;
        let mut redacted = entry.clone();
        redacted.url = crate::core::config::redact_url_userinfo(&entry.url);
        let bytes = serde_json::to_vec_pretty(&redacted)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write(dest, &bytes, false)
    }

    /// Enforce entry-count and aggregate-byte bounds by removing oldest
    /// regular JSON files. Returns the number of files deleted.
    pub fn prune(&self) -> std::io::Result<usize> {
        let Ok(read_dir) = std::fs::read_dir(&self.dir) else {
            return Ok(0);
        };
        let mut files: Vec<(String, PathBuf, u64)> = Vec::new();
        let mut total_bytes: u64 = 0;
        for item in read_dir.flatten() {
            if !item.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let size = item.metadata().map(|m| m.len()).unwrap_or(0);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            total_bytes = total_bytes.saturating_add(size);
            files.push((name, path, size));
        }
        // Sort oldest first by filename (`<unix_secs>-<nanos>.json`).
        files.sort_by(|a, b| a.0.cmp(&b.0));

        let mut removed = 0;
        let mut remaining = files.len();
        for (_name, path, size) in files {
            if remaining <= self.max_entries && total_bytes <= self.max_total_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                remaining -= 1;
                total_bytes = total_bytes.saturating_sub(size);
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(id: &str, ts: u64, url: &str) -> HistoryEntry {
        HistoryEntry {
            id: id.to_string(),
            timestamp: ts,
            url: url.to_string(),
            method: "GET".to_string(),
            load_model: "rps".to_string(),
            target: 100,
            duration_secs: 10,
            ramp_up_secs: 2,
            steady_dur_secs: 6,
            ramp_down_secs: 2,
            think_time_ms: 0,
            requests: 1000,
            success: 995,
            fail: 5,
            bytes: 64_000,
            p50_service_ms: 1.2,
            p90_service_ms: 3.4,
            p95_service_ms: 4.5,
            p99_service_ms: 8.9,
            max_service_ms: 15.0,
            mean_service_ms: 2.0,
            avg_queue_wait_ms: 0.1,
            dropped_scheduled: 0,
            measurement_valid: true,
            status_codes: IndexMap::new(),
            error_counts: IndexMap::new(),
            rss_breach_mb: None,
            sparkline_rps: Vec::new(),
            sparkline_p99_ms: Vec::new(),
        }
    }

    #[test]
    fn history_dir_respects_override_then_xdg_then_home() {
        assert_eq!(
            history_dir_from(Some("/custom"), Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/custom/runs"))
        );
        assert_eq!(
            history_dir_from(None, Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/xdg/rustress/runs"))
        );
        assert_eq!(
            history_dir_from(None, None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.local/share/rustress/runs"))
        );
        assert_eq!(history_dir_from(Some(""), Some(""), None), None);
    }

    #[test]
    fn save_list_delete_and_export_round_trip() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = HistoryStore::new(dir.path().join("runs"));
        let e1 = sample_entry("1000-000000001", 1000, "http://127.0.0.1:8080/a");
        let e2 = sample_entry("2000-000000001", 2000, "http://127.0.0.1:8080/b");

        store.save(&e1).expect("save e1");
        store.save(&e2).expect("save e2");

        let listed = store.list();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, e2.id, "newest first");
        assert_eq!(listed[1].id, e1.id);

        let export_path = dir.path().join("exported.json");
        store
            .export_entry(&listed[0], &export_path)
            .expect("export");
        assert!(export_path.exists());

        store.delete(&e2.id).expect("delete e2");
        let remaining = store.list();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, e1.id);
    }

    #[test]
    fn prune_enforces_max_entries_oldest_first() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = HistoryStore::with_bounds(dir.path().join("runs"), 3, MAX_HISTORY_TOTAL_BYTES);

        for i in 1..=5u64 {
            let entry = sample_entry(&format!("{i:04}-000000000"), i, "http://127.0.0.1/x");
            store.save(&entry).expect("save");
        }

        let listed = store.list();
        assert_eq!(listed.len(), 3, "must retain at most max_entries");
        let ids: Vec<&str> = listed.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["0005-000000000", "0004-000000000", "0003-000000000"]
        );
    }

    #[test]
    fn prune_enforces_max_total_bytes_oldest_first() {
        let dir = tempfile::tempdir().expect("temp dir");
        let first = sample_entry("0001-000000000", 1, "http://127.0.0.1/a");
        let probe = serde_json::to_vec_pretty(&first).expect("serialize");
        let byte_cap = (probe.len() as u64) * 2 + 10;

        let store = HistoryStore::with_bounds(dir.path().join("runs"), 500, byte_cap);
        for i in 1..=4u64 {
            let entry = sample_entry(&format!("{i:04}-000000000"), i, "http://127.0.0.1/a");
            store.save(&entry).expect("save");
        }

        let listed = store.list();
        assert!(
            listed.len() <= 2,
            "byte cap must prune oldest files, got {}",
            listed.len()
        );
        assert_eq!(listed[0].id, "0004-000000000");
    }

    #[test]
    fn to_config_preserves_base_non_form_fields() {
        let base = Config {
            timeout_secs: 17,
            max_concurrency: 42,
            insecure: true,
            http2: true,
            max_rss_mb: 256,
            out_prefix: Some("keep-me".to_string()),
            ..Config::default()
        };

        let mut entry = sample_entry("1-0", 1, "https://example.com/api");
        entry.load_model = "users".to_string();
        entry.target = 25;
        entry.think_time_ms = 120;

        let cfg = entry.to_config(&base);
        assert_eq!(cfg.url, "https://example.com/api");
        assert_eq!(cfg.mode, Mode::Users);
        assert_eq!(cfg.num_users, 25);
        assert_eq!(cfg.think_time_ms, 120);
        assert_eq!(cfg.timeout_secs, 17);
        assert_eq!(cfg.max_concurrency, 42);
        assert!(cfg.insecure);
        assert!(cfg.http2);
        assert_eq!(cfg.max_rss_mb, 256);
        assert_eq!(cfg.out_prefix.as_deref(), Some("keep-me"));
    }

    #[test]
    fn from_run_preserves_measurement_valid_verbatim() {
        let cfg = Config {
            url: "http://127.0.0.1:8080".to_string(),
            ..Default::default()
        };
        let snap = StatsSnapshot {
            measurement_valid: false,
            rss_breach_mb: Some(512),
            ..StatsSnapshot::default()
        };
        let entry = HistoryEntry::from_run(&cfg, &snap);
        assert!(!entry.measurement_valid);
        assert_eq!(entry.rss_breach_mb, Some(512));
    }

    #[test]
    fn path_traversal_id_is_rejected_everywhere() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = HistoryStore::new(dir.path().join("runs"));
        let bad = sample_entry("../../../tmp/evil", 1, "http://127.0.0.1");

        assert!(store.save(&bad).is_err(), "save must reject traversal id");
        assert!(
            store.delete(&bad.id).is_err(),
            "delete must reject traversal id"
        );
        assert!(
            store
                .export_entry(&bad, &dir.path().join("out.json"))
                .is_err(),
            "export_entry must reject traversal id"
        );
        assert!(validate_id("").is_err(), "empty id must be rejected");
        assert!(validate_id("a/b").is_err(), "slash id must be rejected");
        assert!(validate_id("a..b").is_err(), "dot id must be rejected");
    }

    #[test]
    fn save_rejects_zero_bounds_and_list_skips_oversized_files() {
        let dir = tempfile::tempdir().expect("temp dir");
        let zero_store = HistoryStore::with_bounds(dir.path().join("z"), 0, 1024);
        let entry = sample_entry("0001-000000000", 1, "http://127.0.0.1");
        assert!(zero_store.save(&entry).is_err());

        let runs = dir.path().join("runs");
        std::fs::create_dir_all(&runs).expect("mkdir");
        let big = vec![b' '; (MAX_HISTORY_ENTRY_BYTES + 16) as usize];
        std::fs::write(runs.join("huge.json"), big).expect("write huge");
        let store = HistoryStore::new(runs);
        assert!(store.list().is_empty(), "oversized file must be skipped");
    }

    #[test]
    fn list_cache_is_reused_until_a_file_changes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let runs = dir.path().join("runs");
        let store = HistoryStore::new(runs.clone());
        let first = sample_entry("1000-000000001", 1000, "http://127.0.0.1/a");
        store.save(&first).expect("save first");

        let listed = store.list();
        assert_eq!(listed.len(), 1);
        // A second call hits the cache and returns the same parsed entry.
        let again = store.list();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].id, first.id);

        // Rewriting the file with a longer URL must invalidate the cache.
        let second = sample_entry("2000-000000002", 2000, "http://127.0.0.1/longer/path");
        let path = runs.join(format!("{}.json", first.id));
        std::fs::write(&path, serde_json::to_vec(&second).expect("serialize"))
            .expect("rewrite file");
        let refreshed = store.list();
        assert_eq!(refreshed.len(), 1);
        assert_eq!(refreshed[0].id, second.id, "cache must follow the file");
    }

    #[test]
    fn export_entry_strips_url_userinfo_from_the_written_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = HistoryStore::new(dir.path().join("runs"));
        let entry = sample_entry("1000-000000001", 1000, "http://user:pass@host/x");
        let dest = dir.path().join("export.json");
        store.export_entry(&entry, &dest).expect("export");

        let text = String::from_utf8(std::fs::read(&dest).expect("read export")).expect("utf8");
        assert!(
            !text.contains("pass"),
            "the exported file must not carry credentials: {text}"
        );
        assert!(text.contains("http://host/x"), "{text}");

        // The store file itself is 0600 and keeps the full URL for the TUI.
        store.save(&entry).expect("save");
        assert_eq!(store.list()[0].url, "http://user:pass@host/x");
    }

    #[test]
    fn sparkline_downsample_caps_and_serde_defaults_backward_compat() {
        let short = vec![10, 20, 30];
        assert_eq!(downsample_sparkline(&short), short);

        let long: Vec<u64> = (1..=240).collect();
        let down = downsample_sparkline(&long);
        assert_eq!(down.len(), MAX_HISTORY_SPARKLINE_POINTS);
        assert!(down.first().copied().unwrap_or(0) < down.last().copied().unwrap_or(0));

        // Legacy entries lacking sparkline fields still deserialize cleanly.
        let entry = sample_entry("3000-000000003", 3000, "http://127.0.0.1/fast");
        let mut val = serde_json::to_value(&entry).expect("serialize");
        let obj = val.as_object_mut().expect("object");
        obj.remove("sparkline_rps");
        obj.remove("sparkline_p99_ms");
        let parsed: HistoryEntry = serde_json::from_value(val).expect("deserialize legacy");
        assert!(parsed.sparkline_rps.is_empty());
        assert!(parsed.sparkline_p99_ms.is_empty());
    }
}
