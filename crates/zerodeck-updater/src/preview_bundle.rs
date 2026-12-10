//! Importable preview bundles produced by the trusted approval workflow.
//!
//! A bundle is verified as one unit before any file is copied: signed descriptor, detached
//! signature, exactly one payload archive and the qualification evidence. Import never stages,
//! extracts or activates; it only records immutable bytes for a later explicit install.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zerodeck_platform::atomic_write_mode;

use crate::preview::{PreviewDescriptor, verify_preview_archive, verify_preview_files};
use crate::state::UpdateState;
use crate::{GenerationId, UpdateError};

/// Schema of a stored import record.
pub const PREVIEW_RECORD_SCHEMA: u32 = 1;
const DESCRIPTOR: &str = "descriptor.json";
const SIGNATURE: &str = "descriptor.json.sig";
const QUALIFICATION: &str = "qualification.json";
/// Qualification evidence is small JSON; bound it before reading it as root.
const MAX_QUALIFICATION_BYTES: u64 = 1024 * 1024;

/// One verified, imported preview bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPreviewBundle {
    pub descriptor: PreviewDescriptor,
    pub archive: PathBuf,
    pub qualification: serde_json::Value,
}

/// Durable record under `<root>/previews/<pr>/<digest>/record.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewRecord {
    pub schema: u32,
    pub pr: u64,
    pub run_id: u64,
    pub run_attempt: u32,
    pub tested_sha: String,
    pub digest: GenerationId,
    pub imported_at: u64,
    /// Paths relative to the record's bundle directory.
    pub descriptor: String,
    pub signature: String,
    pub archive: String,
}

/// Verifies a bundle directory without copying anything.
///
/// # Errors
///
/// Fails closed when a required file is absent or is not a regular file, when the archive is not
/// exactly the signed size/digest, when the signature or descriptor is invalid, or when the
/// qualification evidence names another run/attempt.
pub fn verify_preview_bundle(
    directory: &Path,
    keys: &Path,
    now: u64,
) -> Result<VerifiedPreviewBundle, UpdateError> {
    require_regular(&directory.join(DESCRIPTOR))?;
    require_regular(&directory.join(SIGNATURE))?;
    let qualification_path = directory.join(QUALIFICATION);
    require_regular(&qualification_path)?;
    let qualification_size = fs::metadata(&qualification_path)
        .map_err(|source| UpdateError::Io {
            path: qualification_path.clone(),
            source,
        })?
        .len();
    if qualification_size > MAX_QUALIFICATION_BYTES {
        return Err(rejected(
            "qualification evidence is larger than the accepted maximum".to_owned(),
        ));
    }
    let descriptor = verify_preview_files(
        &directory.join(DESCRIPTOR),
        &directory.join(SIGNATURE),
        keys,
        now,
    )?;
    let archive = find_archive(directory)?;
    verify_preview_archive(&archive, &descriptor)?;
    let raw = fs::read(&qualification_path).map_err(|source| UpdateError::Io {
        path: qualification_path.clone(),
        source,
    })?;
    let qualification: serde_json::Value = serde_json::from_slice(&raw)
        .map_err(|error| rejected(format!("malformed qualification evidence: {error}")))?;
    let bound = descriptor.qualification.as_ref().ok_or_else(|| {
        rejected("the signed descriptor does not bind qualification.json".to_owned())
    })?;
    if bound.size != qualification_size || bound.digest != crate::util_sha256(&raw) {
        return Err(rejected(
            "qualification.json does not match the signed descriptor".to_owned(),
        ));
    }
    let names_signed_bytes = qualification["run_id"].as_u64() == Some(descriptor.run_id)
        && qualification["run_attempt"].as_u64() == Some(u64::from(descriptor.run_attempt))
        && qualification["tested_sha"].as_str() == Some(descriptor.tested_sha.as_str())
        && qualification["artifact_id"].as_u64() == Some(descriptor.artifact_id)
        && qualification["digest"].as_str() == Some(descriptor.digest.as_str())
        && qualification["size"].as_u64() == Some(descriptor.size);
    let required_jobs = ["rust", "deny", "python", "frontend", "docker"];
    let completed_jobs = qualification["jobs"].as_array().is_some_and(|jobs| {
        let names: Vec<&str> = jobs.iter().filter_map(serde_json::Value::as_str).collect();
        names.len() == required_jobs.len() && required_jobs.iter().all(|job| names.contains(job))
    });
    let supported_suite = qualification["suite"].as_str() == Some("ci-v1");
    if !names_signed_bytes || !completed_jobs || !supported_suite {
        return Err(rejected(
            "qualification evidence does not name the signed run, bytes and completed jobs"
                .to_owned(),
        ));
    }
    Ok(VerifiedPreviewBundle {
        descriptor,
        archive,
        qualification,
    })
}

fn require_regular(path: &Path) -> Result<(), UpdateError> {
    let metadata = fs::symlink_metadata(path).map_err(|source| UpdateError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(rejected(format!(
            "preview bundle entry is not a regular file: {}",
            path.display()
        )));
    }
    Ok(())
}

fn find_archive(directory: &Path) -> Result<PathBuf, UpdateError> {
    let payload = directory.join("payload");
    let metadata = fs::symlink_metadata(&payload).map_err(|source| UpdateError::Io {
        path: payload.clone(),
        source,
    })?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(rejected(
            "the preview bundle payload is not a plain directory".to_owned(),
        ));
    }
    let entries = fs::read_dir(&payload).map_err(|source| UpdateError::Io {
        path: payload.clone(),
        source,
    })?;
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: payload.clone(),
            source,
        })?;
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "gz")
            && path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(".tar.gz"))
        {
            require_regular(&path)?;
            found.push(path);
        }
    }
    if found.len() != 1 {
        return Err(rejected(format!(
            "a preview bundle must contain exactly one payload archive, found {}",
            found.len()
        )));
    }
    Ok(found.remove(0))
}

/// Imports a verified bundle under `<root>/previews/<pr>/<digest>/`.
///
/// # Errors
///
/// Fails when verification fails, `--yes` was not given, or the copy cannot be completed. A
/// partial copy is removed before returning the error.
pub fn import_preview_bundle(
    root: &Path,
    directory: &Path,
    keys: &Path,
    now: u64,
    yes: bool,
) -> Result<PreviewRecord, UpdateError> {
    if !yes {
        return Err(rejected(
            "refusing to import a preview bundle without --yes; verify the plan first".to_owned(),
        ));
    }
    let bundle = verify_preview_bundle(directory, keys, now)?;
    let descriptor = &bundle.descriptor;
    let target = root
        .join("previews")
        .join(descriptor.pr.to_string())
        .join(&descriptor.digest);
    if target.exists() {
        return read_record(&target);
    }
    let staging = root
        .join("previews")
        .join(descriptor.pr.to_string())
        .join(format!(
            ".{}.import-{}",
            descriptor.digest,
            std::process::id()
        ));
    if staging.exists() {
        fs::remove_dir_all(&staging).map_err(|source| UpdateError::Io {
            path: staging.clone(),
            source,
        })?;
    }
    fs::create_dir_all(staging.join("payload")).map_err(|source| UpdateError::Io {
        path: staging.clone(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o700)).map_err(|source| {
            UpdateError::Io {
                path: staging.clone(),
                source,
            }
        })?;
    }
    let result = (|| {
        copy_file(&directory.join(DESCRIPTOR), &staging.join(DESCRIPTOR))?;
        copy_file(&directory.join(SIGNATURE), &staging.join(SIGNATURE))?;
        copy_file(&directory.join(QUALIFICATION), &staging.join(QUALIFICATION))?;
        let archive_name = bundle
            .archive
            .file_name()
            .expect("verified archive has a file name");
        copy_file(&bundle.archive, &staging.join("payload").join(archive_name))?;
        let record = PreviewRecord {
            schema: PREVIEW_RECORD_SCHEMA,
            pr: descriptor.pr,
            run_id: descriptor.run_id,
            run_attempt: descriptor.run_attempt,
            tested_sha: descriptor.tested_sha.clone(),
            digest: GenerationId::new(&descriptor.digest)?,
            imported_at: now,
            descriptor: DESCRIPTOR.to_owned(),
            signature: SIGNATURE.to_owned(),
            archive: format!("payload/{}", archive_name.to_string_lossy()),
        };
        let mut bytes = serde_json::to_vec_pretty(&record)?;
        bytes.push(b'\n');
        atomic_write_mode(&staging.join("record.json"), &bytes, 0o600)?;
        // Prove the copied bytes still verify in their published layout, and that they are the
        // exact bundle whose identity was verified above. A source directory swapped between the
        // first verification and the copy must not be recorded under the old identity.
        let staged = verify_preview_bundle(&staging, keys, now)?;
        if &staged.descriptor != descriptor {
            return Err(rejected(
                "the preview bundle changed while it was being imported".to_owned(),
            ));
        }
        Ok::<_, UpdateError>(record)
    })();
    match result {
        Ok(record) => {
            let _ = record;
            match fs::rename(&staging, &target) {
                Ok(()) => read_record(&target),
                // A concurrent import of the same immutable digest won the race; its copy is
                // byte-identical because the digest and signature are fixed.
                Err(_) if target.exists() => {
                    let _ = fs::remove_dir_all(&staging);
                    read_record(&target)
                }
                Err(source) => Err(UpdateError::Io {
                    path: target.clone(),
                    source,
                }),
            }
        }
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            Err(error)
        }
    }
}

/// Reads one imported record from its bundle directory.
///
/// # Errors
///
/// Fails on I/O, malformed JSON or an unknown schema.
pub fn read_record(bundle: &Path) -> Result<PreviewRecord, UpdateError> {
    let path = bundle.join("record.json");
    let raw = fs::read(&path).map_err(|source| UpdateError::Io {
        path: path.clone(),
        source,
    })?;
    let record: PreviewRecord = serde_json::from_slice(&raw)?;
    if record.schema != PREVIEW_RECORD_SCHEMA {
        return Err(UpdateError::UnsupportedSchema(record.schema));
    }
    validate_record_paths(&record)?;
    Ok(record)
}

/// A stored record is data from an earlier run; never let it name a path outside the bundle.
fn validate_record_paths(record: &PreviewRecord) -> Result<(), UpdateError> {
    use std::path::Component;

    if record.descriptor != DESCRIPTOR || record.signature != SIGNATURE {
        return Err(rejected(
            "the preview record names unexpected descriptor files".to_owned(),
        ));
    }
    let mut parts = Path::new(&record.archive).components();
    let payload = parts.next();
    let name = parts.next();
    let extra = parts.next();
    let inside_payload = matches!(payload, Some(Component::Normal(part)) if part == "payload")
        && matches!(name, Some(Component::Normal(_)))
        && extra.is_none();
    if !inside_payload || !record.archive.ends_with(".tar.gz") {
        return Err(rejected(
            "the preview record names an archive outside payload/".to_owned(),
        ));
    }
    Ok(())
}

/// Lists imported records, optionally filtered by PR.
///
/// # Errors
///
/// Fails on I/O or a malformed record.
pub fn list_previews(
    root: &Path,
    pr: Option<u64>,
) -> Result<Vec<(PreviewRecord, PathBuf)>, UpdateError> {
    let previews = root.join("previews");
    let entries = match fs::read_dir(&previews) {
        Ok(entries) => entries,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(UpdateError::Io {
                path: previews,
                source,
            });
        }
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| UpdateError::Io {
            path: previews.clone(),
            source,
        })?;
        if !entry.path().is_dir() {
            continue;
        }
        let Some(entry_pr) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u64>().ok())
        else {
            continue;
        };
        if pr.is_some_and(|wanted| wanted != entry_pr) {
            continue;
        }
        let digests = fs::read_dir(entry.path()).map_err(|source| UpdateError::Io {
            path: entry.path(),
            source,
        })?;
        for digest in digests {
            let digest = digest.map_err(|source| UpdateError::Io {
                path: entry.path(),
                source,
            })?;
            let path = digest.path();
            if path.join("record.json").is_file() {
                records.push((read_record(&path)?, path));
            }
        }
    }
    records.sort_by_key(|(record, _)| (record.pr, record.digest.to_string()));
    Ok(records)
}

/// Removes one inactive imported preview.
///
/// # Errors
///
/// Refuses to remove the active preview or either generation it can return to.
pub fn remove_preview(
    root: &Path,
    pr: u64,
    digest: &GenerationId,
    state: &UpdateState,
) -> Result<(), UpdateError> {
    if is_protected(digest, state) {
        return Err(rejected(
            "the selected preview is active or retained as a return anchor".to_owned(),
        ));
    }
    let directory = root
        .join("previews")
        .join(pr.to_string())
        .join(digest.as_str());
    match fs::remove_dir_all(&directory) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Err(rejected(
            "no imported preview matches that PR and digest".to_owned(),
        )),
        Err(source) => Err(UpdateError::Io {
            path: directory,
            source,
        }),
    }
}

/// Keeps at most `keep` inactive imported previews, oldest first.
///
/// # Errors
///
/// Fails on an I/O error while removing an old record. Active and return-anchor previews are never
/// removed, so the limit can be exceeded when every record is protected.
pub fn prune_previews(root: &Path, state: &UpdateState, keep: usize) -> Result<usize, UpdateError> {
    let mut records = list_previews(root, None)?;
    records.sort_by_key(|(record, _)| record.imported_at);
    let mut removed = 0;
    while records.len() > keep {
        let (record, directory) = records.remove(0);
        if is_protected(&record.digest, state) {
            continue;
        }
        match fs::remove_dir_all(&directory) {
            Ok(()) => removed += 1,
            Err(source) => {
                return Err(UpdateError::Io {
                    path: directory,
                    source,
                });
            }
        }
    }
    Ok(removed)
}

fn is_protected(digest: &GenerationId, state: &UpdateState) -> bool {
    state.preview.as_ref().is_some_and(|session| {
        &session.digest == digest
            || session
                .anchor
                .as_ref()
                .is_some_and(|anchor| &anchor.generation == digest)
            || session.previous_preview.as_ref() == Some(digest)
    })
}

/// Resolves an exact imported record.
///
/// # Errors
///
/// Fails when no record matches every supplied identity field.
pub fn resolve_record(
    root: &Path,
    pr: u64,
    run_id: u64,
    run_attempt: u32,
    tested_sha: &str,
) -> Result<(PreviewRecord, PathBuf), UpdateError> {
    list_previews(root, Some(pr))?
        .into_iter()
        .find(|(record, _)| {
            record.run_id == run_id
                && record.run_attempt == run_attempt
                && record.tested_sha == tested_sha
        })
        .ok_or_else(|| {
            rejected("no imported preview matches that PR, run, attempt and SHA".to_owned())
        })
}

fn copy_file(from: &Path, to: &Path) -> Result<(), UpdateError> {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|source| UpdateError::Io {
            path: to.to_path_buf(),
            source,
        })
}

fn rejected(reason: impl Into<String>) -> UpdateError {
    UpdateError::PreviewRejected(reason.into())
}

#[cfg(test)]
mod tests {
    use super::{
        import_preview_bundle, list_previews, read_record, remove_preview, resolve_record,
        verify_preview_bundle,
    };
    use crate::{PreviewAsset, PreviewDescriptor, PreviewScope, PreviewSession, UpdateState};
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::Digest as _;
    use std::fs;
    use std::path::{Path, PathBuf};

    struct Temp(PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("zerodeck-bundle-{label}-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("temp");
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn bundle(directory: &Path, payload: &[u8]) -> (PathBuf, PathBuf) {
        let key = SigningKey::from_bytes(&[9_u8; 32]);
        let qualification = serde_json::json!({
            "schema": 1,
            "run_id": 987_654,
            "run_attempt": 1,
            "tested_sha": "b".repeat(40),
            "artifact_id": 42,
            "digest": hex::encode(sha2::Sha256::digest(payload)),
            "size": payload.len(),
            "suite": "ci-v1",
            "jobs": ["rust", "deny", "python", "frontend", "docker"],
        });
        let qualification_bytes = serde_json::to_vec(&qualification).expect("qualification json");
        let descriptor = PreviewDescriptor {
            schema: 1,
            pr: 123,
            head_sha: "a".repeat(40),
            tested_sha: "b".repeat(40),
            base_sha: "c".repeat(40),
            run_id: 987_654,
            run_attempt: 1,
            artifact_id: 42,
            scope: PreviewScope::Managed,
            version: "0.1.4".to_owned(),
            build_id: "ci-1-test".to_owned(),
            digest: hex::encode(sha2::Sha256::digest(payload)),
            size: payload.len() as u64,
            assets: None,
            qualification: Some(PreviewAsset {
                name: "qualification.json".to_owned(),
                digest: hex::encode(sha2::Sha256::digest(&qualification_bytes)),
                size: qualification_bytes.len() as u64,
            }),
            expires: 4_000_000_000,
        };
        let document = serde_json::to_vec_pretty(&descriptor).expect("descriptor");
        fs::write(directory.join("descriptor.json"), &document).expect("descriptor file");
        let signature = key.sign(&document);
        fs::write(
            directory.join("descriptor.json.sig"),
            hex::encode(signature.to_bytes()),
        )
        .expect("signature");
        fs::create_dir_all(directory.join("payload")).expect("payload");
        fs::write(directory.join("payload/zerodeck.managed.tar.gz"), payload).expect("archive");
        fs::write(directory.join("qualification.json"), &qualification_bytes)
            .expect("qualification");
        let keys = directory.join("keys.json");
        fs::write(
            &keys,
            serde_json::json!({"keys": [hex::encode(key.verifying_key().to_bytes())]}).to_string(),
        )
        .expect("keys");
        (keys, directory.to_path_buf())
    }

    #[test]
    fn rejects_a_symlinked_payload_directory() {
        use std::os::unix::fs::symlink;

        let source = Temp::new("symlink-payload");
        let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
        let outside = Temp::new("outside-payload");
        fs::write(outside.0.join("zerodeck.managed.tar.gz"), b"archive bytes")
            .expect("outside archive");
        fs::remove_dir_all(bundle_dir.join("payload")).expect("remove payload");
        symlink(&outside.0, bundle_dir.join("payload")).expect("symlink payload");

        assert!(
            verify_preview_bundle(&bundle_dir, &keys, 1_700_000_000).is_err(),
            "a payload directory that is a symlink must be rejected before it is read"
        );
    }

    #[test]
    fn rejects_record_paths_that_escape_the_bundle() {
        for (label, field, value) in [
            ("descriptor", "descriptor", "../../etc/passwd"),
            ("archive", "archive", "/etc/shadow"),
        ] {
            let root = Temp::new(&format!("record-escape-{label}"));
            let directory = root.0.join("previews/123/abc");
            fs::create_dir_all(&directory).expect("bundle dir");
            let record = serde_json::json!({
                "schema": 1,
                "pr": 123,
                "run_id": 1,
                "run_attempt": 1,
                "tested_sha": "b".repeat(40),
                "digest": "a".repeat(64),
                "imported_at": 1,
                "descriptor": "descriptor.json",
                "signature": "descriptor.json.sig",
                "archive": "payload/zerodeck.managed.tar.gz",
            });
            let mut record = record;
            record[field] = serde_json::json!(value);
            fs::write(
                directory.join("record.json"),
                serde_json::to_vec(&record).expect("record"),
            )
            .expect("record file");

            assert!(
                read_record(&directory).is_err(),
                "a stored {field} outside the bundle must be rejected"
            );
        }
    }

    #[test]
    fn imports_and_lists_a_verified_bundle() {
        let root = Temp::new("root");
        let source = Temp::new("source");
        let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
        let verified = verify_preview_bundle(&bundle_dir, &keys, 1_700_000_000).expect("verify");
        assert_eq!(verified.descriptor.pr, 123);
        let record = import_preview_bundle(&root.0, &bundle_dir, &keys, 1_700_000_000, true)
            .expect("import");
        assert_eq!(record.pr, 123);
        let listed = list_previews(&root.0, Some(123)).expect("list");
        assert_eq!(listed.len(), 1);
        let (resolved, directory) = resolve_record(
            &root.0,
            123,
            record.run_id,
            record.run_attempt,
            &record.tested_sha,
        )
        .expect("resolve");
        assert_eq!(resolved, record);
        // The stored copy, not the source directory, must verify on its own.
        verify_preview_bundle(&directory, &keys, 1_700_000_000).expect("stored bundle verifies");
        let keys_copy = root.0.join("keys.json");
        fs::copy(&keys, &keys_copy).expect("copy keys");
        fs::remove_dir_all(&source.0).expect("remove source");
        verify_preview_bundle(&directory, &keys_copy, 1_700_000_000)
            .expect("stored bundle verifies without the source");
    }

    #[test]
    fn rejects_a_mismatched_qualification_run() {
        let source = Temp::new("mismatch");
        let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
        fs::write(
            bundle_dir.join("qualification.json"),
            r#"{"run_id":1,"run_attempt":1}"#,
        )
        .expect("qualification");
        assert!(verify_preview_bundle(&bundle_dir, &keys, 1_700_000_000).is_err());
    }

    #[test]
    fn rejects_tampered_qualification_bytes() {
        let source = Temp::new("qualification-tamper");
        let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
        let path = bundle_dir.join("qualification.json");
        let mut raw = fs::read(&path).expect("qualification");
        raw.push(b' ');
        fs::write(&path, raw).expect("qualification");
        assert!(verify_preview_bundle(&bundle_dir, &keys, 1_700_000_000).is_err());
    }

    #[test]
    fn rejects_qualification_that_does_not_name_the_signed_bytes() {
        for (label, field, value) in [
            ("digest", "digest", serde_json::json!("f".repeat(64))),
            ("artifact", "artifact_id", serde_json::json!(999)),
            ("sha", "tested_sha", serde_json::json!("c".repeat(40))),
        ] {
            let source = Temp::new(&format!("qualification-{label}"));
            let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
            let raw = fs::read(bundle_dir.join("qualification.json")).expect("qualification");
            let mut document: serde_json::Value = serde_json::from_slice(&raw).expect("json");
            document[field] = value;
            fs::write(
                bundle_dir.join("qualification.json"),
                serde_json::to_vec(&document).expect("json"),
            )
            .expect("qualification");
            assert!(
                verify_preview_bundle(&bundle_dir, &keys, 1_700_000_000).is_err(),
                "a qualification with a wrong {field} must be rejected"
            );
        }
    }

    #[test]
    fn removes_only_inactive_imported_previews() {
        let root = Temp::new("remove-root");
        let source = Temp::new("remove-source");
        let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
        let record = import_preview_bundle(&root.0, &bundle_dir, &keys, 1_700_000_000, true)
            .expect("import");

        let active = UpdateState {
            preview: Some(PreviewSession {
                schema: crate::PREVIEW_SESSION_SCHEMA,
                pr: record.pr,
                tested_sha: record.tested_sha.clone(),
                scope: PreviewScope::Managed,
                version: "0.1.4".to_owned(),
                build_id: "build".to_owned(),
                digest: record.digest.clone(),
                assets: None,
                anchor: None,
                anchor_host: None,
                anchor_host_backup: None,
                previous_preview: None,
                entered_at: 1,
                expires: u64::MAX,
            }),
            ..UpdateState::new()
        };
        assert!(
            remove_preview(&root.0, record.pr, &record.digest, &active).is_err(),
            "an active preview must not be removed"
        );
        remove_preview(&root.0, record.pr, &record.digest, &UpdateState::new())
            .expect("remove inactive");
        assert_eq!(list_previews(&root.0, None).expect("list").len(), 0);
    }

    #[test]
    fn rejects_a_tampered_archive_and_import_without_confirmation() {
        let root = Temp::new("tampered-root");
        let source = Temp::new("tampered");
        let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
        fs::write(
            bundle_dir.join("payload/zerodeck.managed.tar.gz"),
            b"tampered",
        )
        .expect("tamper");
        assert!(verify_preview_bundle(&bundle_dir, &keys, 1_700_000_000).is_err());

        let source = Temp::new("confirm");
        let (keys, bundle_dir) = bundle(&source.0, b"archive bytes");
        assert!(import_preview_bundle(&root.0, &bundle_dir, &keys, 1_700_000_000, false).is_err());
    }
}
