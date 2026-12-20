//! Atomic, permission-aware persistence for user state files (L2-T1).
//!
//! Every store that persists user state (theme choice, run history, saved
//! collections) writes through [`atomic_write`] so a crash mid-write can never
//! leave a torn file: the bytes go to a temporary file in the destination
//! directory, are synced to disk, and are renamed over the final path.
//!
//! Files that may carry credentials (auth headers, cookies) are written
//! owner-only (`0600`) inside an owner-only directory (`0700`) on Unix.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Distinguishes concurrent temporary files from the same process.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Write `bytes` to `path` atomically.
///
/// - Creates missing parent directories (mode `0700` on Unix when
///   `private_mode` is true).
/// - Writes to a temporary file in the *same* directory, so the final rename
///   never crosses a filesystem boundary.
/// - `sync_all`s the temporary file before the rename.
/// - On Unix, sets the temporary file to `0600` when `private_mode` is true,
///   so the rename publishes an owner-only file, never a window with umask
///   permissions.
///
/// Any error removes the temporary file and is returned unchanged.
pub fn atomic_write(path: &Path, bytes: &[u8], private_mode: bool) -> io::Result<()> {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    create_dir(parent, private_mode)?;

    let file_name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "atomic_write needs a path with a file name",
        )
    })?;
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{}.{}.{}.tmp",
        file_name.to_string_lossy(),
        std::process::id(),
        counter
    ));

    match write_synced(&tmp, bytes, private_mode).and_then(|()| std::fs::rename(&tmp, path)) {
        Ok(()) => Ok(()),
        Err(err) => {
            if let Err(cleanup) = std::fs::remove_file(&tmp)
                && cleanup.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(
                    "failed to remove temporary file {}: {cleanup}",
                    tmp.display()
                );
            }
            Err(err)
        }
    }
}

/// Create `dir` and its parents. On Unix a private destination gets `0700`
/// on every directory this call creates; existing directory modes are left
/// untouched.
fn create_dir(dir: &Path, private_mode: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        if private_mode {
            builder.mode(0o700);
        }
        builder.create(dir)
    }
    #[cfg(not(unix))]
    {
        let _ = private_mode;
        std::fs::create_dir_all(dir)
    }
}

/// Write `bytes` into a fresh temporary file and sync it.
fn write_synced(tmp: &Path, bytes: &[u8], private_mode: bool) -> io::Result<()> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    if private_mode {
        use std::os::unix::fs::OpenOptionsExt;
        // Create at the final mode: opening under the umask and chmod-ing
        // afterwards leaves a window where a credential file is readable.
        opts.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private_mode;
    let mut file = opts.open(tmp)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::atomic_write;
    use std::io::Read;

    #[test]
    fn writes_parent_dirs_and_replaces_existing_content() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("nested").join("state.toml");
        atomic_write(&path, b"first = 1\n", true).expect("first write");
        atomic_write(&path, b"second = 2\n", true).expect("replace write");

        let mut text = String::new();
        std::fs::File::open(&path)
            .expect("open")
            .read_to_string(&mut text)
            .expect("read");
        assert_eq!(text, "second = 2\n");
        assert!(
            !dir.path().join("nested").join("state.toml").is_dir(),
            "final path is a file"
        );
    }

    #[cfg(unix)]
    #[test]
    fn private_mode_is_owner_only_for_file_and_created_dir() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("private").join("state.toml");
        atomic_write(&path, b"secret", true).expect("write");

        let file_mode = std::fs::metadata(&path)
            .expect("file metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        let dir_mode = std::fs::metadata(path.parent().expect("parent"))
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
    }

    #[test]
    fn a_path_without_a_file_name_is_rejected() {
        let err = atomic_write(std::path::Path::new("/"), b"x", false)
            .expect_err("root has no file name");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }
}
