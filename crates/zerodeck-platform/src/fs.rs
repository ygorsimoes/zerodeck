use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;

use uuid::Uuid;

use crate::PlatformError;

/// Atomically writes `contents` to `path` via a sibling temp file, `sync_all`, and `rename`.
///
/// An existing target keeps its permission bits, and on Unix the parent directory is synced after
/// the rename so the new directory entry itself survives a power loss.
pub fn atomic_write(path: &Path, contents: &[u8]) -> Result<(), PlatformError> {
    atomic_write_inner(path, contents, None)
}

/// Like [`atomic_write`], but the temp file gets `mode` before any byte is written, so the final
/// file never exists with wider permissions than requested (even briefly).
#[cfg(unix)]
pub fn atomic_write_mode(path: &Path, contents: &[u8], mode: u32) -> Result<(), PlatformError> {
    atomic_write_inner(path, contents, Some(mode))
}

fn atomic_write_inner(
    path: &Path,
    contents: &[u8],
    mode: Option<u32>,
) -> Result<(), PlatformError> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    fs::create_dir_all(parent).map_err(|source| PlatformError::Io {
        path: parent.to_path_buf(),
        source,
    })?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("zerodeck");
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}", Uuid::new_v4()));
    let existing_permissions = fs::metadata(path).ok().map(|meta| meta.permissions());

    let write_res = (|| -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        let mut file = options.open(&tmp_path)?;
        match (mode, existing_permissions) {
            // `OpenOptions::mode` is filtered by the process umask (the privileged bootstrap runs
            // with `umask 077`), so an explicit mode must be applied to the descriptor itself.
            (Some(mode), _) => {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(fs::Permissions::from_mode(mode))?;
            }
            (None, Some(permissions)) => file.set_permissions(permissions)?,
            (None, None) => {}
        }
        file.write_all(contents)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(PlatformError::Io {
            path: path.to_path_buf(),
            source,
        });
    }

    sync_dir(parent)
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<(), PlatformError> {
    File::open(dir)
        .and_then(|handle| handle.sync_all())
        .map_err(|source| PlatformError::Io {
            path: dir.to_path_buf(),
            source,
        })
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn sync_dir(_dir: &Path) -> Result<(), PlatformError> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use uuid::Uuid;

    use super::atomic_write_mode;

    #[test]
    fn atomic_write_mode_sets_mode_before_rename() {
        let dir = std::env::temp_dir().join(format!("zerodeck-fs-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create dir");
        let target = dir.join("secret.json");

        atomic_write_mode(&target, b"{}", 0o600).expect("write");

        let mode = fs::metadata(&target).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .expect("list")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name() != "secret.json")
            .collect();
        assert!(leftovers.is_empty(), "temp files remain: {leftovers:?}");
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn explicit_mode_survives_a_restrictive_umask() {
        if std::env::var_os("ZERODECK_UMASK_CHILD").is_none() {
            let exe = std::env::current_exe().expect("test binary");
            let status = std::process::Command::new("sh")
                .arg("-c")
                .arg(format!(
                    "umask 077; ZERODECK_UMASK_CHILD=1 '{}' --exact fs::tests::explicit_mode_survives_a_restrictive_umask",
                    exe.display()
                ))
                .status()
                .expect("spawn the umask child");
            assert!(status.success(), "the umask 077 child failed");
            return;
        }
        let dir = std::env::temp_dir().join(format!("zerodeck-umask-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create dir");
        let target = dir.join("public-status.json");
        atomic_write_mode(&target, b"{}\n", 0o644).expect("write under umask 077");
        let mode = fs::metadata(&target).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
        fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn explicit_mode_replaces_a_narrower_existing_mode() {
        let dir = std::env::temp_dir().join(format!("zerodeck-fs-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("create dir");
        let target = dir.join("public-status.json");
        fs::write(&target, b"{}").expect("seed");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).expect("seed mode");

        // The privileged bootstrap runs under `umask 077`; an explicit 0644 must still be readable
        // by the desktop user, because the public snapshot exists for `zerodeck status`.
        atomic_write_mode(&target, b"{\"schema\":1}", 0o644).expect("write");

        let mode = fs::metadata(&target).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o644);
        fs::remove_dir_all(&dir).expect("cleanup");
    }
}
