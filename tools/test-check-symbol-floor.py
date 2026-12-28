#!/usr/bin/env python3
"""Fixture and regression tests for tools/check-symbol-floor.sh."""
from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CHECK = ROOT / "tools" / "check-symbol-floor.sh"

BASE_FIXTURE = """\
Version symbols section '.gnu.version' contains 4 entries:
 Addr: 0x0000000000001000  Offset: 0x00001000  Link: 3 (.dynsym)
  000:   0 (*local*)       2 (GLIBC_2.34)    3 (OPENSSL_3.0.0) 1 (*global*)

Version needs section '.gnu.version_r' contains 3 entries:
 Addr: 0x0000000000001200  Offset: 0x00001200  Link: 7 (.dynstr)
  000000: Version: 1  File: libssl.so.3  Cnt: 1
  0x0030:   Name: OPENSSL_3.0.0  Flags: none  Version: 16
  0x0010: Version: 1  File: libcrypto.so.3  Cnt: 1
  0x0040:   Name: OPENSSL_3.0.9  Flags: none  Version: 15
  0x0020: Version: 1  File: libc.so.6  Cnt: 3
  0x0050:   Name: GLIBC_2.2.5  Flags: none  Version: 3
  0x0060:   Name: GLIBC_2.34  Flags: none  Version: 2
  0x0070:   Name: GLIBC_ABI_DT_RELR  Flags: none  Version: 17
"""


def run_stdin(label: str, text: str, *extra: str) -> subprocess.CompletedProcess[str]:
    """Runs the checker in `--stdin` mode with `text` as fake `readelf -V` output."""
    return subprocess.run(
        [str(CHECK), "--stdin", label, *extra],
        input=text,
        text=True,
        capture_output=True,
        check=False,
    )


def assert_ok(name: str, text: str, expect: str, *extra: str) -> None:
    """Asserts the checker exits 0 and mentions `expect` in stdout."""
    res = run_stdin(name, text, *extra)
    if res.returncode != 0:
        raise AssertionError(
            f"[{name}] expected exit 0, got {res.returncode}:\n{res.stdout}{res.stderr}"
        )
    if expect not in res.stdout:
        raise AssertionError(f"[{name}] expected {expect!r} in stdout, got:\n{res.stdout}")
    print(f"ok: {name}")


def assert_fail(name: str, text: str, expect: str, *extra: str) -> None:
    """Asserts the checker exits non-zero and includes `expect` in its output."""
    res = run_stdin(name, text, *extra)
    if res.returncode == 0:
        raise AssertionError(f"[{name}] expected failure, but passed:\n{res.stdout}{res.stderr}")
    combined = res.stdout + res.stderr
    if expect not in combined:
        raise AssertionError(f"[{name}] expected {expect!r} in output, got:\n{combined}")
    print(f"ok: {name}")


def main() -> int:
    """Runs the symbol-floor fixture matrix and returns 0 only if every case passes."""
    # 1. Valid baseline at the bookworm ceiling (GLIBC_2.34 + DT_RELR, OPENSSL_3.0.9).
    assert_ok("baseline passes", BASE_FIXTURE, "GLIBC_2.34 (+DT_RELR>=2.36) OPENSSL_3.0.9")

    # 2. Exact GLIBC_2.36 ceiling passes.
    glibc_236 = BASE_FIXTURE.replace("GLIBC_2.34", "GLIBC_2.36")
    assert_ok("glibc 2.36 passes", glibc_236, "GLIBC_2.36")

    # 3. GLIBC_2.38 (e.g. Ubuntu 24.04/26.04 symbol leak) fails.
    glibc_238 = BASE_FIXTURE.replace("GLIBC_2.34", "GLIBC_2.38")
    assert_fail("glibc 2.38 rejected", glibc_238, "requires GLIBC_2.38 (exceeds floor 2.36)")

    # 4. GLIBC_2.43 (Ubuntu 26.04) fails.
    glibc_243 = BASE_FIXTURE.replace("GLIBC_2.34", "GLIBC_2.43")
    assert_fail("glibc 2.43 rejected", glibc_243, "requires GLIBC_2.43 (exceeds floor 2.36)")

    # 5. Numeric tuple comparison (2.100 > 2.36, 3.0.10 > 3.0.9).
    glibc_2100 = BASE_FIXTURE.replace("GLIBC_2.34", "GLIBC_2.100")
    assert_fail("glibc 2.100 rejected", glibc_2100, "requires GLIBC_2.100")
    openssl_3010 = BASE_FIXTURE.replace("OPENSSL_3.0.9", "OPENSSL_3.0.10")
    assert_fail("openssl 3.0.10 rejected", openssl_3010, "requires OPENSSL_3.0.10 (exceeds floor 3.0.9)")

    # 6. OPENSSL_3.5.0 (Ubuntu 26.04 OpenSSL 3.5) fails.
    openssl_350 = BASE_FIXTURE.replace("OPENSSL_3.0.9", "OPENSSL_3.5.0")
    assert_fail("openssl 3.5.0 rejected", openssl_350, "requires OPENSSL_3.5.0 (exceeds floor 3.0.9)")

    # 7. GLIBCXX_* rejected by default (libstdc++ is not in runtime).
    glibcxx = BASE_FIXTURE + (
        "  0x0080: Version: 1  File: libstdc++.so.6  Cnt: 1\n"
        "  0x0090:   Name: GLIBCXX_3.4.32  Flags: none  Version: 18\n"
    )
    assert_fail("glibcxx rejected by default", glibcxx, "requires GLIBCXX_3.4.32 (disallowed")
    assert_ok("glibcxx allowed with override", glibcxx, "GLIBCXX_3.4.32", "--max-glibcxx", "3.4.32")
    assert_fail(
        "glibcxx exceeding override rejected",
        glibcxx,
        "requires GLIBCXX_3.4.32 (exceeds floor 3.4.30)",
        "--max-glibcxx",
        "3.4.30",
    )

    # 8. DT_RELR rejected when max-glibc < 2.36.
    assert_fail(
        "dt_relr rejected below glibc 2.36",
        BASE_FIXTURE,
        "requires GLIBC_ABI_DT_RELR (needs glibc >= 2.36, floor is 2.34)",
        "--max-glibc",
        "2.34",
    )

    # 9. Missing .gnu.version_r fails closed.
    assert_fail("missing .gnu.version_r rejected", "empty\n", "missing .gnu.version_r")

    # 10. Unrecognized GLIBC_ABI_* fails closed.
    abi_unknown = BASE_FIXTURE.replace("GLIBC_ABI_DT_RELR", "GLIBC_ABI_FUTURE")
    assert_fail("unknown GLIBC_ABI rejected", abi_unknown, "unrecognized glibc ABI tag GLIBC_ABI_FUTURE")

    # 11. Ignore non-version_r sections (e.g. a trailing version definition or noise).
    trailing = (
        "Version needs section '.gnu.version_r' contains 1 entries:\n"
        "  0x0000: Version: 1  File: libc.so.6  Cnt: 1\n"
        "  0x0010:   Name: GLIBC_2.34  Flags: none  Version: 2\n"
        "\n"
        "Other section '.note.test':\n"
        "  Name: GLIBC_2.99  Flags: none\n"
    )
    assert_ok("ignores non-version_r section", trailing, "GLIBC_2.34")

    print("test-check-symbol-floor: ok (14/14)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
