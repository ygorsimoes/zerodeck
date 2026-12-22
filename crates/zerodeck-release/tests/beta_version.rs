//! Release version marker tests: stable and prerelease versions move every marker and lockfile.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("zerodeck-version-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create directory");
    for entry in fs::read_dir(from).expect("read directory") {
        let entry = entry.expect("directory entry");
        let source = entry.path();
        let destination = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&source, &destination);
        } else {
            fs::copy(&source, &destination).expect("copy file");
        }
    }
}

fn new_work(root: &Path) -> PathBuf {
    let source = repo_root();
    let work = root.join(format!("work-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(work.join("fuzz")).expect("create fuzz");
    fs::create_dir_all(work.join("hosts/python")).expect("create python");
    fs::create_dir_all(work.join("frontend")).expect("create frontend");
    for relative in [
        "Cargo.toml",
        "Cargo.lock",
        "Dockerfile",
        "fuzz/Cargo.toml",
        "fuzz/Cargo.lock",
        "hosts/python/pyproject.toml",
        "frontend/package.json",
    ] {
        fs::copy(source.join(relative), work.join(relative)).expect("copy marker");
    }
    copy_dir(&source.join("crates"), &work.join("crates"));
    work
}

fn assert_version(work: &Path, version: &str, python_version: &str) {
    let cargo = fs::read_to_string(work.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        cargo
            .lines()
            .any(|line| line == format!("version = \"{version}\" # x-zerodeck-version")),
        "workspace version was not bumped to {version}"
    );
    let dependency = Regex::new(r#"^zerodeck-[a-z-]+ = \{ version = ""#).expect("regex");
    for line in cargo.lines() {
        if dependency.is_match(line) {
            assert!(
                line.contains(&format!("version = \"{version}\"")),
                "a workspace dependency stayed on the old version: {line}"
            );
        }
    }
    let dockerfile = fs::read_to_string(work.join("Dockerfile")).expect("read Dockerfile");
    assert!(
        dockerfile
            .lines()
            .any(|line| line == format!("ARG VERSION={version}")),
        "Dockerfile ARG VERSION was not bumped"
    );
    let pyproject =
        fs::read_to_string(work.join("hosts/python/pyproject.toml")).expect("read pyproject");
    assert!(
        pyproject
            .lines()
            .any(|line| line == format!("version = \"{python_version}\"")),
        "pyproject version is not the PEP 440 form {python_version}"
    );
    let package: serde_json::Value = serde_json::from_slice(
        &fs::read(work.join("frontend/package.json")).expect("read package.json"),
    )
    .expect("parse package.json");
    assert_eq!(
        package.get("version").and_then(serde_json::Value::as_str),
        Some(version)
    );
    let lock_pattern =
        Regex::new(r#"(?m)^name = "(zerodeck-[\w-]+)"\nversion = "([^"]+)""#).expect("regex");
    for relative in ["Cargo.lock", "fuzz/Cargo.lock"] {
        let path = work.join(relative);
        let text = fs::read_to_string(&path).expect("read lockfile");
        let versions: Vec<(String, String)> = lock_pattern
            .captures_iter(&text)
            .filter_map(|captures| {
                let name = captures.get(1)?.as_str().to_owned();
                let version = captures.get(2)?.as_str().to_owned();
                (!name.starts_with("zerodeck-fuzz")).then_some((name, version))
            })
            .collect();
        assert!(
            !versions.is_empty(),
            "no local crates in {}",
            path.display()
        );
        for (name, declared) in versions {
            assert_eq!(
                declared, version,
                "{relative} kept {name} at {declared}, expected {version}"
            );
        }
    }
    let checked = zerodeck_release::check_versions(work).expect("versions check");
    assert_eq!(checked, version);
    let synced = zerodeck_release::sync_versions(work).expect("versions sync");
    assert_eq!(synced, version);
}

#[test]
fn rejects_invalid_versions() {
    let temp = Temp::new("invalid");
    for bad in [
        "1.2",
        "1.2.3-alpha",
        "1.2.3-beta.0",
        "v1.2.3-beta.1",
        "1.2.3.4",
    ] {
        let work = new_work(temp.path());
        let error = zerodeck_release::bump_version(&work, bad).expect_err(bad);
        assert!(
            error.to_string().contains("expected a SemVer"),
            "{bad}: unexpected error: {error}"
        );
    }
}

#[test]
fn bumps_stable_and_beta_versions_across_every_marker() {
    let temp = Temp::new("bump");
    let stable = new_work(temp.path());
    zerodeck_release::bump_version(&stable, "1.2.3").expect("bump stable");
    assert_version(&stable, "1.2.3", "1.2.3");

    let beta = new_work(temp.path());
    zerodeck_release::bump_version(&beta, "1.2.4-beta.1").expect("bump beta");
    assert_version(&beta, "1.2.4-beta.1", "1.2.4b1");
}
