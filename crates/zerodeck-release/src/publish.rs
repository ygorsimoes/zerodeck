//! Upload, re-download, verify and optionally publish one immutable release.
//!
//! Every mutation re-reads the release first. A published release is never modified: if its bytes
//! do not match, the command fails and asks for a new version. Draft uploads are idempotent and
//! replace only an asset whose remote digest differs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::Error;
use crate::github::{AssetRecord, Gh, Release};
use crate::provenance;
use crate::util::{sha256_file, write_bytes};

/// Inputs for publish/reconcile.
#[derive(Debug, Clone)]
pub struct PublishOptions {
    /// Repository.
    pub repository: String,
    /// Release id.
    pub release_id: u64,
    /// Release tag.
    pub tag: String,
    /// Local asset directory.
    pub dist: PathBuf,
    /// Publish the draft after verification.
    pub publish: bool,
    /// Mark as prerelease.
    pub prerelease: bool,
    /// Download the draft assets before verification.
    pub from_draft: bool,
    /// Optional body file.
    pub body: Option<PathBuf>,
    /// Qualification profile, when provenance must be checked.
    pub profile: Option<String>,
    /// Source commit for provenance checks.
    pub source_sha: Option<String>,
}

/// Result of a publish/reconcile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishOutcome {
    /// Whether the release is published.
    pub published: bool,
    /// Whether any mutation was needed.
    pub changed: bool,
}

/// The exact asset set attached to a release.
pub const ASSETS: [&str; 9] = [
    crate::assets::SUMS,
    crate::assets::CANDIDATE,
    crate::assets::INSTALL,
    crate::assets::INSTALL_CHECKSUM,
    crate::assets::LAUNCHER,
    "zerodeck-install-linux-x86_64",
    "zerodeck-recover-linux-x86_64",
    "zerodeck-{tag}-linux-x86_64.managed.tar.gz",
    "zerodeck-{tag}-linux-x86_64.tar.gz",
];

/// Publishes or reconciles one release.
#[allow(clippy::too_many_lines)]
pub fn publish(gh: &Gh, options: &PublishOptions) -> Result<PublishOutcome, Error> {
    let names = asset_names(&options.tag);
    let mut changed = options.from_draft;
    let mut release = fetch(gh, options)?;
    assert_tag(&release, &options.tag)?;

    if let Some(body) = &options.body {
        assert_draft(&release, &options.tag)?;
        let body = std::fs::read_to_string(body).map_err(|source| Error::Io {
            path: body.clone(),
            source,
        })?;
        // Any PATCH without tag_name makes GitHub replace the identity with an untagged-* placeholder.
        let payload = serde_json::json!({ "body": body, "tag_name": options.tag });
        gh.patch_release(options.release_id, &payload)?;
        release = fetch(gh, options)?;
        assert_tag(&release, &options.tag)?;
        changed = true;
    }

    if options.from_draft {
        for name in &names {
            if !options.dist.join(name).is_file() {
                gh.download_release_asset(&release, name, &options.dist)?;
            }
        }
    }
    validate_dist(&options.dist, &options.tag, options.release_id, &names)?;

    if let Some(profile) = &options.profile {
        let source_sha = options
            .source_sha
            .as_deref()
            .ok_or_else(|| Error::Publish("--profile needs --source-sha".to_owned()))?;
        for name in [
            "candidate.json",
            &format!("zerodeck-{}-linux-x86_64.tar.gz", options.tag),
            &format!("zerodeck-{}-linux-x86_64.managed.tar.gz", options.tag),
        ] {
            provenance::verify_build(
                gh,
                &options.dist.join(name),
                &options.tag,
                source_sha,
                &format!("refs/tags/{}", options.tag),
            )?;
        }
        let source_ref = format!("refs/tags/{}", options.tag);
        provenance::verify_qualification(
            gh,
            &options.dist.join(format!(
                "zerodeck-{}-linux-x86_64.managed.tar.gz",
                options.tag
            )),
            &options.tag,
            profile,
            &provenance::QualificationExpectation {
                source_sha,
                source_ref: &source_ref,
                release_id: Some(options.release_id),
                release: Some(&release),
            },
        )?;
    }

    if !release.draft {
        if !release.immutable {
            return Err(Error::Publish(format!(
                "published release {} is not immutable; refusing to treat it as release bytes",
                options.tag
            )));
        }
        if remote_matches(gh, &release, &options.dist, &names)? {
            return Ok(PublishOutcome {
                published: true,
                changed,
            });
        }
        return Err(Error::Publish(format!(
            "published release {} has different bytes; a published digest is immutable, create a new version",
            options.tag
        )));
    }

    for name in &names {
        let expected = sha256_file(&options.dist.join(name))?;
        release = fetch(gh, options)?;
        assert_draft(&release, &options.tag)?;
        if let Some(asset) = release.asset(name) {
            if download_matches(gh, asset.id, &options.dist.join(name), &expected)? {
                continue;
            }
            gh.delete_asset(asset.id)?;
        }
        release = fetch(gh, options)?;
        assert_draft(&release, &options.tag)?;
        let upload_url = release.upload_url.clone();
        gh.upload_asset(&upload_url, name, &options.dist.join(name))?;
        changed = true;
    }

    release = fetch(gh, options)?;
    assert_draft(&release, &options.tag)?;
    assert_remote_asset_set(&release, &names)?;
    if !remote_matches(gh, &release, &options.dist, &names)? {
        return Err(Error::Publish(
            "the draft does not match the local bytes after upload".to_owned(),
        ));
    }
    if !options.publish {
        return Ok(PublishOutcome {
            published: false,
            changed,
        });
    }
    if std::env::var("IMMUTABLE_RELEASES_CONFIRMED").as_deref() != Ok("1") {
        return Err(Error::Publish(
            "immutable releases were not confirmed by the isolated policy step".to_owned(),
        ));
    }
    let version = options
        .tag
        .strip_prefix('v')
        .ok_or_else(|| Error::Publish("tag must start with v".to_owned()))?;
    let is_prerelease = version.contains('-');
    if is_prerelease != options.prerelease {
        return Err(Error::Publish(format!(
            "{} prerelease flag does not match the tag",
            options.tag
        )));
    }
    let payload = serde_json::json!({
        "draft": false,
        "prerelease": options.prerelease,
        "tag_name": options.tag,
    });
    assert_draft(&release, &options.tag)?;
    gh.patch_release(options.release_id, &payload)?;
    let published = fetch(gh, options)?;
    if published.draft {
        return Err(Error::Publish(format!(
            "release {} is still a draft after the publish request",
            options.tag
        )));
    }
    if published.prerelease != options.prerelease {
        return Err(Error::Publish(format!(
            "release {} has prerelease={}, expected {}",
            options.tag, published.prerelease, options.prerelease
        )));
    }
    if !published.immutable {
        let _ = gh.delete_release(options.release_id);
        return Err(Error::Publish(format!(
            "release {} is not immutable; the mutable release was deleted and tag {} is kept as a reservation",
            options.tag, options.tag
        )));
    }
    assert_remote_asset_set(&published, &names)?;
    if !remote_matches(gh, &published, &options.dist, &names)? {
        return Err(Error::Publish(
            "the published release does not match the local bytes".to_owned(),
        ));
    }
    Ok(PublishOutcome {
        published: true,
        changed: true,
    })
}

fn fetch(gh: &Gh, options: &PublishOptions) -> Result<Release, Error> {
    gh.release(options.release_id)?.ok_or_else(|| {
        Error::Publish(format!(
            "release id {} is not accessible",
            options.release_id
        ))
    })
}

fn assert_tag(release: &Release, expected: &str) -> Result<(), Error> {
    if release.tag_name != expected {
        return Err(Error::Publish(format!(
            "release id {} has tag {}, expected {expected}",
            release.id, release.tag_name
        )));
    }
    Ok(())
}

fn assert_draft(release: &Release, tag: &str) -> Result<(), Error> {
    if !release.draft {
        return Err(Error::Publish(format!(
            "release {tag} is no longer a draft; refusing any asset mutation"
        )));
    }
    Ok(())
}

fn asset_names(tag: &str) -> Vec<String> {
    ASSETS
        .iter()
        .map(|name| name.replace("{tag}", tag))
        .collect()
}

fn validate_dist(dist: &Path, tag: &str, release_id: u64, names: &[String]) -> Result<(), Error> {
    for name in names {
        if !dist.join(name).is_file() {
            return Err(Error::Publish(format!(
                "missing release asset: {}",
                dist.join(name).display()
            )));
        }
    }
    let sums =
        std::fs::read_to_string(dist.join("SHA256SUMS.txt")).map_err(|source| Error::Io {
            path: dist.join("SHA256SUMS.txt"),
            source,
        })?;
    let mut entries = BTreeSet::new();
    for line in sums.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut parts = line.split_whitespace();
        let digest = parts.next().unwrap_or_default();
        let name = parts.next().unwrap_or_default().trim_start_matches('*');
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::Publish(format!("malformed checksum line: {line:?}")));
        }
        if !entries.insert(name.to_owned()) {
            return Err(Error::Publish(format!("duplicate checksum entry: {name}")));
        }
        if name != "SHA256SUMS.txt" {
            let path = dist.join(name);
            if path.is_file() && sha256_file(&path)? != digest {
                return Err(Error::Publish(format!(
                    "local checksum mismatch for {name}"
                )));
            }
        }
    }
    let install_sums =
        std::fs::read_to_string(dist.join("install.sh.sha256")).map_err(|source| Error::Io {
            path: dist.join("install.sh.sha256"),
            source,
        })?;
    let mut parts = install_sums.split_whitespace();
    let expected = parts.next().unwrap_or_default();
    let name = parts.next().unwrap_or_default().trim_start_matches('*');
    if name != "install.sh" || sha256_file(&dist.join("install.sh"))? != expected {
        return Err(Error::Publish(
            "install.sh.sha256 does not match install.sh".to_owned(),
        ));
    }
    let manifest: Value = serde_json::from_slice(&std::fs::read(dist.join("candidate.json"))?)?;
    if manifest.get("schema").and_then(Value::as_u64) != Some(1)
        || manifest.get("tag").and_then(Value::as_str) != Some(tag)
        || manifest.get("releaseId").and_then(Value::as_u64) != Some(release_id)
    {
        return Err(Error::Publish(
            "candidate.json names a different release".to_owned(),
        ));
    }
    let table = manifest
        .get("assets")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::Publish("candidate.json has no asset table".to_owned()))?;
    let expected_assets: BTreeSet<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| *name != crate::assets::CANDIDATE)
        .collect();
    let actual_assets: BTreeSet<&str> = table.keys().map(String::as_str).collect();
    if expected_assets != actual_assets {
        return Err(Error::Publish(
            "candidate.json asset table does not match the release asset set".to_owned(),
        ));
    }
    for name in expected_assets {
        let expected: AssetRecord = serde_json::from_value(
            table
                .get(name)
                .cloned()
                .ok_or_else(|| Error::Publish(format!("candidate.json does not list {name}")))?,
        )?;
        let actual = AssetRecord::from_file(&dist.join(name))?;
        if actual != expected {
            return Err(Error::Publish(format!(
                "candidate.json digest or size does not match {name}"
            )));
        }
    }
    let expected_checksums: BTreeSet<String> = names
        .iter()
        .filter(|name| {
            name.as_str() != crate::assets::SUMS && name.as_str() != crate::assets::CANDIDATE
        })
        .cloned()
        .collect();
    if entries != expected_checksums {
        return Err(Error::Publish(
            "SHA256SUMS.txt does not list exactly the release assets".to_owned(),
        ));
    }
    Ok(())
}

fn download_matches(gh: &Gh, asset_id: u64, local: &Path, expected: &str) -> Result<bool, Error> {
    let temp = local.with_extension("download");
    gh.download_asset(asset_id, &temp)?;
    let actual = sha256_file(&temp)?;
    let _ = std::fs::remove_file(&temp);
    Ok(actual == expected)
}

fn remote_matches(
    gh: &Gh,
    release: &Release,
    dist: &Path,
    names: &[String],
) -> Result<bool, Error> {
    assert_remote_asset_set(release, names)?;
    for name in names {
        let asset = release.asset(name).expect("asset set checked");
        let expected = sha256_file(&dist.join(name))?;
        if !download_matches(gh, asset.id, &dist.join(name), &expected)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn assert_remote_asset_set(release: &Release, names: &[String]) -> Result<(), Error> {
    let expected: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    let actual: BTreeSet<&str> = release
        .assets
        .iter()
        .map(|asset| asset.name.as_str())
        .collect();
    if expected != actual {
        return Err(Error::Publish(format!(
            "release asset set is not exactly the release assets: expected {}, found {}",
            expected.into_iter().collect::<Vec<_>>().join(", "),
            actual.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    Ok(())
}

/// Builds an asset table for `candidate.json`.
pub fn asset_table(
    dist: &Path,
    tag: &str,
) -> Result<std::collections::BTreeMap<String, AssetRecord>, Error> {
    let mut table = std::collections::BTreeMap::new();
    for name in asset_names(tag) {
        if name == "candidate.json" {
            continue;
        }
        let path = dist.join(&name);
        if !path.is_file() {
            if name == "SHA256SUMS.txt" {
                continue;
            }
            return Err(Error::Publish(format!(
                "missing release asset: {}",
                path.display()
            )));
        }
        table.insert(name, AssetRecord::from_file(&path)?);
    }
    Ok(table)
}

/// Renders the asset table into a release body placeholder.
pub fn render_body(input: &Path, assets: Option<&Path>, output: &Path) -> Result<(), Error> {
    let body = std::fs::read_to_string(input).map_err(|source| Error::Io {
        path: input.to_path_buf(),
        source,
    })?;
    let table = if let Some(assets) = assets {
        let table: std::collections::BTreeMap<String, AssetRecord> =
            crate::util::read_json(assets)?;
        let mut lines = vec![
            "| Asset | Size | SHA-256 |".to_owned(),
            "|---|---|---|".to_owned(),
        ];
        for (name, record) in table {
            lines.push(format!(
                "| `{name}` | {} | `{}` |",
                record.size, record.sha256
            ));
        }
        lines.join("\n")
    } else {
        "_Assets are attached by CI._".to_owned()
    };
    let rendered = body.replace("<!-- zerodeck-assets -->", &table);
    write_bytes(output, rendered.trim_end().as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{PublishOptions, asset_names, asset_table, publish, render_body, validate_dist};
    use crate::github::Gh;
    use crate::util::sha256_file;
    use std::fmt::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;

    struct Temp(PathBuf);

    impl Temp {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("zerodeck-publish-{label}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("temp");
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn asset_table_requires_every_published_asset() {
        let temp = Temp::new("assets");
        let tag = "v1.2.3";
        let names = asset_names(tag);
        for name in &names {
            if name == "SHA256SUMS.txt" {
                continue;
            }
            std::fs::write(temp.0.join(name), name.as_bytes()).expect("asset");
        }
        let table = asset_table(&temp.0, tag).expect("table");
        for name in names
            .iter()
            .filter(|name| name.as_str() != "candidate.json" && name.as_str() != "SHA256SUMS.txt")
        {
            assert!(table.contains_key(name), "missing {name}");
        }
        let missing = Temp::new("missing");
        std::fs::write(missing.0.join("zerodeck-v1.2.3-linux-x86_64.tar.gz"), b"x").expect("asset");
        assert!(asset_table(&missing.0, tag).is_err());
    }

    fn complete_dist(temp: &Temp, tag: &str) -> Vec<String> {
        let names = asset_names(tag);
        for name in &names {
            std::fs::write(temp.0.join(name), name.as_bytes()).expect("asset");
        }
        let install = sha256_file(&temp.0.join("install.sh")).expect("install");
        std::fs::write(
            temp.0.join("install.sh.sha256"),
            format!("{install}  install.sh\n"),
        )
        .expect("install checksum");
        let mut sums = String::new();
        for name in names
            .iter()
            .filter(|name| name.as_str() != "SHA256SUMS.txt" && name.as_str() != "candidate.json")
        {
            let digest = sha256_file(&temp.0.join(name)).expect("digest");
            writeln!(sums, "{digest}  {name}").expect("write");
        }
        std::fs::write(temp.0.join("SHA256SUMS.txt"), sums).expect("sums");
        let table = asset_table(&temp.0, tag).expect("asset table");
        let manifest = serde_json::json!({
            "schema": 1,
            "tag": tag,
            "releaseId": 1,
            "assets": table,
        });
        std::fs::write(
            temp.0.join("candidate.json"),
            serde_json::to_vec(&manifest).expect("candidate"),
        )
        .expect("candidate");
        names
    }

    #[test]
    fn publish_preflight_rejects_tampered_bytes_and_a_mismatched_candidate() {
        let temp = Temp::new("preflight");
        let tag = "v1.2.3";
        let names = complete_dist(&temp, tag);
        validate_dist(&temp.0, tag, 1, &names).expect("complete dist");
        std::fs::write(temp.0.join("install.sh"), b"changed").expect("tamper");
        assert!(validate_dist(&temp.0, tag, 1, &names).is_err());
        let temp = Temp::new("candidate-mismatch");
        let names = complete_dist(&temp, tag);
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(temp.0.join("candidate.json")).expect("read"))
                .expect("json");
        manifest["releaseId"] = serde_json::json!(2);
        std::fs::write(
            temp.0.join("candidate.json"),
            serde_json::to_vec(&manifest).expect("candidate"),
        )
        .expect("candidate");
        assert!(validate_dist(&temp.0, tag, 1, &names).is_err());

        let temp = Temp::new("manifest-digest");
        let names = complete_dist(&temp, tag);
        let manifest_path = temp.0.join("candidate.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).expect("read")).expect("json");
        manifest["assets"]["ZeroDeck-Install.desktop"]["sha256"] =
            serde_json::json!("0".repeat(64));
        std::fs::write(
            &manifest_path,
            serde_json::to_vec(&manifest).expect("candidate"),
        )
        .expect("candidate");
        assert!(validate_dist(&temp.0, tag, 1, &names).is_err());
    }

    fn published_fake_gh(temp: &Temp, tag: &str) -> (Gh, PublishOptions) {
        let names = asset_names(tag);
        let assets_dir = temp.0.join("remote-assets");
        std::fs::create_dir_all(&assets_dir).expect("assets");
        let mut assets = Vec::new();
        for (index, name) in names.iter().enumerate() {
            let id = index as u64 + 1;
            std::fs::copy(temp.0.join(name), assets_dir.join(id.to_string())).expect("copy");
            assets.push(serde_json::json!({"id": id, "name": name}));
        }
        let release = serde_json::json!({
            "id": 1,
            "tag_name": tag,
            "draft": false,
            "prerelease": false,
            "immutable": true,
            "upload_url": "https://uploads.github.com/repos/o/r/releases/1/assets{?name,label}",
            "assets": assets,
        });
        let release_path = temp.0.join("release.json");
        std::fs::write(
            &release_path,
            serde_json::to_vec(&release).expect("release"),
        )
        .expect("release");
        let script = temp.0.join("gh");
        let script_body = format!(
            r#"#!/bin/sh
set -eu
endpoint="$2"
case "$endpoint" in
  *releases/1) cat "{release}" ;;
  *releases/assets/*) id="${{endpoint##*/}}"; cat "{assets}/$id" ;;
  *) exit 1 ;;
esac
"#,
            release = release_path.display(),
            assets = assets_dir.display()
        );
        std::fs::write(&script, script_body).expect("fake gh");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("mode");
        (
            Gh::new(script.display().to_string(), "ygorsimoes/zerodeck"),
            PublishOptions {
                repository: "ygorsimoes/zerodeck".to_owned(),
                release_id: 1,
                tag: tag.to_owned(),
                dist: temp.0.clone(),
                publish: true,
                prerelease: false,
                from_draft: false,
                body: None,
                profile: None,
                source_sha: None,
            },
        )
    }

    fn draft_fake_gh(temp: &Temp, tag: &str) -> (Gh, PublishOptions) {
        let names = asset_names(tag);
        let assets_dir = temp.0.join("draft-assets");
        std::fs::create_dir_all(&assets_dir).expect("assets");
        let mut assets = Vec::new();
        for (index, name) in names.iter().enumerate() {
            let id = index as u64 + 1;
            std::fs::copy(temp.0.join(name), assets_dir.join(id.to_string())).expect("copy");
            assets.push(serde_json::json!({"id": id, "name": name}));
        }
        let release = serde_json::json!({
            "id": 1,
            "tag_name": tag,
            "draft": true,
            "prerelease": false,
            "immutable": false,
            "upload_url": "https://uploads.github.com/repos/o/r/releases/1/assets{?name,label}",
            "assets": assets,
        });
        let release_path = temp.0.join("draft-release.json");
        std::fs::write(
            &release_path,
            serde_json::to_vec(&release).expect("release"),
        )
        .expect("release");
        let script = temp.0.join("draft-gh");
        let script_body = format!(
            r#"#!/bin/sh
set -eu
endpoint="$2"
case "$endpoint" in
  *releases/1) cat "{release}" ;;
  *releases/assets/*) id="${{endpoint##*/}}"; cat "{assets}/$id" ;;
  *) exit 1 ;;
esac
"#,
            release = release_path.display(),
            assets = assets_dir.display()
        );
        std::fs::write(&script, script_body).expect("fake gh");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("mode");
        (
            Gh::new(script.display().to_string(), "ygorsimoes/zerodeck"),
            PublishOptions {
                repository: "ygorsimoes/zerodeck".to_owned(),
                release_id: 1,
                tag: tag.to_owned(),
                dist: temp.0.join("download"),
                publish: false,
                prerelease: false,
                from_draft: true,
                body: None,
                profile: None,
                source_sha: None,
            },
        )
    }

    #[test]
    fn from_draft_downloads_the_assets_before_validating_them() {
        let temp = Temp::new("from-draft");
        let tag = "v1.2.3";
        complete_dist(&temp, tag);
        let (gh, options) = draft_fake_gh(&temp, tag);
        std::fs::create_dir_all(&options.dist).expect("download dir");
        let outcome = publish(&gh, &options).expect("download and validate the draft");
        assert!(!outcome.published);
        assert!(options.dist.join("candidate.json").is_file());
        assert!(
            options
                .dist
                .join("zerodeck-v1.2.3-linux-x86_64.tar.gz")
                .is_file()
        );
    }

    #[test]
    fn publish_is_idempotent_for_an_immutable_release_with_the_same_bytes() {
        let temp = Temp::new("publish-idempotent");
        let tag = "v1.2.3";
        complete_dist(&temp, tag);
        let (gh, options) = published_fake_gh(&temp, tag);
        let outcome = publish(&gh, &options).expect("idempotent publish");
        assert!(outcome.published);
        assert!(!outcome.changed);
    }

    #[test]
    fn publish_refuses_changed_bytes_after_publication() {
        let temp = Temp::new("publish-changed");
        let tag = "v1.2.3";
        let names = complete_dist(&temp, tag);
        let (gh, options) = published_fake_gh(&temp, tag);
        let changed = temp.0.join("zerodeck-v1.2.3-linux-x86_64.tar.gz");
        std::fs::write(&changed, b"different local bytes").expect("change");
        let mut sums = String::new();
        for name in names
            .iter()
            .filter(|name| name.as_str() != "SHA256SUMS.txt" && name.as_str() != "candidate.json")
        {
            let digest = sha256_file(&temp.0.join(name)).expect("digest");
            writeln!(sums, "{digest}  {name}").expect("write");
        }
        std::fs::write(temp.0.join("SHA256SUMS.txt"), sums).expect("sums");
        assert!(publish(&gh, &options).is_err());
    }

    #[test]
    fn body_rendering_uses_the_exact_asset_table() {
        let temp = Temp::new("body");
        let input = temp.0.join("body.md");
        std::fs::write(&input, "# ZeroDeck\n\n<!-- zerodeck-assets -->\n").expect("body");
        let assets = temp.0.join("assets.json");
        std::fs::write(&assets, br#"{"example.tar.gz":{"size":3,"sha256":"abc"}}"#)
            .expect("assets");
        let output = temp.0.join("out.md");
        render_body(&input, Some(&assets), &output).expect("render");
        let rendered = std::fs::read_to_string(output).expect("read");
        assert!(
            rendered.contains("| `example.tar.gz` | 3 | `abc` |"),
            "{rendered}"
        );
        let fallback = temp.0.join("fallback.md");
        render_body(&input, None, &fallback).expect("fallback");
        assert!(
            std::fs::read_to_string(fallback)
                .expect("read")
                .contains("_Assets are attached by CI._")
        );
    }
}
