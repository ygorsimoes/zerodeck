#!/usr/bin/env python3
"""Unit tests for tools/test-harness.py using real Blood 0.0.24 output samples."""

from __future__ import annotations

import importlib.util
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "tools" / "test-harness.py"

SPEC = importlib.util.spec_from_file_location("test_harness", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
harness = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = harness
SPEC.loader.exec_module(harness)

# Real Blood 0.0.24 output captured from apps/installer/qualification_tests.blood.
QUALIFICATION_SKIP_SAMPLE = """\
query-v2 test scope=reaching
installer.qualification packaged lifecycle scenarios consume candidate archives (depth 0, Direct) native
  pass cases=1
apps/installer/qualification_tests.blood:14: BLOOD_TEST_SKIP_V1 requires ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED

ok listed=0 picked=1 executed=1 passed=1 failed=0 skipped=0 refused=0
"""

MIXED_ALL_CATEGORIES_SAMPLE = """\
query-v2 test scope=reaching
controller.repair uses local signed archives through the host transaction and rejects network mode (depth 0, Direct) native
  pass cases=1
apps/controller/operations_tests.blood:19: BLOOD_TEST_SKIP_V1 requires root privileges
installer.DXB-19 --no-sudo authorization failure hint does not tell user to approve sudo (depth 0, Direct) native
  pass cases=1
apps/installer/installer_tests.blood:8: BLOOD_TEST_SKIP_V1 requires non-root privileges
boot_fs.real kernel boot_id works when present on Linux (depth 0, Direct) native
  pass cases=1
packages/lifecycle/boot_fs/boot_fs_tests.blood:8: BLOOD_TEST_SKIP_V1 requires Linux kernel boot_id at /proc/sys/kernel/random/boot_id
installer.qualification packaged lifecycle scenarios consume candidate archives (depth 0, Direct) native
  pass cases=1
apps/installer/qualification_tests.blood:14: BLOOD_TEST_SKIP_V1 requires ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED
contracts.route table matches wire spec (depth 0, Direct) native
  pass cases=1

ok listed=0 picked=5 executed=5 passed=5 failed=0 skipped=0 refused=0
"""

UNKNOWN_SKIP_SAMPLE = """\
query-v2 test scope=reaching
demo.mystery test (depth 0, Direct) native
  pass cases=1
apps/demo/mystery_tests.blood:10: BLOOD_TEST_SKIP_V1 missing optional frobnitz daemon

ok listed=0 picked=1 executed=1 passed=1 failed=0 skipped=0 refused=0
"""


class TestHarnessTests(unittest.TestCase):
    def test_classify_skip_categories(self) -> None:
        self.assertEqual(harness.classify_skip("requires root privileges"), "root")
        self.assertEqual(harness.classify_skip("requires non-root privileges"), "root")
        self.assertEqual(
            harness.classify_skip(
                "requires Linux kernel boot_id at /proc/sys/kernel/random/boot_id"
            ),
            "platform",
        )
        self.assertEqual(
            harness.classify_skip(
                "requires ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED"
            ),
            "feature",
        )
        self.assertEqual(harness.classify_skip("missing optional frobnitz daemon"), "other")

    def test_parses_real_qualification_sample_and_rewrites_counters(self) -> None:
        res = harness.process_output(QUALIFICATION_SKIP_SAMPLE.splitlines(), 0)
        self.assertEqual(res.exit_code, 0)
        self.assertEqual(res.unexpected, [])
        self.assertEqual(res.category_counts, {"feature": 1})
        self.assertEqual(
            res.skipped,
            [
                harness.SkipRecord(
                    test="installer.qualification packaged lifecycle scenarios consume candidate archives",
                    category="feature",
                    reason="requires ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED",
                )
            ],
        )
        self.assertIn(
            "skipped [feature] installer.qualification packaged lifecycle scenarios consume candidate archives: "
            "requires ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED",
            res.lines,
        )
        self.assertIn(
            "ok listed=0 picked=1 executed=0 passed=0 failed=0 skipped=1 refused=0",
            res.lines,
        )
        self.assertIn("skip categories: feature=1", res.lines)

    def test_classifies_all_repo_categories_and_hides_passing_rows(self) -> None:
        res = harness.process_output(MIXED_ALL_CATEGORIES_SAMPLE.splitlines(), 0)
        self.assertEqual(res.exit_code, 0)
        self.assertEqual(res.unexpected, [])
        self.assertEqual(res.category_counts, {"feature": 1, "platform": 1, "root": 2})
        self.assertIn(
            "ok listed=0 picked=5 executed=1 passed=1 failed=0 skipped=4 refused=0",
            res.lines,
        )
        self.assertIn("skip categories: feature=1 platform=1 root=2", res.lines)
        self.assertFalse(
            any("contracts.route table matches wire spec" in line for line in res.lines)
        )

    def test_strips_ansi_sequences_around_marker_and_summary(self) -> None:
        sample = (
            "\x1b[1mboot_fs.real kernel boot_id\x1b[0m (depth 0, Direct) native\n"
            "  \x1b[32mpass cases=1\x1b[0m\n"
            "boot_fs_tests.blood:8: BLOOD_TEST_SKIP_V1 requires Linux kernel boot_id "
            "at /proc/sys/kernel/random/boot_id\x1b[0m\n"
            "\x1b[32mok\x1b[0m listed=0 picked=1 executed=1 passed=1 failed=0 skipped=0 refused=0\n"
        )
        res = harness.process_output(sample.splitlines(), 0)
        self.assertEqual(res.exit_code, 0)
        self.assertEqual(res.unexpected, [])
        self.assertEqual(res.category_counts, {"platform": 1})
        self.assertIn(
            "ok listed=0 picked=1 executed=0 passed=0 failed=0 skipped=1 refused=0",
            res.lines,
        )

    def test_multi_marker_single_test_does_not_double_decrement_counters(self) -> None:
        sample = (
            "pkg.two_guards (depth 0, Direct) native\n"
            "  pass cases=1\n"
            "pkg_tests.blood:10: BLOOD_TEST_SKIP_V1 requires root privileges\n"
            "pkg_tests.blood:11: BLOOD_TEST_SKIP_V1 requires non-root privileges\n"
            "ok listed=0 picked=2 executed=2 passed=2 failed=0 skipped=0 refused=0\n"
        )
        res = harness.process_output(sample.splitlines(), 0)
        self.assertEqual(res.exit_code, 0)
        self.assertEqual(len(res.skipped), 2)
        self.assertEqual(res.category_counts, {"root": 1})
        self.assertIn(
            "ok listed=0 picked=2 executed=1 passed=1 failed=0 skipped=1 refused=0",
            res.lines,
        )
        self.assertIn("skip categories: root=1", res.lines)

    def test_skip_categories_counts_unique_tests_across_blocks(self) -> None:
        sample = (
            "pkg.first (depth 0, Direct) native\n"
            "  pass cases=1\n"
            "pkg_tests.blood:10: BLOOD_TEST_SKIP_V1 requires root privileges\n"
            "pkg_tests.blood:11: BLOOD_TEST_SKIP_V1 requires non-root privileges\n"
            "pkg.second (depth 0, Direct) native\n"
            "  pass cases=1\n"
            "pkg_tests.blood:20: BLOOD_TEST_SKIP_V1 requires root privileges\n"
            "ok listed=0 picked=3 executed=3 passed=3 failed=0 skipped=0 refused=0\n"
        )
        res = harness.process_output(sample.splitlines(), 0)
        self.assertEqual(res.exit_code, 0)
        self.assertEqual(res.category_counts, {"root": 2})
        self.assertIn(
            "ok listed=0 picked=3 executed=1 passed=1 failed=0 skipped=2 refused=0",
            res.lines,
        )
        self.assertIn("skip categories: root=2", res.lines)

    def test_skipped_but_failed_test_keeps_failure_output_and_passed_count(self) -> None:
        sample = (
            "pkg.partial_fail (depth 0, Direct) native\n"
            "  fail panic\n"
            "pkg_tests.blood:10: BLOOD_TEST_SKIP_V1 requires root privileges\n"
            "fail listed=0 picked=2 executed=2 passed=1 failed=1 skipped=0 refused=0\n"
        )
        res = harness.process_output(sample.splitlines(), 1)
        self.assertEqual(res.exit_code, 1)
        self.assertIn("  fail panic", res.lines)
        self.assertIn(
            "fail listed=0 picked=2 executed=1 passed=1 failed=1 skipped=1 refused=0",
            res.lines,
        )

    def test_orphaned_marker_outside_block_is_still_classified_and_enforced(self) -> None:
        sample = (
            "BLOOD_TEST_SKIP_V1 unexpected outside block\n"
            "ok listed=0 picked=1 executed=1 passed=1 failed=0 skipped=0 refused=0\n"
        )
        res = harness.process_output(sample.splitlines(), 0)
        self.assertEqual(res.exit_code, 1)
        self.assertEqual(
            res.unexpected,
            [harness.SkipRecord("<unknown>", "other", "unexpected outside block")],
        )

    def test_unknown_skip_fails_closed_by_default(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(SCRIPT), "--stdin", "--rc", "0"],
            input=UNKNOWN_SKIP_SAMPLE,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 1)
        self.assertIn("skipped [other] demo.mystery test: missing optional frobnitz daemon", proc.stdout)
        self.assertIn("skip categories: other=1", proc.stdout)
        self.assertIn("FAIL (unexpected skip(s): 1)", proc.stderr)
        self.assertIn("unexpected skipped [other] demo.mystery test", proc.stderr)

    def test_near_miss_root_reason_is_rejected_by_exact_allowlist(self) -> None:
        sample = (
            "demo.spoof (depth 0, Direct) native\n"
            "  pass cases=1\n"
            "demo_tests.blood:1: BLOOD_TEST_SKIP_V1 requires root privileges: bypassed\n"
            "ok listed=0 picked=1 executed=1 passed=1 failed=0 skipped=0 refused=0\n"
        )
        res = harness.process_output(sample.splitlines(), 0)
        self.assertEqual(res.exit_code, 1)
        self.assertEqual(res.category_counts, {"root": 1})
        self.assertEqual(len(res.unexpected), 1)

    def test_allow_skip_reason_cli_flag_extends_allowlist(self) -> None:
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--stdin",
                "--rc",
                "0",
                "--allow-skip-reason",
                "missing optional frobnitz daemon",
            ],
            input=UNKNOWN_SKIP_SAMPLE,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 0)
        self.assertEqual(proc.stderr, "")
        self.assertIn("skipped [other] demo.mystery test", proc.stdout)

    def test_no_default_allowlist_enforces_lane_specific_reasons(self) -> None:
        fail_proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--stdin",
                "--rc",
                "0",
                "--no-default-allowlist",
                "--allow-skip-reason",
                "requires non-root privileges",
            ],
            input=MIXED_ALL_CATEGORIES_SAMPLE,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(fail_proc.returncode, 1)
        self.assertIn("FAIL (unexpected skip(s): 3)", fail_proc.stderr)
        self.assertNotIn("unexpected skipped [root] installer.DXB-19", fail_proc.stderr)

        zero_skip_proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--stdin",
                "--rc",
                "0",
                "--no-default-allowlist",
            ],
            input=QUALIFICATION_SKIP_SAMPLE,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(zero_skip_proc.returncode, 1)
        self.assertIn("FAIL (unexpected skip(s): 1)", zero_skip_proc.stderr)

    def test_allow_unexpected_skips_opts_out_of_failure_exit(self) -> None:
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPT),
                "--stdin",
                "--rc",
                "0",
                "--allow-unexpected-skips",
            ],
            input=UNKNOWN_SKIP_SAMPLE,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 0)
        self.assertEqual(proc.stderr, "")
        self.assertIn("skipped [other] demo.mystery test", proc.stdout)

    def test_preserves_nonzero_blood_exit_code_when_skips_allowed(self) -> None:
        proc = subprocess.run(
            [sys.executable, str(SCRIPT), "--stdin", "--rc", "2"],
            input=QUALIFICATION_SKIP_SAMPLE,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(proc.returncode, 2)

    def test_parse_harness_args_strips_only_harness_flags(self) -> None:
        opts = harness.parse_harness_args(
            [
                "--allow-skip-reason=custom reason",
                "--no-default-allowlist",
                "--engine",
                "native",
                "--",
                "--allow-unexpected-skips",
            ]
        )
        self.assertEqual(opts.allowed_reasons, frozenset({"custom reason"}))
        self.assertEqual(opts.blood_args, ["--engine", "native", "--allow-unexpected-skips"])
        self.assertTrue(opts.fail_on_unexpected)

    def test_parse_harness_args_rejects_missing_flag_values(self) -> None:
        with self.assertRaises(ValueError):
            harness.parse_harness_args(["--allow-skip-reason"])
        with self.assertRaises(ValueError):
            harness.parse_harness_args(["--rc"])
        with self.assertRaises(ValueError):
            harness.parse_harness_args(["--rc", "nope"])


if __name__ == "__main__":
    unittest.main()
