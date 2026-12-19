//! Bounded global store for saved request collections (L2-T3).
//!
//! Collections live only in the global XDG data directory
//! (`$XDG_DATA_HOME/rustress/collections/`, fallback
//! `~/.local/share/rustress/collections/`); there is no project-local
//! discovery. Files are TOML, owner-only (`0600` file inside a `0700`
//! directory), written atomically through [`crate::core::persist::atomic_write`],
//! and bounded by file count, per-file bytes, and aggregate bytes.
//!
//! Header and cookie values are credentials. Nothing in this module writes
//! them to logs or to error messages.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::core::constants::{
    DEFAULT_METHOD, MAX_COLLECTION_ENTRIES, MAX_COLLECTION_ENTRY_BYTES, MAX_COLLECTION_TOTAL_BYTES,
    MAX_COLLECTIONS,
};
use crate::core::persist::atomic_write;

pub mod bruno;

pub use bruno::{BrunoImportReport, import_bruno_dir};

/// Validate a collection id so it can never escape the store directory.
///
/// Only ASCII alphanumerics, `-`, and `_` are accepted; `..`, `/`, `\`, and
/// empty ids are rejected before any path is joined.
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
            format!("invalid collection id: {id:?}"),
        ))
    }
}

/// Whether a URL embeds userinfo (`scheme://user[:password]@host`).
///
/// A saved collection with embedded credentials is a secret on disk; callers
/// use this to warn or redact without ever printing the userinfo itself.
pub fn url_has_embedded_credentials(url: &str) -> bool {
    let Some((_scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    authority
        .rsplit_once('@')
        .is_some_and(|(userinfo, _host)| !userinfo.is_empty())
}

/// One saved request collection.
///
/// Optional load fields are `#[serde(default)]` so older files keep loading
/// after a field is added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    /// Validated file stem (`[A-Za-z0-9_-]+`).
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default = "default_method")]
    pub method: String,
    #[serde(default)]
    pub headers: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Load model and schedule captured with the request so loading a saved
    /// entry restores the full Setup form, not just URL/headers/body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<crate::core::config::Mode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_rps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub num_users: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steady_dur_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_up_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ramp_down_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub think_time_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<crate::core::config::Stage>,
}

fn default_method() -> String {
    DEFAULT_METHOD.to_string()
}

impl Collection {
    /// A collection with an id and empty request fields.
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            url: String::new(),
            method: default_method(),
            headers: IndexMap::new(),
            body: None,
            folder: None,
            mode: None,
            target_rps: None,
            num_users: None,
            steady_dur_secs: None,
            ramp_up_secs: None,
            ramp_down_secs: None,
            think_time_ms: None,
            stages: Vec::new(),
        }
    }
}

/// Resolve the collections directory from environment values.
pub fn collections_dir_from(
    data_override: Option<&str>,
    xdg_data: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    if let Some(dir) = data_override.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join("collections"));
    }
    if let Some(xdg) = xdg_data.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(xdg).join("rustress").join("collections"));
    }
    home.filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".local/share/rustress/collections"))
}

/// The live collections directory from the process environment.
pub fn default_dir() -> Option<PathBuf> {
    collections_dir_from(
        std::env::var("RUSTRESS_DATA_DIR").ok().as_deref(),
        std::env::var("XDG_DATA_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
    )
}

/// Bounded on-disk store of TOML collection files.
#[derive(Debug, Clone)]
pub struct CollectionStore {
    dir: PathBuf,
    max_entries: usize,
    max_total_bytes: u64,
}

impl CollectionStore {
    /// Open a store backed by `dir` with the crate-level bounds.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            max_entries: MAX_COLLECTIONS,
            max_total_bytes: MAX_COLLECTION_TOTAL_BYTES,
        }
    }

    /// Open a store with custom bounds (for deterministic pruning tests).
    ///
    /// `max_entries` is clamped to [`MAX_COLLECTION_ENTRIES`]; the byte cap
    /// still binds independently.
    pub fn with_bounds(dir: PathBuf, max_entries: usize, max_total_bytes: u64) -> Self {
        Self {
            dir,
            max_entries: max_entries.min(MAX_COLLECTION_ENTRIES),
            max_total_bytes: max_total_bytes.min(MAX_COLLECTION_TOTAL_BYTES),
        }
    }

    /// The store directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn entry_path(&self, id: &str) -> std::io::Result<PathBuf> {
        let valid = validate_id(id)?;
        Ok(self.dir.join(format!("{valid}.toml")))
    }

    /// Persist `collection` as TOML atomically, then prune to the bounds.
    pub fn save(&self, collection: &Collection) -> std::io::Result<PathBuf> {
        if self.max_entries == 0 || self.max_total_bytes == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "collection store bounds must be greater than zero",
            ));
        }
        let path = self.entry_path(&collection.id)?;
        let text = toml::to_string(collection).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("failed to serialize collection: {e}"),
            )
        })?;
        let bytes = text.into_bytes();
        let byte_len = bytes.len() as u64;
        if byte_len > MAX_COLLECTION_ENTRY_BYTES || byte_len > self.max_total_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("collection entry exceeds size limit ({byte_len} bytes)"),
            ));
        }
        atomic_write(&path, &bytes, true)?;
        let _removed = self.prune()?;
        Ok(path)
    }

    /// Load one collection by validated id.
    pub fn load(&self, id: &str) -> std::io::Result<Collection> {
        let path = self.entry_path(id)?;
        // A FIFO or device at the entry path would block the open/read
        // forever; only a regular file is a collection.
        if !std::fs::symlink_metadata(&path)?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "collection entry is not a regular file",
            ));
        }
        let buf = read_bounded(&path)?;
        parse_collection(&buf)
    }

    /// List valid collections, newest file first, capped at `max_entries`.
    ///
    /// Metadata is scanned first and sorted, and only the retained files are
    /// read and parsed: a store with thousands of files costs `stat`s, never
    /// thousands of TOML parses.
    pub fn list(&self) -> Vec<Collection> {
        let Ok(read_dir) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut files: Vec<(SystemTime, String, PathBuf)> = Vec::new();
        for item in read_dir.flatten() {
            if !item.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let modified = item
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            files.push((modified, name, path));
        }
        files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        files.truncate(self.max_entries);
        files
            .into_iter()
            .filter_map(|(_, _, path)| {
                read_bounded(&path)
                    .ok()
                    .and_then(|buf| parse_collection(&buf).ok())
            })
            .collect()
    }

    /// Remove one collection by validated id.
    pub fn delete(&self, id: &str) -> std::io::Result<()> {
        let path = self.entry_path(id)?;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// Enforce count and aggregate-byte bounds, oldest files first.
    pub fn prune(&self) -> std::io::Result<usize> {
        let Ok(read_dir) = std::fs::read_dir(&self.dir) else {
            return Ok(0);
        };
        let mut files: Vec<(SystemTime, String, PathBuf, u64)> = Vec::new();
        let mut total_bytes: u64 = 0;
        for item in read_dir.flatten() {
            if !item.file_type().is_ok_and(|ft| ft.is_file()) {
                continue;
            }
            let path = item.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let metadata = item.metadata()?;
            let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            total_bytes = total_bytes.saturating_add(metadata.len());
            files.push((modified, name, path, metadata.len()));
        }
        files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let mut removed = 0;
        let mut remaining = files.len();
        for (_modified, _name, path, size) in files {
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

/// Read at most one collection file's worth of bytes.
fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(MAX_COLLECTION_ENTRY_BYTES.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_COLLECTION_ENTRY_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "collection file exceeds size limit",
        ));
    }
    Ok(buf)
}

/// Parse one collection; the error names no field values (they may be secrets).
fn parse_collection(buf: &[u8]) -> std::io::Result<Collection> {
    let text = std::str::from_utf8(buf).map_err(|_e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "collection file is not UTF-8",
        )
    })?;
    toml::from_str::<Collection>(text).map_err(|_e| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "collection file is not valid collection TOML",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_credentials_are_detected_without_echoing_them() {
        assert!(url_has_embedded_credentials("http://user:pass@host/x"));
        assert!(url_has_embedded_credentials("https://token@host"));
        assert!(!url_has_embedded_credentials("http://host/x@y"));
        assert!(!url_has_embedded_credentials("not a url"));
    }

    #[test]
    fn ids_reject_traversal_and_separators() {
        assert!(validate_id("team-api_1").is_ok());
        for bad in ["", "..", "../evil", "a/b", "a\\b", "a.b"] {
            assert!(validate_id(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn directory_resolution_prefers_override_then_xdg_then_home() {
        assert_eq!(
            collections_dir_from(Some("/data"), Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/data/collections"))
        );
        assert_eq!(
            collections_dir_from(None, Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/xdg/rustress/collections"))
        );
        assert_eq!(
            collections_dir_from(None, None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.local/share/rustress/collections"))
        );
    }

    #[test]
    fn list_skips_corrupt_and_oversized_files() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CollectionStore::new(dir.path().join("collections"));
        std::fs::create_dir_all(store.dir()).expect("mkdir");
        let mut good = Collection::new("good");
        good.url = "http://127.0.0.1/x".into();
        store.save(&good).expect("save good");
        std::fs::write(store.dir().join("broken.toml"), "{broken").expect("write broken");
        std::fs::write(
            store.dir().join("huge.toml"),
            vec![b' '; (MAX_COLLECTION_ENTRY_BYTES + 1) as usize],
        )
        .expect("write huge");

        let listed = store.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "good");
    }

    #[test]
    fn load_rejects_traversal_and_delete_is_idempotent() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CollectionStore::new(dir.path().join("collections"));
        assert!(store.load("../evil").is_err());
        assert!(store.delete("missing").is_ok());
    }

    #[test]
    fn oversized_collection_is_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CollectionStore::new(dir.path().join("collections"));
        let mut huge = Collection::new("huge");
        huge.body = Some("x".repeat(MAX_COLLECTION_ENTRY_BYTES as usize));
        assert!(store.save(&huge).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn load_rejects_a_non_regular_file() {
        use std::os::unix::net::UnixListener;
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CollectionStore::new(dir.path().join("collections"));
        std::fs::create_dir_all(store.dir()).expect("mkdir");
        let _socket =
            UnixListener::bind(store.dir().join("sock.toml")).expect("bind a socket file");

        let err = store
            .load("sock")
            .expect_err("a socket is not a collection file");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn load_fields_round_trip_and_old_files_still_parse() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = CollectionStore::new(dir.path().join("collections"));
        let mut saved = Collection::new("full");
        saved.url = "http://127.0.0.1:9/x".into();
        saved.mode = Some(crate::core::config::Mode::Users);
        saved.num_users = Some(12);
        saved.steady_dur_secs = Some(7);
        saved.think_time_ms = Some(50);
        saved.stages = vec![crate::core::config::Stage {
            duration_secs: 5,
            target: 10,
        }];
        store.save(&saved).expect("save");
        let loaded = store.load("full").expect("load");
        assert_eq!(loaded.num_users, Some(12));
        assert_eq!(loaded.steady_dur_secs, Some(7));
        assert_eq!(loaded.stages.len(), 1);

        std::fs::create_dir_all(store.dir()).expect("mkdir");
        std::fs::write(
            store.dir().join("legacy.toml"),
            "id = \"legacy\"\nurl = \"http://x\"\n",
        )
        .expect("write legacy");
        let legacy = store.load("legacy").expect("legacy file loads");
        assert_eq!(legacy.target_rps, None);
        assert!(legacy.stages.is_empty());
    }
}
