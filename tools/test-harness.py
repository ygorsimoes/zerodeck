#!/usr/bin/env python3
"""Run `blood test` while surfacing runtime environmental skips.

Blood 0.0.22 only supports compile-time `@skip` metadata; tests that detect a missing
environment (non-root uid, absent kernel file or lifecycle env vars) used to return silently
and count as passes. They now call a local `test_skip(reason)` helper that emits the structured
`BLOOD_TEST_SKIP_V1 <reason>` marker through `dbg`. This harness adds `--show-output` so the
markers are visible, counts them per test, replaces those pass rows with explicit
`skipped <test>: <reason>` lines, and rewrites the final summary counters (`skipped=N`).
"""

from __future__ import annotations

import os
import re
import subprocess
import sys

ANSI_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
HEADER_RE = re.compile(r"^(.*?) \(depth \d+, [^)]+\) (?:native|vm|release|guarded|auto)\s*$")
SUMMARY_RE = re.compile(
    r"^(?:(ok|fail) )?(listed=\d+ picked=\d+ executed=)(\d+)( passed=)(\d+)"
    r"( failed=\d+ skipped=)(\d+)( refused=\d+.*)$"
)
MARKER = "BLOOD_TEST_SKIP_V1 "
PASS_RE = re.compile(r"^\s+pass cases=\d+(\s|$)")


def strip_ansi(text: str) -> str:
    return ANSI_RE.sub("", text)


def main() -> int:
    args = sys.argv[1:]
    user_show = "--show-output" in args
    run_args = list(args)
    if not user_show:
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

    outputs: list[str] = []
    skipped: list[tuple[str, str]] = []
    block_name: str | None = None
    block_lines: list[str] = []
    block_skips: list[str] = []
    block_pass = False

    def flush_block() -> None:
        nonlocal block_name, block_lines, block_skips, block_pass
        if block_name is None:
            return
        if block_skips:
            for reason in block_skips:
                skipped.append((block_name, reason))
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
            for name, reason in skipped:
                outputs.append(f"skipped {name}: {reason}")
            executed = int(summary.group(3))
            passed = int(summary.group(5))
            skipped_base = int(summary.group(7))
            n = len(skipped)
            executed = max(0, executed - n)
            passed = max(0, passed - n)
            prefix = f"{summary.group(1)} " if summary.group(1) else ""
            rewritten = (
                f"{prefix}{summary.group(2)}{executed}"
                f"{summary.group(4)}{passed}{summary.group(6)}{skipped_base + n}"
                f"{summary.group(8)}"
            )
            outputs.append(rewritten)
            continue
        if block_name is not None:
            block_lines.append(line)
            if PASS_RE.match(clean):
                block_pass = True
            marker_at = line.find(MARKER)
            if marker_at >= 0:
                block_skips.append(line[marker_at + len(MARKER):].strip())
            continue
        outputs.append(line)

    flush_block()
    for line in outputs:
        print(line)
    return rc


if __name__ == "__main__":
    sys.exit(main())
