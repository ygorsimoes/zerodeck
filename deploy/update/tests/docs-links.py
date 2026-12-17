#!/usr/bin/env python3
"""Check relative links in Markdown files against the tree they are shipped in.

Usage:
    docs-links.py check <root> [--require PATH ...]

The checker ignores fenced code, inline code, HTML comments, absolute URLs and anchors. It validates
the destination file or directory, and checks the fragment against the headings of a local Markdown
target. This is intentionally small and stdlib-only so it runs in the release container and against
an extracted manual archive.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path
from urllib.parse import unquote, urlsplit

FENCED = re.compile(r"^ {0,3}```[^\n]*\n.*?^ {0,3}```[^\n]*$", re.MULTILINE | re.DOTALL)
COMMENT = re.compile(r"<!--.*?-->", re.DOTALL)
INLINE_CODE = re.compile(r"`[^`\n]*`")
LINK = re.compile(r"\]\(\s*<?([^)\s>]+)>?(?:\s+[\"'][^\"']*[\"'])?\s*\)")
REFERENCE = re.compile(r"^\s{0,3}\[[^\]\n]+\]:\s*<?([^\s>]+)>?", re.MULTILINE)
HTML = re.compile(r"\b(?:href|src|srcset)\s*=\s*\"([^\"]+)\"")
HEADING = re.compile(r"^#{1,6}\s+(.+?)\s*#*\s*$", re.MULTILINE)


def strip_non_content(text: str) -> str:
    text = FENCED.sub("", text)
    text = COMMENT.sub("", text)
    return INLINE_CODE.sub("", text)


def slugify(heading: str) -> str:
    text = re.sub(r"<[^>]+>", "", heading)
    text = text.replace("`", "").strip().lower()
    text = re.sub(r"[^\w\s-]", "", text, flags=re.UNICODE)
    return re.sub(r"\s", "-", text)


def anchors(path: Path) -> set[str]:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return set()
    counts: dict[str, int] = {}
    found: set[str] = set()
    for heading in HEADING.findall(INLINE_CODE.sub(lambda match: match.group(0).strip("`"), COMMENT.sub("", FENCED.sub("", text)))):
        slug = slugify(heading)
        occurrence = counts.get(slug, 0)
        counts[slug] = occurrence + 1
        found.add(slug if occurrence == 0 else f"{slug}-{occurrence}")
    return found


def references(text: str) -> list[tuple[int, str]]:
    text = strip_non_content(text)
    found: list[tuple[int, str]] = []
    for pattern in (LINK, REFERENCE, HTML):
        for match in pattern.finditer(text):
            line = text.count("\n", 0, match.start(1)) + 1
            raw = match.group(1).strip()
            if pattern is HTML and " " in raw and pattern.pattern.startswith(r"\b(?:href|src|srcset)"):
                # srcset holds "url descriptor" pairs; validate only the URL.
                raw = raw.split()[0]
            found.append((line, raw))
    return found


def check(root: Path, required: list[str]) -> int:
    failures = 0
    for name in required:
        if not (root / name).exists():
            print(f"missing required documentation: {name}", file=sys.stderr)
            failures += 1
    for source in sorted(root.rglob("*.md")):
        relative = source.relative_to(root)
        if any(
            part in {".git", "node_modules", "target", ".superpowers", ".ci-cache", "website"}
            for part in relative.parts
        ):
            continue
        # The design archive is local-only and intentionally gitignored.
        if relative.parts[:2] == ("docs", "superpowers"):
            continue
        try:
            text = source.read_text(encoding="utf-8")
        except OSError as error:
            print(f"{source}: unreadable: {error}", file=sys.stderr)
            failures += 1
            continue
        for line, raw in references(text):
            parsed = urlsplit(raw)
            if parsed.scheme or parsed.netloc:
                continue
            if not parsed.path and not parsed.fragment:
                continue
            if parsed.path:
                target = unquote(parsed.path)
                base = root if target.startswith("/") else source.parent
                destination = (root / target.lstrip("/")) if target.startswith("/") else (base / target)
                destination = destination.resolve()
            else:
                destination = source
            if not destination.exists():
                print(f"broken link: {source}:{line}: {raw}", file=sys.stderr)
                failures += 1
                continue
            if parsed.fragment and destination.is_file() and destination.suffix == ".md":
                if parsed.fragment not in anchors(destination):
                    print(
                        f"broken anchor: {source}:{line}: {raw}",
                        file=sys.stderr,
                    )
                    failures += 1
    return failures


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    check_parser = subparsers.add_parser("check")
    check_parser.add_argument("root", type=Path)
    check_parser.add_argument("--require", action="append", default=[], metavar="PATH")
    arguments = parser.parse_args(argv)
    root = arguments.root.resolve()
    if not root.is_dir():
        parser.error(f"root is not a directory: {root}")
    failures = check(root, arguments.require)
    if failures:
        print(f"documentation check failed: {failures} problem(s)", file=sys.stderr)
        return 1
    print(f"documentation links ok: {root}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
