#!/usr/bin/env python3
"""Unit tests for tools/fuzz-check.py using real Blood 0.0.24 output samples."""

from __future__ import annotations

import importlib.util
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "tools" / "fuzz-check.py"

SPEC = importlib.util.spec_from_file_location("fuzz_check", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
fuzz_check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fuzz_check)

ARCHIVES_FUZZ_OK = """\
query-v2 test scope=declarations
archives.zip central-directory parser never exposes an entry outside the jail for tape-fuzzed names (depth 0, Direct) vm
  pass cases=691 corpus=103 edges=1278 milestones=0
skipped archives.zip reader never returns an entry path outside the jail for fuzzed names: seed only; use --seeds START:COUNT
ok listed=0 picked=1 executed=1 passed=1 failed=0 skipped=19 refused=0
"""

ARCHIVES_SEEDS_OK = """\
query-v2 test scope=declarations
archives.zip central-directory parser never exposes an entry outside the jail for tape-fuzzed names (depth 0, Direct) native
  pass cases=8
archives.zip reader never returns an entry path outside the jail for fuzzed names (depth 0, Direct) native
  pass cases=8
ok listed=0 picked=2 executed=2 passed=2 failed=0 skipped=18 refused=0
"""

WS_SESSION_FUZZ_OK = """\
query-v2 test scope=declarations
ws_session.arbitrary bytes fed to a session never trap and keep retention bounded (depth 0, Direct) vm
  pass cases=71 corpus=26 edges=510 milestones=0
ws_session.tape-generated frames round-trip through arbitrary decoder read splits (depth 0, Direct) vm
  pass cases=282 corpus=22 edges=395 milestones=0
ok listed=0 picked=2 executed=2 passed=2 failed=0 skipped=19 refused=0
"""

# Real F01 refusal observed on Blood 0.0.24 when a target has only seed-only tests under --fuzz.
SEED_ONLY_REFUSED = """\
query-v2 test scope=declarations
skipped archives.zip reader never returns an entry path outside the jail for fuzzed names: seed only; use --seeds START:COUNT
refused : no matching tests
listed=0 picked=0 executed=0 passed=0 failed=0 skipped=19 refused=1
"""

FUZZ_FAILURE = """\
query-v2 test scope=declarations
ws_session.arbitrary bytes fed to a session never trap and keep retention bounded (depth 0, Direct) vm
  fail --replay deadbeef1234
fail listed=0 picked=1 executed=1 passed=0 failed=1 skipped=19 refused=0
"""


class FuzzCheckTests(unittest.TestCase):
    """Regression tests for fuzz-check parsing, failure classification and stream passthrough."""

    def test_parses_real_archives_and_ws_session_summaries(self) -> None:
        """Extracts all counters from captured Blood fuzz and seed summaries."""
        self.assertEqual(
            fuzz_check.parse_summary(ARCHIVES_FUZZ_OK),
            {
                "listed": 0,
                "picked": 1,
                "executed": 1,
                "passed": 1,
                "failed": 0,
                "skipped": 19,
                "refused": 0,
            },
        )
        self.assertEqual(
            fuzz_check.parse_summary(ARCHIVES_SEEDS_OK),
            {
                "listed": 0,
                "picked": 2,
                "executed": 2,
                "passed": 2,
                "failed": 0,
                "skipped": 18,
                "refused": 0,
            },
        )
        self.assertEqual(
            fuzz_check.parse_summary(WS_SESSION_FUZZ_OK),
            {
                "listed": 0,
                "picked": 2,
                "executed": 2,
                "passed": 2,
                "failed": 0,
                "skipped": 19,
                "refused": 0,
            },
        )

    def test_parses_ansi_wrapped_summary(self) -> None:
        """Ignores ANSI styling around the `ok` status token when parsing counters."""
        text = "\x1b[32mok\x1b[0m listed=0 picked=2 executed=2 passed=2 failed=0 skipped=19 refused=0\n"
        self.assertEqual(fuzz_check.parse_summary(text)["executed"], 2)

    def test_evaluates_success_even_with_seed_only_sibling_skipped(self) -> None:
        """A passing fuzz run is accepted even when seed-only sibling tests were skipped."""
        ok, line = fuzz_check.evaluate_output(
            ARCHIVES_FUZZ_OK, 0, label="packages/platform/archives (fuzz)"
        )
        self.assertTrue(ok)
        self.assertIn("fuzz-check [packages/platform/archives (fuzz)]: ok", line)
        self.assertIn("executed=1 passed=1 failed=0 skipped=19 refused=0", line)

    def test_rejects_seed_only_refusal_even_if_rc_zero(self) -> None:
        """A run with `executed=0`/`refused=1` fails closed even when the process exits 0."""
        ok, line = fuzz_check.evaluate_output(
            SEED_ONLY_REFUSED, 0, label="packages/platform/archives (fuzz)"
        )
        self.assertFalse(ok)
        self.assertIn("executed=0", line)
        self.assertIn("refused=1", line)
        self.assertIn("use --seeds START:COUNT", line)

    def test_rejects_seed_only_refusal_with_rc_two(self) -> None:
        """The CLI exits 1 and reports both `exit=2` and zero-executed reasons."""
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--stdin",
                "--rc",
                "2",
                "--label",
                "seed-only",
            ],
            input=SEED_ONLY_REFUSED,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 1)
        self.assertIn("exit=2", proc.stderr)
        self.assertIn("executed=0", proc.stderr)
        self.assertIn("refused=1", proc.stderr)

    def test_rejects_zero_executed_without_refusal(self) -> None:
        """An empty selection (`executed=0`) is rejected even with no refusal."""
        text = "ok listed=0 picked=0 executed=0 passed=0 failed=0 skipped=5 refused=0\n"
        ok, line = fuzz_check.evaluate_output(text, 0, label="empty")
        self.assertFalse(ok)
        self.assertIn("executed=0", line)

    def test_rejects_failed_test_and_preserves_replay_token_in_stream(self) -> None:
        """Failed runs keep the command's `--replay` token in stdout and report `failed=1`."""
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--label",
                "ws_session (fuzz)",
                "--",
                sys.executable,
                "-c",
                f"import sys; sys.stdout.write({FUZZ_FAILURE!r}); sys.exit(1)",
            ],
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 1)
        self.assertIn("--replay deadbeef1234", proc.stdout)
        self.assertIn("failed=1", proc.stderr)
        self.assertIn("exit=1", proc.stderr)

    def test_rejects_missing_summary(self) -> None:
        """Output without a Blood summary line is rejected as `missing summary line`."""
        ok, line = fuzz_check.evaluate_output("nothing useful\n", 0, label="missing")
        self.assertFalse(ok)
        self.assertIn("missing summary line", line)

    def test_rejects_nonzero_exit_with_passing_summary(self) -> None:
        """A non-zero exit code fails the run even if the summary counters look clean."""
        ok, line = fuzz_check.evaluate_output(WS_SESSION_FUZZ_OK, 1, label="crash-after-summary")
        self.assertFalse(ok)
        self.assertIn("exit=1", line)

    def test_subprocess_passes_on_real_ws_session_output(self) -> None:
        """End-to-end CLI run exits 0 on a real passing ws_session fuzz summary."""
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--label",
                "ws_session (fuzz)",
                "--",
                sys.executable,
                "-c",
                f"import sys; sys.stdout.write({WS_SESSION_FUZZ_OK!r})",
            ],
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 0)
        self.assertIn("fuzz-check [ws_session (fuzz)]: ok", proc.stdout)
        self.assertIn("executed=2 passed=2", proc.stdout)


if __name__ == "__main__":
    unittest.main()
