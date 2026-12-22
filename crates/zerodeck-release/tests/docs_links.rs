//! Documentation link checker fixtures and repository self-check.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use zerodeck_release::docs_links::check;

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-docs-links-{label}-{}",
            uuid::Uuid::new_v4()
        ));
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

fn write_fixture(root: &Path) {
    fs::create_dir_all(root.join("docs")).expect("docs dir");
    fs::create_dir_all(root.join("assets")).expect("assets dir");
    fs::write(
        root.join("README.md"),
        "# Fixture\n\n[Install](docs/guide.md#install) and [assets](assets/logo.svg).\n\n![mark](assets/logo.svg)\n\n[external](https://example.com/missing) and [anchor](#fixture).\n",
    )
    .expect("readme");
    fs::write(
        root.join("docs/guide.md"),
        "# Guide\n\n## Install\n\n[Back](../README.md)\n",
    )
    .expect("guide");
    fs::write(root.join("assets/logo.svg"), []).expect("logo");
    // CI mounts the cargo cache inside the checkout; registry READMEs must never be scanned.
    fs::create_dir_all(root.join(".ci-cache/cargo-home/registry")).expect("cache dir");
    fs::write(
        root.join(".ci-cache/cargo-home/registry/README.md"),
        "\n[Not repository docs](missing.md)\n",
    )
    .expect("cache readme");
}

fn required(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn valid_fixture_passes_and_ignores_non_content() {
    let temp = Temp::new("valid");
    write_fixture(temp.path());
    let report = check(temp.path(), &required(&["README.md", "docs/guide.md"])).expect("check");
    assert!(
        report.failures.is_empty(),
        "unexpected failures: {:?}",
        report.failures
    );
}

#[test]
fn broken_path_fails() {
    let temp = Temp::new("broken-path");
    write_fixture(temp.path());
    let mut readme = fs::read_to_string(temp.path().join("README.md")).expect("readme");
    readme.push_str("\n[Missing](docs/missing.md)\n");
    fs::write(temp.path().join("README.md"), readme).expect("write readme");
    let report = check(temp.path(), &[]).expect("check");
    assert_eq!(report.failures.len(), 1, "{:?}", report.failures);
    assert!(report.failures[0].contains("broken link"));
    assert!(report.failures[0].contains("docs/missing.md"));
}

#[test]
fn broken_anchor_fails() {
    let temp = Temp::new("broken-anchor");
    write_fixture(temp.path());
    let mut readme = fs::read_to_string(temp.path().join("README.md")).expect("readme");
    readme.push_str("\n[Missing heading](docs/guide.md#uninstall)\n");
    fs::write(temp.path().join("README.md"), readme).expect("write readme");
    let report = check(temp.path(), &[]).expect("check");
    assert_eq!(report.failures.len(), 1, "{:?}", report.failures);
    assert!(report.failures[0].contains("broken anchor"));
    assert!(report.failures[0].contains("docs/guide.md#uninstall"));
}

#[test]
fn missing_required_file_fails() {
    let temp = Temp::new("required");
    write_fixture(temp.path());
    let report = check(temp.path(), &required(&["README.md", "docs/steamdeck.md"])).expect("check");
    assert_eq!(report.failures.len(), 1, "{:?}", report.failures);
    assert_eq!(
        report.failures[0],
        "missing required documentation: docs/steamdeck.md"
    );
}

#[test]
fn cli_reports_success_and_failures() {
    let temp = Temp::new("cli");
    write_fixture(temp.path());
    let binary = env!("CARGO_BIN_EXE_zerodeck-release");
    let root = temp.path().to_str().expect("utf8 path");
    let success = Command::new(binary)
        .args(["docs-links", "check", root, "--require", "README.md"])
        .output()
        .expect("run docs-links");
    assert!(
        success.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&success.stderr)
    );
    assert!(String::from_utf8_lossy(&success.stdout).starts_with("documentation links ok: "));

    let mut readme = fs::read_to_string(temp.path().join("README.md")).expect("readme");
    readme.push_str("\n[Missing](docs/missing.md)\n");
    fs::write(temp.path().join("README.md"), readme).expect("write readme");
    let failure = Command::new(binary)
        .args(["docs-links", "check", root])
        .output()
        .expect("run docs-links");
    assert_eq!(failure.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&failure.stderr);
    assert!(stderr.contains("broken link:"), "{stderr}");
    assert!(stderr.contains("docs/missing.md"), "{stderr}");
    assert!(
        stderr.contains("documentation check failed: 1 problem(s)"),
        "{stderr}"
    );
}

#[test]
fn repository_documentation_is_consistent() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let report = check(
        root,
        &required(&["README.md", "docs/README.md", "docs/guides/steamdeck.md"]),
    )
    .expect("check repository docs");
    assert!(
        report.failures.is_empty(),
        "repository docs have broken links: {:?}",
        report.failures
    );
}
