#!/usr/bin/env python3
"""Run a Blood fuzz/seed test command and fail closed on empty or refused runs.

In Blood 0.0.25, `--fuzz` and `--seeds START:COUNT` are not combinable:
- `(seed: u64)` tests run only under `--seeds START:COUNT` (skipped under `--fuzz`).
- `(seed: u64, word: u64)` / `(seed: u64, mut t: std.Tape)` tests run under `--fuzz Ns`
  (and also under `--seeds START:COUNT` for fixed seeds).

This helper streams the command output unchanged (preserving `--replay` tokens and skip
diagnostics), parses Blood's summary counters (`listed`, `picked`, `executed`, `passed`,
`failed`, `skipped`, `refused`), prints a single status line, and exits non-zero if:
- the command exits non-zero,
- no summary line is emitted,
- `executed == 0`,
- `failed > 0`, or
- `refused > 0`.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys

ANSI_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
SUMMARY_RE = re.compile(
    r"^(?:(?P<status>ok|fail)\s+)?"
    r"listed=(?P<listed>\d+)\s+"
    r"picked=(?P<picked>\d+)\s+"
    r"executed=(?P<executed>\d+)\s+"
    r"passed=(?P<passed>\d+)\s+"
    r"failed=(?P<failed>\d+)\s+"
    r"skipped=(?P<skipped>\d+)\s+"
    r"refused=(?P<refused>\d+)\b"
)
SEED_ONLY_RE = re.compile(r"^skipped\s+(?P<name>.+?):\s+seed only; use --seeds\b")

COUNTER_KEYS = ("listed", "picked", "executed", "passed", "failed", "skipped", "refused")


def strip_ansi(text: str) -> str:
    """Removes ANSI SGR/CSI escape sequences so summary tokens can be matched."""
    return ANSI_RE.sub("", text)


def parse_summary(text: str) -> dict[str, int] | None:
    """Return counters from the last Blood test summary line in `text`, or None."""
    last: dict[str, int] | None = None
    for raw in text.splitlines():
        clean = strip_ansi(raw).strip()
        match = SUMMARY_RE.match(clean)
        if match:
            last = {key: int(match.group(key)) for key in COUNTER_KEYS}
    return last


def find_seed_only_skips(text: str) -> list[str]:
    """Return test names skipped as seed-only under `--fuzz`."""
    names: list[str] = []
    for raw in text.splitlines():
        clean = strip_ansi(raw).strip()
        match = SEED_ONLY_RE.match(clean)
        if match:
            names.append(match.group("name"))
    return names


def format_counters(summary: dict[str, int]) -> str:
    """Formats summary counters as a stable `key=value` line."""
    return " ".join(f"{key}={summary[key]}" for key in COUNTER_KEYS)


def evaluate_output(text: str, rc: int, *, label: str = "") -> tuple[bool, str]:
    """Evaluate a Blood fuzz/seed run and return `(ok, status_line)`."""
    prefix = f"fuzz-check [{label}]: " if label else "fuzz-check: "
    summary = parse_summary(text)
    seed_only = find_seed_only_skips(text)
    reasons: list[str] = []

    if rc != 0:
        reasons.append(f"exit={rc}")
    if summary is None:
        reasons.append("missing summary line")
    else:
        if summary["executed"] == 0:
            reasons.append("executed=0")
        if summary["failed"] > 0:
            reasons.append(f"failed={summary['failed']}")
        if summary["refused"] > 0:
            reasons.append(f"refused={summary['refused']}")

    if seed_only and reasons:
        reasons.append(f"{len(seed_only)} seed-only skipped (use --seeds START:COUNT)")

    counters = format_counters(summary) if summary is not None else "no-summary"
    if reasons:
        return False, f"{prefix}FAIL ({'; '.join(reasons)}) {counters}"
    return True, f"{prefix}ok {counters}"


def main(argv: list[str] | None = None) -> int:
    """CLI entry point: runs or parses a Blood fuzz/seed run and returns 0 only when valid."""
    parser = argparse.ArgumentParser(
        description="Run a Blood fuzz/seed test command and verify executed>0, failed=0, refused=0."
    )
    parser.add_argument("--label", default="", help="Label included in the final status line.")
    parser.add_argument(
        "--stdin",
        action="store_true",
        help="Parse Blood test output from stdin instead of executing a command.",
    )
    parser.add_argument(
        "--rc",
        type=int,
        default=0,
        help="Exit code to pair with --stdin (default: 0).",
    )
    parser.add_argument("cmd", nargs=argparse.REMAINDER, help="Command after `--`.")
    args = parser.parse_args(argv)

    if args.stdin:
        text = sys.stdin.read()
        ok, line = evaluate_output(text, args.rc, label=args.label)
        print(line, file=sys.stdout if ok else sys.stderr)
        return 0 if ok else 1

    cmd = list(args.cmd)
    if cmd and cmd[0] == "--":
        cmd = cmd[1:]
    if not cmd:
        print("fuzz-check: missing command after `--` (or pass --stdin)", file=sys.stderr)
        return 2

    captured: list[str] = []
    try:
        proc = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
        )
    except OSError as err:
        print(f"fuzz-check [{args.label}]: FAIL (cannot execute command: {err})", file=sys.stderr)
        return 127

    assert proc.stdout is not None
    for raw in proc.stdout:
        sys.stdout.write(raw)
        sys.stdout.flush()
        captured.append(raw)
    rc = proc.wait()

    ok, line = evaluate_output("".join(captured), rc, label=args.label)
    print(line, file=sys.stdout if ok else sys.stderr)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
