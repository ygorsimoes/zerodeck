#!/usr/bin/env python3
"""Fail-closed repository rules enforced by `just lint-infra` (stdlib only, Python 3.10+).

Rules:

1. `lockfile-ban`: no `package-lock.json` or `yarn.lock` anywhere outside `node_modules/` (pnpm
   is the only JavaScript package manager).
2. `pyproject-deps`: `hosts/python/pyproject.toml` must declare `project.dependencies = []`; the
   Python worker host has zero third-party runtime dependencies.
3. `ci-workflow`: `.github/workflows/ci.yml` must keep the required top-level job ids (`blood`,
   `infra`, `python`, `frontend`, `docker`) and every workflow step must call `just` recipes instead
   of invoking `blood check|test|build`, `ruff`, `pyright`, `biome`, `playwright`, `oxlint`, `oxfmt`,
   `knip`, `depcruise`, `vitest`, `tsc`, `vp`, `pagefind` or `shellcheck` inline. Only shell text
   under `run:` is inspected; quote-aware comment stripping keeps `#` inside strings, and comments,
   `uses:` steps and YAML metadata keys such as `name:` are allowlisted.
4. `just-recipe-ref`: every backticked `just <recipe>` reference and every `just <recipe>` command
   inside fenced `bash`/`sh` blocks in `AGENTS.md`, `CONTRIBUTING.md`, `README.md`,
   `docs/**/*.md`, `bench/README.md`, `tools/blood/README.md`,
   `.github/pull_request_template.md`, `deploy/update/RELEASE.md` and `.agents/**/*.md` must name
   a recipe that exists. Inline code spans are scanned across the whole file, including fenced code
   blocks, so copy-pasted examples are checked too; non-recipe placeholders (`just <recipe>`,
   `just ...`, flag-only forms such as `just --list`) are ignored. Public recipes come from
   `just --summary`; private `_` recipes are hidden from `--summary` and are accepted when
   `just --show <name>` succeeds.
5. `orphan-doc`: every `docs/**/*.md` (excluding `docs/superpowers/` and `docs/README.md` itself)
   must be linked from `docs/README.md`, listed explicitly in the `meta.json` of its own
   directory, or, in a directory whose `meta.json` uses the `"..."`/`"*"` auto-include wildcard,
   linked from that directory's `README.md`.
6. `todo-ratchet`: the total number of debt-marker occurrences (the four marker tokens defined in
   `DEBT_MARKERS`, matched on word boundaries) under `apps/`, `packages/`, `hosts/`, `tools/`,
   `scripts/`, `bench/` and `frontend/src/` must not exceed `TODO_CEILING`. Occurrences of the
   retired `TODO(tls_native)` literal kept in regression-test comments/strings are ignored. The
   ceiling is a ratchet: lower it when markers are removed, and never raise it without a reviewed
   reason.
7. `banned-command`: contributor scripts and guides must not contain world-writable file modes or
   system package-manager / immutable-root commands. Forbidden hits are exempted only when the
   same sentence or shell clause is an explicit prohibition or warning: `NEGATIVE_CONTEXT`
   matches `never`, `do not`, `don't`, `does not`, `not run`, `must not`, `cannot`, `avoid`,
   `forbid`, `prohibit`, `warning`, `assert_not_mentions`, or `not install|run|use|disable`.
   Matching ignores Markdown emphasis (`*` and backticks) so `Do **not** run ...` is recognized;
   an unrelated negation in another clause or a trailing comment does not exempt a positive hit.

Violations are printed as `path:line: rule: message` and exit status 1; a clean tree prints
`check-repo-rules: ok` and exits 0.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Iterable, List, Optional, Sequence, Tuple

REQUIRED_CI_JOBS = ("blood", "infra", "python", "frontend", "docker")
SCANNED_DOC_FILES = (
    "AGENTS.md",
    "CONTRIBUTING.md",
    "README.md",
    "bench/README.md",
    "tools/blood/README.md",
    ".github/pull_request_template.md",
    "deploy/update/RELEASE.md",
)
SOURCE_DIRS = ("apps", "packages", "hosts", "tools", "scripts", "bench", "frontend/src")
BANNED_DIRS = ("scripts", "tools", "docs/guides")
PRUNE_DIRS = {".git", "node_modules", "__pycache__", ".blood"}

# Broken up so this file never contains the marker tokens as standalone text.
DEBT_MARKERS = tuple(a + b for a, b in (("TO", "DO"), ("FIX", "ME"), ("HA", "CK"), ("XX", "X")))
DEBT_RE = re.compile(r"\b(?:" + "|".join(DEBT_MARKERS) + r")\b")
# Retired marker literals that remain only in regression tests and comments.
RETIRED_DEBT_LITERALS = ("TO" + "DO(tls_native)",)
TODO_CEILING = 0

# Broken up so this file never contains the banned literal strings as source text.
BANNED_PATTERNS: Sequence[Tuple[re.Pattern[str], str]] = (
    (re.compile(r"\b07" + r"77\b"), "world-writable mode"),
    (re.compile(r"steamos-readonly\s+" + r"disable", re.IGNORECASE), "immutable-root disable command"),
    (re.compile(r"pacman\s+-" + r"S\b"), "system package install command"),
    (re.compile(r"apt\s+" + r"install\b"), "system package install command"),
)
NEGATIVE_CONTEXT = re.compile(
    r"(?:\bnever\b|\bdo\s+not\b|\bdon't\b|\bdoes\s+not\b|\bnot\s+run\b|\bmust\s+not\b|"
    r"\bmustn't\b|\bcannot\b|\bavoid\b|\bforbid(?:s|den)?\b|\bprohibit(?:s|ed|ion)?\b|"
    r"\bwarning\b|\bassert_not_mentions\b|\bnot\s+(?:install|run|use|disable)\b)",
    re.IGNORECASE,
)
CLAUSE_BOUNDARY_RE = re.compile(r"&&|\|\||[;!?]|(?<!\S)#|\.(?=\s|$)")

INLINE_FORBIDDEN: Sequence[Tuple[re.Pattern[str], str]] = (
    (re.compile(r"(?<![\w-])blood\s+(?:check|test|build)(?![\w-])"), "blood check/test/build"),
    (
        re.compile(
            r"(?<![\w/-])"
            r"(?:ruff|pyright|biome|playwright|oxlint|oxfmt|knip|depcruise|vitest|tsc|vp|pagefind|shellcheck)"
            r"(?![\w/-])"
        ),
        "ruff/pyright/biome/playwright/oxlint/oxfmt/knip/depcruise/vitest/tsc/vp/pagefind/shellcheck",
    ),
)


@dataclass(frozen=True)
class Violation:
    path: str
    line: int
    rule: str
    message: str


def _rel(root: Path, path: Path) -> str:
    try:
        return path.resolve().relative_to(root).as_posix()
    except ValueError:
        return str(path)


def _iter_files(root: Path, base: Path) -> Iterable[Path]:
    if not base.exists():
        return
    for dirpath, dirnames, filenames in os.walk(base):
        dirnames[:] = sorted(d for d in dirnames if d not in PRUNE_DIRS)
        for name in sorted(filenames):
            yield Path(dirpath) / name


def _read_text(path: Path) -> Optional[str]:
    try:
        return path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        return None


def check_lockfiles(root: Path) -> List[Violation]:
    violations: List[Violation] = []
    for path in _iter_files(root, root):
        if path.name in ("package-lock.json", "yarn.lock"):
            violations.append(
                Violation(
                    _rel(root, path),
                    1,
                    "lockfile-ban",
                    f"{path.name} is forbidden outside node_modules/; use pnpm and pnpm-lock.yaml",
                )
            )
    return violations


def _dependencies_from_pyproject(text: str) -> Tuple[bool, Optional[int], str]:
    """Return (is_valid_empty_list, line_number, detail) without third-party parsers."""
    dependencies_line: Optional[int] = None
    lines = text.splitlines()
    for index, line in enumerate(lines, 1):
        if re.match(r"^\s*dependencies\s*=", line):
            dependencies_line = index
            break
    try:
        import tomllib  # Python 3.11+; absent on 3.10, covered by the fallback below.
    except ImportError:
        tomllib = None  # type: ignore[assignment]
    if tomllib is not None:
        try:
            data = tomllib.loads(text)
        except Exception as exc:  # tomllib.TOMLDecodeError (3.11+) or subclass.
            return False, dependencies_line, f"cannot parse pyproject.toml: {exc}"
        project = data.get("project")
        if not isinstance(project, dict):
            return False, dependencies_line, "pyproject.toml has no [project] table"
        if "dependencies" not in project:
            return False, dependencies_line, "pyproject.toml [project] omits dependencies = []"
        deps = project.get("dependencies")
        if deps != []:
            return False, dependencies_line, f"pyproject.toml project.dependencies must be [], found {deps!r}"
        return True, dependencies_line, ""

    # Python 3.10 fallback: inspect the [project] table directly.
    project_match = re.search(r"(?ms)^\[project\]\s*$(.*?)(?=^\[|\Z)", text)
    if project_match is None:
        return False, dependencies_line, "pyproject.toml has no [project] table"
    block = project_match.group(1)
    dep_match = re.search(r"(?ms)^\s*dependencies\s*=\s*(\[[^\]]*\])", block)
    if dep_match is None:
        return False, dependencies_line, "pyproject.toml [project] omits dependencies = []"
    if re.sub(r"\s+", "", dep_match.group(1)) != "[]":
        return False, dependencies_line, "pyproject.toml project.dependencies must be []"
    return True, dependencies_line, ""


def check_pyproject(root: Path) -> List[Violation]:
    path = root / "hosts" / "python" / "pyproject.toml"
    if not path.is_file():
        return [Violation("hosts/python/pyproject.toml", 1, "pyproject-deps", "required file is missing")]
    text = _read_text(path)
    if text is None:
        return [Violation("hosts/python/pyproject.toml", 1, "pyproject-deps", "cannot read file as UTF-8")]
    valid, line, detail = _dependencies_from_pyproject(text)
    if valid:
        return []
    return [
        Violation(
            "hosts/python/pyproject.toml",
            line or 1,
            "pyproject-deps",
            detail + " (the Python worker host must keep zero third-party runtime dependencies)",
        )
    ]


def _workflow_shell_lines(text: str) -> Iterable[Tuple[int, str]]:
    """Yield (line_number, shell_text) for `run:` scalars and block scalars only."""
    lines = text.splitlines()
    in_block = False
    block_indent = 0
    for number, line in enumerate(lines, 1):
        stripped = line.strip()
        if in_block:
            indent = len(line) - len(line.lstrip(" "))
            if stripped and not stripped.startswith("#") and indent <= block_indent:
                in_block = False
            else:
                if stripped and not stripped.startswith("#"):
                    yield number, stripped
                continue
        if not stripped or stripped.startswith("#"):
            continue
        match = re.match(r"^(\s*)(?:-\s+)?([A-Za-z0-9_-]+):\s*(.*)$", line)
        if match is None:
            continue
        indent, key, value = len(match.group(1)), match.group(2), match.group(3).strip()
        if key != "run":
            continue
        if value in ("|", "|-", "|+", ">", ">-", ">+"):
            in_block = True
            block_indent = indent
        elif value:
            yield number, value


def _strip_shell_comment(line: str) -> str:
    """Drop an unquoted shell comment while keeping `#` inside quotes or escapes."""
    quote: Optional[str] = None
    escaped = False
    for index, char in enumerate(line):
        if escaped:
            escaped = False
            continue
        if char == "\\" and quote != "'":
            escaped = True
            continue
        if quote is not None:
            if char == quote:
                quote = None
            continue
        if char in ("'", '"'):
            quote = char
            continue
        if char == "#" and (
            index == 0 or line[index - 1].isspace() or line[index - 1] in ";|&()"
        ):
            return line[:index].strip()
    return line.strip()


def check_ci_workflow(root: Path) -> List[Violation]:
    violations: List[Violation] = []
    ci = root / ".github" / "workflows" / "ci.yml"
    if not ci.is_file():
        return [Violation(".github/workflows/ci.yml", 1, "ci-workflow", "required CI workflow is missing")]
    text = _read_text(ci)
    if text is None:
        return [Violation(".github/workflows/ci.yml", 1, "ci-workflow", "cannot read CI workflow as UTF-8")]
    lines = text.splitlines()
    jobs: dict[str, int] = {}
    jobs_line = 1
    for index, line in enumerate(lines):
        if re.match(r"^jobs:\s*(?:#.*)?$", line):
            jobs_line = index + 1
            child_indent: Optional[int] = None
            for offset in range(index + 1, len(lines)):
                current = lines[offset]
                if not current.strip() or current.lstrip().startswith("#"):
                    continue
                indent = len(current) - len(current.lstrip(" "))
                if indent == 0:
                    break
                if child_indent is None:
                    child_indent = indent
                if indent != child_indent:
                    continue
                match = re.match(r"^\s*([A-Za-z0-9_-]+):", current)
                if match:
                    jobs[match.group(1)] = offset + 1
            break
    if not jobs:
        violations.append(
            Violation(
                ".github/workflows/ci.yml",
                jobs_line,
                "ci-workflow",
                "no top-level jobs mapping found; keep jobs: with the required job ids",
            )
        )
    for required in REQUIRED_CI_JOBS:
        if required not in jobs:
            violations.append(
                Violation(
                    ".github/workflows/ci.yml",
                    jobs_line,
                    "ci-workflow",
                    f"missing required job id '{required}' (branch protection expects {', '.join(REQUIRED_CI_JOBS)})",
                )
            )

    workflow_files = []
    workflows_dir = root / ".github" / "workflows"
    if workflows_dir.is_dir():
        workflow_files = sorted(
            list(workflows_dir.glob("*.yml")) + list(workflows_dir.glob("*.yaml"))
        )
    for workflow in workflow_files:
        workflow_text = _read_text(workflow)
        if workflow_text is None:
            violations.append(
                Violation(_rel(root, workflow), 1, "ci-workflow", "cannot read workflow as UTF-8")
            )
            continue
        for number, raw in _workflow_shell_lines(workflow_text):
            shell_line = _strip_shell_comment(raw)
            if not shell_line:
                continue
            for pattern, label in INLINE_FORBIDDEN:
                if pattern.search(shell_line):
                    violations.append(
                        Violation(
                            _rel(root, workflow),
                            number,
                            "ci-workflow",
                            f"inline '{label}' invocation bypasses just; move the command into a justfile recipe and call `just <recipe>` from CI",
                        )
                    )
                    break
    return violations


def _load_just_recipes(root: Path, just_bin: str) -> set[str]:
    try:
        completed = subprocess.run(
            [just_bin, "--summary"],
            cwd=root,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise RuntimeError(f"cannot run `{just_bin} --summary`: {exc}") from exc
    if completed.returncode != 0:
        raise RuntimeError(
            f"`{just_bin} --summary` failed in {root}: {completed.stderr.strip() or completed.stdout.strip()}"
        )
    return set(completed.stdout.split())


def _recipe_exists(root: Path, just_bin: str, recipes: set[str], name: str, cache: dict[str, bool]) -> bool:
    if name in recipes:
        return True
    if not name.startswith("_"):
        return False
    if name not in cache:
        try:
            completed = subprocess.run(
                [just_bin, "--show", name],
                cwd=root,
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            )
            cache[name] = completed.returncode == 0
        except (OSError, subprocess.TimeoutExpired):
            cache[name] = False
    return cache[name]


def _recipe_name_from_token(token: str) -> Optional[str]:
    name = token.strip("\"'")
    if not name:
        return None
    if name.startswith(("<", "[", "-", "{", "$", "…", ".")):
        return None
    return name


def _shell_recipe_names(line: str) -> Iterable[str]:
    """Yield recipe names referenced by `just` commands on one fenced shell line."""
    shell_line = _strip_shell_comment(line)
    if not shell_line:
        return
    try:
        lexer = shlex.shlex(shell_line, posix=True, punctuation_chars=";&|()")
        lexer.whitespace_split = True
        tokens = list(lexer)
    except ValueError:
        return
    expect_command = True
    index = 0
    while index < len(tokens):
        token = tokens[index]
        if token in (";", "&", "&&", "|", "||", "(", ")"):
            expect_command = True
            index += 1
            continue
        if not expect_command:
            index += 1
            continue
        if re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", token):
            index += 1
            continue
        expect_command = False
        if token == "just" or token.endswith("/just"):
            arg_index = index + 1
            while arg_index < len(tokens):
                argument = tokens[arg_index]
                if argument in (";", "&", "&&", "|", "||", "(", ")"):
                    break
                if argument.startswith("-"):
                    arg_index += 1
                    continue
                name = _recipe_name_from_token(argument)
                if name:
                    yield name
                break
        index += 1


def check_just_references(root: Path, just_bin: str) -> List[Violation]:
    violations: List[Violation] = []
    try:
        recipes = _load_just_recipes(root, just_bin)
    except RuntimeError as exc:
        return [Violation("justfile", 1, "just-recipe-ref", str(exc))]
    files: List[Path] = []
    for relative in SCANNED_DOC_FILES:
        candidate = root / relative
        if candidate.is_file():
            files.append(candidate)
    docs = root / "docs"
    if docs.is_dir():
        files.extend(sorted(p for p in docs.rglob("*.md") if p.is_file()))
    agents = root / ".agents"
    if agents.is_dir():
        files.extend(sorted(p for p in agents.rglob("*.md") if p.is_file()))
    private_cache: dict[str, bool] = {}
    for path in sorted(set(files)):
        text = _read_text(path)
        if text is None:
            continue
        lines = text.splitlines()
        seen: set[Tuple[int, str]] = set()

        def record(number: int, name: str) -> None:
            key = (number, name)
            if key in seen:
                return
            seen.add(key)
            if not _recipe_exists(root, just_bin, recipes, name, private_cache):
                violations.append(
                    Violation(
                        _rel(root, path),
                        number,
                        "just-recipe-ref",
                        f"`just {name}` does not exist in `just --summary`; update the reference or add the recipe",
                    )
                )

        for number, line in enumerate(lines, 1):
            for match in re.finditer(r"`([^`\n]+)`", line):
                span = match.group(1).strip()
                if not re.match(r"^just\s+", span):
                    continue
                rest = re.sub(r"^just\s+", "", span).strip()
                if not rest:
                    continue
                name = _recipe_name_from_token(rest.split()[0])
                if name:
                    record(number, name)

        in_fence = False
        fence_char = ""
        fence_len = 0
        fence_is_shell = False
        for number, line in enumerate(lines, 1):
            fence = re.match(r"^\s*(`{3,}|~{3,})(.*)$", line)
            if in_fence:
                if (
                    fence
                    and fence.group(1)[0] == fence_char
                    and len(fence.group(1)) >= fence_len
                    and not fence.group(2).strip()
                ):
                    in_fence = False
                    fence_is_shell = False
                    continue
                if fence_is_shell:
                    for name in _shell_recipe_names(line):
                        record(number, name)
                continue
            if fence:
                marker = fence.group(1)
                info = fence.group(2).strip().split()
                language = info[0].lower() if info else ""
                in_fence = True
                fence_char = marker[0]
                fence_len = len(marker)
                fence_is_shell = language in ("bash", "sh")
    return violations


def _doc_links(readme: Path) -> set[Path]:
    links: set[Path] = set()
    text = _read_text(readme)
    if text is None:
        return links
    for match in re.finditer(r"\[[^\]]*\]\(([^)\s]+)(?:\s+[^)]*)?\)", text):
        target = match.group(1).strip().strip("<>")
        if not target or target.startswith(("#", "http://", "https://", "mailto:")):
            continue
        target = target.split("#", 1)[0]
        if not target:
            continue
        try:
            links.add((readme.parent / target).resolve())
        except OSError:
            continue
    return links


def _directory_meta_match(path: Path) -> str:
    meta = path.parent / "meta.json"
    if not meta.is_file():
        return "none"
    try:
        data = json.loads(meta.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return "none"
    pages = data.get("pages") if isinstance(data, dict) else None
    if not isinstance(pages, list):
        return "none"
    wildcard = False
    for entry in pages:
        if not isinstance(entry, str):
            continue
        if entry in ("...", "*"):
            wildcard = True
        elif entry == path.stem or entry == path.name:
            return "explicit"
    return "wildcard" if wildcard else "none"


def check_orphan_docs(root: Path) -> List[Violation]:
    docs = root / "docs"
    if not docs.is_dir():
        return []
    readme = docs / "README.md"
    if not readme.is_file():
        return [Violation("docs/README.md", 1, "orphan-doc", "documentation index is missing")]
    linked = _doc_links(readme)
    directory_links: dict[Path, set[Path]] = {}
    violations: List[Violation] = []
    for path in sorted(docs.rglob("*.md")):
        if not path.is_file():
            continue
        relative_parts = path.relative_to(docs).parts
        if "superpowers" in relative_parts:
            continue
        if path.resolve() == readme.resolve():
            continue
        resolved = path.resolve()
        if resolved in linked:
            continue
        meta_match = _directory_meta_match(path)
        if meta_match == "explicit":
            continue
        if meta_match == "wildcard":
            directory_readme = path.parent / "README.md"
            if directory_readme.is_file():
                key = directory_readme.resolve()
                if key not in directory_links:
                    directory_links[key] = _doc_links(directory_readme)
                if resolved in directory_links[key]:
                    continue
        violations.append(
            Violation(
                _rel(root, path),
                1,
                "orphan-doc",
                f"page is neither linked from docs/README.md nor listed in {_rel(root, path.parent / 'meta.json')}",
            )
        )
    return violations


def check_todo_ratchet(root: Path) -> List[Violation]:
    matches: List[Tuple[str, int, str]] = []
    for directory in SOURCE_DIRS:
        base = root / directory
        if not base.exists():
            continue
        for path in _iter_files(root, base):
            text = _read_text(path)
            if text is None:
                continue
            relative = _rel(root, path)
            for number, line in enumerate(text.splitlines(), 1):
                scan_line = line
                for retired in RETIRED_DEBT_LITERALS:
                    scan_line = scan_line.replace(retired, "")
                for match in DEBT_RE.finditer(scan_line):
                    matches.append((relative, number, match.group(0)))
    if len(matches) <= TODO_CEILING:
        return []
    violations: List[Violation] = []
    for relative, number, marker in matches:
        violations.append(
            Violation(
                relative,
                number,
                "todo-ratchet",
                f"debt marker {marker!r} count {len(matches)} exceeds the ratchet ceiling of {TODO_CEILING}; "
                "remove stale markers before adding new ones (lower TODO_CEILING as markers are retired)",
            )
        )
    return violations


def _normalize_for_negation(line: str) -> str:
    return line.replace("*", "").replace("`", "")


def _clause_for_span(line: str, start: int, end: int) -> str:
    clause_start = 0
    for match in CLAUSE_BOUNDARY_RE.finditer(line, 0, start):
        clause_start = match.end()
    clause_end = len(line)
    trailing = CLAUSE_BOUNDARY_RE.search(line, end)
    if trailing is not None:
        clause_end = trailing.start()
    return line[clause_start:clause_end]


def _has_negative_context(line: str, start: int, end: int) -> bool:
    clause = _clause_for_span(line, start, end)
    normalized = _normalize_for_negation(clause)
    return bool(NEGATIVE_CONTEXT.search(clause) or NEGATIVE_CONTEXT.search(normalized))


def check_banned_patterns(root: Path) -> List[Violation]:
    violations: List[Violation] = []
    for directory in BANNED_DIRS:
        base = root / directory
        if not base.exists():
            continue
        for path in _iter_files(root, base):
            text = _read_text(path)
            if text is None:
                continue
            relative = _rel(root, path)
            for number, line in enumerate(text.splitlines(), 1):
                hit_labels: List[str] = []
                for pattern, label in BANNED_PATTERNS:
                    for match in pattern.finditer(line):
                        if _has_negative_context(line, match.start(), match.end()):
                            continue
                        hit_labels.append(label)
                        break
                for label in hit_labels:
                    violations.append(
                        Violation(
                            relative,
                            number,
                            "banned-command",
                            f"forbidden {label} in contributor materials; use a user-space path instead "
                            "(document explicit prohibitions in a warning/negative sentence)",
                        )
                    )
    return violations


def run_all(root: Path, just_bin: str = "just") -> List[Violation]:
    violations: List[Violation] = []
    violations.extend(check_lockfiles(root))
    violations.extend(check_pyproject(root))
    violations.extend(check_ci_workflow(root))
    violations.extend(check_just_references(root, just_bin))
    violations.extend(check_orphan_docs(root))
    violations.extend(check_todo_ratchet(root))
    violations.extend(check_banned_patterns(root))
    return sorted(violations, key=lambda v: (v.path, v.line, v.rule, v.message))


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Fail-closed repository rules for ZeroDeck.")
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="repository root (default: parent of tools/)",
    )
    parser.add_argument("--just-bin", default="just", help="just executable (default: just)")
    args = parser.parse_args(argv)
    root = args.root.resolve()
    violations = run_all(root, args.just_bin)
    if violations:
        for violation in violations:
            print(
                f"{violation.path}:{violation.line}: {violation.rule}: {violation.message}",
                file=sys.stderr,
            )
        print(f"check-repo-rules: {len(violations)} violation(s)", file=sys.stderr)
        return 1
    print("check-repo-rules: ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
