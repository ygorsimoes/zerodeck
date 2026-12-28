#!/usr/bin/env python3
"""Run `blood test` while surfacing and classifying runtime environmental skips.

Blood only supports compile-time `@skip` metadata; tests that detect a missing
environment (non-root uid, absent kernel file or lifecycle env vars) used to return silently
and count as passes. They now emit the structured `BLOOD_TEST_SKIP_V1 <reason>` marker through
`dbg`. This harness adds `--show-output` so the markers are visible, classifies each skip by
cause (`root`, `platform`, `feature`, `other`), replaces those pass rows with explicit
`skipped [<category>] <test>: <reason>` lines, rewrites the final summary counters
(`skipped=N`), prints a `skip categories:` breakdown, and fails closed on any skip reason not
in the approved allowlist.

Checked-in repository skip inventory (30 marker callsites across 29 unique tests in 11 files;
27 fire on non-root Linux without lifecycle env vars, 2 fire on root Linux without them):

| Category | Marker reason | File (callsites) |
| --- | --- | --- |
| root | `requires root privileges` | `apps/controller/operations_tests.blood` (9) |
| root | `requires root privileges` | `apps/controller/network_tests.blood` (2) |
| root | `requires root privileges` | `apps/controller/cli_validation_tests.blood` (1) |
| root | `requires root privileges` | `apps/installer/installer_tests.blood` (6) |
| root | `requires root privileges` | `apps/installer/security_w3_tests.blood` (2) |
| root | `requires root privileges` | `apps/installer/online_tests.blood` (2) |
| root | `requires root privileges` | `apps/daemon/vertical_slice_tests.blood` (1) |
| root | `requires root privileges` | `apps/daemon/security_w3_tests.blood` (2) |
| root | `requires root privileges` | `packages/platform/processes/spawn_tests.blood` (1) |
| root | `requires non-root privileges` | `apps/installer/installer_tests.blood` (1) |
| feature | `requires ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED` | `apps/installer/qualification_tests.blood` (2 in 1 test) |
| platform | `requires Linux kernel boot_id at /proc/sys/kernel/random/boot_id` | `packages/lifecycle/boot_fs/boot_fs_tests.blood` (1) |
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from collections import Counter
from dataclasses import dataclass

ANSI_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
HEADER_RE = re.compile(r"^(.*?) \(depth \d+, [^)]+\) (?:native|vm|release|guarded|auto)\s*$")
SUMMARY_RE = re.compile(
    r"^(?:(ok|fail) )?(listed=\d+ picked=\d+ executed=)(\d+)( passed=)(\d+)"
    r"( failed=\d+ skipped=)(\d+)( refused=\d+.*)$"
)
MARKER = "BLOOD_TEST_SKIP_V1 "
PASS_RE = re.compile(r"^\s+pass cases=\d+(\s|$)")

ROOT_RE = re.compile(r"\b(?:non-?root|root)\s+privileges?\b", re.IGNORECASE)
PLATFORM_RE = re.compile(
    r"\b(?:linux|kernel|macos|darwin|windows|freebsd|procfs|boot_id)\b|/proc/",
    re.IGNORECASE,
)
FEATURE_RE = re.compile(r"\b[A-Z][A-Z0-9]*_[A-Z0-9_]+\b|\bfeature\b")

# Exact approved skip reasons present in this repository. Any skip whose raw reason is not in
# the active allowlist causes the harness to exit non-zero unless `--allow-unexpected-skips` is
# passed.
DEFAULT_ALLOWED_SKIP_REASONS: tuple[str, ...] = (
    "requires root privileges",
    "requires non-root privileges",
    "requires ZERODECK_LIFECYCLE_MANUAL and ZERODECK_LIFECYCLE_MANAGED",
    "requires Linux kernel boot_id at /proc/sys/kernel/random/boot_id",
)


@dataclass(frozen=True)
class SkipRecord:
    """One runtime-skipped test with its raw server reason and derived category."""

    test: str
    category: str
    reason: str


@dataclass(frozen=True)
class HarnessOptions:
    """Parsed harness CLI options and the `blood test` arguments to forward."""

    blood_args: list[str]
    allowed_reasons: frozenset[str]
    fail_on_unexpected: bool
    stdin_mode: bool
    stdin_rc: int
    user_show: bool


@dataclass(frozen=True)
class ProcessResult:
    """Rewritten `blood test` output plus the skips observed and the resulting exit code."""

    lines: list[str]
    skipped: list[SkipRecord]
    unexpected: list[SkipRecord]
    category_counts: dict[str, int]
    exit_code: int


def strip_ansi(text: str) -> str:
    """Removes ANSI SGR/CSI escape sequences before matching markers and summaries."""
    return ANSI_RE.sub("", text)


def classify_skip(reason: str) -> str:
    """Classify a `BLOOD_TEST_SKIP_V1` reason into a stable cause category."""
    normalized = reason.strip()
    if ROOT_RE.search(normalized):
        return "root"
    if PLATFORM_RE.search(normalized):
        return "platform"
    if FEATURE_RE.search(normalized):
        return "feature"
    return "other"


def parse_harness_args(argv: list[str]) -> HarnessOptions:
    """Split harness-specific flags from arguments forwarded to `blood test`."""
    blood_args: list[str] = []
    extra_allowed: list[str] = []
    use_default_allowlist = True
    fail_on_unexpected = True
    stdin_mode = False
    stdin_rc = 0

    idx = 0
    while idx < len(argv):
        arg = argv[idx]
        if arg == "--":
            blood_args.extend(argv[idx + 1 :])
            break
        if arg == "--allow-skip-reason":
            if idx + 1 >= len(argv):
                raise ValueError("--allow-skip-reason requires a value")
            extra_allowed.append(argv[idx + 1].strip())
            idx += 2
            continue
        if arg.startswith("--allow-skip-reason="):
            extra_allowed.append(arg.split("=", 1)[1].strip())
            idx += 1
            continue
        if arg == "--no-default-allowlist":
            use_default_allowlist = False
            idx += 1
            continue
        if arg == "--forbid-unexpected-skips":
            fail_on_unexpected = True
            idx += 1
            continue
        if arg == "--allow-unexpected-skips":
            fail_on_unexpected = False
            idx += 1
            continue
        if arg == "--stdin":
            stdin_mode = True
            idx += 1
            continue
        if arg == "--rc":
            if idx + 1 >= len(argv):
                raise ValueError("--rc requires an integer value")
            stdin_rc = int(argv[idx + 1])
            idx += 2
            continue
        if arg.startswith("--rc="):
            stdin_rc = int(arg.split("=", 1)[1])
            idx += 1
            continue
        blood_args.append(arg)
        idx += 1

    allowed = set(DEFAULT_ALLOWED_SKIP_REASONS) if use_default_allowlist else set()
    allowed.update(reason for reason in extra_allowed if reason)
    user_show = "--show-output" in blood_args
    return HarnessOptions(
        blood_args=blood_args,
        allowed_reasons=frozenset(allowed),
        fail_on_unexpected=fail_on_unexpected,
        stdin_mode=stdin_mode,
        stdin_rc=stdin_rc,
        user_show=user_show,
    )


def count_skip_categories(skipped: list[SkipRecord]) -> Counter[str]:
    """Counts unique skipped tests per category, deduplicating repeated markers in one test."""
    counts: Counter[str] = Counter()
    seen_tests: set[str] = set()
    for record in skipped:
        if record.test != "<unknown>":
            if record.test in seen_tests:
                continue
            seen_tests.add(record.test)
        counts[record.category] += 1
    return counts


def process_output(
    raw_lines: list[str],
    rc: int,
    *,
    user_show: bool = False,
    allowed_reasons: frozenset[str] = frozenset(DEFAULT_ALLOWED_SKIP_REASONS),
    fail_on_unexpected: bool = True,
) -> ProcessResult:
    """Parse `blood test` output, classify skips, rewrite counters, and enforce allowlist."""
    outputs: list[str] = []
    skipped: list[SkipRecord] = []
    skipped_blocks = 0
    passed_skipped_blocks = 0
    block_name: str | None = None
    block_lines: list[str] = []
    block_skips: list[str] = []
    block_pass = False

    def flush_block() -> None:
        nonlocal block_name, block_lines, block_skips, block_pass
        nonlocal skipped_blocks, passed_skipped_blocks
        if block_name is None:
            return
        if block_skips:
            skipped_blocks += 1
            if block_pass:
                passed_skipped_blocks += 1
            for reason in block_skips:
                skipped.append(SkipRecord(block_name, classify_skip(reason), reason))
            if not block_pass:
                outputs.extend(line.rstrip("\n") for line in block_lines)
        elif user_show or not block_pass:
            outputs.extend(line.rstrip("\n") for line in block_lines)
        block_name = None
        block_lines = []
        block_skips = []
        block_pass = False

    for raw in raw_lines:
        line = raw.rstrip("\n")
        clean = strip_ansi(line)
        header = HEADER_RE.match(clean)
        if header:
            flush_block()
            block_name = header.group(1).strip()
            block_lines = [line]
            block_skips = []
            block_pass = False
            continue
        summary = SUMMARY_RE.match(clean)
        if summary:
            flush_block()
            for record in skipped:
                outputs.append(f"skipped [{record.category}] {record.test}: {record.reason}")
            executed = int(summary.group(3))
            passed = int(summary.group(5))
            skipped_base = int(summary.group(7))
            executed = max(0, executed - skipped_blocks)
            passed = max(0, passed - passed_skipped_blocks)
            prefix = f"{summary.group(1)} " if summary.group(1) else ""
            rewritten = (
                f"{prefix}{summary.group(2)}{executed}"
                f"{summary.group(4)}{passed}{summary.group(6)}{skipped_base + skipped_blocks}"
                f"{summary.group(8)}"
            )
            outputs.append(rewritten)
            if skipped:
                counts = count_skip_categories(skipped)
                breakdown = " ".join(f"{cat}={counts[cat]}" for cat in sorted(counts))
                outputs.append(f"skip categories: {breakdown}")
            continue
        marker_at = clean.find(MARKER)
        if block_name is not None:
            block_lines.append(line)
            if PASS_RE.match(clean):
                block_pass = True
            if marker_at >= 0:
                block_skips.append(clean[marker_at + len(MARKER) :].strip())
            continue
        if marker_at >= 0:
            reason = clean[marker_at + len(MARKER) :].strip()
            skipped.append(SkipRecord("<unknown>", classify_skip(reason), reason))
            skipped_blocks += 1
            continue
        outputs.append(line)

    flush_block()
    counts = count_skip_categories(skipped)
    unexpected = [record for record in skipped if record.reason not in allowed_reasons]
    exit_code = rc
    if exit_code == 0 and fail_on_unexpected and unexpected:
        exit_code = 1
    return ProcessResult(
        lines=outputs,
        skipped=skipped,
        unexpected=unexpected,
        category_counts=dict(sorted(counts.items())),
        exit_code=exit_code,
    )


def main(argv: list[str] | None = None) -> int:
    """Runs `blood test` (or reads stdin), rewrites skip rows and returns the fail-closed code."""
    try:
        opts = parse_harness_args(sys.argv[1:] if argv is None else argv)
    except ValueError as err:
        print(f"test-harness: invalid arguments: {err}", file=sys.stderr)
        return 2

    if opts.stdin_mode:
        raw_lines = sys.stdin.readlines()
        rc = opts.stdin_rc
    else:
        run_args = list(opts.blood_args)
        if not opts.user_show:
            run_args.append("--show-output")
        if "--no-color" not in run_args:
            run_args.append("--no-color")
        env = dict(os.environ)
        env.setdefault("NO_COLOR", "1")
        try:
            proc = subprocess.Popen(
                ["blood", "test", *run_args],
                stdout=subprocess.PIPE,
                stderr=subprocess.STDOUT,
                text=True,
                errors="replace",
                env=env,
            )
        except OSError as err:
            print(f"test-harness: cannot run blood: {err}", file=sys.stderr)
            return 127
        assert proc.stdout is not None
        raw_lines = proc.stdout.readlines()
        rc = proc.wait()

    result = process_output(
        raw_lines,
        rc,
        user_show=opts.user_show,
        allowed_reasons=opts.allowed_reasons,
        fail_on_unexpected=opts.fail_on_unexpected,
    )
    for line in result.lines:
        print(line)
    if opts.fail_on_unexpected and result.unexpected:
        print(
            f"test-harness: FAIL (unexpected skip(s): {len(result.unexpected)})",
            file=sys.stderr,
        )
        for record in result.unexpected:
            print(
                f"  unexpected skipped [{record.category}] {record.test}: {record.reason}",
                file=sys.stderr,
            )
    return result.exit_code


if __name__ == "__main__":
    sys.exit(main())
