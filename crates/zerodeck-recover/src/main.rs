//! Independent recovery entry point.
//!
//! This binary deliberately does not link the controller, the updater library, or the
//! `UpdateState` parser. It understands only the durable recovery journal and the commit marker,
//! so a controller regression cannot make recovery unreadable. It never restores the monotonic
//! trust state because that file is never listed in a journal.

#![forbid(unsafe_code)]

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::Parser;
use serde::Deserialize;

const JOURNAL_FILE: &str = "recovery-journal.json";
const MARKER_FILE: &str = "last-committed";

#[derive(Debug, Parser)]
#[command(
    name = "zerodeck-recover",
    about = "Restore an interrupted ZeroDeck transaction"
)]
struct Cli {
    /// Root-owned update root (`/home/.zerodeck`).
    #[arg(long, default_value = "/home/.zerodeck")]
    root: PathBuf,
    /// Print the plan without restoring files.
    #[arg(long)]
    check: bool,
}

#[derive(Debug, Deserialize)]
struct Journal {
    schema: u32,
    transaction_id: String,
    #[serde(default)]
    backups: Vec<Backup>,
}

#[allow(clippy::struct_field_names)]
#[derive(Debug, Deserialize)]
struct Backup {
    path: PathBuf,
    backup: PathBuf,
    #[serde(default = "default_mode")]
    mode: u32,
    #[serde(default = "default_existed")]
    existed: bool,
    #[serde(default)]
    directory: bool,
}

fn default_existed() -> bool {
    true
}

fn default_mode() -> u32 {
    0o600
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("filesystem error at `{path}`: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("invalid recovery journal: {0}")]
    Invalid(String),
}

fn main() {
    if let Err(error) = run(&Cli::parse()) {
        eprintln!("zerodeck-recover: {error}");
        std::process::exit(1);
    }
}

#[allow(clippy::too_many_lines)]
fn run(cli: &Cli) -> Result<(), Error> {
    // `GenerationStore` canonicalizes the update root, so every journal path is recorded under the
    // canonical path. Recover must canonicalize the same way or a TMPDIR symlink makes an intact
    // backup look like it is outside the root.
    let root = fs::canonicalize(&cli.root).map_err(|source| Error::Io {
        path: cli.root.clone(),
        source,
    })?;
    let journal_path = root.join("state").join(JOURNAL_FILE);
    let bytes = match fs::read(&journal_path) {
        Ok(bytes) => bytes,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            println!("zerodeck-recover: no interrupted transaction");
            return Ok(());
        }
        Err(source) => {
            return Err(Error::Io {
                path: journal_path,
                source,
            });
        }
    };
    let journal: Journal = serde_json::from_slice(&bytes)
        .map_err(|error| Error::Invalid(format!("malformed JSON: {error}")))?;
    if journal.schema != 1 {
        return Err(Error::Invalid(format!(
            "unsupported journal schema {}",
            journal.schema
        )));
    }
    let transaction_id = uuid::Uuid::parse_str(journal.transaction_id.trim())
        .map_err(|_| Error::Invalid("journal transaction id is not a UUID".to_owned()))?;
    if transaction_id.to_string() != journal.transaction_id.trim() {
        return Err(Error::Invalid(
            "journal transaction id is not a canonical UUID".to_owned(),
        ));
    }
    let marker = fs::read_to_string(root.join("state").join(MARKER_FILE))
        .unwrap_or_default()
        .trim()
        .to_owned();
    if marker == transaction_id.to_string() {
        if !cli.check {
            remove_journal(&root, &transaction_id.to_string())?;
        }
        println!(
            "zerodeck-recover: transaction {} is committed; nothing to restore",
            journal.transaction_id
        );
        return Ok(());
    }
    for entry in &journal.backups {
        let canonical_backup = fs::canonicalize(&entry.backup).map_err(|source| Error::Io {
            path: entry.backup.clone(),
            source,
        })?;
        if !canonical_backup.starts_with(&root) || !normalized(&entry.backup) {
            return Err(Error::Invalid(
                "journal backup is outside the update root".to_owned(),
            ));
        }
        if !normalized(&entry.path) {
            return Err(Error::Invalid(
                "journal target is not a normalized absolute path".to_owned(),
            ));
        }
        if cli.check {
            println!("would restore {}", entry.path.display());
            continue;
        }
        if !entry.existed {
            let is_directory = entry.directory
                || fs::symlink_metadata(&entry.path).is_ok_and(|metadata| metadata.is_dir());
            let removed = if is_directory {
                fs::remove_dir_all(&entry.path)
            } else {
                fs::remove_file(&entry.path)
            };
            match removed {
                Ok(()) => {}
                Err(source) if source.kind() == io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(Error::Io {
                        path: entry.path.clone(),
                        source,
                    });
                }
            }
            continue;
        }
        if let Some(parent) = entry.path.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        if entry.directory {
            let _ = fs::remove_dir_all(&entry.path);
            copy_tree(&entry.backup, &entry.path)?;
        } else {
            fs::copy(&entry.backup, &entry.path).map_err(|source| Error::Io {
                path: entry.path.clone(),
                source,
            })?;
            sync_file(&entry.path)?;
        }
        if let Some(parent) = entry.path.parent() {
            fs::File::open(parent)
                .and_then(|directory| directory.sync_all())
                .map_err(|source| Error::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&entry.path, fs::Permissions::from_mode(entry.mode)).map_err(
                |source| Error::Io {
                    path: entry.path.clone(),
                    source,
                },
            )?;
        }
    }
    if !cli.check {
        remove_journal(&root, &transaction_id.to_string())?;
        println!(
            "zerodeck-recover: restored {} file(s) from transaction {}",
            journal.backups.len(),
            transaction_id
        );
    }
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), Error> {
    fs::create_dir_all(to).map_err(|source| Error::Io {
        path: to.to_path_buf(),
        source,
    })?;
    for entry in fs::read_dir(from).map_err(|source| Error::Io {
        path: from.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| Error::Io {
            path: from.to_path_buf(),
            source,
        })?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(|source| Error::Io {
                path: target.clone(),
                source,
            })?;
            sync_file(&target)?;
        }
    }
    fs::File::open(to)
        .and_then(|directory| directory.sync_all())
        .map_err(|source| Error::Io {
            path: to.to_path_buf(),
            source,
        })?;
    Ok(())
}

fn remove_journal(root: &Path, transaction_id: &str) -> Result<(), Error> {
    let path = root.join("state").join(JOURNAL_FILE);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(source) if source.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(Error::Io { path, source }),
    }
    let retained = root.join("state/recovery").join(transaction_id);
    let _ = fs::remove_dir_all(retained);
    fs::File::open(root.join("state"))
        .and_then(|directory| directory.sync_all())
        .map_err(|source| Error::Io {
            path: root.join("state"),
            source,
        })?;
    Ok(())
}

fn normalized(path: &Path) -> bool {
    path.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
}

fn sync_file(path: &Path) -> Result<(), Error> {
    fs::File::open(path)
        .and_then(|file| file.sync_all())
        .map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
}

#[cfg(test)]
mod tests {
    use super::{Cli, JOURNAL_FILE, MARKER_FILE, run};
    use std::fs;
    use std::path::PathBuf;

    struct Temp(PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("zerodeck-recover-{label}-{}", std::process::id()));
            fs::create_dir_all(&path).expect("temp");
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn seed(root: &Temp) -> (PathBuf, PathBuf) {
        let state_dir = root.0.join("state");
        fs::create_dir_all(&state_dir).expect("state");
        let target = state_dir.join("update.json");
        let backup = state_dir.join("backup");
        fs::write(&target, b"new").expect("target");
        fs::write(&backup, b"old").expect("backup");
        let journal = serde_json::json!({
            "schema": 1,
            "transaction_id": "00000000-0000-0000-0000-000000000001",
            "phase": "mutating",
            "created_at": 1,
            "backups": [{
                "path": target,
                "backup": backup,
                "mode": 384
            }]
        });
        fs::write(
            state_dir.join(JOURNAL_FILE),
            serde_json::to_vec(&journal).expect("json"),
        )
        .expect("journal");
        (target, backup)
    }

    #[test]
    fn restores_an_uncommitted_transaction() {
        let root = Temp::new("restore");
        let (target, _) = seed(&root);
        run(&Cli {
            root: root.0.clone(),
            check: false,
        })
        .expect("recover");
        assert_eq!(fs::read(&target).expect("read"), b"old");
        assert!(!root.0.join("state").join(JOURNAL_FILE).exists());
    }

    #[test]
    fn restores_through_a_symlinked_update_root() {
        use std::os::unix::fs::symlink;
        let root = Temp::new("symlink-root");
        let (target, _) = seed(&root);
        let link = root
            .0
            .parent()
            .expect("parent")
            .join(format!("zerodeck-recover-link-{}", uuid::Uuid::new_v4()));
        symlink(&root.0, &link).expect("symlink");
        run(&Cli {
            root: link.clone(),
            check: false,
        })
        .expect("recover through a symlink");
        assert_eq!(fs::read(&target).expect("read"), b"old");
        let _ = fs::remove_file(link);
    }

    #[test]
    fn rejects_transaction_ids_that_are_not_canonical_uuids() {
        for (index, id) in ["..", "/tmp/escape", "a/b", "not-a-uuid"]
            .iter()
            .enumerate()
        {
            let root = Temp::new(&format!("bad-id-{index}"));
            let state_dir = root.0.join("state");
            fs::create_dir_all(&state_dir).expect("state");
            let target = state_dir.join("update.json");
            fs::write(&target, b"new").expect("target");
            let journal = serde_json::json!({
                "schema": 1,
                "transaction_id": id,
                "phase": "mutating",
                "created_at": 1,
                "backups": [{
                    "path": target,
                    "backup": state_dir.join("0.backup"),
                    "mode": 384
                }]
            });
            fs::write(
                state_dir.join(JOURNAL_FILE),
                serde_json::to_vec(&journal).expect("json"),
            )
            .expect("journal");
            assert!(
                run(&Cli {
                    root: root.0.clone(),
                    check: false,
                })
                .is_err(),
                "accepted transaction id {id:?}"
            );
        }
    }

    #[test]
    fn recovery_removes_the_retained_backup_directory() {
        let root = Temp::new("retained");
        let state_dir = root.0.join("state");
        fs::create_dir_all(&state_dir).expect("state");
        let target = state_dir.join("update.json");
        fs::write(&target, b"new").expect("target");
        let retained = state_dir.join("recovery/00000000-0000-0000-0000-000000000002");
        fs::create_dir_all(&retained).expect("retained");
        let backup = retained.join("0.backup");
        fs::write(&backup, b"old").expect("backup");
        let journal = serde_json::json!({
            "schema": 1,
            "transaction_id": "00000000-0000-0000-0000-000000000002",
            "phase": "mutating",
            "created_at": 1,
            "backups": [{
                "path": target,
                "backup": backup,
                "mode": 384
            }]
        });
        fs::write(
            state_dir.join(JOURNAL_FILE),
            serde_json::to_vec(&journal).expect("json"),
        )
        .expect("journal");
        run(&Cli {
            root: root.0.clone(),
            check: false,
        })
        .expect("recover");
        assert_eq!(fs::read(&target).expect("read"), b"old");
        assert!(!retained.exists(), "recovery left its backup directory");
    }

    #[test]
    fn rejects_a_lexically_escaping_backup_path() {
        let root = Temp::new("escape");
        let state_dir = root.0.join("state");
        fs::create_dir_all(&state_dir).expect("state");
        let target = state_dir.join("update.json");
        fs::write(&target, b"new").expect("target");
        let journal = serde_json::json!({
            "schema": 1,
            "transaction_id": "00000000-0000-0000-0000-000000000003",
            "phase": "mutating",
            "created_at": 1,
            "backups": [{
                "path": target,
                "backup": root.0.join("state/../outside"),
                "mode": 384
            }]
        });
        fs::write(
            state_dir.join(JOURNAL_FILE),
            serde_json::to_vec(&journal).expect("json"),
        )
        .expect("journal");
        assert!(
            run(&Cli {
                root: root.0.clone(),
                check: false,
            })
            .is_err()
        );
    }

    #[test]
    fn keeps_a_committed_transaction() {
        let root = Temp::new("committed");
        let (target, _) = seed(&root);
        fs::write(
            root.0.join("state").join(MARKER_FILE),
            b"00000000-0000-0000-0000-000000000001\n",
        )
        .expect("marker");
        run(&Cli {
            root: root.0.clone(),
            check: false,
        })
        .expect("recover");
        assert_eq!(fs::read(&target).expect("read"), b"new");
        assert!(!root.0.join("state").join(JOURNAL_FILE).exists());
    }
}
