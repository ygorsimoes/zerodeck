//! Independent validation test for finding 11c: release notes must direct users to
//! `zerodeck update --check` and `zerodeck upgrade`, not `sudo zerodeck update`.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use zerodeck_release::{CutOptions, Gh, cut};

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-release-validation-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("temp");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_file(path: &Path, contents: &str, mode: u32) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, contents).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
}

fn run(program: &str, args: &[&str], cwd: &Path) -> String {
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|error| panic!("cannot run {program}: {error}"));
    assert!(
        output.status.success(),
        "{program} {args:?} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn git(cwd: &Path, args: &[&str]) -> String {
    run("git", args, cwd)
}

fn commit(cwd: &Path, message: &str) {
    git(
        cwd,
        &[
            "-c",
            "user.name=Validation Bot",
            "-c",
            "user.email=validation@example.test",
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
}

#[test]
fn finding_11c_stable_release_notes_document_the_public_update_and_upgrade_commands() {
    let temp = Temp::new("notes");
    let repo = temp.0.join("repo");
    fs::create_dir_all(&repo).expect("repo");

    write_file(
        &repo.join("Cargo.toml"),
        r#"[workspace]
members = ["crates/*"]

[workspace.package]
version = "0.1.0" # x-zerodeck-version

[workspace.dependencies]
# x-zerodeck-start-version
zerodeck-fake = { version = "0.1.0", path = "crates/zerodeck-fake" }
# x-zerodeck-end
"#,
        0o644,
    );
    write_file(
        &repo.join("crates/zerodeck-fake/Cargo.toml"),
        "[package]\nname = \"zerodeck-fake\"\nversion = \"0.1.0\"\n",
        0o644,
    );
    for lock in ["Cargo.lock", "fuzz/Cargo.lock"] {
        write_file(
            &repo.join(lock),
            "version = 4\n\n[[package]]\nname = \"zerodeck-fake\"\nversion = \"0.1.0\"\n",
            0o644,
        );
    }
    write_file(&repo.join("Dockerfile"), "ARG VERSION=0.1.0\n", 0o644);
    write_file(
        &repo.join("frontend/package.json"),
        "{\n  \"name\": \"fake\",\n  \"version\": \"0.1.0\"\n}\n",
        0o644,
    );
    write_file(
        &repo.join("hosts/python/pyproject.toml"),
        "[project]\nname = \"zerodeck-fake\"\nversion = \"0.1.0\"\n",
        0o644,
    );
    write_file(
        &repo.join("CHANGELOG.md"),
        "# Changelog\n\n## [0.1.0] - 2026-01-01\n\n- Initial release\n",
        0o644,
    );
    write_file(&repo.join("cliff.toml"), "# fake config\n", 0o644);
    write_file(
        &repo.join("deploy/update/release-notes/body.md.tera"),
        "{{ changes }}\n",
        0o644,
    );
    write_file(&repo.join("README.md"), "initial\n", 0o644);

    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    commit(&repo, "chore: initial fixture");
    git(&repo, &["tag", "v0.1.0"]);
    write_file(
        &repo.join("README.md"),
        "initial\n\nchange for the release\n",
        0o644,
    );
    git(&repo, &["add", "-A"]);
    commit(&repo, "feat: release note fixture");
    let source = git(&repo, &["rev-parse", "HEAD"]).trim().to_owned();

    let remote = temp.0.join("remote.git");
    run(
        "git",
        &["init", "-q", "--bare", remote.to_str().expect("path")],
        &temp.0,
    );
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().expect("path")],
    );
    git(&repo, &["push", "-q", "-u", "origin", "main"]);

    let fake_cliff = temp.0.join("fake-git-cliff");
    write_file(
        &fake_cliff,
        r#"#!/bin/sh
case " $* " in
  *" --bumped-version "*) printf 'v0.2.0\n' ;;
  *) printf '### Features\n\n- **release:** validate notes\n' ;;
esac
"#,
        0o755,
    );

    let payload = temp.0.join("created-release.json");
    let fake_gh = temp.0.join("fake-gh");
    write_file(
        &fake_gh,
        &format!(
            r#"#!/bin/sh
set -eu
args="$*"
case "$args" in
  *"contents/stable.json?ref=channels"*)
    echo "HTTP 404: Not Found" >&2
    exit 1
    ;;
  *"releases?per_page=100"*)
    printf '[]'
    ;;
  *"git/ref/tags/"*)
    printf '{{"ref":"refs/tags/v0.2.0"}}'
    ;;
  *"actions/workflows/release-pipeline.yml/dispatches"*)
    cat >/dev/null
    printf '{{"id":99}}'
    ;;
  *"--method POST repos/o/r/releases"*)
    cat > "{}"
    printf '{{"id":42,"tag_name":"v0.2.0","draft":true,"prerelease":false}}'
    ;;
  *)
    echo "unexpected gh invocation: $args" >&2
    exit 1
    ;;
esac
"#,
            payload.display()
        ),
        0o755,
    );

    let gh = Gh::new(fake_gh.display().to_string(), "o/r");
    let outcome = cut(
        &gh,
        &CutOptions {
            root: repo.clone(),
            channel: "stable".to_owned(),
            operation: "release".to_owned(),
            sha: Some(source),
            version: None,
            tag: None,
            offline: true,
            cliff: fake_cliff.display().to_string(),
        },
    );
    let outcome = outcome.unwrap_or_else(|error| {
        panic!(
            "stable cut did not reach release-note composition: {error}\npayload exists: {}",
            payload.exists()
        )
    });
    assert_eq!(outcome.tag, "v0.2.0");

    // The fake gh captured the release creation payload; its body is the generated note.
    let payload_text = fs::read_to_string(&payload).expect("captured release payload");
    let payload: serde_json::Value =
        serde_json::from_str(&payload_text).expect("release payload JSON");
    let body = payload
        .get("body")
        .and_then(serde_json::Value::as_str)
        .expect("release body");

    assert!(
        body.contains("zerodeck update --check"),
        "stable release notes do not document `zerodeck update --check`:\n{body}"
    );
    assert!(
        body.contains("zerodeck upgrade"),
        "stable release notes do not document `zerodeck upgrade`:\n{body}"
    );
    assert!(
        !body
            .lines()
            .any(|line| line.trim() == "sudo zerodeck update"),
        "stable release notes still instruct `sudo zerodeck update`:\n{body}"
    );
}
