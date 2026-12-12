//! Minimal GitHub API access through the `gh` CLI, shared by every release command.
//!
//! Authentication stays in `gh`; release tooling never handles a token except to pass the ambient
//! `GH_TOKEN` to the upload request. Every JSON field is bounded and validated by the caller.

use std::path::Path;
use std::process::Command;

use serde::Deserialize;
use serde_json::Value;

use crate::Error;
use crate::util::{run, run_with_input};

/// One asset attached to a GitHub release.
#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    /// Asset id.
    pub id: u64,
    /// File name.
    pub name: String,
    /// Exact size in bytes.
    #[serde(default)]
    pub size: u64,
    /// `sha256:<hex>` digest reported by GitHub, when available.
    #[serde(default)]
    pub digest: Option<String>,
}

/// One GitHub release, draft or published.
#[derive(Debug, Clone, Deserialize)]
pub struct Release {
    /// Release id.
    pub id: u64,
    /// Tag name requested or attached by GitHub.
    #[serde(default)]
    pub tag_name: String,
    /// Whether the release is a draft.
    #[serde(default)]
    pub draft: bool,
    /// Whether the release is a prerelease.
    #[serde(default)]
    pub prerelease: bool,
    /// Whether GitHub reports the release immutable.
    #[serde(default)]
    pub immutable: bool,
    /// Commit the release targets.
    #[serde(default)]
    pub target_commitish: String,
    /// Release body.
    #[serde(default)]
    pub body: String,
    /// Upload endpoint template.
    #[serde(default)]
    pub upload_url: String,
    /// Release assets.
    #[serde(default)]
    pub assets: Vec<Asset>,
}

impl Release {
    /// Whether this release carries `name`.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// The set of asset names.
    #[must_use]
    pub fn asset_names(&self) -> Vec<&str> {
        self.assets
            .iter()
            .map(|asset| asset.name.as_str())
            .collect()
    }
}

/// A GitHub client bound to one repository.
#[derive(Debug, Clone)]
pub struct Gh {
    binary: String,
    repo: String,
}

impl Gh {
    /// Creates a client using `binary` (normally `gh`) for `owner/repo`.
    #[must_use]
    pub fn new(binary: impl Into<String>, repo: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
            repo: repo.into(),
        }
    }

    /// The repository in `owner/repo` form.
    #[must_use]
    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// The `gh` executable used by this client.
    #[must_use]
    pub fn binary(&self) -> &str {
        &self.binary
    }

    /// Runs arbitrary `gh` arguments and returns stdout.
    pub fn raw(&self, args: &[String]) -> Result<String, Error> {
        run(&self.binary, args, None)
    }

    /// Reads one API endpoint as JSON.
    pub fn api(&self, endpoint: &str) -> Result<Value, Error> {
        let text = self.raw(&["api".to_owned(), endpoint.to_owned()])?;
        serde_json::from_str(&text).map_err(Error::Serialize)
    }

    /// Reads one API endpoint as JSON, returning `None` for a non-zero exit.
    pub fn api_optional(&self, endpoint: &str) -> Result<Option<Value>, Error> {
        let output = Command::new(&self.binary)
            .args(["api", endpoint])
            .output()
            .map_err(|source| Error::Command {
                program: self.binary.clone(),
                source,
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("HTTP 404") {
                return Ok(None);
            }
            return Err(Error::Release(format!(
                "gh api {endpoint} failed: {}",
                stderr.trim()
            )));
        }
        serde_json::from_slice(&output.stdout)
            .map(Some)
            .map_err(Error::Serialize)
    }

    /// Lists releases, newest first as returned by GitHub.
    pub fn releases(&self) -> Result<Vec<Release>, Error> {
        let mut releases: Vec<Release> = serde_json::from_value(
            self.api(&format!("repos/{}/releases?per_page=100", self.repo))?,
        )
        .map_err(Error::Serialize)?;
        while !releases.is_empty() && releases.len().is_multiple_of(100) {
            let page = releases.len() / 100 + 1;
            let next: Vec<Release> = serde_json::from_value(self.api(&format!(
                "repos/{}/releases?per_page=100&page={page}",
                self.repo
            ))?)
            .map_err(Error::Serialize)?;
            if next.is_empty() {
                break;
            }
            let before = releases.len();
            releases.extend(next);
            if releases.len() == before {
                break;
            }
        }
        Ok(releases)
    }

    /// Reads a release by numeric id.
    pub fn release(&self, id: u64) -> Result<Option<Release>, Error> {
        match self.api_optional(&format!("repos/{}/releases/{id}", self.repo))? {
            Some(value) => Ok(Some(
                serde_json::from_value(value).map_err(Error::Serialize)?,
            )),
            None => Ok(None),
        }
    }

    /// Reads a release by tag.
    pub fn release_by_tag(&self, tag: &str) -> Result<Option<Release>, Error> {
        match self.api_optional(&format!("repos/{}/releases/tags/{tag}", self.repo))? {
            Some(value) => Ok(Some(
                serde_json::from_value(value).map_err(Error::Serialize)?,
            )),
            None => Ok(None),
        }
    }

    /// Creates a draft release and returns its response.
    pub fn create_release(&self, payload: &Value) -> Result<Value, Error> {
        let body = serde_json::to_vec(payload)?;
        let args = vec![
            "api".to_owned(),
            "--method".to_owned(),
            "POST".to_owned(),
            format!("repos/{}/releases", self.repo),
            "--input".to_owned(),
            "-".to_owned(),
        ];
        let text = run_with_input(&self.binary, &args, None, &body)?;
        serde_json::from_str(&text).map_err(Error::Serialize)
    }

    /// Patches a release and returns its response.
    pub fn patch_release(&self, id: u64, payload: &Value) -> Result<Value, Error> {
        let body = serde_json::to_vec(payload)?;
        let args = vec![
            "api".to_owned(),
            "--method".to_owned(),
            "PATCH".to_owned(),
            format!("repos/{}/releases/{id}", self.repo),
            "--input".to_owned(),
            "-".to_owned(),
        ];
        let text = run_with_input(&self.binary, &args, None, &body)?;
        serde_json::from_str(&text).map_err(Error::Serialize)
    }

    /// Deletes a release.
    pub fn delete_release(&self, id: u64) -> Result<(), Error> {
        self.raw(&[
            "api".to_owned(),
            "--method".to_owned(),
            "DELETE".to_owned(),
            format!("repos/{}/releases/{id}", self.repo),
        ])?;
        Ok(())
    }

    /// Deletes a tag ref.
    pub fn delete_tag(&self, tag: &str) -> Result<(), Error> {
        self.raw(&[
            "api".to_owned(),
            "--method".to_owned(),
            "DELETE".to_owned(),
            format!("repos/{}/git/refs/tags/{tag}", self.repo),
        ])?;
        Ok(())
    }

    /// Deletes one release asset.
    pub fn delete_asset(&self, id: u64) -> Result<(), Error> {
        self.raw(&[
            "api".to_owned(),
            "--method".to_owned(),
            "DELETE".to_owned(),
            format!("repos/{}/releases/assets/{id}", self.repo),
        ])?;
        Ok(())
    }

    /// Whether the API can resolve a tag ref.
    pub fn tag_exists(&self, tag: &str) -> Result<bool, Error> {
        Ok(self
            .api_optional(&format!("repos/{}/git/ref/tags/{tag}", self.repo))?
            .is_some())
    }

    /// The commit SHA a tag resolves to.
    pub fn commit_for_tag(&self, tag: &str) -> Result<String, Error> {
        let value = self.api(&format!("repos/{}/commits/{tag}", self.repo))?;
        value
            .get("sha")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| Error::Release(format!("cannot resolve commit for {tag}")))
    }

    /// Downloads one release asset by id.
    pub fn download_asset(&self, id: u64, destination: &Path) -> Result<(), Error> {
        let output = Command::new(&self.binary)
            .args([
                "api",
                &format!("repos/{}/releases/assets/{id}", self.repo),
                "-H",
                "Accept: application/octet-stream",
            ])
            .output()
            .map_err(|source| Error::Command {
                program: self.binary.clone(),
                source,
            })?;
        if !output.status.success() {
            return Err(Error::Release(format!(
                "cannot download release asset {id}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        crate::util::write_bytes(destination, &output.stdout)
    }

    /// Uploads one asset to a draft using the release's `upload_url` and `GH_TOKEN`.
    pub fn upload_asset(&self, upload_url: &str, name: &str, file: &Path) -> Result<(), Error> {
        let token = std::env::var("GH_TOKEN")
            .or_else(|_| std::env::var("GITHUB_TOKEN"))
            .map_err(|_| Error::Publish("GH_TOKEN is required for asset upload".to_owned()))?;
        let base = upload_url
            .split('{')
            .next()
            .ok_or_else(|| Error::Publish("release upload_url is empty".to_owned()))?;
        if !base.starts_with("https://uploads.github.com/") {
            return Err(Error::Publish(format!(
                "release upload_url is not uploads.github.com: {base}"
            )));
        }
        let encoded = url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>();
        let url = format!("{base}?name={encoded}");
        let bytes = std::fs::read(file).map_err(|source| Error::Io {
            path: file.to_path_buf(),
            source,
        })?;
        let response = reqwest::blocking::Client::new()
            .post(&url)
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/octet-stream")
            .body(bytes)
            .send()
            .map_err(|source| Error::Http {
                url: url.clone(),
                source: Box::new(source),
            })?;
        if !response.status().is_success() {
            return Err(Error::Publish(format!(
                "upload of {name} returned {}",
                response.status()
            )));
        }
        Ok(())
    }

    /// Reads `stable-install.json` and its signature from the channels branch as bytes.
    pub fn channel_contents(&self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let output = Command::new(&self.binary)
            .args([
                "api",
                &format!("repos/{}/contents/{name}?ref=channels", self.repo),
                "-H",
                "Accept: application/vnd.github.raw",
            ])
            .output()
            .map_err(|source| Error::Command {
                program: self.binary.clone(),
                source,
            })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("HTTP 404") {
                return Ok(None);
            }
            return Err(Error::Release(format!(
                "cannot read {name} from the channels branch: {}",
                stderr.trim()
            )));
        }
        Ok(Some(output.stdout))
    }

    /// Downloads a named asset from a published release into `directory`.
    pub fn download_release_asset(
        &self,
        release: &Release,
        name: &str,
        directory: &Path,
    ) -> Result<std::path::PathBuf, Error> {
        let asset = release
            .asset(name)
            .ok_or_else(|| Error::Release(format!("release {} has no {name}", release.tag_name)))?;
        let path = directory.join(name);
        self.download_asset(asset.id, &path)?;
        Ok(path)
    }
}

/// One asset record in `candidate.json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AssetRecord {
    /// Lowercase SHA-256.
    pub sha256: String,
    /// Exact size.
    pub size: u64,
}

impl AssetRecord {
    /// Builds a record from a file.
    pub fn from_file(path: &Path) -> Result<Self, Error> {
        Ok(Self {
            sha256: crate::util::sha256_file(path)?,
            size: std::fs::metadata(path)
                .map_err(|source| Error::Io {
                    path: path.to_path_buf(),
                    source,
                })?
                .len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Gh;

    fn fake(directory: &std::path::Path, stderr: &str) -> Gh {
        use std::os::unix::fs::PermissionsExt as _;
        let script = directory.join(format!("gh-{}", uuid::Uuid::new_v4()));
        std::fs::write(&script, format!("#!/bin/sh\necho '{stderr}' >&2\nexit 1\n"))
            .expect("fake gh");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("mode");
        Gh::new(script.display().to_string(), "o/r")
    }

    #[test]
    fn api_optional_returns_none_only_for_a_missing_resource() {
        let directory = std::env::temp_dir().join(format!("zerodeck-gh-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).expect("temp");
        let missing = fake(&directory, "HTTP 404: Not Found");
        assert!(
            missing
                .api_optional("repos/o/r/releases/tags/v1")
                .expect("missing")
                .is_none()
        );
        let failed = fake(&directory, "dial tcp 127.0.0.1:443: connection refused");
        assert!(
            failed.api_optional("repos/o/r/releases/tags/v1").is_err(),
            "an operational API failure must not look like a missing release"
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}
