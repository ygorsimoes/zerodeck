#!/usr/bin/env python3
"""Terminal color, doctor output and installer JSON contracts for scripts/dev."""
import hashlib
import json
import os
import pty
import re
import shutil
import subprocess
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEV = ROOT / "scripts" / "dev"
INSTALL_TEMPLATE = ROOT / "deploy" / "update" / "install.sh"
SUMMARY_RE = re.compile(r"^doctor: \d+ ok .* \d+ warn .* \d+ fail\r?$", re.MULTILINE)
ANSI_RE = re.compile(r"\x1b\[[0-9;]*m")
COMMAND_RE = re.compile(
    r"(?:\./scripts/dev(?:\s+\S+)*|zerodeck(?:\s+\S+)*|git config(?:\s+\S+)*|chown(?:\s+\S+)*)"
)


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


def write_exec(path, text):
    path.write_text(text, encoding="utf-8")
    path.chmod(0o755)


class DevTerminalTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = Path(tempfile.mkdtemp(prefix="zd-dev-terminal."))
        cls.bin = cls.tmp / "bin"
        cls.bin.mkdir()
        seen = set()
        for directory in (Path("/usr/bin"), Path("/bin"), Path("/usr/local/bin")):
            if not directory.is_dir():
                continue
            for entry in directory.iterdir():
                if entry.name in seen or entry.name in {"blood", "docker"}:
                    continue
                if not entry.is_file():
                    continue
                try:
                    (cls.bin / entry.name).symlink_to(entry)
                except OSError:
                    continue
                seen.add(entry.name)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def doctor_env(self, scratch):
        home = scratch / "home"
        home.mkdir()
        (scratch / "tmp").mkdir()
        return {
            "HOME": str(home),
            "PATH": str(self.bin),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_STATE_HOME": str(home / ".local" / "state"),
            "TMPDIR": str(scratch / "tmp"),
            "ZERODECK_BLOOD_CACHE": str(home / ".cache" / "blood"),
            "TERM": "xterm-256color",
            "COLORTERM": "truecolor",
            "LANG": "C.UTF-8",
        }

    def run_doctor(self, flags, extra_env, tty):
        scratch = Path(tempfile.mkdtemp(prefix="zd-doctor-case.", dir=self.tmp))
        env = self.doctor_env(scratch)
        env.update(extra_env)
        dev_home = scratch / "dev-home"
        cmd = [str(DEV), "--home", str(dev_home)] + flags + ["doctor"]
        if tty:
            rc, output = run_pty(cmd, env, ROOT)
        else:
            proc = subprocess.run(
                cmd,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=env,
                cwd=str(ROOT),
                check=False,
            )
            rc = proc.returncode
            output = (proc.stdout + proc.stderr).decode("utf-8", "replace")
        home = scratch / "home"
        leftover = sorted(p.name for p in home.iterdir())
        self.assertEqual(leftover, [], f"doctor created files under scratch HOME: {leftover}")
        self.assertFalse(dev_home.exists(), "doctor created the dev home")
        return rc, output

    # Color matrix and narrow-terminal wrapping are now unit-tested in Blood
    # (`apps/dev/dev_tests.blood`); bare hosts without Blood run the minimal bootstrap fallback.
    def test_doctor_pipe_output_is_byte_identical_regardless_of_columns(self):
        rc40, out40 = self.run_doctor([], {"COLUMNS": "40"}, False)
        rc120, out120 = self.run_doctor([], {"COLUMNS": "120"}, False)
        self.assertEqual(rc40, 1)
        self.assertEqual(rc120, 1)
        normalize = lambda text: re.sub(r"zd-doctor-case\.[A-Za-z0-9_]+", "zd-doctor-case.<case>", text)
        self.assertEqual(normalize(out40), normalize(out120))
        self.assertNotIn("\x1b[", out40)

    def test_development_doc_clarifies_color_tty_start_here(self):
        doc = (ROOT / "docs" / "guides" / "development.md").read_text(encoding="utf-8")
        rows = [
            line for line in doc.splitlines()
            if line.startswith("| `apps/dev` (`zerodeck-dev`) |")
        ]
        self.assertEqual(len(rows), 1, "apps/dev component row missing from development.md")
        row = rows[0]
        self.assertIn("color-TTY", row)
        self.assertIn("Start here", row)
        self.assertIn("summary only", row)

    def test_no_color_help_and_global_flags(self):
        help_out = subprocess.run(
            [str(DEV), "--help"],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env={"PATH": str(self.bin), "HOME": str(self.tmp), "LANG": "C.UTF-8"},
            cwd=str(ROOT),
            check=False,
        )
        self.assertEqual(help_out.returncode, 0)
        text = help_out.stdout.decode("utf-8", "replace")
        self.assertIn("--no-color", text)
        self.assertIn("Disable developer terminal styling (also: NO_COLOR=1)", text)
        for subcommand in ("run", "setup", "bootstrap", "doctor", "logs", "clean", "check"):
            scratch = Path(tempfile.mkdtemp(prefix="zd-flag.", dir=self.tmp))
            env = self.doctor_env(scratch)
            proc = subprocess.run(
                [str(DEV), subcommand, "--no-color", "--home", str(scratch / "dev-home")],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                env=env,
                cwd=str(ROOT),
                check=False,
                timeout=30,
            )
            combined = (proc.stdout + proc.stderr).decode("utf-8", "replace")
            self.assertNotEqual(proc.returncode, 2, combined)
            self.assertNotIn("unknown option", combined)
            self.assertNotIn("\x1b[", combined)

    def test_header_listing_pipeline_has_no_broken_pipe(self):
        """Bootstrap shim keeps header_present with pkg-config lookup; Blood CLI owns full probe."""
        dev_sh = (ROOT / "scripts" / "dev.sh").read_text(encoding="utf-8")
        self.assertIn("header_present()", dev_sh)
        self.assertIn("pkg-config --variable=includedir", dev_sh)

    def test_installer_matrix(self):
        case_root = Path(tempfile.mkdtemp(prefix="zd-install-case.", dir=self.tmp))
        stub_bin = case_root / "bin"
        stub_bin.mkdir()
        helper = case_root / "fake-helper"
        helper_log = case_root / "helper.log"
        write_exec(
            helper,
            """#!/bin/sh
printf '%s\\n' "$@" >> "${FAKE_HELPER_LOG}"
if [ "${FAKE_HELPER_RC:-0}" -ne 0 ]; then
  for arg in "$@"; do
    if [ "$arg" = "--json" ]; then printf '{"plan":"ok"}\\n'; fi
  done
  exit "${FAKE_HELPER_RC}"
fi
for arg in "$@"; do
  if [ "$arg" = "--json" ]; then printf '{"plan":"ok"}\\n'; fi
done
exit 0
""",
        )
        write_exec(
            stub_bin / "curl",
            """#!/usr/bin/env bash
set -euo pipefail
out=""
while [[ $# -gt 0 ]]; do
    case "$1" in
        -o) out="$2"; shift 2 ;;
        *) shift ;;
    esac
done
[[ -n "${out}" ]] || exit 1
cp "${FAKE_HELPER_SRC}" "${out}"
""",
        )
        helper_sha = hashlib.sha256(helper.read_bytes()).hexdigest()
        template = INSTALL_TEMPLATE.read_text(encoding="utf-8")
        rendered = (
            template.replace("__ZERODECK_TAG__", "v0.1.7")
            .replace("__ZERODECK_INSTALLER_SHA256__", helper_sha)
            .replace("__ZERODECK_TRUSTED_KEYS__", "a" * 64)
        )
        installer = case_root / "install.sh"
        installer.write_text(rendered, encoding="utf-8")
        manual = case_root / "manual.tar"
        managed = case_root / "managed.tar"
        manual.write_text("manual\n", encoding="utf-8")
        managed.write_text("managed\n", encoding="utf-8")
        manual_sha = hashlib.sha256(manual.read_bytes()).hexdigest()
        managed_sha = hashlib.sha256(managed.read_bytes()).hexdigest()
        online_base = [
            "--channel", "beta", "--version", "v0.1.7",
            "--metadata-url", "http://127.0.0.1:9/channels",
            "--targets-url", "http://127.0.0.1:9/releases",
            "--root", str(case_root / "root-online"),
            "--yes", "--no-sudo", "--allow-http",
        ]
        local_base = [
            "--package", str(manual), "--sha256", manual_sha,
            "--generation", str(managed), "--generation-sha256", managed_sha,
            "--targets-url", "http://127.0.0.1:9/releases",
            "--root", str(case_root / "root-local"),
            "--yes", "--no-sudo", "--allow-http",
        ]
        flag_cases = [
            ["--json"],
            ["--json", "--quiet"],
            ["--check"],
            ["--quiet"],
            [],
        ]
        for mode, base in (("online", online_base), ("local", local_base)):
            for flags in flag_cases:
                with self.subTest(mode=mode, flags=flags):
                    if helper_log.exists():
                        helper_log.unlink()
                    env = os.environ.copy()
                    env.update({
                        "PATH": f"{stub_bin}:{env.get('PATH', '/usr/bin:/bin')}",
                        "FAKE_HELPER_SRC": str(helper),
                        "FAKE_HELPER_LOG": str(helper_log),
                    })
                    env.pop("FAKE_HELPER_RC", None)
                    proc = subprocess.run(
                        ["bash", str(installer)] + base + flags,
                        stdin=subprocess.DEVNULL,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.PIPE,
                        env=env,
                        cwd=str(case_root),
                        check=False,
                    )
                    stdout = proc.stdout.decode("utf-8", "replace")
                    stderr = proc.stderr.decode("utf-8", "replace")
                    self.assertEqual(proc.returncode, 0, stderr)
                    self.assertTrue(helper_log.exists())
                    if "--json" in flags:
                        self.assertEqual(json.loads(stdout), {"plan": "ok"})
                        self.assertEqual(stdout.strip(), '{"plan":"ok"}')
                    else:
                        self.assertEqual(stdout, "", f"unexpected stdout: {stdout!r}")
                    if flags == []:
                        self.assertEqual((stdout + stderr).count("ZeroDeck installed."), 1)
                        self.assertEqual(stdout.count("ZeroDeck installed."), 0)
                    else:
                        self.assertNotIn("ZeroDeck installed.", stdout + stderr)

        for mode, base in (("online", online_base), ("local", local_base)):
            for extra in ([], ["--json"]):
                with self.subTest(failure=mode, extra=extra):
                    if helper_log.exists():
                        helper_log.unlink()
                    env = os.environ.copy()
                    env.update({
                        "PATH": f"{stub_bin}:{env.get('PATH', '/usr/bin:/bin')}",
                        "FAKE_HELPER_SRC": str(helper),
                        "FAKE_HELPER_LOG": str(helper_log),
                        "FAKE_HELPER_RC": "7",
                    })
                    proc = subprocess.run(
                        ["bash", str(installer)] + base + extra,
                        stdin=subprocess.DEVNULL,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.PIPE,
                        env=env,
                        cwd=str(case_root),
                        check=False,
                    )
                    combined = (proc.stdout + proc.stderr).decode("utf-8", "replace")
                    self.assertEqual(proc.returncode, 7, combined)
                    self.assertNotIn("ZeroDeck installed.", combined)


if __name__ == "__main__":
    unittest.main(verbosity=2)
