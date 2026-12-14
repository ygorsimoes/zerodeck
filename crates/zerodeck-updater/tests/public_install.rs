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
