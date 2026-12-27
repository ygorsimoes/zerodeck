#!/usr/bin/env python3
"""Negative regression tests for tools/check-graph.sh (finding #7).

Copies the workspace metadata/sources into a temporary directory, injects one
forbidden violation per test case, and asserts tools/check-graph.sh rejects it
with the expected diagnostic.
"""
from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHECK_GRAPH = ROOT / "tools" / "check-graph.sh"


def copy_workspace(dst: Path) -> None:
    shutil.copy2(ROOT / "workspace.blood", dst / "workspace.blood")
    shutil.copy2(ROOT / "package.lock", dst / "package.lock")
    for rel in ("apps", "packages", "tools/dto-gen"):
        src_dir = ROOT / rel
        if src_dir.exists():
            shutil.copytree(src_dir, dst / rel)


def run_check(ws: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(CHECK_GRAPH), str(ws)],
        text=True,
        capture_output=True,
        check=False,
    )


def mutate_and_assert(name: str, mutate, expected_substring: str) -> None:
    with tempfile.TemporaryDirectory(prefix="zd-check-graph-") as tmp:
        ws = Path(tmp)
        copy_workspace(ws)
        mutate(ws)
        res = run_check(ws)
        if res.returncode == 0:
            raise AssertionError(f"[{name}] expected failure, but check-graph passed!")
        combined = res.stderr + res.stdout
        if expected_substring not in combined:
            raise AssertionError(
                f"[{name}] expected diagnostic containing {expected_substring!r}, got:\n{combined}"
            )
    print(f"ok: {name}")


def main() -> int:
    # Sanity: clean copy must pass.
    with tempfile.TemporaryDirectory(prefix="zd-check-graph-clean-") as tmp:
        ws = Path(tmp)
        copy_workspace(ws)
        res = run_check(ws)
        if res.returncode != 0:
            print(res.stderr + res.stdout, file=sys.stderr)
            raise AssertionError("clean workspace copy failed check-graph.sh")
    print("ok: clean baseline")

    # (a) External test_only provider `verify` given caps above package.lock.
    def inject_test_only_caps(ws: Path) -> None:
        manifest = ws / "packages/contracts/package.blood"
        text = manifest.read_text(encoding="utf-8")
        if 'name: "verify"' in text:
            text = text.replace(
                'Dep { name: "verify"',
                'Dep { name: "verify", caps: [.Fs]',
                1,
            )
            # avoid duplicate caps if already present
            import re
            text = re.sub(
                r'(Dep\s*\{\s*name:\s*"verify"[^}]*?)caps:\s*\[\s*\]',
                r'\1caps: [.Fs]',
                text,
                count=1,
            )
            manifest.write_text(text, encoding="utf-8")
        else:
            # Put inside existing test_deps list or add it.
            if "test_deps:" in text:
                text = text.replace(
                    "test_deps: [",
                    'test_deps: [\n        Dep { name: "verify", source: .Blood, caps: [.Fs] }',
                    1,
                )
            else:
                text = text.replace(
                    "caps: []",
                    'caps: []\n    test_deps: [\n        Dep { name: "verify", source: .Blood, caps: [.Fs] }\n    ]',
                    1,
                )
            manifest.write_text(text, encoding="utf-8")

    mutate_and_assert(
        "external test_only dep caps above lock",
        inject_test_only_caps,
        "above the lock",
    )

    # (b1) Extern symbol in .blood missing from ffi.symbols.
    def inject_undeclared_extern(ws: Path) -> None:
        src = ws / "packages/platform/notify/notify.blood"
        text = src.read_text(encoding="utf-8")
        text = text.replace(
            'fn unsetenv_raw(name: std.ffi.CStr) -> i32 = "unsetenv";',
            'fn unsetenv_raw(name: std.ffi.CStr) -> i32 = "unsetenv";\n    fn sneaked() -> i32 = "zc_sneaked_sym";',
            1,
        )
        src.write_text(text, encoding="utf-8")

    mutate_and_assert(
        "extern symbol missing from ffi.symbols",
        inject_undeclared_extern,
        "zc_sneaked_sym",
    )

    # (b2) Extra .c file on disk outside ALLOWED_C_SHIMS.
    def inject_extra_c_file(ws: Path) -> None:
        (ws / "packages/platform/storage/evil.c").write_text("int evil(void) { return 0; }\n", encoding="utf-8")

    mutate_and_assert(
        "extra .c file outside ALLOWED_C_SHIMS",
        inject_extra_c_file,
        "ALLOWED_C_SHIMS",
    )

    # (c) test_caps exceeding ceiling on a pure package.
    def inject_excess_test_caps(ws: Path) -> None:
        manifest = ws / "packages/contracts/package.blood"
        text = manifest.read_text(encoding="utf-8")
        text = text.replace("test_caps: []", "test_caps: [.Net]", 1)
        manifest.write_text(text, encoding="utf-8")

    mutate_and_assert(
        "test_caps exceeding ceiling",
        inject_excess_test_caps,
        "test_caps",
    )

    # (d) Unauthorized Grant in workspace.blood.
    def inject_workspace_grant(ws: Path) -> None:
        ws_file = ws / "workspace.blood"
        text = ws_file.read_text(encoding="utf-8")
        text = text.replace(
            'Grant { via: ["http", "tls.io"], caps: [.Fs, .Net] }',
            'Grant { via: ["http", "tls.io"], caps: [.Fs, .Net] }\n        Grant { via: ["evil", "pkg"], caps: [.Process] }',
            1,
        )
        ws_file.write_text(text, encoding="utf-8")

    mutate_and_assert(
        "unauthorized Grant in workspace.blood",
        inject_workspace_grant,
        "Grant not authorized",
    )

    print("test-check-graph: ok (6/6)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
