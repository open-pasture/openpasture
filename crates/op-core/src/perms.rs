//! Owner-only files and folders. The data dir holds the database (farm
//! records, the app token and other settings), its snapshots, keys and logs;
//! none of it is for other users of the machine or of a shared volume, so
//! folders are 0700 and files 0600 on Unix, whatever the umask. On Windows
//! the data dir under the user's profile inherits its ACL (the user, SYSTEM,
//! Administrators); these are no-ops there (docs/SELF-HOSTING.md says so).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Create `dir` (and parents) if needed and make it (and every newly created
/// parent) owner-only (`0700`). A folder this process can't change (someone
/// else's) is left as it is, with a warning.
pub fn private_dir(dir: &Path) -> io::Result<()> {
    let mut created: Vec<PathBuf> = Vec::new();
    let mut cur = Some(dir);
    while let Some(p) = cur {
        if p.as_os_str().is_empty() || p.exists() {
            break;
        }
        created.push(p.to_path_buf());
        cur = p.parent();
    }
    std::fs::create_dir_all(dir)?;
    for p in created.iter().rev() {
        restrict(p, 0o700);
    }
    restrict(dir, 0o700);
    Ok(())
}

/// Make an existing file owner-only; a missing file is fine.
pub fn private_file(path: &Path) {
    if path.exists() {
        restrict(path, 0o600);
    }
}

/// Create (or truncate) a file that is owner-only from the start.
pub fn create_private(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let f = opts.open(path)?;
    restrict(path, 0o600);
    Ok(f)
}

/// Create a brand-new owner-only file, failing with `AlreadyExists` if `path`
/// is already present.
pub fn create_new_private(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let f = opts.open(path)?;
    restrict(path, 0o600);
    Ok(f)
}

/// Open a file for reading and writing, creating it owner-only if missing
/// without truncating it (e.g. a lock file).
pub fn open_rw_private(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let f = opts.open(path)?;
    restrict(path, 0o600);
    Ok(f)
}

/// Open a file for appending, owner-only (created so, or tightened).
pub fn append_private(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let f = opts.open(path)?;
    restrict(path, 0o600);
    Ok(f)
}

/// Write `bytes` to `path` atomically (unique temp file in the same folder,
/// `0600` from creation, `sync_all`, then rename).
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.{}.tmp", ulid::Ulid::new()));
    let res = (|| -> io::Result<()> {
        let mut f = create_new_private(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else { return };
    if meta.permissions().mode() & 0o777 == mode {
        return;
    }
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)) {
        tracing::warn!(path = %path.display(), "can't make it private ({mode:o}): {e}");
    }
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}
