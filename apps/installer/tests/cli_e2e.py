#!/usr/bin/env python3
"""End-to-end contracts for the compiled `zerodeck-install` binary.

Exercises the real binary (not just pure helpers) for the presentation contracts:
- `install --check --json` emits exactly one JSON document and no human text.
- `--quiet --yes` suppresses progress and summary; the elevated parent never duplicates
  output that the child already owns.
- `--no-color` is accepted by `verify`, `plan`, and `host`, and disables ANSI on a color TTY.
- `CI` disables automatic color on a color TTY, while a plain color TTY still colors help.
"""

from __future__ import annotations

import hashlib
import http.server
import json
import os
import pty
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[3]
DEFAULT_BIN = REPO_ROOT / ".blood" / "bin" / "zerodeck-install"


def run_pty(cmd, env, cwd):
    master, slave = pty.openpty()
    chunks = []

    def drain():
        while True:
            try:
                data = os.read(master, 4096)
            except OSError:
                break
            if not data:
                break
            chunks.append(data)

    reader = threading.Thread(target=drain, daemon=True)
    reader.start()
    proc = subprocess.Popen(
        cmd,
        stdin=slave,
        stdout=slave,
        stderr=slave,
        env=env,
        cwd=str(cwd),
        close_fds=True,
    )
    os.close(slave)
    try:
        rc = proc.wait(timeout=60)
    finally:
        try:
            os.close(master)
        except OSError:
            pass
        if proc.poll() is None:
            proc.kill()
            proc.wait()
    reader.join(timeout=5)
    return rc, b"".join(chunks).decode("utf-8", "replace")


class InstallerCliE2ETest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        install_env = os.environ.get("ZERODECK_INSTALL_BIN")
        signer_env = os.environ.get("ZERODECK_SIGNER_BIN")
        cls.bin = Path(install_env) if install_env is not None else DEFAULT_BIN
        if not cls.bin.is_file() or not os.access(cls.bin, os.X_OK):
            if install_env is not None:
                raise RuntimeError(f"configured ZERODECK_INSTALL_BIN not found or not executable: {cls.bin}")
            raise unittest.SkipTest(f"compiled installer not found at {cls.bin}")
        cls.signer = Path(signer_env) if signer_env is not None else (cls.bin.parent / "zerodeck-signer")
        if not cls.signer.is_file() or not os.access(cls.signer, os.X_OK):
            if install_env is not None or signer_env is not None:
                raise RuntimeError(f"compiled signer not found or not executable: {cls.signer}")
            raise unittest.SkipTest(f"compiled signer not found at {cls.signer}")
        cls.tmp = Path(tempfile.mkdtemp(prefix="zd-installer-cli-e2e."))
        cls.keys = cls.tmp / "keys.json"
        cls.manifest = cls.tmp / "install.json"
        cls.manifest_sig = cls.tmp / "install.json.sig"
        cls.serve = cls.tmp / "serve"
        cls._write_signed_fixture()
        cls._start_server()

    @classmethod
    def tearDownClass(cls):
        server = getattr(cls, "server", None)
        if server is not None:
            server.shutdown()
            server.server_close()
        shutil.rmtree(cls.tmp, ignore_errors=True)

    @classmethod
    def _signer_cmd(cls, *args):
        return subprocess.run(
            [str(cls.signer), *args],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=True,
        ).stdout

    @classmethod
    def _write_signed_fixture(cls):
        priv = cls.tmp / "key.bin"
        pub_hex = cls._signer_cmd("keygen", "--output", str(priv)).decode("utf-8").strip()
        cls.keys.write_text(json.dumps({"keys": [pub_hex]}) + "\n", encoding="utf-8")

        manual_digest = hashlib.sha256(b"manual-archive").hexdigest()
        managed_digest = hashlib.sha256(b"managed-archive").hexdigest()
        manifest = {
            "schema": 1,
            "channel": "stable",
            "sequence": 1,
            "expires": 4102444800,
            "version": "0.1.7",
            "build_id": "build-e2e",
            "tag": "v0.1.7",
            "manual": {"name": "manual.tar", "digest": manual_digest, "size": 14},
            "managed": {"name": "managed.tar", "digest": managed_digest, "size": 15},
        }
        manifest_bytes = (json.dumps(manifest, separators=(",", ":")) + "\n").encode()
        doc = {
            "schema": 1,
            "channel": "stable",
            "sequence": 1,
            "expires": 4102444800,
            "version": "0.1.7",
            "digest": managed_digest,
            "size": 15,
            "build_id": "build-e2e",
            "min_updater": "0.1.0",
            "target": "v0.1.7/managed.tar",
        }
        doc_bytes = (json.dumps(doc, separators=(",", ":")) + "\n").encode()

        def sign(raw: bytes, path: Path) -> None:
            raw_path = path.with_suffix(path.suffix + ".raw")
            raw_path.write_bytes(raw)
            cls._signer_cmd(
                "sign", "--key", str(priv), "--input", str(raw_path), "--output", str(path),
            )
            raw_path.unlink()

        cls.manifest.write_bytes(manifest_bytes)
        sign(manifest_bytes, cls.manifest_sig)
        channels = cls.serve / "channels"
        channels.mkdir(parents=True)
        (channels / "stable.json").write_bytes(doc_bytes)
        sign(doc_bytes, channels / "stable.json.sig")
        (channels / "stable-install.json").write_bytes(manifest_bytes)
        sign(manifest_bytes, channels / "stable-install.json.sig")

    @classmethod
    def _start_server(cls):
        class QuietHandler(http.server.SimpleHTTPRequestHandler):
            def log_message(self, fmt, *args):
                return

        handler = lambda *args, **kwargs: QuietHandler(*args, directory=str(cls.serve), **kwargs)
        cls.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        cls.port = cls.server.server_address[1]
        thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        thread.start()

    def base_env(self, extra=None):
        env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(self.tmp / "home"),
            "TERM": "xterm-256color",
            "COLORTERM": "truecolor",
            "LANG": "C.UTF-8",
        }
        if extra:
            env.update(extra)
        return env

    def base_online_args(self, root):
        return [
            "--keys", str(self.keys),
            "--channel", "stable",
            "--metadata-url", f"http://127.0.0.1:{self.port}/channels",
            "--targets-url", f"http://127.0.0.1:{self.port}/releases",
            "--root", str(root),
            "--allow-http",
        ]

    def test_check_json_stdout_is_a_single_pure_document(self):
        root = self.tmp / "check-json-root"
        self.assertFalse(root.exists())
        proc = subprocess.run(
            [str(self.bin), "install", "--check", "--json"] + self.base_online_args(root),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=self.base_env(),
            check=False,
            timeout=60,
        )
        stdout = proc.stdout.decode("utf-8", "replace")
        stderr = proc.stderr.decode("utf-8", "replace")
        self.assertEqual(proc.returncode, 0, stderr)
        self.assertEqual(stderr, "")
        self.assertNotIn("\x1b[", stdout)
        parsed = json.loads(stdout)
        self.assertEqual(parsed["plan"]["channel"], "stable")
        self.assertEqual(parsed["plan"]["version"], "0.1.7")
        self.assertEqual(parsed["plan"]["build_id"], "build-e2e")
        self.assertNotIn("plan: stable", stdout)

    @unittest.skipIf(os.geteuid() == 0, "elevation stub requires a non-root caller")
    def test_quiet_yes_suppresses_progress_and_summary_via_elevation(self):
        fakebin = self.tmp / "fakebin"
        fakebin.mkdir(exist_ok=True)
        log = self.tmp / "sudo.log"
        sudo = fakebin / "sudo"
        sudo.write_text(
            "#!/bin/sh\n"
            'printf "%s\\n" "$*" >> "${FAKE_SUDO_LOG}"\n'
            'case " $* " in\n'
            '  *" --quiet "*) ;;\n'
            '  *) printf "Installed 0.1.7 (build-e2e); generation gen-e2e (changed=true)\\n" ;;\n'
            "esac\n"
            "exit 0\n",
            encoding="utf-8",
        )
        sudo.chmod(0o755)
        env = self.base_env({
            "PATH": f"{fakebin}:{os.environ.get('PATH', '/usr/bin:/bin')}",
            "FAKE_SUDO_LOG": str(log),
        })
        root = self.tmp / "quiet-root"

        quiet = subprocess.run(
            [str(self.bin), "install", "--quiet", "--yes"] + self.base_online_args(root),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            check=False,
            timeout=60,
        )
        self.assertEqual(quiet.returncode, 0, quiet.stderr.decode("utf-8", "replace"))
        self.assertEqual(quiet.stdout, b"")
        self.assertEqual(quiet.stderr, b"")
        self.assertIn("--quiet", log.read_text(encoding="utf-8"))
        self.assertIn("--yes", log.read_text(encoding="utf-8"))

        log.unlink()
        loud = subprocess.run(
            [str(self.bin), "install", "--yes"] + self.base_online_args(root),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            check=False,
            timeout=60,
        )
        loud_stdout = loud.stdout.decode("utf-8", "replace")
        loud_stderr = loud.stderr.decode("utf-8", "replace")
        self.assertEqual(loud.returncode, 0, loud_stderr)
        self.assertEqual(
            loud_stdout,
            "Installed 0.1.7 (build-e2e); generation gen-e2e (changed=true)\n",
        )
        self.assertEqual(loud_stdout.count("Installed 0.1.7"), 1)
        self.assertIn("Requesting elevation", loud_stderr)
        self.assertNotIn("Installed 0.1.7", loud_stderr)
        self.assertNotIn("\x1b[", loud_stdout)

    def test_no_color_is_accepted_by_verify_plan_and_host(self):
        verify = subprocess.run(
            [str(self.bin), "verify", "--no-color",
             "--manifest", str(self.manifest),
             "--signature", str(self.manifest_sig),
             "--keys", str(self.keys)],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=self.base_env(),
            check=False,
            timeout=60,
        )
        self.assertEqual(verify.returncode, 0, verify.stderr.decode("utf-8", "replace"))
        self.assertNotIn("unexpected argument", verify.stderr.decode("utf-8", "replace"))

        plan = subprocess.run(
            [str(self.bin), "plan", "--no-color",
             "--manifest", str(self.manifest),
             "--signature", str(self.manifest_sig),
             "--keys", str(self.keys),
             "--free-bytes", "999999999"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=self.base_env(),
            check=False,
            timeout=60,
        )
        self.assertEqual(plan.returncode, 0, plan.stderr.decode("utf-8", "replace"))
        self.assertNotIn("unexpected argument", plan.stderr.decode("utf-8", "replace"))

        host = subprocess.run(
            [str(self.bin), "host", "--no-color",
             "--package", str(self.tmp / "manual.tar"),
             "--sha256", "a" * 64,
             "--generation", str(self.tmp / "managed.tar"),
             "--generation-sha256", "b" * 64,
             "--check"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=self.base_env(),
            check=False,
            timeout=60,
        )
        combined = (host.stdout + host.stderr).decode("utf-8", "replace")
        self.assertNotEqual(host.returncode, 2, combined)
        self.assertNotIn("unexpected argument", combined)

    def test_no_color_and_ci_disable_ansi_on_a_color_tty(self):
        env = self.base_env()
        env.pop("CI", None)
        env.pop("NO_COLOR", None)

        rc, colored_help = run_pty([str(self.bin), "--help"], env, REPO_ROOT)
        self.assertEqual(rc, 0)
        self.assertIn("\x1b[", colored_help)

        ci_env = dict(env)
        ci_env["CI"] = "1"
        rc, ci_help = run_pty([str(self.bin), "--help"], ci_env, REPO_ROOT)
        self.assertEqual(rc, 0)
        self.assertNotIn("\x1b[", ci_help)

        friendly_env = dict(env)
        friendly_env["CI"] = ""
        rc, verify_out = run_pty(
            [str(self.bin), "verify", "--no-color",
             "--manifest", str(self.manifest),
             "--signature", str(self.manifest_sig),
             "--keys", str(self.keys)],
            friendly_env,
            REPO_ROOT,
        )
        self.assertEqual(rc, 0, verify_out)
        self.assertNotIn("\x1b[", verify_out)


if __name__ == "__main__":
    unittest.main(verbosity=2)
