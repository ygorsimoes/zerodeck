//! Regression probe for the dashboard first-paint deadline when controller queries are slow.

#![forbid(unsafe_code)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "zerodeck-validation-find14-{label}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_executable(path: &Path, contents: &str) {
    fs::write(path, contents).expect("write executable");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod executable");
}

const PROBE_PY: &str = r#"
import fcntl
import json
import os
import pty
import select
import struct
import subprocess
import sys
import termios
import time

binary, controller, root, delay_ms = sys.argv[1:5]
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
env = os.environ.copy()
env["NO_COLOR"] = "1"
env["TERM"] = "xterm-256color"
start = time.monotonic()
proc = subprocess.Popen(
    [binary, "--controller", controller, "--root", root, "--no-color", "dashboard"],
    stdin=slave,
    stdout=slave,
    stderr=slave,
    env=env,
    close_fds=True,
)
os.close(slave)
data = b""
first = None
drew = False
deadline = start + 8.0
while time.monotonic() < deadline:
    ready, _, _ = select.select([master], [], [], 0.05)
    if ready:
        try:
            chunk = os.read(master, 65536)
        except OSError:
            break
        if not chunk:
            break
        if first is None:
            first = time.monotonic() - start
        data += chunk
        if b"Dashboard" in data and b"ZeroDeck" in data:
            drew = True
            break
    if proc.poll() is not None:
        break
try:
    os.write(master, b"q")
except OSError:
    pass
end = time.monotonic() + 2.0
while time.monotonic() < end:
    ready, _, _ = select.select([master], [], [], 0.05)
    if ready:
        try:
            chunk = os.read(master, 65536)
        except OSError:
            break
        if not chunk:
            break
        data += chunk
    elif proc.poll() is not None:
        break
if proc.poll() is None:
    proc.terminate()
    time.sleep(0.2)
    if proc.poll() is None:
        proc.kill()
    proc.wait()
try:
    os.close(master)
except OSError:
    pass
print(json.dumps({
    "first_output_ms": None if first is None else round(first * 1000.0, 1),
    "drew": drew,
    "alt_enter": data.count(b"\x1b[?1049h"),
    "alt_leave": data.count(b"\x1b[?1049l"),
    "bytes": len(data),
    "exit": proc.returncode,
}))
"#;

fn measure(delay_ms: u64) -> (TempDir, Value) {
    let temp = TempDir::new(&format!("delay-{delay_ms}"));
    let controller = temp.0.join("zerodeckctl");
    let root = temp.0.join("root");
    fs::create_dir_all(&root).expect("create root");
    let sleep_secs = format!(
        "{:.3}",
        f64::from(u32::try_from(delay_ms).expect("delay u32")) / 1000.0
    );
    write_executable(
        &controller,
        &format!(
            "#!/bin/sh\ncase \"$1\" in\n  status) sleep {sleep_secs}; printf '%s\\n' '{{\"active\":\"gen-test\",\"candidate\":null,\"quarantine\":[]}}' ;;\n  doctor) sleep {sleep_secs}; printf '%s\\n' '{{\"healthy\":true,\"checks\":[]}}' ;;\n  logs) sleep {sleep_secs}; printf '%s\\n' 'validation log line' ;;\n  *) printf '%s\\n' '{{}}' ;;\nesac\n"
        ),
    );
    let probe = temp.0.join("probe.py");
    fs::write(&probe, PROBE_PY).expect("write probe script");
    let output = Command::new("python3")
        .arg(&probe)
        .arg(env!("CARGO_BIN_EXE_zerodeck"))
        .arg(&controller)
        .arg(&root)
        .arg(delay_ms.to_string())
        .output()
        .expect("run pty probe");
    assert!(
        output.status.success(),
        "probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metrics: Value = serde_json::from_slice(&output.stdout).expect("parse probe metrics json");
    eprintln!(
        "dashboard delay={delay_ms}ms metrics={}",
        serde_json::to_string(&metrics).expect("metrics")
    );
    (temp, metrics)
}

#[test]
fn dashboard_first_paint_is_immediate_without_controller_delay() {
    let (_temp, metrics) = measure(0);
    let first = metrics["first_output_ms"]
        .as_f64()
        .expect("first output time");
    assert_eq!(metrics["drew"], Value::Bool(true), "{metrics}");
    assert!(
        first < 250.0,
        "baseline first paint took {first} ms; metrics={metrics}"
    );
    assert_eq!(metrics["alt_enter"], Value::from(1), "{metrics}");
    assert_eq!(metrics["alt_leave"], Value::from(1), "{metrics}");
}

#[test]
fn dashboard_first_paint_does_not_wait_for_three_delayed_controller_queries() {
    let (_temp, metrics) = measure(250);
    let first = metrics["first_output_ms"]
        .as_f64()
        .expect("first output time");
    assert_eq!(metrics["drew"], Value::Bool(true), "{metrics}");
    assert!(
        first < 250.0,
        "first paint waited {first} ms for serial status+doctor+logs queries (expected <250 ms); \
         metrics={metrics}"
    );
}

const INTERACTIVE_PROBE_PY: &str = r#"
import fcntl
import json
import os
import pty
import select
import struct
import subprocess
import sys
import termios
import time

binary, controller, root = sys.argv[1:4]
master, slave = pty.openpty()
fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
env = os.environ.copy()
env["NO_COLOR"] = "1"
env["TERM"] = "xterm-256color"
proc = subprocess.Popen(
    [binary, "--controller", controller, "--root", root, "--no-color", "dashboard"],
    stdin=slave,
    stdout=slave,
    stderr=slave,
    env=env,
    close_fds=True,
)
os.close(slave)
data = b""

def pump(seconds):
    global data
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        ready, _, _ = select.select([master], [], [], 0.05)
        if not ready:
            if proc.poll() is not None:
                break
            continue
        try:
            chunk = os.read(master, 65536)
        except OSError:
            break
        if not chunk:
            break
        data += chunk

pump(2.0)
initial_len = len(data)
# Tab to Diagnostic tab
os.write(master, b"\t")
pump(0.8)
after_tab = data[initial_len:]
after_tab_len = len(after_tab)
# Open help
os.write(master, b"?")
pump(0.8)
after_help = data[initial_len + after_tab_len:]
after_help_len = len(after_help)
# Resize
fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
try:
    os.kill(proc.pid, 28)  # SIGWINCH
except OSError:
    pass
pump(0.8)
after_resize = data[initial_len + after_tab_len + after_help_len:]
after_resize_len = len(after_resize)
# Quit
try:
    os.write(master, b"q")
except OSError:
    pass
pump(1.0)
if proc.poll() is None:
    proc.terminate()
    try:
        proc.wait(timeout=2)
    except Exception:
        proc.kill()
        proc.wait()
try:
    os.close(master)
except OSError:
    pass
text = data.decode("utf-8", errors="ignore")
print(json.dumps({
    "initial_len": initial_len,
    "after_tab_bytes": after_tab_len,
    "after_help_bytes": after_help_len,
    "after_resize_bytes": after_resize_len,
    "saw_diagnostic": ("Diagnostic" in text[initial_len:initial_len + after_tab_len + 4096]) or ("Checks" in text),
    "saw_help": ("close help" in text.lower()) or ("keyboard" in text.lower()),
    "exit": proc.returncode,
}))
"#;

#[test]
fn dashboard_redraws_on_tab_help_and_resize() {
    let temp = TempDir::new("interactive");
    let controller = temp.0.join("zerodeckctl");
    let root = temp.0.join("root");
    fs::create_dir_all(&root).expect("create root");
    // Fast controller: status/doctor/logs return immediately.
    write_executable(
        &controller,
        r#"#!/bin/sh
case "$1" in
  status) printf '%s\n' '{"active":"gen-test","candidate":null,"quarantine":[],"channel":"stable","active_version":"1.0.0"}' ;;
  doctor) printf '%s\n' '{"healthy":true,"checks":[{"name":"root","status":"ok","detail":"ok"}]}' ;;
  logs) printf '%s\n' 'validation log line' ;;
  *) printf '%s\n' '{}' ;;
esac
"#,
    );
    let probe = temp.0.join("probe.py");
    fs::write(&probe, INTERACTIVE_PROBE_PY).expect("write probe script");
    let output = Command::new("python3")
        .arg(&probe)
        .arg(env!("CARGO_BIN_EXE_zerodeck"))
        .arg(&controller)
        .arg(&root)
        .output()
        .expect("run pty probe");
    assert!(
        output.status.success(),
        "probe failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metrics: Value = serde_json::from_slice(&output.stdout).expect("parse probe metrics json");
    eprintln!(
        "interactive metrics={}",
        serde_json::to_string(&metrics).expect("metrics")
    );
    assert!(
        metrics["initial_len"].as_u64().unwrap_or(0) > 0,
        "dashboard produced no initial paint: {metrics}"
    );
    assert!(
        metrics["after_tab_bytes"].as_u64().unwrap_or(0) > 0,
        "tab key did not trigger redraw: {metrics}"
    );
    assert!(
        metrics["after_help_bytes"].as_u64().unwrap_or(0) > 0,
        "help key did not trigger redraw: {metrics}"
    );
    assert!(
        metrics["after_resize_bytes"].as_u64().unwrap_or(0) > 0,
        "resize did not trigger redraw: {metrics}"
    );
}
