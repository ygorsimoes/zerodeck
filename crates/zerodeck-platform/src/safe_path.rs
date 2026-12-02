use std::fs::{self, File, Metadata};
use std::path::{Component, Path, PathBuf};

use crate::PlatformError;

/// A file opened through [`SafePath`], with the metadata of the exact object served.
#[derive(Debug)]
pub struct OpenedPath {
    file: File,
    metadata: Metadata,
    path: PathBuf,
}

impl OpenedPath {
    /// The open file object. Serving it cannot follow a replaced path.
    #[must_use]
    pub fn file(self) -> File {
        self.file
    }

    /// Metadata of the open object.
    #[must_use]
    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// Canonical path used for content-type selection and diagnostics.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Canonicalized single-root directory jail that prevents traversal and symlink escapes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafePath {
    canonical_root: PathBuf,
    #[cfg(unix)]
    root_device: u64,
    #[cfg(unix)]
    root_inode: u64,
}

impl SafePath {
    /// Creates a new [`SafePath`] jail anchored at `root`.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, PlatformError> {
        let root_ref = root.as_ref();
        let canonical_root = fs::canonicalize(root_ref).map_err(|source| PlatformError::Io {
            path: root_ref.to_path_buf(),
            source,
        })?;
        #[cfg(unix)]
        let metadata = fs::metadata(&canonical_root).map_err(|source| PlatformError::Io {
            path: canonical_root.clone(),
            source,
        })?;
        #[cfg(unix)]
        let (root_device, root_inode) = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        Ok(Self {
            canonical_root,
            #[cfg(unix)]
            root_device,
            #[cfg(unix)]
            root_inode,
        })
    }

    /// Returns the canonicalized root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.canonical_root
    }

    /// Resolves `relative` inside this jail, rejecting traversal, absolute paths, and escaping symlinks.
    pub fn resolve(&self, relative: impl AsRef<Path>) -> Result<PathBuf, PlatformError> {
        let rel = relative.as_ref();
        for component in rel.components() {
            match component {
                Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                    return Err(PlatformError::PathEscape {
                        candidate: rel.to_path_buf(),
                        root: self.canonical_root.clone(),
                    });
                }
                Component::CurDir | Component::Normal(_) => {}
            }
        }

        let joined = self.canonical_root.join(rel);
        let canonical = fs::canonicalize(&joined).map_err(|source| PlatformError::Io {
            path: joined,
            source,
        })?;

        if !canonical.starts_with(&self.canonical_root) {
            return Err(PlatformError::PathEscape {
                candidate: canonical,
                root: self.canonical_root.clone(),
            });
        }

        Ok(canonical)
    }

    /// Opens `relative` inside this jail and returns the exact object that was validated.
    ///
    /// On Unix every component is opened with `O_NOFOLLOW` relative to the previous directory
    /// descriptor, so replacing a validated path with a symlink cannot redirect the open. The root
    /// descriptor is checked against the device/inode recorded at construction.
    ///
    /// # Errors
    /// Returns [`PlatformError::PathEscape`] for traversal or a symlink component, and
    /// [`PlatformError::Io`] for a missing file or another filesystem error.
    pub fn open(&self, relative: impl AsRef<Path>) -> Result<OpenedPath, PlatformError> {
        let rel = relative.as_ref();
        let mut names = Vec::new();
        for component in rel.components() {
            match component {
                Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                    return Err(PlatformError::PathEscape {
                        candidate: rel.to_path_buf(),
                        root: self.canonical_root.clone(),
                    });
                }
                Component::CurDir => {}
                Component::Normal(name) => names.push(name.to_owned()),
            }
        }
        if names.is_empty() {
            return Err(PlatformError::Io {
                path: self.canonical_root.clone(),
                source: std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "a file path inside the jail is required",
                ),
            });
        }

        #[cfg(unix)]
        {
            self.open_unix(&names)
        }
        #[cfg(not(unix))]
        {
            let path = self.resolve(rel)?;
            let file = File::open(&path).map_err(|source| PlatformError::Io {
                path: path.clone(),
                source,
            })?;
            let metadata = file.metadata().map_err(|source| PlatformError::Io {
                path: path.clone(),
                source,
            })?;
            Ok(OpenedPath {
                file,
                metadata,
                path,
            })
        }
    }

    #[cfg(unix)]
    fn open_unix(&self, names: &[std::ffi::OsString]) -> Result<OpenedPath, PlatformError> {
        use rustix::fs::{Mode, OFlags, fstat, open, openat};

        let map_err = |path: PathBuf, err: rustix::io::Errno| {
            // A broken symlink is a missing file, not an escape attempt. The follow-up stat only
            // classifies the error; it never selects the bytes served.
            if err == rustix::io::Errno::LOOP
                && let Err(source) = fs::metadata(&path)
                && source.kind() == std::io::ErrorKind::NotFound
            {
                return PlatformError::Io { path, source };
            }
            if matches!(err, rustix::io::Errno::LOOP | rustix::io::Errno::NOTDIR) {
                PlatformError::PathEscape {
                    candidate: path,
                    root: self.canonical_root.clone(),
                }
            } else {
                PlatformError::Io {
                    path,
                    source: std::io::Error::from(err),
                }
            }
        };

        let root = open(
            &self.canonical_root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|err| map_err(self.canonical_root.clone(), err))?;
        let stat = fstat(&root).map_err(|err| {
            map_err(
                self.canonical_root.clone(),
                rustix::io::Errno::from_raw_os_error(err.raw_os_error()),
            )
        })?;
        if stat_device(&stat) != self.root_device || stat.st_ino != self.root_inode {
            return Err(PlatformError::PathEscape {
                candidate: self.canonical_root.clone(),
                root: self.canonical_root.clone(),
            });
        }

        let mut directory = root;
        let mut path = self.canonical_root.clone();
        for (index, name) in names.iter().enumerate() {
            path.push(name);
            let last = index + 1 == names.len();
            let flags = if last {
                // `NONBLOCK` keeps a FIFO or device from pinning a runtime thread before the
                // regular-file check below rejects it.
                OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK
            } else {
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
            };
            let opened = openat(&directory, name, flags, Mode::empty())
                .map_err(|err| map_err(path.clone(), err))?;
            if last {
                let file = File::from(opened);
                let metadata = file.metadata().map_err(|source| PlatformError::Io {
                    path: path.clone(),
                    source,
                })?;
                if !metadata.is_file() {
                    return Err(PlatformError::Io {
                        path,
                        source: std::io::Error::new(
                            std::io::ErrorKind::NotFound,
                            "path is not a regular file",
                        ),
                    });
                }
                return Ok(OpenedPath {
                    file,
                    metadata,
                    path,
                });
            }
            directory = opened;
        }
        Err(PlatformError::Io {
            path,
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "a file path inside the jail is required",
            ),
        })
    }
}

#[cfg(unix)]
fn stat_device(stat: &rustix::fs::Stat) -> u64 {
    // macOS exposes `st_dev` as `i32`; Linux exposes it as `u64`. Keep the conversion explicit
    // only where it is needed so clippy stays clean on both targets.
    #[cfg(target_os = "macos")]
    {
        u64::try_from(stat.st_dev).unwrap_or(u64::MAX)
    }
    #[cfg(not(target_os = "macos"))]
    {
        stat.st_dev
    }
}

/// Multi-root canonical path jail (e.g. for `filepicker` browsing across `$HOME` and `/run/media`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafePathSet {
    roots: Vec<PathBuf>,
}

impl SafePathSet {
    /// Creates a [`SafePathSet`] requiring all provided roots to exist and canonicalize.
    pub fn new(roots: Vec<PathBuf>) -> Result<Self, PlatformError> {
        if roots.is_empty() {
            return Err(PlatformError::EmptyRootSet);
        }
        let mut canonical_roots = Vec::with_capacity(roots.len());
        for root in roots {
            let canonical = fs::canonicalize(&root)
                .map_err(|source| PlatformError::Io { path: root, source })?;
            canonical_roots.push(canonical);
        }
        Ok(Self {
            roots: canonical_roots,
        })
    }

    /// Creates a [`SafePathSet`] from whichever configured roots currently exist on disk.
    pub fn from_existing(roots: Vec<PathBuf>) -> Result<Self, PlatformError> {
        let canonical_roots: Vec<PathBuf> = roots
            .into_iter()
            .filter_map(|root| fs::canonicalize(root).ok())
            .collect();
        if canonical_roots.is_empty() {
            return Err(PlatformError::EmptyRootSet);
        }
        Ok(Self {
            roots: canonical_roots,
        })
    }

    /// Resolves an arbitrary candidate path and verifies it falls inside at least one allowed root.
    pub fn resolve(&self, candidate: impl AsRef<Path>) -> Result<PathBuf, PlatformError> {
        let cand_ref = candidate.as_ref();
        let canonical = fs::canonicalize(cand_ref).map_err(|source| PlatformError::Io {
            path: cand_ref.to_path_buf(),
            source,
        })?;

        if self.roots.iter().any(|root| canonical.starts_with(root)) {
            Ok(canonical)
        } else {
            Err(PlatformError::PathOutsideRoots {
                candidate: canonical,
                roots: self.roots.clone(),
            })
        }
    }
}
