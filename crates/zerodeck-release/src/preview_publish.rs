//! Manual preview publisher: immutable release, signed descriptor and monotonic index.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::Error;
use crate::github::Gh;
use crate::preview::{
    DescriptorInput, PreviewIndex, index_entry, upsert_entry, verify_descriptor_with_key,
    verify_index_with_key, write_signed_index,
};
use crate::util::{read_json, sha256_file, write_json};
use zerodeck_protocol::PreviewScope;

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Inputs for `preview prepare`.
#[derive(Debug, Clone)]
pub struct PreviewPrepareOptions {
    pub input: PathBuf,
    pub key: PathBuf,
    pub output: PathBuf,
}

/// Output of `preview prepare`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewPrepareOutcome {
    pub descriptor: PathBuf,
    pub signature: PathBuf,
    pub tag: String,
}

/// Inputs for `preview publish`.
#[derive(Debug, Clone)]
pub struct PreviewPublishOptions {
    pub tag: String,
    pub release_id: Option<u64>,
    pub descriptor: PathBuf,
    pub signature: PathBuf,
    pub assets: Vec<PathBuf>,
    pub index: Option<PathBuf>,
    pub key: PathBuf,
    pub output_index: PathBuf,
    pub sequence: u64,
    pub expires: u64,
}

/// Result of publishing an immutable preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewPublishOutcome {
    pub tag: String,
    pub release_id: u64,
    pub index_changed: bool,
}

/// Builds and signs a descriptor from a JSON input.
pub fn prepare(options: &PreviewPrepareOptions) -> Result<PreviewPrepareOutcome, Error> {
    let input: DescriptorInput = read_json(&options.input)?;
    let descriptor = input.descriptor()?;
    write_json(&options.output, &descriptor)?;
    let signature = crate::channel::sign_document(&options.output, &options.key)?;
    let tag = format!(
        "preview-pr-{}-run-{}-attempt-{}",
        descriptor.pr, descriptor.run_id, descriptor.run_attempt
    );
    Ok(PreviewPrepareOutcome {
        descriptor: options.output.clone(),
        signature,
        tag,
    })
}

/// Revokes one `pr/digest` entry after verifying the existing signed index.
pub fn revoke(
    index: &Path,
    pr: u64,
    digest: &str,
    key: &Path,
    output: &Path,
    sequence: u64,
) -> Result<bool, Error> {
    let mut next = verify_index_with_key(index, key)?;
    let revocation = format!("{pr}/{digest}");
    if next.revocations.contains(&revocation) {
        return Ok(false);
    }
    next.revocations.push(revocation);
    next.sequence = next.sequence.saturating_add(1).max(sequence);
    write_signed_index(&next, key, output)?;
    Ok(true)
}

/// Creates/reuses the immutable preview release, uploads its assets and then writes the signed index.
///
/// The index is written last. A failure before that point leaves the release unpublished from the
/// index and therefore not selectable by clients.
#[allow(clippy::too_many_lines)]
pub fn publish(gh: &Gh, options: &PreviewPublishOptions) -> Result<PreviewPublishOutcome, Error> {
    let tag_pattern = regex::Regex::new(r"^preview-pr-[0-9]+-run-[0-9]+-attempt-[0-9]+$")
        .expect("preview tag regex");
    if !tag_pattern.is_match(&options.tag) {
        return Err(Error::Preview(format!(
            "invalid preview tag: {}",
            options.tag
        )));
    }
    let parsed = verify_descriptor_with_key(
        &options.descriptor,
        &options.signature,
        &options.key,
        now_seconds(),
    )?;
    let expected_tag = format!(
        "preview-pr-{}-run-{}-attempt-{}",
        parsed.pr, parsed.run_id, parsed.run_attempt
    );
    if expected_tag != options.tag {
        return Err(Error::Preview(format!(
            "descriptor names tag {expected_tag}, not {}",
            options.tag
        )));
    }
    verify_descriptor_assets(&parsed, &options.assets)?;
    let pr = parsed.pr;
    let tested_sha = parsed.tested_sha.clone();
    let scope = parsed.scope.as_str();
    let expires = parsed.expires.max(options.expires);
    let mut files = vec![options.descriptor.clone(), options.signature.clone()];
    files.extend(options.assets.iter().cloned());
    let mut release = match options.release_id {
        Some(id) => gh
            .release(id)?
            .ok_or_else(|| Error::Preview(format!("release {id} not found")))?,
        None => {
            if let Some(release) = gh.release_by_tag(&options.tag)? {
                release
            } else {
                let payload = serde_json::json!({
                    "tag_name": options.tag,
                    "target_commitish": tested_sha,
                    "name": options.tag,
                    "body": format!("ZeroDeck preview for PR #{pr} ({scope} scope)."),
                    "draft": true,
                    "prerelease": true,
                });
                let created = gh.create_release(&payload)?;
                let id = created
                    .get("id")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| Error::Preview("draft creation returned no id".to_owned()))?;
                gh.release(id)?
                    .ok_or_else(|| Error::Preview("created release disappeared".to_owned()))?
            }
        }
    };
    if release.tag_name != options.tag {
        return Err(Error::Preview(format!(
            "release {} has tag {}, expected {}",
            release.id, release.tag_name, options.tag
        )));
    }
    if !release.draft && (!release.immutable || !release.prerelease) {
        return Err(Error::Preview(
            "published preview is not an immutable prerelease".to_owned(),
        ));
    }
    for file in &files {
        let name = file
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        if let Some(asset) = release.asset(&name) {
            let expected = sha256_file(file)?;
            let temp = file.with_extension("download");
            gh.download_asset(asset.id, &temp)?;
            let actual = sha256_file(&temp)?;
            let _ = std::fs::remove_file(&temp);
            if actual != expected {
                return Err(Error::Preview(format!(
                    "existing preview asset {name} has different bytes"
                )));
            }
            continue;
        }
        if release.draft {
            gh.upload_asset(&release.upload_url, &name, file)?;
        } else {
            return Err(Error::Preview(format!(
                "published preview is missing {name}; create a new build"
            )));
        }
    }
    release = gh
        .release(release.id)?
        .ok_or_else(|| Error::Preview("preview release disappeared after upload".to_owned()))?;
    if release.draft {
        let payload = serde_json::json!({
            "draft": false,
            "prerelease": true,
            "tag_name": options.tag,
        });
        gh.patch_release(release.id, &payload)?;
        release = gh.release(release.id)?.ok_or_else(|| {
            Error::Preview("preview release disappeared after publication".to_owned())
        })?;
        if release.draft || !release.prerelease {
            return Err(Error::Preview(
                "preview release did not publish as a prerelease".to_owned(),
            ));
        }
        if !release.immutable {
            let _ = gh.delete_release(release.id);
            return Err(Error::Preview(
                "preview release is not immutable; the mutable release was deleted".to_owned(),
            ));
        }
    }
    let mut index: PreviewIndex = match &options.index {
        Some(path) if path.is_file() => verify_index_with_key(path, &options.key)?,
        _ => PreviewIndex {
            schema: zerodeck_protocol::PREVIEW_INDEX_SCHEMA,
            sequence: 0,
            expires: 0,
            revocations: Vec::new(),
            entries: Vec::new(),
        },
    };
    let managed_name = parsed.assets.as_ref().map_or_else(
        || {
            files
                .iter()
                .filter_map(|file| file.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .find(|name| name.ends_with("managed.tar.gz"))
                .unwrap_or_else(|| "managed.tar.gz".to_owned())
        },
        |assets| assets.managed.name.clone(),
    );
    let entry = index_entry(
        &parsed,
        managed_name,
        options.tag.clone(),
        release.id,
        options
            .descriptor
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        options
            .signature
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
    );
    let sequence = index.sequence.saturating_add(1).max(options.sequence);
    let changed = upsert_entry(&mut index, entry, sequence, expires);
    write_signed_index(&index, &options.key, &options.output_index)?;
    Ok(PreviewPublishOutcome {
        tag: options.tag.clone(),
        release_id: release.id,
        index_changed: changed,
    })
}

fn asset_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn verify_descriptor_assets(
    descriptor: &zerodeck_protocol::PreviewDescriptor,
    paths: &[PathBuf],
) -> Result<(), Error> {
    let mut seen = std::collections::BTreeSet::new();
    for path in paths {
        let name = asset_name(path);
        if name.is_empty() || !seen.insert(name.clone()) {
            return Err(Error::Preview(format!(
                "preview asset name is empty or duplicated: {name:?}"
            )));
        }
    }
    if descriptor.scope == PreviewScope::Managed {
        let expected_len = if descriptor.qualification.is_some() {
            2
        } else {
            1
        };
        if paths.len() != expected_len {
            return Err(Error::Preview(
                "a managed preview carries one archive and optional qualification evidence"
                    .to_owned(),
            ));
        }
        let path = paths
            .iter()
            .find(|path| asset_name(path).ends_with("managed.tar.gz"))
            .ok_or_else(|| {
                Error::Preview("a managed preview requires a managed archive".to_owned())
            })?;
        let size = std::fs::metadata(path)
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?
            .len();
        if sha256_file(path)? != descriptor.digest || size != descriptor.size {
            return Err(Error::Preview(
                "preview archive does not match the signed descriptor".to_owned(),
            ));
        }
        if let Some(qualification) = &descriptor.qualification {
            verify_one_asset(qualification, paths)?;
        }
        return Ok(());
    }
    let assets = descriptor
        .assets
        .as_ref()
        .ok_or_else(|| Error::Preview("full preview descriptor has no asset table".to_owned()))?;
    let mut expected = vec![
        &assets.managed,
        &assets.manual,
        &assets.installer,
        &assets.recover,
    ];
    if let Some(qualification) = &descriptor.qualification {
        expected.push(qualification);
    }
    if paths.len() != expected.len() {
        return Err(Error::Preview(
            "the uploaded assets do not match the signed descriptor set".to_owned(),
        ));
    }
    for asset in expected {
        verify_one_asset(asset, paths)?;
    }
    Ok(())
}

fn verify_one_asset(
    asset: &zerodeck_protocol::PreviewAsset,
    paths: &[PathBuf],
) -> Result<(), Error> {
    let path = paths
        .iter()
        .find(|path| asset_name(path) == asset.name)
        .ok_or_else(|| {
            Error::Preview(format!(
                "the signed descriptor expects asset {}",
                asset.name
            ))
        })?;
    let size = std::fs::metadata(path)
        .map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?
        .len();
    if sha256_file(path)? != asset.digest || size != asset.size {
        return Err(Error::Preview(format!(
            "preview asset {} does not match the signed descriptor",
            asset.name
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::publish;
    use crate::github::Gh;
    use crate::preview::DescriptorInput;
    use std::path::PathBuf;

    struct Temp(PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "zerodeck-preview-publish-{label}-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&path).expect("temp");
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn key(path: &std::path::Path) {
        use base64::Engine as _;
        use ed25519_dalek::pkcs8::EncodePrivateKey as _;
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7_u8; 32]);
        let der = signing.to_pkcs8_der().expect("der");
        let encoded = base64::engine::general_purpose::STANDARD.encode(der.as_bytes());
        let mut pem = String::from("-----BEGIN PRIVATE KEY-----\n");
        for chunk in encoded.as_bytes().chunks(64) {
            pem.push_str(std::str::from_utf8(chunk).expect("base64"));
            pem.push('\n');
        }
        pem.push_str("-----END PRIVATE KEY-----\n");
        std::fs::write(path, pem).expect("key");
    }

    #[test]
    fn publish_refuses_a_descriptor_signature_from_another_key() {
        let temp = Temp::new("tampered");
        let key_path = temp.0.join("key.pem");
        key(&key_path);
        let managed = temp.0.join("managed.tar.gz");
        std::fs::write(&managed, b"managed").expect("managed");
        let input = temp.0.join("input.json");
        let descriptor = DescriptorInput {
            pr: 7,
            head_sha: "a".repeat(40),
            tested_sha: "b".repeat(40),
            base_sha: "c".repeat(40),
            run_id: 42,
            run_attempt: 1,
            artifact_id: 9,
            scope: zerodeck_protocol::PreviewScope::Managed,
            version: "0.1.7".to_owned(),
            build_id: "build".to_owned(),
            managed: crate::preview::asset(&managed).expect("asset"),
            manual: None,
            installer: None,
            recover: None,
            units: None,
            qualification: None,
            expires: 4_000_000_000,
        };
        std::fs::write(&input, serde_json::to_vec(&descriptor).expect("json")).expect("input");
        let outcome = super::prepare(&super::PreviewPrepareOptions {
            input,
            key: key_path.clone(),
            output: temp.0.join("descriptor.json"),
        })
        .expect("prepare");
        std::fs::write(&outcome.signature, b"00").expect("tamper signature");
        let error = publish(
            &Gh::new("definitely-not-gh", "ygorsimoes/zerodeck"),
            &super::PreviewPublishOptions {
                tag: outcome.tag,
                release_id: Some(1),
                descriptor: outcome.descriptor,
                signature: outcome.signature,
                assets: vec![managed],
                index: None,
                key: key_path,
                output_index: temp.0.join("previews.json"),
                sequence: 1,
                expires: 4_000_000_000,
            },
        )
        .expect_err("tampered descriptor signature");
        assert!(error.to_string().contains("descriptor"));
    }

    #[test]
    fn publish_rejects_an_archive_that_does_not_match_the_descriptor() {
        let temp = Temp::new("assets");
        let key_path = temp.0.join("key.pem");
        key(&key_path);
        let managed = temp.0.join("managed.tar.gz");
        std::fs::write(&managed, b"managed").expect("managed");
        let input = temp.0.join("input.json");
        let descriptor = DescriptorInput {
            pr: 7,
            head_sha: "a".repeat(40),
            tested_sha: "b".repeat(40),
            base_sha: "c".repeat(40),
            run_id: 42,
            run_attempt: 1,
            artifact_id: 9,
            scope: zerodeck_protocol::PreviewScope::Managed,
            version: "0.1.7".to_owned(),
            build_id: "build".to_owned(),
            managed: crate::preview::asset(&managed).expect("asset"),
            manual: None,
            installer: None,
            recover: None,
            units: None,
            qualification: None,
            expires: 4_000_000_000,
        };
        std::fs::write(&input, serde_json::to_vec(&descriptor).expect("json")).expect("input");
        let outcome = super::prepare(&super::PreviewPrepareOptions {
            input,
            key: key_path.clone(),
            output: temp.0.join("descriptor.json"),
        })
        .expect("prepare");
        std::fs::write(&managed, b"tampered").expect("tamper");
        let error = publish(
            &Gh::new("definitely-not-gh", "ygorsimoes/zerodeck"),
            &super::PreviewPublishOptions {
                tag: outcome.tag,
                release_id: Some(1),
                descriptor: outcome.descriptor,
                signature: outcome.signature,
                assets: vec![managed],
                index: None,
                key: key_path,
                output_index: temp.0.join("previews.json"),
                sequence: 1,
                expires: 4_000_000_000,
            },
        )
        .expect_err("tampered archive");
        assert!(error.to_string().contains("signed descriptor"), "{error}");
    }
}
