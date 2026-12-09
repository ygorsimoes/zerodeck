//! End-to-end lifecycle test for the packaged bootstrap and controller.
//!
//! The test runs as the invoking user and redirects every install path into a disposable directory.
//! It uses the real `bootstrap.sh` and the real `zerodeckctl` binary; only `systemctl` and the
//! readiness endpoint are fixtures. This is the Docker-first replacement for the VM install path:
//! the same commands run inside the `dev`/lifecycle container without QEMU.

#![cfg(unix)]

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use sha2::{Digest as _, Sha256};

const VERSION: &str = "0.0.0-test";
const BUILD_ID: &str = "test-build";
const WRAPPER: &str = "zerodeck-v0.0.0-test-linux-x86_64";

struct Temp(PathBuf);

impl Temp {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-lifecycle-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("temp dir");
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_file(path: &Path, bytes: &[u8], mode: u32) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, bytes).expect("write");
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("mode");
}

fn copy_file(from: &Path, to: &Path, mode: u32) {
    fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
    fs::copy(from, to).expect("copy");
    fs::set_permissions(to, fs::Permissions::from_mode(mode)).expect("mode");
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn archive(dir: &Path, prefix: &str) -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    append_children(&mut builder, dir, Path::new(""), prefix);
    let encoder = builder.into_inner().expect("tar finish");
    encoder.finish().expect("gzip finish")
}

fn append_children<W: io::Write>(
    builder: &mut tar::Builder<W>,
    base: &Path,
    relative: &Path,
    prefix: &str,
) {
    let path = base.join(relative);
    let mut entries: Vec<_> = fs::read_dir(&path)
        .expect("read archive directory")
        .map(|entry| entry.expect("archive entry").path())
        .collect();
    entries.sort();
    for entry in entries {
        let name = relative.join(entry.file_name().expect("file name"));
        let archive_name = if prefix.is_empty() {
            name.to_string_lossy().replace('\\', "/")
        } else {
            format!("{prefix}/{}", name.to_string_lossy().replace('\\', "/"))
        };
        let metadata = fs::symlink_metadata(&entry).expect("archive metadata");
        if metadata.is_dir() {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Directory);
            header.set_mode(0o755);
            header.set_size(0);
            header.set_cksum();
            builder
                .append_data(&mut header, format!("{archive_name}/"), io::empty())
                .expect("append directory");
            append_children(builder, base, &name, prefix);
        } else {
            let mut file = fs::File::open(&entry).expect("open archive member");
            let mut header = tar::Header::new_gnu();
            header.set_metadata(&metadata);
            header.set_cksum();
            builder
                .append_data(&mut header, archive_name, &mut file)
                .expect("append file");
        }
    }
}

fn release_json() -> Vec<u8> {
    let document = serde_json::json!({
        "schema": 1,
        "version": VERSION,
        "build_id": BUILD_ID,
    });
    format!("{document}\n").into_bytes()
}

fn repo_file(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn write_systemd_units(dir: &Path) {
    for unit in [
        "zerodeck.service",
        "zerodeck-apply.service",
        "zerodeck-recovery.service",
        "zerodeck-check.service",
        "zerodeck-check.timer",
    ] {
        copy_file(
            &repo_file(&format!("deploy/systemd/{unit}")),
            &dir.join(unit),
            0o644,
        );
    }
}

fn make_manual(temp: &Temp, controller: &Path) -> (PathBuf, String) {
    let root = temp.0.join("manual").join(WRAPPER);
    write_file(&root.join("bin/zerodeckd"), b"#!/bin/sh\nexit 0\n", 0o755);
    copy_file(controller, &root.join("bin/zerodeckctl"), 0o755);
    copy_file(
        &repo_file("deploy/update/bootstrap.sh"),
        &root.join("bootstrap.sh"),
        0o755,
    );
    copy_file(
        &repo_file("deploy/update/trusted-root.json"),
        &root.join("trusted-root.json"),
        0o644,
    );
    write_systemd_units(&root.join("systemd"));
    write_file(&root.join("python/zerodeck_py_host"), b"fixture\n", 0o644);
    write_file(
        &root.join("frontend/index.js"),
        b"console.log('ok');\n",
        0o644,
    );
    write_file(
        &root.join("frontend/bootstrap.js"),
        b"console.log('ok');\n",
        0o644,
    );
    write_file(
        &root.join("frontend/fallback.js"),
        b"console.log('ok');\n",
        0o644,
    );
    write_file(&root.join("release.json"), &release_json(), 0o644);
    let bytes = archive(&temp.0.join("manual"), "");
    let path = temp.0.join("zerodeck-v0.0.0-test-linux-x86_64.tar.gz");
    fs::write(&path, &bytes).expect("write manual");
    (path, sha256(&bytes))
}

fn make_managed(temp: &Temp) -> (PathBuf, String) {
    let root = temp.0.join("managed");
    write_file(&root.join("bin/zerodeckd"), b"#!/bin/sh\nexit 0\n", 0o755);
    write_file(&root.join("python/zerodeck_py_host"), b"fixture\n", 0o644);
    write_file(
        &root.join("frontend/index.js"),
        b"console.log('ok');\n",
        0o644,
    );
    write_file(
        &root.join("frontend/bootstrap.js"),
        b"console.log('ok');\n",
        0o644,
    );
    write_file(
        &root.join("frontend/fallback.js"),
        b"console.log('ok');\n",
        0o644,
    );
    write_file(&root.join("release.json"), &release_json(), 0o644);
    let bytes = archive(&root, ".");
    let path = temp
        .0
        .join("zerodeck-v0.0.0-test-linux-x86_64.managed.tar.gz");
    fs::write(&path, &bytes).expect("write managed");
    (path, sha256(&bytes))
}

fn fake_systemctl(temp: &Temp) -> PathBuf {
    let state = temp.0.join("systemctl-state");
    fs::create_dir_all(&state).expect("state");
    let path = temp.0.join("fake-systemctl");
    let script = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
state="{state}"
mkdir -p "$state"
printf '%s\n' "$*" >>"{log}"
if [[ "${{1:-}}" == "show" ]]; then
    property="${{2:-}}"
    if [[ "${{property}}" == "-p" ]]; then property="${{3:-}}"; fi
    property="${{property#--property=}}"
    case "$property" in
        InvocationID) echo "test-invocation" ;;
        MainPID) echo "1234" ;;
        ActiveState) echo "active" ;;
        *) echo "" ;;
    esac
    exit 0
fi
if [[ "${{1:-}}" == "is-active" ]]; then
    unit="${{3:-}}"
    case "$unit" in
        decky.service|decky-loader.service|plugin_loader.service) exit 3 ;;
    esac
    exit 0
fi
if [[ "${{1:-}}" == "is-enabled" ]]; then
    if grep -qx "${{2:-}}" "$state/enabled" 2>/dev/null; then echo enabled; exit 0; fi
    echo disabled
    exit 1
fi
if [[ "${{1:-}}" == "enable" ]]; then
    shift
    for unit in "$@"; do
        grep -qx "$unit" "$state/enabled" 2>/dev/null || echo "$unit" >>"$state/enabled"
    done
    exit 0
fi
if [[ "${{1:-}}" == "disable" ]]; then
    shift
    for unit in "$@"; do
        grep -vx "$unit" "$state/enabled" >"$state/enabled.tmp" 2>/dev/null || true
        mv "$state/enabled.tmp" "$state/enabled" 2>/dev/null || true
    done
    exit 0
fi
exit 0
"#,
        state = state.display(),
        log = temp.0.join("systemctl.log").display()
    );
    write_file(&path, script.as_bytes(), 0o755);
    path
}

fn ready_server(version: String, build_id: String) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0_u8; 4096];
            let read = stream.read(&mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            let (status, body) = match path {
                "/auth/token" => ("200 OK", "test-token".to_owned()),
                "/readyz" => (
                    "200 OK",
                    serde_json::json!({
                        "version": version,
                        "build_id": build_id,
                        "python_host_ready": true,
                        "invocation_id": "test-invocation",
                    })
                    .to_string(),
                ),
                "/frontend/index.js" => ("200 OK", "console.log('ok');".to_owned()),
                _ => ("404 Not Found", "not found".to_owned()),
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    port
}

fn sha256_file(path: &Path) -> String {
    let bytes = fs::read(path).expect("read archive");
    sha256(&bytes)
}

fn extract_archive(archive: &Path, destination: &Path) {
    fs::create_dir_all(destination).expect("extract dir");
    let file = fs::File::open(archive).expect("open archive");
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    archive.unpack(destination).expect("unpack archive");
}

fn release_identity(managed: &Path, destination: &Path) -> (String, String) {
    extract_archive(managed, destination);
    let document: serde_json::Value =
        serde_json::from_slice(&fs::read(destination.join("release.json")).expect("release.json"))
            .expect("release json");
    (
        document["version"].as_str().expect("version").to_owned(),
        document["build_id"].as_str().expect("build_id").to_owned(),
    )
}

#[test]
#[ignore = "packaged lifecycle test; run with just test-lifecycle"]
fn bootstrap_installs_and_confirms_a_verified_generation() {
    let temp = Temp::new("bootstrap");
    let controller = Path::new(env!("CARGO_BIN_EXE_zerodeckctl"));
    let (manual, manual_digest) = make_manual(&temp, controller);
    let (managed, managed_digest) = make_managed(&temp);
    let systemctl = fake_systemctl(&temp);
    let port = ready_server(VERSION.to_owned(), BUILD_ID.to_owned());
    let base = temp.0.join("install");
    let root = base.join("var/lib/zerodeck");
    let controller_root = base.join("usr/local/lib/zerodeck");
    let systemd_dir = base.join("etc/systemd/system");
    let config_dir = base.join("etc/zerodeck");
    let keep_list_dir = base.join("etc/atomic-update.conf.d");
    let data_dir = base.join("home/deck/homebrew");

    let output = Command::new("bash")
        .arg(repo_file("deploy/update/bootstrap.sh"))
        .arg("--package")
        .arg(&manual)
        .arg("--sha256")
        .arg(&manual_digest)
        .arg("--generation")
        .arg(&managed)
        .arg("--generation-sha256")
        .arg(&managed_digest)
        .arg("--root")
        .arg(&root)
        .arg("--controller-root")
        .arg(&controller_root)
        .arg("--systemd-dir")
        .arg(&systemd_dir)
        .arg("--config-dir")
        .arg(&config_dir)
        .arg("--keep-list-dir")
        .arg(&keep_list_dir)
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--ready-url")
        .arg(format!("http://127.0.0.1:{port}"))
        .arg("--systemctl")
        .arg(&systemctl)
        .arg("--start")
        .env("FAKE_SYSTEMCTL_STATE", temp.0.join("systemctl-state"))
        .env("FAKE_SYSTEMCTL_LOG", temp.0.join("systemctl.log"))
        .output()
        .expect("run bootstrap");

    assert!(
        output.status.success(),
        "bootstrap failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let current = fs::read_to_string(root.join("current")).expect("current");
    assert_eq!(current.trim(), managed_digest);
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("state/update.json")).expect("state"))
            .expect("state json");
    assert_eq!(state["last_confirmed"], managed_digest);
    assert!(state["pending"].is_null());
    assert!(root.join("generations").join(&managed_digest).is_dir());
    assert!(systemd_dir.join("zerodeck.service").is_file());
    assert!(config_dir.join("trusted-root.json").is_file());
    assert!(config_dir.join("update.env").is_file());
}

#[test]
#[ignore = "requires packaged release archives; run with just test-qualification"]
fn packaged_release_installs_and_confirms() {
    if std::env::consts::ARCH != "x86_64" {
        eprintln!("skipping packaged release qualification: artifacts target linux-x86_64");
        return;
    }
    let manual = PathBuf::from(
        std::env::var("ZERODECK_LIFECYCLE_MANUAL")
            .expect("set ZERODECK_LIFECYCLE_MANUAL to the manual release archive"),
    );
    let managed = PathBuf::from(
        std::env::var("ZERODECK_LIFECYCLE_MANAGED")
            .expect("set ZERODECK_LIFECYCLE_MANAGED to the managed release archive"),
    );
    assert!(
        manual.is_file(),
        "manual archive is missing: {}",
        manual.display()
    );
    assert!(
        managed.is_file(),
        "managed archive is missing: {}",
        managed.display()
    );

    let temp = Temp::new("packaged");
    let (version, build_id) = release_identity(&managed, &temp.0.join("release"));
    let manual_root = temp.0.join("manual-extract");
    extract_archive(&manual, &manual_root);
    let wrapper = fs::read_dir(&manual_root)
        .expect("manual root")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("manual wrapper");
    let bootstrap = wrapper.join("bootstrap.sh");
    assert!(
        bootstrap.is_file(),
        "bootstrap missing: {}",
        bootstrap.display()
    );

    let systemctl = fake_systemctl(&temp);
    let port = ready_server(version, build_id);
    let base = temp.0.join("install");
    let root = base.join("var/lib/zerodeck");
    let controller_root = base.join("usr/local/lib/zerodeck");
    let systemd_dir = base.join("etc/systemd/system");
    let config_dir = base.join("etc/zerodeck");
    let keep_list_dir = base.join("etc/atomic-update.conf.d");
    let data_dir = base.join("home/deck/homebrew");
    let manual_digest = sha256_file(&manual);
    let managed_digest = sha256_file(&managed);

    let output = Command::new("bash")
        .arg(&bootstrap)
        .arg("--package")
        .arg(&manual)
        .arg("--sha256")
        .arg(&manual_digest)
        .arg("--generation")
        .arg(&managed)
        .arg("--generation-sha256")
        .arg(&managed_digest)
        .arg("--root")
        .arg(&root)
        .arg("--controller-root")
        .arg(&controller_root)
        .arg("--systemd-dir")
        .arg(&systemd_dir)
        .arg("--config-dir")
        .arg(&config_dir)
        .arg("--keep-list-dir")
        .arg(&keep_list_dir)
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--ready-url")
        .arg(format!("http://127.0.0.1:{port}"))
        .arg("--systemctl")
        .arg(&systemctl)
        .arg("--start")
        .env("FAKE_SYSTEMCTL_STATE", temp.0.join("systemctl-state"))
        .env("FAKE_SYSTEMCTL_LOG", temp.0.join("systemctl.log"))
        .output()
        .expect("run bootstrap");

    assert!(
        output.status.success(),
        "packaged bootstrap failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let current = fs::read_to_string(root.join("current")).expect("current");
    assert_eq!(current.trim(), managed_digest);
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("state/update.json")).expect("state"))
            .expect("state json");
    assert_eq!(state["last_confirmed"], managed_digest);
    assert!(state["pending"].is_null());
}
