//! Small filesystem, hashing and command helpers shared by the release commands.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha2::{Digest as _, Sha256};

use crate::Error;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// A temporary directory removed on drop.
#[derive(Debug)]
pub struct TempDir(PathBuf);

impl TempDir {
    /// Creates a new uniquely named directory under the system temporary directory.
    pub fn new(prefix: &str) -> Result<Self, Error> {
        let path = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    /// The directory path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a command to completion and returns its output.
pub fn command(program: &str, args: &[String], cwd: Option<&Path>) -> Result<Output, Error> {
    let mut process = Command::new(program);
    process.args(args);
    if let Some(cwd) = cwd {
        process.current_dir(cwd);
    }
    process.output().map_err(|source| Error::Command {
        program: program.to_owned(),
        source,
    })
}

/// Runs a command and returns stdout, rejecting a non-zero exit status.
pub fn run(program: &str, args: &[String], cwd: Option<&Path>) -> Result<String, Error> {
    let output = command(program, args, cwd)?;
    if !output.status.success() {
        return Err(Error::CommandFailed {
            command: display_command(program, args),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            stdout: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Runs a command with stdin and returns stdout, rejecting a non-zero exit status.
pub fn run_with_input(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    input: &[u8],
) -> Result<String, Error> {
    use std::process::Stdio;

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .current_dir(cwd.unwrap_or_else(|| Path::new(".")))
        .spawn()
        .map_err(|source| Error::Command {
            program: program.to_owned(),
            source,
        })?;
    child
        .stdin
        .as_mut()
        .expect("stdin was piped")
        .write_all(input)
        .map_err(|source| Error::Io {
            path: PathBuf::from("<stdin>"),
            source,
        })?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(Error::CommandFailed {
            command: display_command(program, args),
            status: output.status.to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            stdout: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Quotes a command for an error message without exposing tokens.
fn display_command(program: &str, args: &[String]) -> String {
    let mut parts = vec![program.to_owned()];
    let mut redact = false;
    for arg in args {
        if redact {
            parts.push("<redacted>".to_owned());
            redact = false;
            continue;
        }
        if arg == "--github-token" || arg == "--token" {
            parts.push(arg.clone());
            redact = true;
            continue;
        }
        if arg.contains("AUTHORIZATION") || arg.to_ascii_uppercase().contains("BEARER ") {
            parts.push("<redacted>".to_owned());
            continue;
        }
        parts.push(shell_quote(arg));
    }
    parts.join(" ")
}

fn shell_quote(value: &str) -> String {
    if value.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b'/' | b':')
    }) {
        value.to_owned()
    } else {
        format!("{value:?}")
    }
}

/// SHA-256 of an exact file.
pub fn sha256_file(path: &Path) -> Result<String, Error> {
    let mut file = File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// SHA-256 of an in-memory byte slice.
#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Reads a JSON document.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let bytes = fs::read(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_slice(&bytes).map_err(Error::Serialize)
}

/// Writes a pretty JSON document with a trailing newline, creating parent directories.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), Error> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    write_bytes(path, &bytes)
}

/// Writes bytes atomically, creating parent directories.
///
/// The temporary file lives beside the destination so the final `rename` cannot cross a
/// filesystem boundary. Replacing the directory entry (instead of truncating it) also means a
/// symbolic link at the destination is replaced rather than followed.
pub fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|source| Error::Io {
        path: parent.to_path_buf(),
        source,
    })?;
    let name = path
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy());
    let temporary = parent.join(format!(".{name}.tmp.{}", uuid::Uuid::new_v4()));
    let result = (|| -> io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Copies a file preserving its permission bits, creating parent directories.
pub fn copy_file(from: &Path, to: &Path) -> Result<(), Error> {
    if let Some(parent) = to.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|source| Error::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    fs::copy(from, to).map_err(|source| Error::Io {
        path: to.to_path_buf(),
        source,
    })?;
    let mode = fs::metadata(from)
        .map_err(|source| Error::Io {
            path: from.to_path_buf(),
            source,
        })?
        .permissions();
    fs::set_permissions(to, mode).map_err(|source| Error::Io {
        path: to.to_path_buf(),
        source,
    })?;
    Ok(())
}

/// Creates a directory and all parents.
pub fn make_dir(path: &Path) -> Result<(), Error> {
    fs::create_dir_all(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Removes a file if it exists.
pub fn remove_file(path: &Path) -> Result<(), Error> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(Error::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Parses a `key=value` line from a CLI argument list.
#[must_use]
pub fn split_assignment(value: &str) -> Option<(&str, &str)> {
    value.split_once('=')
}

/// Leaves one blank line between Markdown sections and compacts consecutive list items.
#[must_use]
pub fn normalize_markdown(value: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in value.lines() {
        let line = line.trim_end();
        if line.is_empty() && lines.last().is_some_and(|last| last.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
/// Writes an executable test fixture through a temporary file, so a concurrently forked child
/// can never inherit a still-open write descriptor for the final path (`ETXTBSY`).
pub(crate) fn write_executable(path: &Path, contents: &str) {
    use std::os::unix::fs::PermissionsExt as _;

    let temporary = path.with_file_name(format!(
        ".{}.tmp.{}",
        path.file_name()
            .map_or_else(|| "fixture".into(), |name| name.to_string_lossy()),
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&temporary, contents).expect("fake executable");
    std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).expect("mode");
    std::fs::rename(&temporary, path).expect("publish fake executable");
    // Some overlay filesystems briefly report ETXTBSY when a just-renamed script is executed
    // under instrumentation. A short settle keeps the fixture deterministic without touching
    // production command execution.
    std::thread::sleep(std::time::Duration::from_millis(10));
}

#[cfg(test)]
mod tests {
    use super::{normalize_markdown, sha256_bytes, write_bytes};

    #[test]
    fn sha256_matches_a_known_vector() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn write_bytes_replaces_a_symlink_without_following_it() {
        let directory =
            std::env::temp_dir().join(format!("zerodeck-write-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("temp");
        let target = directory.join("target");
        let link = directory.join("link");
        std::fs::write(&target, b"original").expect("target");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        write_bytes(&link, b"replacement").expect("write");
        assert_eq!(std::fs::read(&target).expect("target"), b"original");
        assert_eq!(std::fs::read(&link).expect("link"), b"replacement");
        assert!(
            !std::fs::symlink_metadata(&link)
                .expect("metadata")
                .file_type()
                .is_symlink()
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn markdown_normalization_removes_repeated_blank_lines() {
        assert_eq!(
            normalize_markdown("# A\n\n\n\ntext\n\n\n- one\n- two\n"),
            "# A\n\ntext\n\n- one\n- two\n"
        );
    }
}
