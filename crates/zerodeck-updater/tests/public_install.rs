//! Exercise the shipped bootstrap and Rust verifier against an ephemeral signed channel.
#![cfg(unix)]

use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::process::Command;

use ed25519_dalek::{Signer as _, SigningKey};

#[test]
fn bootstrap_checks_once_retries_transient_errors_and_cleans_up() {
    use sha2::{Digest as _, Sha256};
    let root = std::env::temp_dir().join(format!("public-install-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).expect("fixture");
    // Route the helper to the test build and a private root without giving the script
    // production flags that redirect privileged writes.
    let helper =
        b"#!/bin/sh\nexec \"$TEST_INSTALLER\" \"$@\" --no-sudo --root \"$TMPDIR/isolated\"\n";
    let key = SigningKey::from_bytes(&[17; 32]);
    let script = include_str!("../../../deploy/update/install.sh")
        .replace("__ZERODECK_TAG__", "v1.0.0")
        .replace(
            "__ZERODECK_INSTALLER_SHA256__",
            &hex::encode(Sha256::digest(helper)),
        )
        .replace(
            "__ZERODECK_TRUSTED_KEYS__",
            &hex::encode(key.verifying_key().to_bytes()),
        );
    let asset = |suffix: &str| serde_json::json!({"name":format!("zerodeck-v1.0.0-linux-x86_64{suffix}.tar.gz"),"digest":"a".repeat(64),"size":100});
    let manifest=serde_json::json!({"schema":1,"version":"1.0.0","tag":"v1.0.0","channel":"stable","sequence":42,"expires":4_000_000_000u64,"build_id":"fixture","manual":asset(""),"managed":asset(".managed")}).to_string();
    let signature = hex::encode(key.sign(manifest.as_bytes()).to_bytes());
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        for (path, status, body) in [
            (
                "/v1.0.0/zerodeck-install-linux-x86_64",
                200,
                helper.as_slice(),
            ),
            ("/stable-install.json", 503, b""),
            ("/stable-install.json", 200, manifest.as_bytes()),
            ("/stable-install.json.sig", 200, signature.as_bytes()),
        ] {
            let (mut stream, _) = listener.accept().expect("connection");
            let mut buf = [0; 2048];
            let n = stream.read(&mut buf).expect("request");
            assert!(String::from_utf8_lossy(&buf[..n]).starts_with(&format!("GET {path} ")));
            write!(stream,"HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nRetry-After: 0\r\nConnection: close\r\n\r\n",body.len()).expect("headers");
            stream.write_all(body).expect("body");
        }
    });
    let output = Command::new("bash")
        .args([
            "-c",
            &script,
            "install.sh",
            "--targets-url",
            &url,
            "--metadata-url",
            &url,
            "--allow-http",
            "--check",
            "--json",
        ])
        .env("TMPDIR", &root)
        .env("TEST_INSTALLER", env!("CARGO_BIN_EXE_zerodeck-install"))
        .output()
        .expect("bootstrap");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    server.join().expect("server");
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json plan");
    assert_eq!(plan["sequence"], 42);
    assert_eq!(plan["plan"]["build_id"], "fixture");
    fs::remove_dir(root).expect("no installer leftovers or persistent state");
}

#[test]
fn escalated_reports_preserve_child_stage_code_and_cancelled_result() {
    use std::os::unix::fs::PermissionsExt as _;

    for (label, sentinel, expected_result, expected_stage, expected_code) in [
        (
            "failure",
            r#"{"result":"failure","stage":"daemon_readiness","error_code":"DAEMON_READINESS_FAILED","version":"1.0.0","build_id":"build-a","generation":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","warnings":["cleanup pending"]}"#,
            "failure",
            "daemon_readiness",
            "DAEMON_READINESS_FAILED",
        ),
        (
            "cancelled",
            r#"{"result":"cancelled","stage":"confirmation","error_code":"CANCELLED","version":"1.0.0"}"#,
            "cancelled",
            "confirmation",
            "CANCELLED",
        ),
    ] {
        let root = std::env::temp_dir().join(format!(
            "public-install-report-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        let bin = root.join("bin");
        fs::create_dir_all(&bin).expect("bin");
        let log = root.join("sudo.log");
        let sudo = bin.join("sudo");
        fs::write(
            &sudo,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$FAKE_SUDO_LOG\"\nprintf '%s\\n' 'zerodeck-install: child helper failure detail' >&2\nprintf '%s\\n' 'ZERODECK_INSTALL_REPORT {sentinel}' >&2\nexit 1\n"
            ),
        )
        .expect("fake sudo");
        fs::set_permissions(&sudo, fs::Permissions::from_mode(0o755)).expect("chmod sudo");
        let keys = root.join("keys.json");
        fs::write(&keys, "{}").expect("keys");
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let output = Command::new(env!("CARGO_BIN_EXE_zerodeck-install"))
            .args([
                "install",
                "--metadata-url",
                "http://127.0.0.1:9",
                "--targets-url",
                "http://127.0.0.1:9",
                "--allow-http",
                "--keys",
                keys.to_str().expect("keys path"),
                "--root",
                root.join("root").to_str().expect("root path"),
                "--yes",
            ])
            .env("PATH", path)
            .env("HOME", root.join("home"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env("FAKE_SUDO_LOG", &log)
            .output()
            .expect("run wrapper");
        assert_eq!(output.status.code(), Some(1));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("child helper failure detail"),
            "child output must be forwarded:\n{stderr}"
        );
        assert!(
            !stderr.contains("ZERODECK_INSTALL_REPORT"),
            "the sentinel is internal and must not be shown:\n{stderr}"
        );
        let sudo_log = fs::read_to_string(&log).expect("sudo log");
        assert!(
            sudo_log.contains("--report-to-stderr"),
            "the child must be asked for a structured report: {sudo_log}"
        );
        let reports = root.join("state/zerodeck/logs");
        let report_paths: Vec<_> = fs::read_dir(&reports)
            .expect("reports dir")
            .map(|entry| entry.expect("entry").path())
            .collect();
        assert_eq!(report_paths.len(), 1);
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(&report_paths[0]).expect("report"))
                .expect("report json");
        assert_eq!(report["result"], expected_result);
        assert_eq!(report["stage"], expected_stage);
        assert_eq!(report["error_code"], expected_code);
        assert_eq!(report["target"]["version"], "1.0.0");
        if label == "failure" {
            assert_eq!(report["target"]["build_id"], "build-a");
            assert_eq!(report["warnings"][0], "cleanup pending");
        }
        fs::remove_dir_all(root).expect("cleanup");
    }
}

#[test]
fn exact_check_does_not_probe_assets_with_head() {
    let root = std::env::temp_dir().join(format!("public-exact-check-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).expect("fixture");
    let key = SigningKey::from_bytes(&[23; 32]);
    let keys = root.join("trusted-root.json");
    fs::write(
        &keys,
        serde_json::json!({"keys":[hex::encode(key.verifying_key().to_bytes())]}).to_string(),
    )
    .expect("keys");
    let asset = |name: &str| {
        serde_json::json!({
            "name": name,
            "digest": "a".repeat(64),
            "size": 100,
        })
    };
    let descriptor = serde_json::json!({
        "schema": 1,
        "tag": "v1.0.0",
        "version": "1.0.0",
        "build_id": "fixture",
        "source_sha": "b".repeat(40),
        "expires": 4_000_000_000u64,
        "sequence": 42,
        "manual": asset("zerodeck-v1.0.0-linux-x86_64.tar.gz"),
        "managed": asset("zerodeck-v1.0.0-linux-x86_64.managed.tar.gz"),
        "installer": asset("zerodeck-install-linux-x86_64"),
        "launcher": asset("ZeroDeck-Install.desktop"),
        "helper": asset("zerodeck-install-helper"),
    })
    .to_string();
    let signature = hex::encode(key.sign(descriptor.as_bytes()).to_bytes());
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("addr"));
    let server = std::thread::spawn(move || {
        for (path, body) in [
            ("/releases/v1.0.0/install-release.json", descriptor),
            ("/releases/v1.0.0/install-release.json.sig", signature),
        ] {
            let (mut stream, _) = listener.accept().expect("connection");
            let mut buf = [0; 4096];
            let n = stream.read(&mut buf).expect("request");
            let request = String::from_utf8_lossy(&buf[..n]);
            assert!(
                request.starts_with(&format!("GET {path} ")),
                "unexpected request: {request}"
            );
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .expect("response");
        }
    });
    let output = Command::new(env!("CARGO_BIN_EXE_zerodeck-install"))
        .args([
            "install",
            "--version",
            "v1.0.0",
            "--check",
            "--json",
            "--metadata-url",
            &url,
            "--targets-url",
            &url,
            "--keys",
            keys.to_str().expect("keys path"),
            "--root",
            root.join("root").to_str().expect("root"),
            "--allow-http",
            "--no-sudo",
        ])
        .output()
        .expect("exact check");
    assert!(
        output.status.success(),
        "exact check failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    server.join().expect("server");
    let plan: serde_json::Value = serde_json::from_slice(&output.stdout).expect("plan json");
    assert_eq!(plan["plan"]["version"], "1.0.0");
    fs::remove_dir_all(root).expect("cleanup");
}
